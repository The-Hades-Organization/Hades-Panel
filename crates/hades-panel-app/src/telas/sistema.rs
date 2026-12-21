//! Telas de lista dos grupos Ambiente, Operação e Sistema (`pages/quality.tsx`, `extensoes.tsx`, `code.tsx`,
//! `notify.tsx`, `onboard.tsx`, `herdr.tsx`): grupos de linhas sobre o `sistema_vm`, com os interruptores e botões do
//! web (`acoes_ui`) e a busca; o detalhe, o log ou o pane abre num `Sheet`.

use gpui::{
    AnyElement, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled, Window,
    div, px,
};
use gpui_component::input::InputState;
use hades_core::Env;
use std::process::Command;

use hades_panel_core::{PanelEnv, ambiente, amostra, config, herdr, logs, qualidade};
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
use super::{Arquivo, arquivo_sheet, panel_env, recarga_periodica, tone};
use crate::vm::{Tarefa, plural};

/// Qual das telas de lista.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leitura {
    Qualidade,
    Extensoes,
    Code,
    Notify,
    Onboard,
    Herdr,
}

/// A partir de quantas linhas a tela ganha a busca.
const COM_BUSCA: usize = 8;

impl Leitura {
    pub fn de(id: &str) -> Option<Self> {
        Some(match id {
            "quality" => Self::Qualidade,
            "extensoes" => Self::Extensoes,
            "code" => Self::Code,
            "notify" => Self::Notify,
            "onboard" => Self::Onboard,
            "herdr" => Self::Herdr,
            _ => return None,
        })
    }

    fn titulo(self) -> &'static str {
        match self {
            Self::Qualidade => "Qualidade",
            Self::Extensoes => "Extensões",
            Self::Code => "Branch e PRs",
            Self::Notify => "Notificações",
            Self::Onboard => "Onboarding",
            Self::Herdr => "Herdr",
        }
    }

    fn descricao(self) -> &'static str {
        match self {
            Self::Qualidade => {
                "Regras de qualidade: ligue e desligue o que entra nos briefs, na entrega, no inbox e na revisão"
            }
            Self::Extensoes => "Ferramentas externas: instalada, versão, saúde",
            Self::Code => "A base do hades/local, as PRs incluídas e os conflitos do rebuild",
            Self::Notify => "Canais, vigia e as últimas 50 notificações",
            Self::Onboard => {
                "Escolher só marca o recurso: nada roda. O Hades só executa um passo com o seu ok; túnel público, login, sudo e tokens são seus: mostramos só o comando. Comando com ! na frente: rode no Claude Code com o !."
            }
            Self::Herdr => "Sessões, workspaces e panes do herdr, só leitura",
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
            Self::Code => (
                "Sem dados do rebuild",
                "A branch local ainda não foi montada.",
            ),
            Self::Notify => ("Sem notificações", "O notify.sh não devolveu estado."),
            Self::Onboard => (
                "Nada a configurar",
                "Nenhum recurso declarado pelo onboarding.",
            ),
            Self::Herdr => ("Nenhum pane", "A sessão do herdr não tem workspaces."),
        }
    }

    /// O Herdr muda sozinho enquanto a tela está aberta.
    fn viva(self) -> bool {
        matches!(self, Self::Herdr)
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
            Self::Code => ambiente_vm::code(&amostra::snapshot(e)["branch"]),
            Self::Notify => ambiente_vm::notify(&ambiente::notify_status(e)?),
            // "Verificar de novo" mede tudo, como o web (sem `--quick`)
            Self::Onboard => ambiente_vm::onboard(&ambiente::onboard_status(e, false)?),
            Self::Herdr => return ambiente_vm::herdr(&herdr::overview(e, None)),
        })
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
        Abrir::Pane { sessao, id } => herdr::pane_read(e, sessao, id)
            .map(|t| serde_json::json!({ "file": id, "text": format!("```\n{t}\n```") })),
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
        if leitura.viva() {
            recarga_periodica(cx, Self::recarregar);
        }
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

    fn grupo(&self, gi: usize, g: &sistema_vm::Grupo, cx: &mut Context<Self>) -> Card {
        let p = palette(cx);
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
                    topo = topo.child(
                        Switch::new(("chave", n), it.ligado)
                            .label(it.para(!it.ligado).rotulo.clone())
                            .disabled(self.ocupado)
                            .on_change(move |on, window, cx| {
                                let b = it2.para(on).clone();
                                ent.update(cx, |v, cx| v.clicar(b, window, cx));
                            }),
                    );
                }
                topo = topo.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(SharedString::from(l.titulo.clone())),
                );
                if let Some((rotulo, tom)) = &l.selo {
                    topo = topo.child(StatusBadge::new(
                        SharedString::from(rotulo.clone()),
                        tone(*tom),
                    ));
                }
                if let Some(a) = l.abre.clone() {
                    let ent = cx.entity();
                    let titulo = l.titulo.clone();
                    topo = topo.child(
                        Button::new(("abrir", n), "Abrir")
                            .kind(ButtonKind::Ghost)
                            .size(ButtonSize::Xs)
                            .on_click(move |_, _, cx| {
                                let (a, titulo) = (a.clone(), titulo.clone());
                                ent.update(cx, |v, cx| v.abrir(a, titulo, cx));
                            }),
                    );
                }
                let mut linha = div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(p.border)
                    .child(topo);
                if !l.detalhe.is_empty() {
                    linha = linha.child(
                        div()
                            .text_size(px(size::META))
                            .text_color(p.muted_fg)
                            .child(SharedString::from(l.detalhe.clone())),
                    );
                }
                if let Some(c) = &l.copiar {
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
                            ),
                    );
                }
                if !l.botoes.is_empty() {
                    linha = linha.child(self.botoes(&format!("l{n}"), &l.botoes, cx));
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
            card = card.action(self.botoes(&format!("g{gi}"), &g.botoes, cx));
        }
        card.child(div().flex().flex_col().children(linhas))
    }
}

impl Render for SistemaView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let l = self.leitura;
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
                    header = header.action(self.botoes("pagina", &lista.botoes, cx));
                }
                let mut out = vec![
                    div()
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
                for (i, g) in vista.grupos.iter().enumerate() {
                    out.push(self.grupo(i, g, cx).into_any_element());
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
            .child(Page::new("sistema").header(header).children(corpo))
            .children(sheet)
    }
}
