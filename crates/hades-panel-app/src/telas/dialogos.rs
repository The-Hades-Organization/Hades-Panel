//! Diálogos de ciclo (`RunHadesDialog` e `UpdateDialog`, `app.tsx:948-1018`), como `Sheet` lateral: "Subir o Hades"
//! (conjunto de PRs com o seletor, túnel e recompilar) e "Atualizar o Hades" (`--all`). Abrem da Visão geral, da
//! página Branch e PRs e da paleta Ctrl K; a entidade fica num `Global` e o `PanelView` a desenha acima do corpo.
//! Os passos ligáveis do plugin (`panel.runFlags`) entram no Subir depois do túnel, com o padrão da chave de cada um.

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, AppContext, Context, Entity, Global, IntoElement, ParentElement, Render,
    Styled, Subscription, Window, div, px,
};
use gpui_component::input::{Input, InputEvent, InputState};
use hades_core::Env;
use hades_ui::components::{Button, ButtonKind, Sheet, Switch};
use hades_ui::icons::{Icon, IconName};
use hades_ui::tokens::{FONT_MONO, size};
use hades_ui::{Palette, palette};
use serde_json::Value;

use super::seletor_prs::{self, SeletorPrs};
use super::visao_geral_vm::{Subir, anexar_prs, pedido_atualizar};
use crate::acoes::Resultado;
use crate::casca::{self, ComandoPagina};

/// Dono dos comandos da paleta (não é página: não sai ao trocar de página).
const DONO: &str = "ciclo";

/// Qual diálogo abrir.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialogo {
    Subir,
    Atualizar,
}

enum Aberto {
    Subir(Subir),
    Atualizar(bool),
}

pub struct Dialogos {
    env: Env,
    snapshot: Value,
    aberto: Option<Aberto>,
    campo: Option<Entity<InputState>>,
    seletor: Option<(Entity<SeletorPrs>, Subscription)>,
    _subs: Vec<Subscription>,
}

struct Instalado(Entity<Dialogos>);
impl Global for Instalado {}

/// Cria a entidade, guarda no `Global` e põe "Subir o Hades" e "Atualizar o Hades" na paleta.
pub fn instalar(env: Env, cx: &mut App) -> Entity<Dialogos> {
    let e = cx.new(|_| Dialogos {
        env,
        snapshot: Value::Null,
        aberto: None,
        campo: None,
        seletor: None,
        _subs: Vec::new(),
    });
    cx.set_global(Instalado(e.clone()));
    casca::registrar_comandos(
        DONO,
        vec![
            ComandoPagina::new(
                "subir",
                "Ambiente",
                "Subir o Hades",
                IconName::Rocket,
                |_, cx| abrir(Dialogo::Subir, cx),
            )
            .descricao("run-hades com PRs, túnel e recompilar"),
            ComandoPagina::new(
                "atualizar",
                "Ambiente",
                "Atualizar o Hades",
                IconName::RefreshCw,
                |_, cx| abrir(Dialogo::Atualizar, cx),
            )
            .descricao("refaz a hades/local e recompila o que mudou"),
        ],
        cx,
    );
    e
}

/// O snapshot mais recente: o padrão do túnel e a porta vêm dele.
pub fn definir_snapshot(s: &Value, cx: &mut App) {
    if let Some(e) = cx.try_global::<Instalado>().map(|i| i.0.clone()) {
        e.update(cx, |v, _| v.snapshot = s.clone());
    }
}

pub fn abrir(d: Dialogo, cx: &mut App) {
    if let Some(e) = cx.try_global::<Instalado>().map(|i| i.0.clone()) {
        e.update(cx, |v, cx| v.abrir(d, cx));
    }
}

impl Dialogos {
    fn abrir(&mut self, d: Dialogo, cx: &mut Context<Self>) {
        self.aberto = Some(match d {
            Dialogo::Subir => {
                Aberto::Subir(Subir::de(&self.snapshot, &crate::plugins::run_flags(cx)))
            }
            Dialogo::Atualizar => Aberto::Atualizar(false),
        });
        if let Some((s, _)) = &self.seletor {
            s.update(cx, |s, cx| s.limpar(cx));
        }
        self.campo = None;
        cx.notify();
    }

    fn fechar(&mut self, cx: &mut Context<Self>) {
        self.aberto = None;
        cx.notify();
    }

    fn garantir(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.campo.is_none() {
            let prs = match &self.aberto {
                Some(Aberto::Subir(s)) => s.prs.clone(),
                _ => String::new(),
            };
            let c = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("vazio = conjunto atual · 4937 @me -4964 · develop")
                    .default_value(prs)
            });
            self._subs
                .push(cx.subscribe(&c, |v: &mut Self, c, e: &InputEvent, cx| {
                    if matches!(e, InputEvent::Change)
                        && let Some(Aberto::Subir(s)) = v.aberto.as_mut()
                    {
                        s.prs = c.read(cx).value().to_string();
                        cx.notify();
                    }
                }));
            self.campo = Some(c);
        }
        if self.seletor.is_none() {
            self.seletor = Some(seletor_prs::criar(self.env.clone(), cx));
        }
    }

    /// Acrescenta as PRs marcadas no seletor ao conjunto digitado.
    fn usar_selecao(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((sel, _)) = &self.seletor else {
            return;
        };
        let nums = seletor_prs::selecao(sel, cx);
        sel.update(cx, |s, cx| s.limpar(cx));
        if let (Some(Aberto::Subir(s)), Some(c)) = (self.aberto.as_mut(), &self.campo) {
            s.prs = anexar_prs(&s.prs, &nums);
            let t = s.prs.clone();
            c.update(cx, |c, cx| c.set_value(t, window, cx));
        }
        cx.notify();
    }

    fn lancar(&mut self, cx: &mut Context<Self>) {
        let pedido = match &self.aberto {
            Some(Aberto::Subir(s)) => s.pedido(),
            Some(Aberto::Atualizar(t)) => pedido_atualizar(*t),
            None => return,
        };
        let alvo = cx.entity().downgrade();
        casca::lancar_com(pedido, cx, move |r, cx| {
            if matches!(r, Some(Resultado::Lancada { .. })) {
                let _ = alvo.update(cx, |v, cx| v.fechar(cx));
            }
        });
    }

    fn subir(&self, p: &Palette, s: &Subir, cx: &mut Context<Self>) -> AnyElement {
        let campo = self.campo.clone().expect("campo criado no render");
        let (sel, _) = self.seletor.as_ref().expect("seletor criado no render");
        let marcadas = seletor_prs::selecao(sel, cx).len();
        let (e1, e2, e3) = (cx.entity(), cx.entity(), cx.entity());
        let codigo = |t: &'static str| div().font_family(FONT_MONO).text_color(p.fg).child(t);
        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(
                div()
                    .text_size(px(size::BODY))
                    .text_color(p.muted_fg)
                    .child("Refaz a hades/local com as PRs, sobe infra e serviços, compila o que mudou e liga o túnel (se estiver ligado abaixo). Pode repetir sem efeito colateral: serve depois de um reboot."),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(div().text_size(px(size::BODY)).child("Conjunto de PRs"))
                    .child(
                        div()
                            .px(px(8.0))
                            .h(px(32.0))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .bg(p.popover)
                            .shadow(vec![Palette::baseline(p.line, 2.0)])
                            .child(Icon::new(IconName::GitPullRequest).color(p.muted_fg))
                            .child(div().flex_1().child(Input::new(&campo).appearance(false))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap(px(4.0))
                            .text_size(px(size::META))
                            .text_color(p.muted_fg)
                            .child("Números,")
                            .child(codigo("@me"))
                            .child(",")
                            .child(codigo("author:login"))
                            .child(",")
                            .child(codigo("-N"))
                            .child("para tirar, ou")
                            .child(codigo("develop"))
                            .child("para a base pura do projeto."),
                    ),
            )
            .child(sel.clone())
            .child(
                Button::new(
                    "subir-usar",
                    format!("Acrescentar as marcadas ({marcadas})"),
                )
                .kind(ButtonKind::Ghost)
                .icon(IconName::Plus)
                .when(marcadas == 0, |b| b.disabled("Marque PRs na lista"))
                .on_click(move |_, window, cx| e1.update(cx, |v, cx| v.usar_selecao(window, cx))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        Switch::new("subir-tunel", s.tunel)
                            .label("Túnel público")
                            .on_change(move |on, _, cx| {
                                e2.update(cx, |v, cx| {
                                    if let Some(Aberto::Subir(s)) = v.aberto.as_mut() {
                                        s.tunel = on;
                                        cx.notify();
                                    }
                                })
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(size::META))
                            .text_color(p.muted_fg)
                            .child(s.dica_tunel.clone()),
                    ),
            )
            .children(s.passos.iter().enumerate().map(|(i, passo)| {
                let e = cx.entity();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        Switch::new(("subir-passo", i), passo.ligado)
                            .label(passo.rotulo.clone())
                            .on_change(move |on, _, cx| {
                                e.update(cx, |v, cx| {
                                    if let Some(Aberto::Subir(s)) = v.aberto.as_mut()
                                        && let Some(p) = s.passos.get_mut(i)
                                    {
                                        p.ligado = on;
                                        cx.notify();
                                    }
                                })
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(size::META))
                            .text_color(p.muted_fg)
                            .child(passo.dica.clone()),
                    )
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        Switch::new("subir-recompilar", s.recompilar)
                            .label("Recompilar tudo")
                            .on_change(move |on, _, cx| {
                                e3.update(cx, |v, cx| {
                                    if let Some(Aberto::Subir(s)) = v.aberto.as_mut() {
                                        s.recompilar = on;
                                        cx.notify();
                                    }
                                })
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(size::META))
                            .text_color(p.muted_fg)
                            .child("Recompila tudo, mesmo sem mudança (--rebuild)"),
                    ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(10.0))
                    .p(px(12.0))
                    .bg(p.card)
                    .border_l_2()
                    .border_color(p.warn)
                    .text_size(px(size::META))
                    .child(Icon::new(IconName::TriangleAlert).color(p.warn))
                    .child("Firewall (sudo) e o primeiro login no devtunnel exigem terminal: numa máquina nova, rode o primeiro run-hades lá."),
            )
            .child(
                div()
                    .px(px(12.0))
                    .py(px(8.0))
                    .bg(p.muted)
                    .font_family(FONT_MONO)
                    .text_size(px(size::META))
                    .text_color(p.muted_fg)
                    .child(s.linha()),
            )
            .into_any_element()
    }

    fn atualizar(&self, p: &Palette, tudo: bool, cx: &mut Context<Self>) -> AnyElement {
        let e = cx.entity();
        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(
                div()
                    .text_size(px(size::BODY))
                    .text_color(p.muted_fg)
                    .child("Refaz a hades/local do zero (git reset --hard na base): commits e alterações feitos direto nela se perdem; as resoluções de conflito voltam pelo rerere. Depois recompila e reinicia só o que mudou. Conflito novo interrompe o ciclo sem reiniciar nada."),
            )
            .child(
                Switch::new("atualizar-tudo", tudo)
                    .label("Recompilar tudo (--all)")
                    .on_change(move |on, _, cx| {
                        e.update(cx, |v, cx| {
                            v.aberto = Some(Aberto::Atualizar(on));
                            cx.notify();
                        })
                    }),
            )
            .child(
                div()
                    .text_size(px(size::META))
                    .text_color(p.muted_fg)
                    .child("Recompila e reinicia todos os serviços."),
            )
            .into_any_element()
    }
}

impl Render for Dialogos {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.aberto.is_none() {
            return div().into_any_element();
        }
        if matches!(self.aberto, Some(Aberto::Subir(_))) {
            self.garantir(window, cx);
        }
        let p = palette(cx);
        let (titulo, corpo, rotulo, icone) = match &self.aberto {
            Some(Aberto::Subir(s)) => (
                "Subir o Hades",
                self.subir(&p, &s.clone(), cx),
                "Subir Hades",
                IconName::Rocket,
            ),
            Some(Aberto::Atualizar(t)) => (
                "Atualizar o Hades",
                self.atualizar(&p, *t, cx),
                "Atualizar",
                IconName::RefreshCw,
            ),
            None => unreachable!(),
        };
        let (f1, f2, l) = (cx.entity(), cx.entity(), cx.entity());
        let rodape = div()
            .flex()
            .justify_end()
            .gap(px(8.0))
            .child(
                Button::new("dialogo-cancelar", "Cancelar")
                    .kind(ButtonKind::Ghost)
                    .on_click(move |_, _, cx| f1.update(cx, |v, cx| v.fechar(cx))),
            )
            .child(
                Button::new("dialogo-ir", rotulo)
                    .primary()
                    .icon(icone)
                    .on_click(move |_, _, cx| l.update(cx, |v, cx| v.lancar(cx))),
            );
        Sheet::new("dialogo-ciclo", titulo)
            .width(640.0)
            .on_close(move |_, cx| f2.update(cx, |v, cx| v.fechar(cx)))
            .footer(rodape)
            .child(
                div()
                    .px(px(24.0))
                    .py(px(20.0))
                    .text_color(p.fg)
                    .child(corpo),
            )
            .into_any_element()
    }
}
