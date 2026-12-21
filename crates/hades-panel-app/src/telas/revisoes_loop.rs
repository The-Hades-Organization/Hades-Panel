//! O loop de revisão na tela Revisões: o card (estado com motivo, opções com que subiu, rodadas, "Ver o log",
//! "Parar o loop" e "Iniciar o loop") e o formulário em `Sheet` com todas as opções de `hades review --loop`, a
//! prévia do comando e a simulação (`--dry-run`, em primeiro plano). Iniciar lança o CLI num job do painel
//! (`revisoes_loop::iniciar`): ele sobrevive ao painel e a saída fica no log do job.

use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, IntoElement, ParentElement, SharedString,
    Styled, Window, div, px,
};
use gpui_component::input::InputState;
use hades_core::proc::{RunOptions, run};
use hades_panel_core::leitura::worktree;
use hades_panel_core::revisoes_loop;
use hades_panel_core::vivo::Sistema;
use hades_ui::components::{
    Button, ButtonKind, ButtonSize, Card, Segmented, Sheet, Spinner, StatusBadge, Switch,
    TermBlock, TextField,
};
use hades_ui::icons::{Icon, IconName};
use hades_ui::tokens::size;
use hades_ui::{Palette, palette};

use super::RevisoesView;
use super::{meta, recusa_previa};
use crate::casca;
use crate::casca_vm::Aviso;
use crate::confirmacao::Confirmacao;
use crate::telas::acoes_ui;
use crate::telas::fundo::em_fundo;
use crate::telas::revisoes_loop_vm::{
    CAMPOS, Campo, ESCOPOS, Escopo, FormLoop, Simulacao, bloqueio, dica_intervalo, dica_rodadas,
    rotulo_iniciar,
};
use crate::telas::revisoes_vm::{JobLoop, Loop};
use crate::telas::{panel_env, tone};
use crate::vm::Tom;

/// A simulação chama o `gh` por PR do escopo: até 3 min antes de desistir (o mesmo teto do painel web).
const SIMULAR_S: u64 = 180;
/// Quanto esperar depois de lançar para saber se o CLI recusou (argumento, lock, remoto).
const CONFERIR_S: u64 = 3;
/// Linhas do fim do log mostradas quando o loop não subiu.
const CAUDA: usize = 4;

/// O formulário aberto: as chaves e o escopo, os campos de texto (criados na primeira render) e a simulação.
pub(super) struct Aberto {
    form: FormLoop,
    campos: [Option<Entity<InputState>>; 8],
    /// O texto inicial das PRs: as marcadas na lista quando o formulário abriu.
    prs_iniciais: String,
    /// `None`: sem simulação; `Some(None)`: simulando.
    simulacao: Option<Option<Simulacao>>,
    iniciando: bool,
    /// O worktree do ambiente, o `--wt` padrão.
    wt: String,
}

fn indice(c: Campo) -> usize {
    CAMPOS.iter().position(|x| *x == c).unwrap_or(0)
}

/// Como o loop subiu: rodando, recusado pelo CLI logo de cara, ou já terminado.
enum Subida {
    Rodando,
    Recusado(String),
    Terminou(String),
}

/// As últimas linhas não vazias do log do job.
fn cauda_log(env: &hades_panel_core::PanelEnv, id: &str) -> String {
    let log = hades_panel_core::jobs::pasta(env).join(format!("{id}.log"));
    let texto = std::fs::read_to_string(log).unwrap_or_default();
    let linhas: Vec<&str> = texto
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with("$ "))
        .collect();
    linhas[linhas.len().saturating_sub(CAUDA)..].join("\n")
}

impl RevisoesView {
    /// Abre o formulário; as PRs marcadas na lista já vêm no campo de PRs.
    pub(super) fn abrir_loop(&mut self, cx: &mut Context<Self>) {
        let nums = super::seletor_prs::selecao(&self.seletor, cx);
        let wt = panel_env(self.env.clone())
            .map(|e| worktree(&e).to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut form = FormLoop::default();
        if !nums.is_empty() {
            form.prs = nums
                .iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join(" ");
        }
        self.form_loop = Some(Aberto {
            prs_iniciais: form.prs.clone(),
            form,
            campos: Default::default(),
            simulacao: None,
            iniciando: false,
            wt,
        });
        cx.notify();
    }

    fn fechar_loop(&mut self, cx: &mut Context<Self>) {
        self.form_loop = None;
        cx.notify();
    }

    fn loop_ativo(&self) -> bool {
        matches!(&self.dados, Some(Ok(r)) if r.loop_ativo())
    }

    fn intervalo_padrao(&self) -> u64 {
        match &self.dados {
            Some(Ok(r)) => r.intervalo_padrao,
            _ => revisoes_loop::EVERY_PADRAO_MIN,
        }
    }

    fn mudar(&mut self, cx: &mut Context<Self>, muda: impl FnOnce(&mut FormLoop)) {
        if let Some(a) = self.form_loop.as_mut() {
            muda(&mut a.form);
            // a simulação era de outra combinação
            a.simulacao = None;
        }
        cx.notify();
    }

    /// Cria os campos de texto (precisam da janela) e copia o texto deles para o formulário.
    fn sincronizar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let padrao = self.intervalo_padrao();
        let Some(a) = self.form_loop.as_mut() else {
            return;
        };
        for c in CAMPOS {
            let i = indice(c);
            if a.campos[i].is_none() && c == Campo::Prs && !a.prs_iniciais.is_empty() {
                let ini = a.prs_iniciais.clone();
                let e = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(c.dica(padrao))
                        .default_value(ini)
                });
                cx.subscribe(
                    &e,
                    |v: &mut Self, _, ev: &gpui_component::input::InputEvent, cx| {
                        if matches!(ev, gpui_component::input::InputEvent::Change)
                            && let Some(a) = v.form_loop.as_mut()
                        {
                            a.simulacao = None;
                            cx.notify();
                        }
                    },
                )
                .detach();
                a.campos[i] = Some(e);
            }
            let e = acoes_ui::campo(&mut a.campos[i], &c.dica(padrao), window, cx);
            let t = e.read(cx).value().to_string();
            if t.trim() != a.form.texto(c) {
                a.form.definir(c, &t);
                a.simulacao = None;
            }
        }
    }

    /// "Usar as marcadas": as PRs marcadas na lista viram o escopo.
    fn usar_marcadas(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let nums = super::seletor_prs::selecao(&self.seletor, cx);
        let Some(a) = self.form_loop.as_mut() else {
            return;
        };
        let t = nums
            .iter()
            .map(u64::to_string)
            .collect::<Vec<_>>()
            .join(" ");
        if let Some(e) = &a.campos[indice(Campo::Prs)] {
            e.update(cx, |s, cx| s.set_value(t.clone(), window, cx));
        }
        a.form.prs = t;
        a.form.escopo = Escopo::Prs;
        a.simulacao = None;
        cx.notify();
    }

    /// "Simular rodada": `hades review --loop --dry-run …` em primeiro plano; mostra o plano que o CLI imprime.
    fn simular(&mut self, cx: &mut Context<Self>) {
        let padrao = self.intervalo_padrao();
        let Some(a) = self.form_loop.as_mut() else {
            return;
        };
        if !a.form.valido() || matches!(a.simulacao, Some(None)) {
            return;
        }
        if let Err(e) = a.form.conferir(&a.wt, padrao) {
            a.simulacao = Some(Some(Simulacao::de(String::new(), 2, "", &e)));
            cx.notify();
            return;
        }
        let mut args = vec!["review".to_owned(), "--loop".into()];
        args.extend(a.form.args(&a.wt));
        args.push("--dry-run".into());
        let comando = a.form.comando(&a.wt, true);
        let cwd =
            Some(std::path::PathBuf::from(a.form.clone_efetivo(&a.wt))).filter(|p| p.is_dir());
        a.simulacao = Some(None);
        cx.notify();
        em_fundo(
            cx,
            move || {
                let refs: Vec<&str> = args.iter().map(String::as_str).collect();
                let r = run(
                    "hades",
                    &refs,
                    &RunOptions {
                        cwd,
                        timeout: Some(Duration::from_secs(SIMULAR_S)),
                        ..RunOptions::default()
                    },
                );
                if r.timed_out {
                    let msg = format!("A simulação passou de {SIMULAR_S} s e foi interrompida.");
                    return Simulacao::de(comando, 124, &r.stdout, &format!("{}\n{msg}", r.stderr));
                }
                Simulacao::de(comando, r.status, &r.stdout, &r.stderr)
            },
            |v, s, cx| {
                if let Some(a) = v.form_loop.as_mut()
                    && matches!(a.simulacao, Some(None))
                {
                    a.simulacao = Some(Some(s));
                    cx.notify();
                }
            },
        );
    }

    /// "Iniciar": confirma quando publica (com o escopo) e lança o job.
    fn iniciar_loop(&mut self, cx: &mut Context<Self>) {
        let ativo = self.loop_ativo();
        let padrao = self.intervalo_padrao();
        let Some(a) = self.form_loop.as_ref() else {
            return;
        };
        if a.iniciando || bloqueio(&a.form, ativo).is_some() || recusa_previa(cx) {
            return;
        }
        let args = a.form.args(&a.wt);
        match a.form.confirmacao(padrao) {
            Some((titulo, detalhe)) => {
                let c = Confirmacao::new(titulo)
                    .detalhe(detalhe)
                    .rotulo("Iniciar e publicar");
                let alvo = cx.entity().downgrade();
                casca::confirmar(
                    c,
                    move |_, cx| {
                        if let Some(a) = alvo.upgrade() {
                            a.update(cx, |v, cx| v.lancar_loop(args, cx));
                        }
                    },
                    cx,
                );
            }
            None => self.lancar_loop(args, cx),
        }
    }

    fn lancar_loop(&mut self, args: Vec<String>, cx: &mut Context<Self>) {
        if let Some(a) = self.form_loop.as_mut() {
            a.iniciando = true;
        }
        cx.notify();
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let e2 = env.clone();
            let lancado = cx
                .background_executor()
                .spawn(async move {
                    let e = panel_env(e2)?;
                    revisoes_loop::iniciar(&e, &Sistema, &args).map_err(|e| e.message)
                })
                .await;
            let r = match lancado {
                Err(e) => Err(e),
                Ok(id) => {
                    cx.background_executor()
                        .timer(Duration::from_secs(CONFERIR_S))
                        .await;
                    let id2 = id.clone();
                    let subida = cx
                        .background_executor()
                        .spawn(async move {
                            let Ok(e) = panel_env(env) else {
                                return Subida::Rodando;
                            };
                            let estado = hades_panel_core::jobs::job(&e, &Sistema, &id2)
                                .and_then(|j| j["state"].as_str().map(str::to_owned))
                                .unwrap_or_default();
                            match estado.as_str() {
                                "falhou" | "interrompido" => {
                                    Subida::Recusado(cauda_log(&e, &id2))
                                }
                                "ok" => Subida::Terminou(cauda_log(&e, &id2)),
                                _ => Subida::Rodando,
                            }
                        })
                        .await;
                    Ok((id, subida))
                }
            };
            let _ = this.update(cx, |v, cx| {
                if let Some(a) = v.form_loop.as_mut() {
                    a.iniciando = false;
                }
                match r {
                    Err(e) => casca::avisar(
                        Aviso::new(Tom::Ruim, "Não foi possível iniciar o loop").detalhe(e),
                        cx,
                    ),
                    Ok((_, Subida::Rodando)) => {
                        casca::avisar(
                            Aviso::new(Tom::Ocupado, "Loop de revisão iniciado").detalhe(
                                "Roda em segundo plano: fechar o painel não o para. O log fica em Execuções.",
                            ),
                            cx,
                        );
                        v.form_loop = None;
                    }
                    Ok((id, Subida::Recusado(cauda))) => {
                        casca::avisar(
                            Aviso::new(Tom::Ruim, "O loop não subiu").detalhe(cauda),
                            cx,
                        );
                        casca::abrir_job(id, cx);
                    }
                    Ok((id, Subida::Terminou(cauda))) => {
                        casca::avisar(
                            Aviso::new(Tom::Aviso, "O loop já terminou").detalhe(cauda),
                            cx,
                        );
                        v.form_loop = None;
                        casca::abrir_job(id, cx);
                    }
                }
                v.recarregar(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// O card do loop: sempre presente, com "Iniciar o loop" quando parado.
    pub(super) fn card_loop(
        &self,
        p: &Palette,
        l: Option<&Loop>,
        job: Option<&JobLoop>,
        cx: &mut Context<Self>,
    ) -> Card {
        let ativo = l.is_some_and(|l| l.ativo);
        let mut acoes = div().flex().items_center().gap(px(4.0));
        if let Some(j) = job {
            let id = j.id.clone();
            acoes = acoes.child(
                Button::new("rev-loop-log", "Ver o log")
                    .kind(ButtonKind::Ghost)
                    .size(ButtonSize::Xs)
                    .icon(IconName::SquareTerminal)
                    .on_click(move |_, _, cx| casca::abrir_job(id.clone(), cx)),
            );
        }
        let ent = cx.entity();
        acoes = if ativo {
            acoes.child(
                Button::new("rev-parar-loop", "Parar o loop")
                    .kind(ButtonKind::GhostDestructive)
                    .size(ButtonSize::Xs)
                    .icon(IconName::CircleStop)
                    .on_click(move |_, _, cx| ent.update(cx, |v, cx| v.parar_loop(cx))),
            )
        } else {
            acoes.child(
                Button::new("rev-iniciar-loop", "Iniciar o loop")
                    .kind(ButtonKind::Ghost)
                    .size(ButtonSize::Xs)
                    .icon(IconName::Play)
                    .on_click(move |_, _, cx| ent.update(cx, |v, cx| v.abrir_loop(cx))),
            )
        };
        let mut c = Card::new().title("Loop de revisão").action(acoes);
        let Some(l) = l else {
            let mut corpo = div().flex().flex_col().gap(px(6.0)).child(meta(
                p,
                "Revisa de tempos em tempos as PRs do escopo que mudaram de head desde o último review. Roda em segundo plano, fora do painel.",
                None,
            ));
            if job.is_some_and(|j| j.falhou) {
                corpo = corpo.child(meta(
                    p,
                    "O último início falhou: veja o log.",
                    Some(Tom::Ruim),
                ));
            }
            return c
                .status(StatusBadge::new("parado", tone(Tom::Parado)))
                .child(corpo);
        };
        c = c.status(StatusBadge::new(
            SharedString::from(l.estado.clone()),
            tone(l.tom),
        ));
        if !l.detalhe.is_empty() {
            c = c.description(l.detalhe.clone());
        }
        let mut corpo = div().flex().flex_col();
        if let Some(cmd) = &l.iniciado_com {
            corpo = corpo.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .pb(px(8.0))
                    .child(meta(p, "Iniciado com", None))
                    .child(
                        TermBlock::new()
                            .line(cmd.clone())
                            .copy("rev-loop-cmd", cmd.clone()),
                    ),
            );
        }
        if !ativo && job.is_some_and(|j| j.falhou) {
            corpo = corpo.child(meta(
                p,
                "O último início falhou: veja o log.",
                Some(Tom::Ruim),
            ));
        }
        let rodadas = l.rodadas.iter().map(|r| {
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .py(px(6.0))
                .child(SharedString::from(r.titulo.clone()))
                .child(meta(p, r.resumo.clone(), None))
        });
        c.child(corpo.children(rodadas))
    }

    /// O formulário do loop em `Sheet`.
    pub(super) fn sheet_loop(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Sheet> {
        self.form_loop.as_ref()?;
        self.sincronizar(window, cx);
        let p = palette(cx);
        let ativo = self.loop_ativo();
        let estado = match &self.dados {
            Some(Ok(r)) => r.loop_.as_ref().map(|l| l.estado.clone()),
            _ => None,
        };
        let padrao = self.intervalo_padrao();
        let marcadas = super::seletor_prs::selecao(&self.seletor, cx).len();
        let a = self.form_loop.as_ref()?;
        let f = a.form.clone();
        let campo = |c: Campo| {
            a.campos[indice(c)]
                .clone()
                .expect("campo criado em sincronizar")
        };
        let rotulo = |t: &'static str| {
            div()
                .text_color(p.fg)
                .text_size(px(size::LABEL))
                .font_weight(FontWeight::MEDIUM)
                .child(t)
        };
        let dica = |t: String| meta(&p, t, None);
        // um campo de texto com rótulo, erro e a dica (a dica some quando há erro)
        let texto = |c: Campo, r: &'static str, d: String| {
            let erro = f.erro_visivel(c);
            let tem_erro = erro.is_some();
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(TextField::new(&campo(c)).label(r).error_opt(erro))
                .when(!tem_erro, |d2| d2.child(meta(&p, d, None)))
        };
        let linha = || div().flex().items_start().gap(px(16.0));
        let chave = |id: &'static str,
                     r: &'static str,
                     on: bool,
                     d: &'static str,
                     muda: fn(&mut FormLoop, bool),
                     desligada: bool,
                     cx: &mut Context<Self>| {
            let ent = cx.entity();
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    Switch::new(id, on && !desligada)
                        .label(r)
                        .disabled(desligada)
                        .on_change(move |on, _, cx| {
                            ent.update(cx, |v, cx| v.mudar(cx, |f| muda(f, on)))
                        }),
                )
                .child(div().pl(px(44.0)).child(meta(&p, d, None)))
        };

        // escopo
        let ent = cx.entity();
        let escopo = Segmented::new("rev-loop-escopo", ESCOPOS)
            .selected(f.escopo.indice())
            .on_select(move |i, _, cx| {
                ent.update(cx, |v, cx| v.mudar(cx, |f| f.escopo = Escopo::de_indice(i)))
            });
        let mut bloco_escopo = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(rotulo("Escopo"))
            .child(escopo);
        bloco_escopo = match f.escopo {
            Escopo::Pedidas => bloco_escopo.child(dica(
                "As PRs abertas com revisão pedida a você (review-requested:@me). PR sua nunca entra.".into(),
            )),
            Escopo::Autor => bloco_escopo.child(texto(
                Campo::Autor,
                "Autor",
                "As PRs abertas desse login.".into(),
            )),
            Escopo::Prs => {
                let ent = cx.entity();
                bloco_escopo
                    .child(texto(
                        Campo::Prs,
                        "PRs",
                        "Só essas, separadas por espaço; rascunho entra.".into(),
                    ))
                    .child(
                        div().flex().child(
                            Button::new("rev-loop-marcadas", format!("Usar as marcadas na lista ({marcadas})"))
                                .kind(ButtonKind::Ghost)
                                .size(ButtonSize::Xs)
                                .icon(IconName::ListChecks)
                                .when(marcadas == 0, |b| b.disabled("Marque PRs na lista da página"))
                                .on_click(move |_, window, cx| {
                                    ent.update(cx, |v, cx| v.usar_marcadas(window, cx))
                                }),
                        ),
                    )
            }
        };

        let cadencia = div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(
                linha()
                    .child(texto(Campo::Intervalo, "Intervalo", dica_intervalo(padrao)))
                    .child(texto(
                        Campo::Maximo,
                        "Máximo por rodada",
                        "O excedente fica para a próxima; é também o teto de revisões ao mesmo tempo.".into(),
                    )),
            )
            .child(
                linha()
                    .child(texto(
                        Campo::Ate,
                        "Até",
                        "Para de abrir rodadas nesse horário. HH:MM já passada vale amanhã.".into(),
                    ))
                    .child(texto(Campo::Rodadas, "Rodadas", dica_rodadas())),
            );

        let chaves = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(chave(
                "rev-loop-publicar",
                "Publicar nas PRs",
                f.publicar,
                "Um review por PR, só comentário e só com achado novo. Desligado (--no-post): o relatório fica só aqui.",
                |f, on| f.publicar = on,
                false,
                cx,
            ))
            .child(chave(
                "rev-loop-deep",
                "Revisão profunda",
                f.profunda,
                "/review-agents em vez de /review-pr: subagentes em paralelo, bem mais caro.",
                |f, on| f.profunda = on,
                false,
                cx,
            ))
            .child(chave(
                "rev-loop-drafts",
                "Incluir rascunhos",
                f.rascunhos,
                "Rascunhos do escopo também entram. Com PRs escolhidas, já entram.",
                |f, on| f.rascunhos = on,
                f.escopo == Escopo::Prs,
                cx,
            ))
            .child(chave(
                "rev-loop-skip",
                "Pular as que já revisei",
                f.pular_revisadas,
                "PR com review seu, em qualquer head, fica de fora mesmo com head novo.",
                |f, on| f.pular_revisadas = on,
                false,
                cx,
            ));

        let avancado = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .pt(px(20.0))
            .border_t_1()
            .border_color(p.border)
            .child(rotulo("Avançado"))
            .child(
                linha()
                    .child(texto(
                        Campo::Nota,
                        "Nota do canvas",
                        "Recebe o resumo de cada rodada.".into(),
                    ))
                    .child(texto(
                        Campo::Clone,
                        "Clone",
                        "Outro clone do mesmo repositório; vazio, o do ambiente.".into(),
                    )),
            )
            .child(chave(
                "rev-loop-terminais",
                "Um terminal por revisão",
                f.terminais,
                "Cada revisão num terminal do herdr-core. Só vale com o loop num terminal do herdr-core; daqui ele segue sem e avisa no log.",
                |f, on| f.terminais = on,
                false,
                cx,
            ));

        let comando = f.comando(&a.wt, false);
        let previa = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(rotulo("Comando"))
            .child(
                TermBlock::new()
                    .line(comando.clone())
                    .copy("rev-loop-previa", comando),
            )
            .child(dica(
                "Modelo e esforço: os de Configurações → Revisão de PR alheia.".into(),
            ));

        let voltar = cx.entity();
        let comando_simulado = match &a.simulacao {
            Some(Some(s)) if !s.comando.is_empty() => s.comando.clone(),
            _ => f.comando(&a.wt, true),
        };
        let simulacao = a.simulacao.as_ref().map(|s| {
            let corpo: AnyElement = match s {
                None => div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(Spinner::new("rev-loop-simulando"))
                    .child(meta(&p, "Simulando: o CLI busca as PRs do escopo…", None))
                    .into_any_element(),
                Some(s) => {
                    let mut t = TermBlock::new().terminal();
                    for (l, aviso) in &s.linhas {
                        t = match (aviso, s.ok) {
                            (false, _) => t.line(l.clone()),
                            (true, true) => t.warn(l.clone()),
                            (true, false) => t.bad(l.clone()),
                        };
                    }
                    t.into_any_element()
                }
            };
            let titulo = match s {
                Some(s) if !s.ok => "Simulação recusada",
                _ => "Simulação",
            };
            let pronto = matches!(s, Some(s) if s.ok);
            div()
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(
                    div().flex().child(
                        Button::new("rev-loop-voltar", "Voltar ao formulário")
                            .kind(ButtonKind::Ghost)
                            .size(ButtonSize::Xs)
                            .icon(IconName::ArrowLeft)
                            .on_click(move |_, _, cx| {
                                voltar.update(cx, |v, cx| {
                                    if let Some(a) = v.form_loop.as_mut() {
                                        a.simulacao = None;
                                    }
                                    cx.notify();
                                })
                            }),
                    ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(rotulo("Comando"))
                        .child(TermBlock::new().line(comando_simulado.clone())),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(rotulo(titulo))
                        .child(corpo)
                        .when(pronto, |d| {
                            d.child(dica(
                                "Só o plano da próxima rodada: nada foi revisado nem publicado. Se ele estiver bom, inicie daqui.".into(),
                            ))
                        }),
                )
        });

        let aviso_ativo = ativo.then(|| {
            let ent = cx.entity();
            div()
                .flex()
                .items_start()
                .gap(px(10.0))
                .p(px(12.0))
                .bg(p.card)
                .border_l_2()
                .border_color(p.warn)
                .child(Icon::new(IconName::TriangleAlert).color(p.warn))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .text_size(px(size::BODY))
                        .child(format!(
                            "Já há um loop {} neste repositório. Pare-o antes de iniciar outro; a simulação continua liberada.",
                            estado.unwrap_or_else(|| "rodando".into())
                        ))
                        .child(
                            div().flex().child(
                                Button::new("rev-loop-parar", "Parar o loop")
                                    .kind(ButtonKind::GhostDestructive)
                                    .size(ButtonSize::Xs)
                                    .icon(IconName::CircleStop)
                                    .on_click(move |_, _, cx| {
                                        ent.update(cx, |v, cx| v.parar_loop(cx))
                                    }),
                            ),
                        ),
                )
        });

        let (f1, f2, s1, i1) = (cx.entity(), cx.entity(), cx.entity(), cx.entity());
        let simulando = matches!(a.simulacao, Some(None));
        let sim = Button::new(
            "rev-loop-simular",
            if a.simulacao.is_some() {
                "Simular de novo"
            } else {
                "Simular rodada"
            },
        )
        .kind(ButtonKind::Ghost)
        .icon(IconName::ScanSearch)
        .loading(simulando);
        let sim = match bloqueio(&f, false) {
            None => sim.on_click(move |_, _, cx| s1.update(cx, |v, cx| v.simular(cx))),
            Some(m) => sim.disabled(m),
        };
        let ir = Button::new("rev-loop-iniciar", rotulo_iniciar(&f))
            .primary()
            .icon(if f.publicar {
                IconName::Send
            } else {
                IconName::Play
            })
            .loading(a.iniciando);
        let ir = match bloqueio(&f, ativo) {
            Some(m) => ir.disabled(m),
            None => ir.on_click(move |_, _, cx| i1.update(cx, |v, cx| v.iniciar_loop(cx))),
        };
        let rodape = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                Button::new("rev-loop-cancelar", "Cancelar")
                    .kind(ButtonKind::Ghost)
                    .on_click(move |_, _, cx| f1.update(cx, |v, cx| v.fechar_loop(cx))),
            )
            .child(sim)
            .child(ir);

        Some(
            Sheet::new("rev-loop", "Iniciar o loop de revisão")
                .meta(SharedString::from("hades review --loop"))
                .width(640.0)
                .on_close(move |_, cx| f2.update(cx, |v, cx| v.fechar_loop(cx)))
                .footer(rodape)
                .child(
                    div()
                        .px(px(24.0))
                        .py(px(20.0))
                        .flex()
                        .flex_col()
                        .gap(px(24.0))
                        .text_color(p.fg)
                        .child(
                            div()
                                .text_size(px(size::BODY))
                                .text_color(p.muted_fg)
                                .child("Revisa de tempos em tempos as PRs do escopo que mudaram de head desde o último review. Roda em segundo plano, num job do painel: fechar o painel não para o loop."),
                        )
                        .children(aviso_ativo)
                        .map(|d| match simulacao {
                            // a simulação toma o corpo: o resultado aparece onde o dono está olhando
                            Some(sim) => d.child(sim),
                            None => d
                                .child(bloco_escopo)
                                .child(cadencia)
                                .child(chaves)
                                .child(avancado)
                                .child(previa),
                        }),
                ),
        )
    }
}
