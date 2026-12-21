//! Telas de lista dos grupos Operação e Sistema (`pages/quality.tsx`, `extensoes.tsx`, `notify.tsx`, `onboard.tsx`):
//! grupos de linhas sobre o `sistema_vm`, com os interruptores e botões do web (`acoes_ui`) e a busca; o detalhe ou o
//! log abre num `Sheet`. As âncoras do tour de cada página ficam em [`Mapa`].

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled, Window,
    div, px,
};
use gpui_component::input::InputState;
use hades_core::Env;
use std::process::Command;

use hades_panel_core::{PanelEnv, ambiente, config, logs, qualidade};
use hades_ui::components::{
    Button, ButtonKind, ButtonSize, Card, CopyButton, EmptyState, Page, PageHeader, StatusBadge,
    Switch, TextField,
};
use hades_ui::palette;
use hades_ui::tokens::{FONT_MONO, size};
use serde_json::Value;

use super::acoes_ui::{self, botao, disparar};
use super::ambiente_vm;
use super::sistema_vm::{self, Abrir, Botao, Lista};
use super::{Arquivo, arquivo_sheet, panel_env, tone};
use crate::tours::{self, Ancorar};
use crate::vm::{Tarefa, plural};

/// Qual das telas de lista.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leitura {
    Qualidade,
    Extensoes,
    Notify,
    Onboard,
}

/// A partir de quantas linhas a tela ganha a busca.
const COM_BUSCA: usize = 8;

impl Leitura {
    pub fn de(id: &str) -> Option<Self> {
        Some(match id {
            "quality" => Self::Qualidade,
            "extensoes" => Self::Extensoes,
            "notify" => Self::Notify,
            "onboard" => Self::Onboard,
            _ => return None,
        })
    }

    fn titulo(self) -> &'static str {
        match self {
            Self::Qualidade => "Qualidade",
            Self::Extensoes => "Extensões",
            Self::Notify => "Notificações",
            Self::Onboard => "Onboarding",
        }
    }

    fn descricao(self) -> &'static str {
        match self {
            Self::Qualidade => {
                "Regras de qualidade: ligue e desligue o que entra nos briefs, na entrega, no inbox e na revisão"
            }
            Self::Extensoes => "Ferramentas externas: instalada, versão, saúde",
            Self::Notify => "Canais, vigia e as últimas 50 notificações",
            Self::Onboard => {
                "Escolher só marca o recurso: nada roda. O Hades só executa um passo com o seu ok; túnel público, login, sudo e tokens são seus: mostramos só o comando. Comando com ! na frente: rode no Claude Code com o !."
            }
        }
    }

    fn vazio(self) -> (&'static str, &'static str) {
        match self {
            Self::Qualidade => (
                "Nenhuma regra",
                "O catálogo de qualidade da skill está vazio.",
            ),
            Self::Extensoes => (
                "Nenhuma extensão declarada",
                "A pasta extensions/ da skill não tem manifesto válido.",
            ),
            Self::Notify => ("Sem notificações", "O notify.sh não devolveu estado."),
            Self::Onboard => (
                "Nada a configurar",
                "Nenhum recurso declarado pelo onboarding.",
            ),
        }
    }

    fn ler(self, e: &PanelEnv) -> Result<Lista, String> {
        Ok(match self {
            Self::Qualidade => sistema_vm::qualidade(&qualidade::quality_state(e)),
            Self::Extensoes => {
                let valores = config::state_json(e)
                    .map(|c| sistema_vm::valores_config(&c))
                    .unwrap_or_default();
                sistema_vm::extensoes(&ext_list()?, &valores)
            }
            Self::Notify => ambiente_vm::notify(&ambiente::notify_status(e)?),
            // "Verificar de novo" mede tudo, como o web (sem `--quick`)
            Self::Onboard => ambiente_vm::onboard(&ambiente::onboard_status(e, false)?),
        })
    }
}

/// Onde cada passo do tour da página cai na lista (o `data-tour-step-id` do web). As partes de linha (`linha`, `selo`,
/// `copiar`…) marcam só a primeira linha que tem a parte, dentro do grupo do coringa `""` de `grupos` (ou em qualquer
/// grupo, quando não há coringa).
#[derive(Default)]
struct Mapa {
    pagina: &'static str,
    cabeca: &'static str,
    resumo: &'static str,
    busca: &'static str,
    botoes: &'static str,
    /// Título do grupo → âncora do card; `""` casa o primeiro grupo que nenhum outro título casou.
    grupos: &'static [(&'static str, &'static str)],
    /// Botões do card de um grupo, pelo título do grupo.
    botoes_grupo: &'static [(&'static str, &'static str)],
    /// Título da linha → âncora da linha inteira.
    linhas: &'static [(&'static str, &'static str)],
    linha: &'static str,
    interruptor: &'static str,
    selo: &'static str,
    abrir: &'static str,
    copiar: &'static str,
    botoes_linha: &'static str,
    /// A nota do pé da página: âncora e texto.
    rodape: Option<(&'static str, &'static str)>,
}

impl Leitura {
    fn mapa(self) -> Mapa {
        match self {
            Self::Qualidade => Mapa {
                pagina: "quality",
                cabeca: "tour-quality",
                resumo: "quality-estado",
                busca: "quality-busca",
                botoes: "quality-todas",
                grupos: &[
                    ("Pacotes", "quality-pacotes"),
                    ("Conflitos com o projeto", "quality-conflitos"),
                    ("", "quality-grupo"),
                ],
                linha: "quality-regra",
                rodape: Some((
                    "quality-comando",
                    "Escolhas em choices.tsv, na pasta de dados do Hades (só o que difere do padrão). Linha de \
                     comando: hades quality list | packs | on | off [--pack <id>] | reset.",
                )),
                ..Mapa::default()
            },
            Self::Extensoes => Mapa {
                pagina: "extensoes",
                cabeca: "tour-extensoes",
                linha: "extensoes-extensao",
                selo: "extensoes-estado",
                interruptor: "extensoes-ligar",
                abrir: "extensoes-problemas extensoes-chaves",
                copiar: "extensoes-instalar",
                rodape: Some((
                    "extensoes-comando",
                    "Linha de comando: hades ext list | info <nome> | enable <nome> | disable <nome> | doctor.",
                )),
                ..Mapa::default()
            },
            Self::Notify => Mapa {
                pagina: "notify",
                cabeca: "tour-notify",
                resumo: "notify-estado",
                grupos: &[
                    ("Canais", "notify-canais"),
                    ("Fontes", "notify-checagem"),
                    ("Últimas notificações", "notify-historico"),
                ],
                botoes_grupo: &[("Canais", "notify-configurar")],
                linhas: &[
                    ("Notificações", "notify-vigia"),
                    ("Desktop", "notify-desktop"),
                    ("ntfy", "notify-celular"),
                    ("Silêncio", "notify-silencio"),
                ],
                ..Mapa::default()
            },
            Self::Onboard => Mapa {
                pagina: "onboard",
                // a descrição do cabeçalho é o "Escolher só marca" do web
                cabeca: "tour-onboard onboard-intro",
                resumo: "onboard-resumo",
                botoes: "onboard-fazer-tour",
                // o fio de progresso do web é a contagem "n de m feitos" do card
                grupos: &[("", "onboard-recurso onboard-fio")],
                linha: "onboard-passo",
                copiar: "onboard-comando",
                botoes_linha: "onboard-acoes",
                ..Mapa::default()
            },
        }
    }
}

impl Mapa {
    /// A âncora do card do grupo `titulo`; `coringa` diz se o `""` ainda está livre.
    fn grupo(&self, titulo: &str, coringa: bool) -> Option<&'static str> {
        self.grupos
            .iter()
            .find(|(t, _)| *t == titulo)
            .or_else(|| {
                coringa
                    .then(|| self.grupos.iter().find(|(t, _)| t.is_empty()))
                    .flatten()
            })
            .map(|(_, a)| *a)
    }

    fn tem_coringa(&self) -> bool {
        self.grupos.iter().any(|(t, _)| t.is_empty())
    }
}

/// As partes de linha já marcadas neste quadro.
#[derive(Default)]
struct Marcas(Vec<&'static str>);

impl Marcas {
    /// `id` se ele ainda não foi usado (e não é vazio); marca como usado.
    fn tomar(&mut self, id: &'static str) -> Option<&'static str> {
        if id.is_empty() || self.0.contains(&id) {
            return None;
        }
        self.0.push(id);
        Some(id)
    }
}

/// Roda `hades ext list --json` (o mesmo JSON de `GET /api/extensions`). Bloqueia até ~5 s por extensão (versão e
/// saúde): chame no executor de fundo.
fn ext_list() -> Result<Value, String> {
    let out = Command::new("hades")
        .args(["ext", "list", "--json"])
        .output()
        .map_err(|e| format!("hades não encontrado no PATH: {e}"))?;
    if !out.status.success() {
        let erro = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        return Err(format!("hades ext list falhou: {erro}"));
    }
    serde_json::from_slice(&out.stdout)
        .map_err(|e| format!("hades ext list não devolveu JSON: {e}"))
}

/// Texto do `Sheet`: o texto já montado em markdown; o log e o pane como bloco de código.
fn abrir_texto(e: &PanelEnv, a: &Abrir) -> Result<Value, String> {
    match a {
        Abrir::Doc(id) => hades_panel_core::docs::doc_text(e, id)
            .map(|v| serde_json::json!({ "file": id, "text": v["text"] }))
            .map_err(|e| e.message),
        Abrir::Log(src) => logs::read_log(e, src, logs::LOG_LINES_DEFAULT, None, &[])
            .map(|v| {
                let t = v["text"].as_str().unwrap_or_default();
                serde_json::json!({ "file": src, "text": format!("```\n{t}\n```") })
            })
            .map_err(|e| e.message),
        Abrir::Texto(t) => Ok(serde_json::json!({ "file": "", "text": t })),
    }
}

pub struct SistemaView {
    env: Env,
    leitura: Leitura,
    dados: Option<Result<Lista, String>>,
    tarefa: Tarefa,
    detalhe: Option<Arquivo>,
    busca: Option<Entity<InputState>>,
    /// Um efeito rodando: os botões esperam.
    ocupado: bool,
}

impl SistemaView {
    pub fn new(env: Env, leitura: Leitura, cx: &mut Context<Self>) -> Self {
        let mut v = Self {
            env,
            leitura,
            dados: None,
            tarefa: Tarefa::default(),
            detalhe: None,
            busca: None,
            ocupado: false,
        };
        v.recarregar(cx);
        v
    }

    fn recarregar(&mut self, cx: &mut Context<Self>) {
        let Some(g) = self.tarefa.iniciar() else {
            return;
        };
        let (env, leitura) = (self.env.clone(), self.leitura);
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { panel_env(env).and_then(|e| leitura.ler(&e)) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.tarefa.concluir(g) {
                    v.dados = Some(r);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn abrir(&mut self, a: Abrir, titulo: String, cx: &mut Context<Self>) {
        self.detalhe = Some(Arquivo::lendo(titulo));
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { panel_env(env).and_then(|e| abrir_texto(&e, &a)) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if let Some(d) = v.detalhe.as_mut() {
                    d.leitura = Some(Arquivo::de_json(r));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// O clique de um botão: confirma, roda o efeito e relê a tela.
    fn clicar(&mut self, b: Botao, window: &mut Window, cx: &mut Context<Self>) {
        use sistema_vm::Efeito;
        if b.efeito == Efeito::Recarregar {
            self.recarregar(cx);
            return;
        }
        // os botões esperam o IO de um efeito sem confirmação; com confirmação o dono pode cancelar
        let io = !matches!(b.efeito, Efeito::Ir(_) | Efeito::Tour(_));
        if io && b.confirmacao.is_none() {
            self.ocupado = true;
            cx.notify();
        }
        let ent = cx.entity().downgrade();
        disparar(
            &b,
            self.env.clone(),
            window,
            cx,
            Box::new(move |cx| {
                let _ = ent.update(cx, |v, cx| {
                    v.ocupado = false;
                    v.recarregar(cx);
                });
            }),
        );
    }

    fn botoes(&self, chave: &str, bs: &[Botao], cx: &mut Context<Self>) -> gpui::Div {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .children(bs.iter().enumerate().map(|(i, b)| {
                let ent = cx.entity();
                let b2 = b.clone();
                let mut x = botao(SharedString::from(format!("{chave}-{i}")), b);
                if self.ocupado {
                    x = x.disabled("Esperando a ação anterior");
                } else {
                    x = x.on_click(move |_, window, cx| {
                        let b = b2.clone();
                        ent.update(cx, |v, cx| v.clicar(b, window, cx));
                    });
                }
                x
            }))
    }

    fn grupo(
        &self,
        gi: usize,
        g: &sistema_vm::Grupo,
        ancora: Option<&'static str>,
        marcas: &mut Marcas,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let mapa = self.leitura.mapa();
        // as partes de linha caem no grupo do coringa (ou em qualquer um, sem coringa)
        let partes = !mapa.tem_coringa() || ancora.is_some_and(|a| mapa.grupo("", true) == Some(a));
        let parte = |m: &mut Marcas, id: &'static str| if partes { m.tomar(id) } else { None };
        let linhas: Vec<AnyElement> = g
            .linhas
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let n = gi * 10_000 + i;
                let mut topo = div().flex().items_center().gap(px(12.0));
                if let Some(it) = &l.interruptor {
                    let ent = cx.entity();
                    let it2 = it.clone();
                    let chave = Switch::new(("chave", n), it.ligado)
                        .label(it.para(!it.ligado).rotulo.clone())
                        .disabled(self.ocupado)
                        .on_change(move |on, window, cx| {
                            let b = it2.para(on).clone();
                            ent.update(cx, |v, cx| v.clicar(b, window, cx));
                        });
                    topo = match parte(marcas, mapa.interruptor) {
                        Some(a) => topo.child(tours::ancora(a, chave)),
                        None => topo.child(chave),
                    };
                }
                topo = topo.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(SharedString::from(l.titulo.clone())),
                );
                if let Some((rotulo, tom)) = &l.selo {
                    let selo = StatusBadge::new(SharedString::from(rotulo.clone()), tone(*tom));
                    topo = match parte(marcas, mapa.selo) {
                        Some(a) => topo.child(tours::ancora(a, selo)),
                        None => topo.child(selo),
                    };
                }
                if let Some(a) = l.abre.clone() {
                    let ent = cx.entity();
                    let titulo = l.titulo.clone();
                    let abrir = Button::new(("abrir", n), "Abrir")
                        .kind(ButtonKind::Ghost)
                        .size(ButtonSize::Xs)
                        .on_click(move |_, _, cx| {
                            let (a, titulo) = (a.clone(), titulo.clone());
                            ent.update(cx, |v, cx| v.abrir(a, titulo, cx));
                        });
                    topo = match parte(marcas, mapa.abrir) {
                        Some(a) => topo.child(tours::ancora(a, abrir)),
                        None => topo.child(abrir),
                    };
                }
                let mut linha = div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(p.border)
                    .child(topo);
                let por_titulo = mapa
                    .linhas
                    .iter()
                    .find(|(t, _)| *t == l.titulo)
                    .and_then(|(_, a)| marcas.tomar(a));
                if let Some(a) = por_titulo.or_else(|| parte(marcas, mapa.linha)) {
                    linha = linha.ancora_tour(a);
                }
                if !l.detalhe.is_empty() {
                    linha = linha.child(
                        div()
                            .text_size(px(size::META))
                            .text_color(p.muted_fg)
                            .child(SharedString::from(l.detalhe.clone())),
                    );
                }
                if let Some(c) = &l.copiar {
                    let ancora = parte(marcas, mapa.copiar);
                    linha = linha.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .bg(p.muted)
                            .pl(px(12.0))
                            .pr(px(4.0))
                            .py(px(4.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .font_family(FONT_MONO)
                                    .text_size(px(size::META))
                                    .child(SharedString::from(c.clone())),
                            )
                            .child(
                                CopyButton::new(("copiar", n), SharedString::from(c.clone()))
                                    .label("Copiar")
                                    .icon_only(),
                            )
                            .when_some(ancora, |d, a| d.ancora_tour(a)),
                    );
                }
                if !l.botoes.is_empty() {
                    let mut botoes = self.botoes(&format!("l{n}"), &l.botoes, cx);
                    if let Some(a) = parte(marcas, mapa.botoes_linha) {
                        botoes = botoes.ancora_tour(a);
                    }
                    linha = linha.child(botoes);
                }
                linha.into_any_element()
            })
            .collect();
        let meta = if g.meta.is_empty() {
            plural(g.linhas.len(), "item", "itens")
        } else {
            g.meta.clone()
        };
        let mut card = Card::new()
            .title(SharedString::from(g.titulo.clone()))
            .meta(meta);
        if !g.botoes.is_empty() {
            let mut botoes = self.botoes(&format!("g{gi}"), &g.botoes, cx);
            if let Some((_, a)) = mapa.botoes_grupo.iter().find(|(t, _)| *t == g.titulo) {
                botoes = botoes.ancora_tour(*a);
            }
            card = card.action(botoes);
        }
        let card = card.child(div().flex().flex_col().children(linhas));
        match ancora {
            Some(a) => tours::ancora(a, card).into_any_element(),
            None => card.into_any_element(),
        }
    }
}

impl Render for SistemaView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let l = self.leitura;
        let mapa = l.mapa();
        let mut header = PageHeader::new(l.titulo()).description(l.descricao());
        let corpo: Vec<AnyElement> = match self.dados.clone() {
            None => vec![EmptyState::new("Lendo…").into_any_element()],
            Some(Err(e)) => vec![
                EmptyState::new("Sem dados do Hades")
                    .hint(e)
                    .into_any_element(),
            ],
            Some(Ok(lista)) => {
                if !lista.botoes.is_empty() {
                    let mut botoes = self.botoes("pagina", &lista.botoes, cx);
                    if !mapa.botoes.is_empty() {
                        botoes = botoes.ancora_tour(mapa.botoes);
                    }
                    header = header.action(botoes);
                }
                let mut out = vec![
                    div()
                        .when(!mapa.resumo.is_empty(), |d| d.ancora_tour(mapa.resumo))
                        .text_size(px(size::META))
                        .text_color(p.muted_fg)
                        .child(SharedString::from(lista.linha.clone()))
                        .into_any_element(),
                ];
                let total = lista.total();
                let mut vista = lista.clone();
                if total > COM_BUSCA {
                    let campo = acoes_ui::campo(
                        &mut self.busca,
                        "Buscar por nome, id ou grupo",
                        window,
                        cx,
                    );
                    let q = acoes_ui::valor(&self.busca, cx);
                    vista = lista.filtrada(&q);
                    let mut barra = div()
                        .when(!mapa.busca.is_empty(), |d| d.ancora_tour(mapa.busca))
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .child(div().w(px(320.0)).child(TextField::new(&campo)));
                    if !q.trim().is_empty() {
                        barra = barra
                            .child(acoes_ui::meta(&p, format!("{} de {total}", vista.total())));
                    }
                    out.push(barra.into_any_element());
                }
                if lista.grupos.iter().all(|g| g.linhas.is_empty()) {
                    let (t, h) = l.vazio();
                    out.push(EmptyState::new(t).hint(h).into_any_element());
                } else if vista.total() == 0 {
                    out.push(
                        EmptyState::new("Nada encontrado")
                            .hint("Nenhuma linha com esses termos.")
                            .into_any_element(),
                    );
                }
                let mut marcas = Marcas::default();
                let mut coringa = true;
                for (i, g) in vista.grupos.iter().enumerate() {
                    let ancora = mapa.grupo(&g.titulo, coringa);
                    if ancora.is_some() && !mapa.grupos.iter().any(|(t, _)| *t == g.titulo) {
                        coringa = false;
                    }
                    out.push(self.grupo(i, g, ancora, &mut marcas, cx));
                }
                if let Some((a, texto)) = mapa.rodape {
                    out.push(
                        div()
                            .ancora_tour(a)
                            .text_size(px(size::META))
                            .text_color(p.muted_fg)
                            .child(texto)
                            .into_any_element(),
                    );
                }
                out
            }
        };
        let fechar = cx.entity();
        let sheet = self.detalhe.as_ref().map(|d| {
            arquivo_sheet(
                "sistema-arquivo",
                d,
                "O arquivo está vazio ou não existe.",
                move |_, cx| {
                    fechar.update(cx, |v, cx| {
                        v.detalhe = None;
                        cx.notify();
                    })
                },
                cx,
            )
        });
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .flex()
            .child(
                Page::new("sistema")
                    .header(tours::ancora(
                        mapa.cabeca,
                        header.action(tours::botao(mapa.pagina, cx)),
                    ))
                    .children(corpo),
            )
            .children(sheet)
    }
}
