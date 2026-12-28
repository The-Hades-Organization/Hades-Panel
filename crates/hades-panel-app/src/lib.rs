//! App gpui do painel do Hades: o trilho, a página aberta (Visão geral, Loop e Fila de gates aqui; as outras em
//! `telas`), a barra de estado, a paleta Ctrl K e a casca (`casca`: ações, confirmação, toasts, folhas de job e de
//! log, comandos das páginas e o modo congelado). Ctrl B recolhe o trilho. Por cima de tudo, o tour guiado (`tours`)
//! e os diálogos do plugin do projeto (`plugins`), cujas páginas entram no trilho.

pub mod acoes;
pub mod argos;
pub mod casca;
pub mod casca_vm;
pub mod confirmacao;
pub mod embutidas;
pub mod embutidas_vm;
pub mod job_ao_vivo;
pub mod jobs_vm;
pub mod navegacao;
pub mod plugin_vm;
pub mod plugins;
pub mod service;
pub mod telas;
pub mod tours;
pub mod tours_vm;
pub mod vm;

use std::rc::Rc;
use std::time::Duration;

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use hades_core::Env;
use hades_ui::components::{
    Button, CommandPalette, Dot, EmptyState, Kbd, PageHeader, PaletteItem, Rail, RailBrand,
    RailGroup, RailItem, Sparkline, StatusBar,
};
use hades_ui::icons::{Icon, IconName};
use hades_ui::tokens::size;
use hades_ui::{Palette, Tone, palette};

use crate::acoes::Pedido;
use crate::casca::{Casca, EventoCasca};
use crate::casca_vm::{Aviso, ComandoCasca};
use crate::embutidas::{Aberta, Registro};
use crate::embutidas_vm::{Destino, GrupoFerramenta};
use crate::service::Dados;
use crate::tours::Ancorar;
use crate::vm::{Historico, Leitura, Pagina, Tarefa, Tom, VisaoGeral};

pub const NOME: &str = "Hades";

/// Como a janela abre: a página, a ferramenta embutida no corpo, a paleta aberta, o detalhe do primeiro gate da Fila
/// e o tour da página. Serve às flags `--tela`, `--ferramenta`, `--paleta`, `--detalhe` e `--tour` do binário.
#[derive(Clone, Debug, Default)]
pub struct Abertura {
    pub pagina: Option<String>,
    pub ferramenta: Option<(String, String)>,
    pub paleta: bool,
    pub detalhe: bool,
    /// O tour da página aberto no passo dado (0 é o primeiro).
    pub tour: Option<usize>,
}

/// Intervalo da amostra periódica: snapshot e fila relidos no executor de fundo.
const PERIODO_MS: u64 = 15_000;

pub struct PanelView {
    env: Env,
    pagina: &'static Pagina,
    recolhida: bool,
    paleta: bool,
    foco: FocusHandle,
    dados: Option<Dados>,
    aviso: Option<String>,
    historico: Historico,
    tarefa: Tarefa,
    detalhe: Option<telas::Detalhe>,
    visao_fila: telas::fila::Visao,
    historico_fila: telas::fila::HistoricoFila,
    tela: Option<telas::Tela>,
    registros: Vec<Registro>,
    grupos_ferramentas: Vec<GrupoFerramenta>,
    /// Views de ferramenta já abertas: seguem vivas ao trocar de página.
    abertas: Vec<(&'static str, Rc<dyn Aberta>)>,
    /// Ferramenta e tela no corpo, no lugar da página.
    ferramenta: Option<(&'static str, &'static str)>,
    casca: Entity<Casca>,
    tours: Entity<tours::Tours>,
    plugins: Entity<plugins::Plugins>,
    /// A página de plugin aberta no corpo, no lugar da página.
    plugin: Option<(String, Entity<plugins::PaginaPluginView>)>,
    /// Sem o Argos embutido: se o `argos-app` está no `PATH` (ou o link do canvas web).
    argos: Option<argos::Estado>,
    /// A página Argos foi pedida sem janela à mão (Visão geral, paleta, `navegacao::ir`): o próximo desenho leva o
    /// corpo à primeira tela do Argos embutido.
    ir_argos: bool,
    /// Uma view solta ao sair (`Registro::solta_ao_sair`) podia ter o foco: o próximo desenho devolve o foco ao
    /// painel se ninguém mais o tem.
    refocar: bool,
    /// Abre o detalhe do primeiro gate na primeira leitura da Fila (`Abertura::detalhe`).
    abrir_detalhe: bool,
    /// Ações e cartões da Visão geral (ciclo, Agora, Atenção, endereços, túnel, diagnóstico, disco).
    visao: Option<(
        Entity<telas::visao_geral::VisaoGeralExtra>,
        gpui::Subscription,
    )>,
    /// Diálogos Subir/Atualizar o Hades.
    dialogos: Entity<telas::dialogos::Dialogos>,
}

fn tone(t: Tom) -> Tone {
    match t {
        Tom::Ok => Tone::Ok,
        Tom::Aviso => Tone::Warn,
        Tom::Ruim => Tone::Bad,
        Tom::Parado => Tone::Neutral,
        Tom::Ocupado => Tone::Busy,
    }
}

fn cor(p: &Palette, t: Option<Tom>) -> gpui::Hsla {
    match t {
        Some(Tom::Aviso) => p.warn,
        Some(Tom::Ruim) => p.bad,
        _ => p.fg,
    }
}

impl PanelView {
    pub fn new(env: Env, foco: FocusHandle, cx: &mut Context<Self>) -> Self {
        Self::new_com(env, foco, &Abertura::default(), cx)
    }

    pub fn new_com(
        env: Env,
        foco: FocusHandle,
        abertura: &Abertura,
        cx: &mut Context<Self>,
    ) -> Self {
        let pagina = abertura
            .pagina
            .as_deref()
            .and_then(vm::por_id)
            .unwrap_or_else(|| vm::por_id(vm::VISAO_GERAL).expect("Visão geral no trilho"));
        let casca = casca::instalar(env.clone(), cx);
        let dialogos = telas::dialogos::instalar(env.clone(), cx);
        let mut v = Self {
            env: env.clone(),
            pagina,
            recolhida: false,
            paleta: abertura.paleta,
            foco,
            dados: None,
            aviso: None,
            historico: Historico::default(),
            tarefa: Tarefa::default(),
            detalhe: None,
            visao_fila: telas::fila::Visao::default(),
            historico_fila: telas::fila::HistoricoFila::default(),
            tela: None,
            registros: embutidas::registros(),
            grupos_ferramentas: Vec::new(),
            abertas: Vec::new(),
            ferramenta: None,
            casca,
            tours: tours::instalar(env.clone(), pagina.id, cx),
            plugins: plugins::instalar(env.clone(), cx),
            plugin: None,
            argos: None,
            ir_argos: false,
            refocar: false,
            abrir_detalhe: abertura.detalhe,
            visao: None,
            dialogos,
        };
        let ligadas: Vec<_> = v.registros.iter().map(|r| r.ligada).collect();
        let ocupados: Vec<&str> = vm::paginas().map(|p| p.rotulo).collect();
        v.grupos_ferramentas = embutidas_vm::grupos(&ligadas, &ocupados);
        if let Some(passo) = abertura.tour {
            tours::iniciar_em(pagina.id, passo, cx);
        }
        cx.subscribe(&v.casca, |v, _, e: &EventoCasca, cx| match e {
            EventoCasca::Mudou => v.recarregar_em(Duration::from_millis(500), cx),
            EventoCasca::Ir(id) => {
                if let Some(p) = vm::por_id(id) {
                    v.ir(p, cx);
                }
            }
        })
        .detach();
        cx.observe(&v.plugins, |_, _, cx| cx.notify()).detach();
        let alvo = cx.entity().downgrade();
        navegacao::instalar(
            move |id, cx| {
                let _ = alvo.update(cx, |v, cx| v.ir_id(id, cx));
            },
            cx,
        );
        if v.pagina.id == vm::ARGOS {
            if v.argos_embutido() {
                v.pagina = vm::por_id(vm::VISAO_GERAL).expect("Visão geral no trilho");
                v.ir_argos = true;
            } else {
                v.consultar_argos(cx);
            }
        }
        v.tela = telas::Tela::abrir(v.pagina.id, &v.env, cx);
        v.garantir_visao(cx);
        v.recarregar(cx);
        v
    }

    /// Cria (na Visão geral) ou solta (nas outras páginas) a entidade das ações e cartões da Visão geral.
    fn garantir_visao(&mut self, cx: &mut Context<Self>) {
        if self.pagina.id != vm::VISAO_GERAL {
            self.visao = None;
            return;
        }
        if self.visao.is_some() {
            return;
        }
        let e = telas::visao_geral::criar(self.env.clone(), cx);
        if let Some(d) = &self.dados {
            e.update(cx, |x, cx| x.definir(&d.snapshot, cx));
        }
        let sub = cx.subscribe(&e, |v, _, ev: &telas::visao_geral::EventoVisao, cx| {
            let telas::visao_geral::EventoVisao::Ir(id) = ev;
            if let Some(pg) = vm::por_id(id) {
                v.ir(pg, cx);
            }
        });
        self.visao = Some((e, sub));
    }

    /// Lê snapshot e fila no executor de fundo; resultado de uma geração velha é descartado.
    fn recarregar(&mut self, cx: &mut Context<Self>) {
        let Some(g) = self.tarefa.iniciar() else {
            return;
        };
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { service::carregar(env, false) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if !v.tarefa.concluir(g) {
                    return;
                }
                match r {
                    Ok(d) => {
                        v.historico
                            .registrar(vm::ponto(d.t_ms, &d.snapshot, &d.fila));
                        v.historico_fila.registrar(d.t_ms, &d.fila);
                        if std::mem::take(&mut v.abrir_detalhe) && v.pagina.id == "queue" {
                            let fila = telas::fila::FilaVm::de(&d.fila);
                            v.detalhe = fila.lista().next().and_then(|g| fila.detalhe(&g.pid));
                        }
                        telas::dialogos::definir_snapshot(&d.snapshot, cx);
                        if let Some((x, _)) = &v.visao {
                            x.update(cx, |x, cx| x.definir(&d.snapshot, cx));
                        }
                        v.dados = Some(d);
                        v.aviso = None;
                    }
                    Err(e) => v.aviso = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Amostra periódica enquanto a janela existir.
    pub fn iniciar(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(PERIODO_MS))
                    .await;
                let tique = this.update(cx, |v, cx| {
                    if !casca::congelado(cx) {
                        v.recarregar(cx);
                    }
                });
                if tique.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Relê a amostra depois de `espera` (`setTimeout(refresh, 500)` depois de lançar uma ação).
    fn recarregar_em(&mut self, espera: Duration, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(espera).await;
            let _ = this.update(cx, |v, cx| v.recarregar(cx));
        })
        .detach();
    }

    /// Ação escolhida na paleta: a casca confirma (pelo catálogo), lança e avisa.
    fn pedir_acao(&mut self, p: Pedido, cx: &mut Context<Self>) {
        casca::lancar(p, cx);
    }

    /// Comando fixo da casca escolhido na paleta.
    fn comando_casca(&mut self, c: ComandoCasca, cx: &mut Context<Self>) {
        match c {
            ComandoCasca::Reiniciar(svc) => {
                casca::lancar(Pedido::new("svc").op("restart").lista("targets", [svc]), cx)
            }
            ComandoCasca::Log(svc) => casca::abrir_log(format!("svc:{svc}"), svc, cx),
            ComandoCasca::VerStatus => casca::abrir_log("doc:STATUS.md", "STATUS.md", cx),
            ComandoCasca::Congelar => {
                let sim = !casca::congelado(cx);
                casca::congelar(sim, cx);
                cx.notify();
            }
            ComandoCasca::Tema => {
                hades_ui::toggle_mode(cx);
                cx.refresh_windows();
            }
            ComandoCasca::Trilho => {
                self.recolhida = !self.recolhida;
                cx.notify();
            }
        }
    }

    /// O Argos veio embutido neste binário (feature `argos`).
    fn argos_embutido(&self) -> bool {
        self.registros.iter().any(|r| r.ligada.info.id == argos::ID)
    }

    /// Solta as views de ferramenta que não ficam vivas fora do corpo (o Argos), menos a que está nele.
    fn soltar_as_de_fora(&mut self) {
        let fica = self.ferramenta.map(|f| f.0);
        let registros = &self.registros;
        let antes = self.abertas.len();
        self.abertas.retain(|(id, _)| {
            Some(*id) == fica
                || !registros
                    .iter()
                    .any(|r| r.ligada.info.id == *id && r.solta_ao_sair)
        });
        if self.abertas.len() != antes {
            self.refocar = true;
        }
    }

    /// A ferramenta no corpo pode ter ido sozinha para outra tela dela (o Argos, pelo "ver histórico" da coluna): o
    /// trilho passa a destacar essa.
    fn seguir_a_ferramenta(&mut self, cx: &App) {
        if let Some((f, t)) = self.ferramenta
            && let Some((_, a)) = self.abertas.iter().find(|(id, _)| *id == f)
        {
            let agora = a.tela(cx);
            if agora != t {
                self.ferramenta = Some((f, agora));
            }
        }
    }

    /// Procura o `argos-app` (e, sem ele, o link do canvas web) no executor de fundo.
    fn consultar_argos(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async { argos::consultar() })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.argos = Some(r);
                cx.notify();
            });
        })
        .detach();
    }

    /// Abre a tela `tela` da ferramenta `id`, criando a view dela na primeira vez.
    fn ir_ferramenta(
        &mut self,
        id: &str,
        tela: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Rc<dyn Aberta>> {
        let item = embutidas_vm::item(&self.grupos_ferramentas, id, tela)?;
        let (fid, tid) = (item.ferramenta, item.tela);
        let aberta = match self.abertas.iter().find(|(f, _)| *f == fid) {
            Some((_, a)) => {
                a.ir(tid, cx);
                a.clone()
            }
            None => {
                let r = self.registros.iter().find(|r| r.ligada.info.id == fid)?;
                let cwd = std::env::current_dir().unwrap_or_default();
                let a = (r.abrir)(self.env.clone(), cwd, tid, window, cx);
                self.abertas.push((fid, a.clone()));
                a
            }
        };
        self.ferramenta = Some((fid, tid));
        self.plugin = None;
        self.soltar_as_de_fora();
        tours::pagina_mudou(fid, cx);
        self.tela = None;
        self.detalhe = None;
        cx.notify();
        Some(aberta)
    }

    /// Roda o comando `comando` da ferramenta `id`, levando o corpo para ela (na primeira tela, se ainda não aberta).
    fn rodar(&mut self, id: &str, comando: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.ferramenta.map(|f| f.0) == Some(id)
            && let Some((_, a)) = self.abertas.iter().find(|(f, _)| *f == id)
        {
            let a = a.clone();
            a.executar(comando, window, cx);
            return;
        }
        let primeira = self
            .grupos_ferramentas
            .iter()
            .flat_map(|g| g.itens.iter())
            .find(|i| i.ferramenta == id)
            .map(|i| i.tela);
        if let Some(a) = primeira.and_then(|t| self.ir_ferramenta(id, t, window, cx)) {
            a.executar(comando, window, cx);
        }
    }

    fn ir(&mut self, pagina: &'static Pagina, cx: &mut Context<Self>) {
        if pagina.id == vm::ARGOS && self.argos_embutido() {
            self.ir_argos = true;
            cx.notify();
            return;
        }
        if self.pagina.id != pagina.id {
            casca::limpar_comandos(self.pagina.id, cx);
        }
        self.ferramenta = None;
        self.plugin = None;
        self.soltar_as_de_fora();
        if pagina.id == vm::ARGOS {
            self.consultar_argos(cx);
        }
        self.pagina = pagina;
        tours::pagina_mudou(pagina.id, cx);
        self.detalhe = None;
        self.tela = telas::Tela::abrir(pagina.id, &self.env, cx);
        self.garantir_visao(cx);
        cx.notify();
    }

    /// Abre a página `id`, do núcleo ou de plugin (`navegacao::ir`).
    fn ir_id(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(pg) = vm::por_id(id) {
            self.ir(pg, cx);
        } else if let Some(pg) = plugins::pagina(id, cx) {
            self.ir_plugin(pg, cx);
        }
    }

    /// Abre a página de um plugin: o corpo é a vista genérica das rotas e ações dele.
    fn ir_plugin(&mut self, pg: plugin_vm::PaginaPlugin, cx: &mut Context<Self>) {
        casca::limpar_comandos(self.pagina.id, cx);
        self.ferramenta = None;
        self.soltar_as_de_fora();
        self.tela = None;
        self.detalhe = None;
        tours::pagina_mudou(&pg.id, cx);
        let id = pg.id.clone();
        self.plugin = Some((id, cx.new(|cx| plugins::PaginaPluginView::new(pg, cx))));
        cx.notify();
    }

    fn rail(&self, cx: &mut Context<Self>) -> Rail {
        let recolhimento = cx.entity();
        let selecao = cx.entity();
        let mut grupos: Vec<RailGroup> = Vec::new();
        let doplugin = plugins::paginas(cx);
        // com o Argos embutido, o item fixo dá lugar ao grupo dele, com as telas
        let argos_embutido = self.argos_embutido();
        for g in plugins::grupos_trilho(cx) {
            let itens: Vec<RailItem> = g
                .ids
                .iter()
                .filter(|id| !(argos_embutido && id.as_str() == vm::ARGOS))
                .filter_map(|id| match vm::por_id(id) {
                    Some(pg) => Some(RailItem::new(pg.rotulo).icon(pg.icone)),
                    None => doplugin
                        .iter()
                        .find(|p| p.id == *id)
                        .map(|p| RailItem::new(p.rotulo.clone()).icon(p.icone)),
                })
                .collect();
            let so_o_argos = argos_embutido && !g.ids.is_empty() && itens.is_empty();
            if !so_o_argos {
                grupos.push(RailGroup::new(g.titulo.clone(), itens));
            }
            if g.titulo == vm::FERRAMENTAS {
                grupos.extend(self.grupos_ferramentas.iter().map(|g| {
                    RailGroup::new(
                        g.titulo,
                        g.itens
                            .iter()
                            .map(|i| RailItem::new(i.rotulo.clone()).icon(i.icone)),
                    )
                }));
            }
        }
        let selecionado = self
            .ferramenta
            .and_then(|(f, t)| embutidas_vm::item(&self.grupos_ferramentas, f, t))
            .map_or_else(
                || SharedString::from(self.pagina.rotulo),
                |i| SharedString::from(i.rotulo.clone()),
            );
        let selecionado = match &self.plugin {
            Some((id, _)) => doplugin
                .iter()
                .find(|p| p.id == *id)
                .map_or(selecionado, |p| SharedString::from(p.rotulo.clone())),
            None => selecionado,
        };
        let projeto = self
            .dados
            .as_ref()
            .and_then(|d| d.snapshot["instance"]["project"].as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("—")
            .to_owned();
        let rodape = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .text_size(px(size::META))
            .child(projeto)
            .child(Kbd::new("Ctrl K"));
        Rail::new(grupos)
            .brand(RailBrand::hades())
            .theme_toggle()
            .footer(rodape)
            .collapsed(self.recolhida)
            .on_collapse(move |recolher, _, cx| {
                recolhimento.update(cx, |v, cx| {
                    v.recolhida = recolher;
                    cx.notify();
                });
            })
            .on_select(move |rotulo, window, cx| {
                selecao.update(cx, |v, cx| {
                    if let Some(pg) = vm::por_rotulo(rotulo) {
                        v.ir(pg, cx);
                    } else if let Some(i) = embutidas_vm::por_rotulo(&v.grupos_ferramentas, rotulo)
                    {
                        let (f, t) = (i.ferramenta, i.tela);
                        v.ir_ferramenta(f, t, window, cx);
                    } else if let Some(pg) = plugins::por_rotulo(rotulo, cx) {
                        v.ir_plugin(pg, cx);
                    }
                });
            })
            .selected(selecionado)
    }

    fn corpo(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        if let Some((f, _)) = self.ferramenta
            && let Some((_, a)) = self.abertas.iter().find(|(id, _)| *id == f)
        {
            return a.elemento();
        }
        if let Some((_, e)) = &self.plugin {
            return e.clone().into_any_element();
        }
        if self.pagina.id == vm::ARGOS {
            return self.tela_argos(cx);
        }
        if let Some(t) = &self.tela {
            return t.elemento();
        }
        match (&self.dados, &self.aviso) {
            (Some(d), _) => self.tela(d, cx),
            (None, Some(e)) => EmptyState::new("Sem dados do Hades")
                .hint(e.clone())
                .fill()
                .into_any_element(),
            (None, None) => EmptyState::new("Lendo o estado do Hades…")
                .fill()
                .into_any_element(),
        }
    }

    fn tela(&self, d: &Dados, cx: &mut Context<Self>) -> gpui::AnyElement {
        let alvo = cx.entity();
        let abrir: telas::loop_::AoAbrir = Rc::new(move |d, _, cx| {
            alvo.update(cx, |v, cx| {
                v.detalhe = Some(d);
                cx.notify();
            });
        });
        let descricao = self.pagina.descricao;
        match self.pagina.id {
            "loop" => {
                // a prévia do tour (dados de exemplo) no lugar da fila, enquanto o tour do Loop roda
                let previa = tours::previa("loop", cx);
                let vm = telas::loop_::LoopVm::de(
                    previa.as_ref().unwrap_or(&d.fila),
                    d.t_ms as f64 / 1000.0,
                );
                telas::loop_::tela(&vm, descricao, abrir, cx)
            }
            "queue" => {
                let vm = telas::fila::FilaVm::de(&d.fila);
                let alvo = cx.entity();
                telas::fila::tela(
                    telas::fila::Props {
                        vm: &vm,
                        historico: &self.historico_fila,
                        visao: self.visao_fila,
                        descricao,
                        abrir,
                        trocar_visao: Rc::new(move |visao, cx| {
                            alvo.update(cx, |v, cx| {
                                v.visao_fila = visao;
                                cx.notify();
                            });
                        }),
                    },
                    cx,
                )
            }
            _ => self.visao_geral(d, cx).into_any_element(),
        }
    }

    fn visao_geral(&self, d: &Dados, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let v = VisaoGeral::de(&d.snapshot, &d.fila);
        let mut pagina = div()
            .id("visao-geral")
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(24.0))
            .p(px(24.0))
            .child(tours::ancora(
                "tour-overview",
                PageHeader::new("Visão geral")
                    .description(self.pagina.descricao)
                    .action(tours::botao("overview", cx)),
            ));
        if v.pedem > 0 {
            let alvo = cx.entity();
            let responder = Button::new("responder-herdr", "Responder no Herdr")
                .primary()
                .on_click(move |_, _, cx| {
                    alvo.update(cx, |v, cx| {
                        if let Some(pg) = vm::por_id("herdr") {
                            v.ir(pg, cx);
                        }
                    })
                });
            pagina = pagina.child(tours::ancora(
                "overview-espera",
                pedem_voce(&p, v.pedem)
                    .child(div().flex_1())
                    .child(responder),
            ));
        }
        pagina
            .child(tours::ancora("overview-estado", estado(&p, &v)))
            .children(self.visao.as_ref().map(|(x, _)| x.clone()))
            .child(
                div()
                    .ancora_tour("overview-leituras")
                    .flex()
                    .flex_wrap()
                    .gap(px(12.0))
                    .children(v.leituras.iter().map(|l| leitura(&p, l))),
            )
            .child(tours::ancora(
                "overview-hora",
                tendencia(&p, &self.historico),
            ))
    }

    /// A página Argos sem o Argos embutido (binário sem a feature `argos`).
    fn tela_argos(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let cabeca = PageHeader::new("Argos").description(self.pagina.descricao);
        let corpo: gpui::AnyElement = match &self.argos {
            None => EmptyState::new("Procurando o Argos…").into_any_element(),
            Some(argos::Estado::NaoInstalado(link)) => {
                EmptyState::new("O Argos não veio neste painel")
                    .hint(format!(
                        "Este hades-panel foi compilado sem a feature argos e o {} não está no PATH. Instale o Argos \
                         para abrir o grafo em janela própria; enquanto isso, o canvas está no painel web: {link}",
                        argos::BINARIO
                    ))
                    .into_any_element()
            }
            Some(argos::Estado::Instalado) => div()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(12.0))
                .child(EmptyState::new("O Argos não veio neste painel").hint(
                    "Este hades-panel foi compilado sem a feature argos. O grafo abre em janela própria, \
                     sobre o mesmo supervisor.",
                ))
                .child(self.botao_janela_argos(cx))
                .into_any_element(),
        };
        div()
            .id("argos")
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(24.0))
            .p(px(24.0))
            .child(cabeca)
            .child(corpo)
            .into_any_element()
    }

    fn botao_janela_argos(&self, cx: &mut Context<Self>) -> Button {
        let alvo = cx.entity();
        Button::new("argos-abrir", "Abrir em janela própria")
            .icon(IconName::ExternalLink)
            .on_click(move |_, _, cx| alvo.update(cx, |_, cx| abrir_janela_argos(cx)))
    }

    fn paleta(&self, cx: &mut Context<Self>) -> CommandPalette {
        let fechar = cx.entity();
        let ir = cx.entity();
        let ligadas: Vec<_> = self.registros.iter().map(|r| r.ligada).collect();
        let mut itens = vm::itens_paleta();
        itens.extend(embutidas_vm::itens_paleta(&ligadas));
        let casca = self.casca.read(cx);
        itens.extend(acoes::itens_paleta(casca.acoes()));
        itens.extend(casca.itens_paleta());
        itens.extend(casca_vm::itens_casca(
            self.dados.as_ref().map(|d| &d.snapshot),
            casca.congelado(),
            self.recolhida,
        ));
        itens.push(
            PaletteItem::new(
                argos::ITEM_JANELA,
                "Argos",
                "Abrir o Argos em janela própria",
                IconName::ExternalLink,
            )
            .desc("O argos-app num processo à parte, sobre o mesmo supervisor"),
        );
        CommandPalette::new("paleta", itens)
            .placeholder("Ir para uma página, tela ou ação…")
            .on_close(move |window, cx| {
                fechar.update(cx, |v, cx| {
                    v.paleta = false;
                    window.focus(&v.foco, cx);
                    cx.notify();
                });
            })
            .on_pick(move |id, window, cx| {
                ir.update(cx, |v, cx| {
                    if let Some(pg) = vm::destino_paleta(id) {
                        v.ir(pg, cx);
                    } else if let Some(d) = embutidas_vm::destino(id) {
                        match d {
                            Destino::Tela { ferramenta, tela } => {
                                v.ir_ferramenta(ferramenta, tela, window, cx);
                            }
                            Destino::Comando {
                                ferramenta,
                                comando,
                            } => v.rodar(ferramenta, comando, window, cx),
                        }
                    } else if let Some(p) = acoes::pedido(id) {
                        v.pedir_acao(p, cx);
                    } else if id == argos::ITEM_JANELA {
                        abrir_janela_argos(cx);
                    } else if let Some(c) = casca_vm::comando_casca(id) {
                        v.comando_casca(c, cx);
                    } else if let Some(rodar) = v.casca.read(cx).comando(id) {
                        rodar(window, cx);
                    }
                });
            })
    }
}

/// Abre o `argos-app` como processo à parte; a falha vira aviso.
fn abrir_janela_argos(cx: &mut App) {
    if let Err(e) = argos::abrir_janela() {
        casca::avisar(Aviso::new(Tom::Ruim, e), cx);
    }
}

fn pedem_voce(p: &Palette, n: u64) -> gpui::Div {
    let texto = if n == 1 {
        "Um agente pede resposta.".to_owned()
    } else {
        format!("{n} agentes pedem resposta.")
    };
    div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .px(px(20.0))
        .py(px(16.0))
        .border_1()
        .border_color(p.warn)
        .bg(p.card)
        .child(Icon::new(IconName::Hand).color(p.warn))
        .child(
            div()
                .flex()
                .flex_col()
                .child(
                    div()
                        .text_size(px(size::SECTION))
                        .child(format!("Pedem você {n}")),
                )
                .child(
                    div()
                        .text_size(px(size::BODY))
                        .text_color(p.muted_fg)
                        .child(texto),
                ),
        )
}

fn estado(p: &Palette, v: &VisaoGeral) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .text_size(px(size::DISPLAY))
                .child(Dot::new("estado", tone(v.tom)).pulse(v.tom == Tom::Ocupado))
                .child(format!("{}.", v.estado)),
        )
        .child(
            div()
                .text_size(px(size::BODY))
                .text_color(p.muted_fg)
                .child(v.fatos.clone()),
        )
}

fn leitura(p: &Palette, l: &Leitura) -> impl IntoElement {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .min_w(px(200.0))
        .flex_1()
        .p(px(16.0))
        .border_1()
        .border_color(p.border)
        .bg(p.card)
        .child(
            div()
                .text_size(px(size::META))
                .text_color(p.muted_fg)
                .child(l.rotulo),
        )
        .child(
            div()
                .text_size(px(size::DISPLAY))
                .text_color(cor(p, l.tom))
                .child(l.valor.clone()),
        )
        .child(
            div()
                .text_size(px(size::META))
                .text_color(p.muted_fg)
                .child(l.detalhe.clone()),
        )
}

fn tendencia(p: &Palette, h: &Historico) -> impl IntoElement {
    let caixa = div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .p(px(16.0))
        .border_1()
        .border_color(p.border)
        .bg(p.card)
        .child(div().text_size(px(size::SECTION)).child("Última hora"));
    if h.len() < 2 {
        return caixa.child(
            div()
                .text_size(px(size::BODY))
                .text_color(p.muted_fg)
                .child(
                    "Coletando a tendência: um ponto a cada 15 s enquanto o painel está aberto.",
                ),
        );
    }
    let linha = |rotulo: &'static str, valores: Vec<f64>, cor: gpui::Hsla| {
        div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .child(
                div()
                    .w(px(140.0))
                    .text_size(px(size::META))
                    .text_color(p.muted_fg)
                    .child(rotulo),
            )
            .child(Sparkline::new(valores).color(cor).size(320.0, 28.0))
    };
    caixa
        .child(linha("Memória do Hades", h.serie(|x| x.memoria), p.vivo))
        .child(linha("Fila de gates", h.serie(|x| x.fila), p.info))
        .child(linha("Agentes ativos", h.serie(|x| x.agentes), p.ok))
}

impl Render for PanelView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.ir_argos) {
            let alvo = cx.entity();
            window.defer(cx, move |window, cx| {
                alvo.update(cx, |v, cx| {
                    if let Some(t) = embutidas_vm::primeira_tela(&v.grupos_ferramentas, argos::ID) {
                        v.ir_ferramenta(argos::ID, t, window, cx);
                    }
                });
            });
        }
        if std::mem::take(&mut self.refocar) && window.focused(cx).is_none() {
            window.focus(&self.foco, cx);
        }
        self.seguir_a_ferramenta(cx);
        let p = palette(cx);
        let rail = self.rail(cx);
        let corpo = self.corpo(cx);
        let (mut esquerda, direita) = self.dados.as_ref().map_or_else(
            || vm::barra_estado(&serde_json::Value::Null),
            |d| vm::barra_estado(&d.snapshot),
        );
        if casca::congelado(cx) {
            esquerda = format!("Congelado: a tela não atualiza · {esquerda}");
        }
        let mut raiz = div()
            .id("painel")
            .track_focus(&self.foco)
            .on_key_down(cx.listener(|v, ev: &KeyDownEvent, window, cx| {
                let m = &ev.keystroke.modifiers;
                // o tour primeiro: com ele aberto, Esc e setas são dele; parado, Shift+? o abre
                if !v.paleta && tours::tecla(&ev.keystroke, !v.foco.is_focused(window), cx) {
                    cx.stop_propagation();
                    cx.notify();
                } else if vm::abre_paleta(&ev.keystroke.key, m.control, m.platform) {
                    v.paleta = true;
                    cx.stop_propagation();
                    cx.notify();
                } else if casca_vm::recolhe_trilho(
                    &ev.keystroke.key,
                    m.control,
                    m.platform,
                    m.shift,
                    m.alt,
                ) {
                    v.recolhida = !v.recolhida;
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.bg)
            .text_color(p.fg)
            .child(div().flex_1().flex().min_h_0().child(rail).child(corpo))
            .child(
                StatusBar::new(esquerda, direita)
                    .version(concat!("hades-panel ", env!("CARGO_PKG_VERSION"))),
            );
        if self.paleta {
            raiz = raiz.child(self.paleta(cx));
        }
        if let Some(d) = &self.detalhe {
            let fechar = cx.entity();
            raiz = raiz.child(telas::detalhe_sheet(d, cx, move |_, cx| {
                fechar.update(cx, |v, cx| {
                    v.detalhe = None;
                    cx.notify();
                });
            }));
        }
        raiz.child(self.dialogos.clone())
            .child(self.casca.clone())
            .child(self.plugins.clone())
            .child(self.tours.clone())
    }
}

pub fn abrir_janela(cx: &mut App) {
    abrir_janela_com(cx, Abertura::default());
}

pub fn abrir_janela_com(cx: &mut App, abertura: Abertura) {
    let aberta = cx.open_window(gpui::WindowOptions::default(), |window, cx| {
        window.set_window_title(NOME);
        let view: Entity<PanelView> = cx.new(|cx| {
            PanelView::iniciar(cx);
            PanelView::new_com(Env::from_process(), cx.focus_handle(), &abertura, cx)
        });
        if let Some((id, tela)) = &abertura.ferramenta {
            view.update(cx, |v, cx| {
                v.ir_ferramenta(id, tela, window, cx);
            });
        }
        let foco = view.read(cx).foco.clone();
        window.focus(&foco, cx);
        view
    });
    if aberta.is_err() {
        cx.quit();
    }
}
