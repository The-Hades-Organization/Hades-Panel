//! Tour guiado do painel (`kit/panel/ui/tour.tsx`): o tour por página (popover ancorado no card, Próximo, Voltar,
//! Pular, progresso, Esc e setas), a prévia com dados de exemplo enquanto ele roda, o tour geral do Hades (Visão geral,
//! Loop e Onboarding, gravado com `onboard.sh tour seen|skip`) e o cartão que o oferece no primeiro uso. A regra pura
//! fica em `crate::tours_vm`; a entidade [`Tours`] fica num global e é desenhada pelo `PanelView` por cima de tudo.
//!
//! # Como uma página usa
//!
//! **Âncoras.** O passo `reviews-prs` do tour aponta para o elemento marcado com esse id (o `data-tour-step-id` do
//! web). Marque o elemento com o trait [`Ancorar`] (em `div()` e `div().id(..)`) ou embrulhe um componente:
//!
//! ```ignore
//! use crate::tours::{self, Ancorar};
//! div().ancora_tour("reviews-prs").child(..)              // um div
//! tours::ancora("reviews-historico", Card::new().title(..)) // qualquer elemento (embrulha num div)
//! tours::ancora("tour-onboard-pending onboard-passo", x)     // vários ids, separados por espaço
//! ```
//!
//! O marcador mede o elemento a cada quadro; vários elementos com o mesmo id são destacados juntos. Os ids de cada
//! página estão em `src/tours/tours.json` (o primeiro passo, `tour-<página>`, é o cabeçalho: embrulhe o `PageHeader`).
//! Passo sem alvo na tela centraliza o popover e mostra o `fallback` do passo.
//!
//! **Abrir.** `tours::iniciar("reviews", cx)` abre o tour da página; `tours::iniciar_geral(cx)` abre o tour geral do
//! Hades (o "Fazer o tour" do Onboarding). O item "Tour desta página" entra sozinho na paleta Ctrl K, e `Shift+?` abre
//! o tour fora de campo de texto. O botão `[ ? ]` do cabeçalho, com o ponto de "ainda não visto":
//! `PageHeader::new(..).action(tours::botao("reviews", cx))` (vazio em página sem tour). Num vazio, o link "Ver como
//! funciona": `tours::ver_como_funciona("reviews")`.
//!
//! **Prévia.** Em página que pode aparecer vazia, o tour traz dados de exemplo no formato da rota que a página lê
//! (`/api/reviews`, `/api/gates`…). Enquanto ele roda, `tours::previa("reviews", cx)` devolve esses dados (com as datas
//! de agora), senão `None`: a página lê `previa.unwrap_or(real)` no render. Ações lançadas pela casca são recusadas
//! durante a prévia ("Exemplo do tour: nada é gravado nem executado."), como o `post` do web.
//!
//! **Progresso.** Visto e pulado por página ficam em `$XDG_STATE_HOME/hades-panel/hades-tour-pages.json`
//! (`~/.local/state/...`), com o mesmo JSON que o web guarda no `localStorage` (`hades-tour-pages`): só tira o ponto
//! do `[ ? ]`; o botão sempre reabre.

use std::collections::HashMap;
use std::path::PathBuf;

use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Div, Entity, Global, InteractiveElement,
    IntoElement, Keystroke, ParentElement, Pixels, Render, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Window, canvas, div, fill, outline, point, px, size,
};
use hades_core::Env;
use hades_ui::components::{Button, ButtonKind, ButtonSize, CopyButton, IconButton};
use hades_ui::icons::{Icon, IconName};
use hades_ui::palette;
use hades_ui::tokens::{FONT_HEADING, FONT_MONO, size as fonte};
use serde_json::Value;

use crate::casca::{self, ComandoPagina};
use crate::navegacao;
use crate::telas::panel_env;
use crate::tours_vm::{
    self, Avanco, CHAVE_PROGRESSO, Corrida, Passo, Progresso, Ret, TeclaTour, Visto,
};

/// Dono dos comandos do tour na paleta.
const DONO: &str = "tours";
/// Texto da prévia (`previewRefusal` e `PreviewBanner`).
pub const RECUSA_PREVIA: &str = "Exemplo do tour: nada é gravado nem executado.";
/// Folga do anel em volta do alvo.
const FOLGA: f32 = 2.0;

// ------------------------------------------------------------------ âncoras

/// Onde cada âncora estava no último quadro. `geracao` sobe a cada quadro (a sonda do [`Tours`] a sobe depois de ler),
/// então âncora que não foi desenhada no quadro fica velha e não conta.
#[derive(Default)]
struct Ancoras {
    geracao: u64,
    mapa: HashMap<String, (u64, Vec<Ret>)>,
}

impl Global for Ancoras {}

fn ret(b: Bounds<Pixels>) -> Ret {
    Ret {
        x: f32::from(b.origin.x),
        y: f32::from(b.origin.y),
        w: f32::from(b.size.width),
        h: f32::from(b.size.height),
    }
}

fn registrar(ids: &str, b: Bounds<Pixels>, cx: &mut App) {
    let r = ret(b);
    if r.w <= 0.0 && r.h <= 0.0 {
        return;
    }
    let a = cx.default_global::<Ancoras>();
    let g = a.geracao;
    for id in ids.split_whitespace() {
        let e = a.mapa.entry(id.to_owned()).or_default();
        if e.0 != g {
            *e = (g, Vec::new());
        }
        e.1.push(r);
    }
}

/// O marcador invisível que mede o pai a cada quadro.
fn medidor(ids: SharedString) -> impl IntoElement {
    canvas(move |b, _, cx| registrar(&ids, b, cx), |_, _, _, _| {})
        .absolute()
        .top_0()
        .left_0()
        .size_full()
}

/// Marca um `div` como alvo de passo de tour (ids separados por espaço).
pub trait Ancorar: ParentElement + Styled + Sized {
    fn ancora_tour(self, ids: impl Into<SharedString>) -> Self {
        self.relative().child(medidor(ids.into()))
    }
}

impl Ancorar for Div {}
impl Ancorar for Stateful<Div> {}

/// Embrulha `elemento` num `div` marcado como alvo dos passos `ids`.
pub fn ancora(ids: impl Into<SharedString>, elemento: impl IntoElement) -> Div {
    div().ancora_tour(ids).child(elemento)
}

// ------------------------------------------------------------------ API das páginas

struct ToursGlobal(Entity<Tours>);

impl Global for ToursGlobal {}

fn tours(cx: &App) -> Option<Entity<Tours>> {
    cx.try_global::<ToursGlobal>().map(|g| g.0.clone())
}

fn com(cx: &mut App, f: impl FnOnce(&mut Tours, &mut Context<Tours>)) {
    if let Some(t) = tours(cx) {
        t.update(cx, f);
    }
}

/// Cria a entidade e a deixa no global; o `PanelView` chama uma vez, depois da casca.
pub fn instalar(env: Env, pagina: &str, cx: &mut App) -> Entity<Tours> {
    let e = cx.new(|cx| Tours::new(env, pagina, cx));
    cx.set_global(ToursGlobal(e.clone()));
    registrar_comando(pagina, cx);
    e
}

/// A página tem tour.
pub fn tem_tour(pagina: &str) -> bool {
    tours_vm::tour(pagina).is_some()
}

/// Abre o tour da página (`startPageTour`); `false` se ela não tem tour.
pub fn iniciar(pagina: &str, cx: &mut App) -> bool {
    iniciar_em(pagina, 0, cx)
}

/// Abre o tour da página já no passo `indice` (o `--tour <passo>` do binário); passo fora do tour vira o último.
pub fn iniciar_em(pagina: &str, indice: usize, cx: &mut App) -> bool {
    let Some(t) = tours_vm::tour(pagina) else {
        return false;
    };
    let previa = t
        .previa
        .as_ref()
        .map(|p| tours_vm::remontar(p, hades_core::journal::now_ms()));
    let c = Corrida {
        pagina: Some(t.pagina.clone()),
        passos: t.passos.clone(),
        indice: indice.min(t.passos.len().saturating_sub(1)),
    };
    com(cx, |v, cx| v.comecar(c, previa, cx));
    true
}

/// Abre o tour geral do Hades (o "Fazer o tour" do Onboarding; `HadesTour.start()`).
pub fn iniciar_geral(cx: &mut App) {
    let c = Corrida {
        pagina: None,
        passos: tours_vm::tour_geral(),
        indice: 0,
    };
    com(cx, |v, cx| v.comecar(c, None, cx));
}

/// Fecha o tour em curso sem marcar nada.
pub fn encerrar(cx: &mut App) {
    com(cx, |v, cx| v.encerrar(cx));
}

/// Há um tour rodando.
pub fn rodando(cx: &App) -> bool {
    tours(cx).is_some_and(|t| t.read(cx).corrida.is_some())
}

/// Os dados de exemplo da página enquanto o tour dela roda com prévia (`useTourPreview`); senão `None`.
pub fn previa(pagina: &str, cx: &App) -> Option<Value> {
    let t = tours(cx)?;
    let t = t.read(cx);
    t.previa
        .as_ref()
        .filter(|(p, _)| p == pagina)
        .map(|(_, v)| v.clone())
}

/// Alguma prévia ligada: ações e gravações são recusadas.
pub fn previa_ativa(cx: &App) -> bool {
    tours(cx).is_some_and(|t| t.read(cx).previa.is_some())
}

/// O `PanelView` avisa a troca de página: o tour de outra página fecha e a paleta ganha o "Tour desta página".
pub fn pagina_mudou(pagina: &str, cx: &mut App) {
    let p = pagina.to_owned();
    com(cx, move |v, cx| {
        v.pagina = p.clone();
        if v.corrida
            .as_ref()
            .is_some_and(|c| c.pagina.as_ref().is_some_and(|cp| *cp != p))
        {
            v.encerrar(cx);
        }
    });
    registrar_comando(pagina, cx);
}

fn registrar_comando(pagina: &str, cx: &mut App) {
    if !tem_tour(pagina) {
        casca::limpar_comandos(DONO, cx);
        return;
    }
    let p = pagina.to_owned();
    casca::registrar_comandos(
        DONO,
        vec![
            ComandoPagina::new(
                "pagina",
                "Painel",
                "Tour desta página",
                IconName::CircleHelp,
                move |_, cx| {
                    iniciar(&p, cx);
                },
            )
            .descricao("passo a passo dos cards, com exemplo"),
        ],
        cx,
    );
}

/// Tecla no painel: com tour rodando, Esc fecha e as setas navegam; parado, `Shift+?` abre o tour da página.
/// `digitando` é verdade quando o foco está num campo de texto. Devolve se a tecla foi usada.
pub fn tecla(k: &Keystroke, digitando: bool, cx: &mut App) -> bool {
    let m = &k.modifiers;
    let mods = m.control || m.alt || m.platform;
    let Some(t) = tours(cx) else {
        return false;
    };
    let (rodando, pagina) = {
        let v = t.read(cx);
        (v.corrida.is_some(), v.pagina.clone())
    };
    if rodando {
        let Some(acao) = tours_vm::tecla_tour(&k.key, mods) else {
            return false;
        };
        t.update(cx, |v, cx| match acao {
            TeclaTour::Fechar => v.fechar(cx),
            TeclaTour::Proximo => v.proximo(cx),
            TeclaTour::Anterior => v.anterior(cx),
        });
        return true;
    }
    let chave = k.key_char.as_deref().unwrap_or(&k.key);
    if tours_vm::abre_tour(chave, m.shift, mods, tem_tour(&pagina), false, digitando)
        || tours_vm::abre_tour(&k.key, m.shift, mods, tem_tour(&pagina), false, digitando)
    {
        return iniciar(&pagina, cx);
    }
    false
}

/// O botão `[ ? ]` do cabeçalho da página, com um ponto enquanto o tour não foi visto nem pulado. Vazio sem tour.
pub fn botao(pagina: &str, cx: &App) -> AnyElement {
    if !tem_tour(pagina) {
        return div().into_any_element();
    }
    let novo = tours(cx).is_some_and(|t| t.read(cx).progresso.novo(pagina));
    let p = palette(cx);
    let id = pagina.to_owned();
    let mut caixa = div().relative().child(
        IconButton::new(
            SharedString::from(format!("tour-botao-{pagina}")),
            IconName::CircleHelp,
            "Tour desta página",
        )
        .on_click(move |_, _, cx| {
            iniciar(&id, cx);
        }),
    );
    if novo {
        caixa = caixa.child(
            div()
                .absolute()
                .top(px(6.0))
                .right(px(6.0))
                .size(px(6.0))
                .rounded_full()
                .bg(p.primary),
        );
    }
    caixa.into_any_element()
}

/// O link "Ver como funciona" do vazio de uma página com tour (`Empty`); vazio sem tour.
pub fn ver_como_funciona(pagina: &str) -> AnyElement {
    if !tem_tour(pagina) {
        return div().into_any_element();
    }
    let id = pagina.to_owned();
    Button::new(
        SharedString::from(format!("tour-ver-{pagina}")),
        "Ver como funciona",
    )
    .kind(ButtonKind::Link)
    .size(ButtonSize::Xs)
    .on_click(move |_, _, cx| {
        iniciar(&id, cx);
    })
    .into_any_element()
}

// ------------------------------------------------------------------ a entidade

pub struct Tours {
    env: Env,
    pagina: String,
    corrida: Option<Corrida>,
    /// (página, dados) da prévia ligada.
    previa: Option<(String, Value)>,
    progresso: Progresso,
    /// O cartão "Tour de 1 minuto" do primeiro uso.
    oferta: bool,
    /// Alvos do passo medidos no último quadro, e o passo a que pertencem.
    alvos: Vec<Ret>,
    medido: Option<String>,
    /// Altura do popover no último quadro.
    altura: f32,
}

impl Tours {
    fn new(env: Env, pagina: &str, cx: &mut Context<Self>) -> Self {
        let v = Self {
            env,
            pagina: pagina.to_owned(),
            corrida: None,
            previa: None,
            progresso: Progresso::default(),
            oferta: false,
            alvos: Vec::new(),
            medido: None,
            altura: 220.0,
        };
        v.ler_progresso(cx);
        v.consultar_onboarding(cx);
        v
    }

    fn ler_progresso(&self, cx: &mut Context<Self>) {
        let arquivo = arquivo_progresso(&self.env);
        cx.spawn(async move |this, cx| {
            let p = cx
                .background_executor()
                .spawn(async move {
                    arquivo
                        .and_then(|a| std::fs::read_to_string(a).ok())
                        .map(|t| Progresso::ler(&t))
                        .unwrap_or_default()
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.progresso = p;
                cx.notify();
            });
        })
        .detach();
    }

    fn gravar_progresso(&self, cx: &mut Context<Self>) {
        let (Some(arquivo), texto) = (arquivo_progresso(&self.env), self.progresso.texto()) else {
            return;
        };
        cx.background_executor()
            .spawn(async move {
                if let Some(d) = arquivo.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                // sem onde gravar: o ponto volta, sem dano
                let _ = std::fs::write(arquivo, texto);
            })
            .detach();
    }

    /// O `Gate` do web: onboarding incompleto e tour geral nem visto nem pulado oferecem o tour; na Visão geral, a
    /// primeira leitura leva ao Onboarding.
    fn consultar_onboarding(&self, cx: &mut Context<Self>) {
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    panel_env(env)
                        .and_then(|e| hades_panel_core::ambiente::onboard_status(&e, true))
                })
                .await;
            let Ok(r) = r else {
                return;
            };
            if crate::telas::sim(&r["complete"]) || r.get("error").is_some_and(crate::telas::sim) {
                return;
            }
            let _ = this.update(cx, |v, cx| {
                if v.pagina == crate::vm::VISAO_GERAL {
                    navegacao::ir("onboard", cx);
                }
                if !crate::telas::sim(&r["tour"]) {
                    v.oferta = true;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn comecar(&mut self, c: Corrida, previa: Option<Value>, cx: &mut Context<Self>) {
        self.previa = c.pagina.clone().zip(previa);
        self.corrida = Some(c);
        self.medido = None;
        self.alvos.clear();
        self.seguir_rota(cx);
        cx.notify();
    }

    /// Passo do tour geral em outra página: navega até ela.
    fn seguir_rota(&mut self, cx: &mut Context<Self>) {
        if let Some(rota) = self.corrida.as_ref().and_then(|c| c.passo().rota)
            && rota != self.pagina
        {
            navegacao::ir(rota, cx);
        }
    }

    fn encerrar(&mut self, cx: &mut Context<Self>) {
        self.corrida = None;
        self.previa = None;
        self.alvos.clear();
        self.medido = None;
        cx.notify();
    }

    fn proximo(&mut self, cx: &mut Context<Self>) {
        let Some(c) = self.corrida.as_mut() else {
            return;
        };
        match c.proximo() {
            Avanco::Andou => {
                self.medido = None;
                self.seguir_rota(cx);
                cx.notify();
            }
            Avanco::Concluiu => self.terminar(Visto::Visto, cx),
        }
    }

    fn anterior(&mut self, cx: &mut Context<Self>) {
        if let Some(c) = self.corrida.as_mut() {
            c.anterior();
            self.medido = None;
            self.seguir_rota(cx);
            cx.notify();
        }
    }

    /// Esc, ✕ e Pular: o tour de página fica pulado (salvo se já visto); o geral grava `skip`.
    fn fechar(&mut self, cx: &mut Context<Self>) {
        self.terminar(Visto::Pulado, cx);
    }

    fn terminar(&mut self, v: Visto, cx: &mut Context<Self>) {
        let Some(c) = self.corrida.take() else {
            return;
        };
        match c.pagina {
            Some(p) => {
                self.progresso.marcar(&p, v);
                self.gravar_progresso(cx);
            }
            None => {
                self.oferta = false;
                gravar_tour_geral(self.env.clone(), v, cx);
            }
        }
        self.encerrar(cx);
    }

    /// O link da referência: conclui e abre a Documentação (`openRef`).
    fn abrir_referencia(&mut self, cx: &mut Context<Self>) {
        self.terminar(Visto::Visto, cx);
        navegacao::ir("docs", cx);
    }

    fn pular_oferta(&mut self, cx: &mut Context<Self>) {
        self.oferta = false;
        gravar_tour_geral(self.env.clone(), Visto::Pulado, cx);
        cx.notify();
    }

    fn oferta(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let pular = cx.entity();
        let comecar = cx.entity();
        div()
            .id("tour-oferta")
            .absolute()
            .right(px(16.0))
            .bottom(px(40.0))
            .w(px(384.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .p(px(16.0))
            .bg(p.popover)
            .text_color(p.fg)
            .border_t_2()
            .border_color(p.primary)
            .shadow(vec![p.dialog_shadow()])
            .occlude()
            .child(
                div()
                    .flex()
                    .gap(px(12.0))
                    .child(Icon::new(IconName::Compass).size(px(16.0)).color(p.muted_fg))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .font_family(FONT_HEADING)
                                    .text_size(px(fonte::SECTION))
                                    .child("Tour de 1 minuto"),
                            )
                            .child(
                                div()
                                    .text_size(px(fonte::BODY))
                                    .text_color(p.muted_fg)
                                    .whitespace_normal()
                                    .child("Serviços no ar, o loop até a PR e o que falta preparar. Refaça pelo Onboarding."),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .pl(px(28.0))
                    .child(
                        Button::new("tour-oferta-pular", "Pular")
                            .kind(ButtonKind::Ghost)
                            .size(ButtonSize::Xs)
                            .on_click(move |_, _, cx| pular.update(cx, |v, cx| v.pular_oferta(cx))),
                    )
                    .child(
                        Button::new("tour-oferta-comecar", "Começar o tour")
                            .primary()
                            .size(ButtonSize::Xs)
                            .icon(IconName::Play)
                            .on_click(move |_, _, cx| {
                                comecar.update(cx, |v, cx| {
                                    v.oferta = false;
                                    cx.notify();
                                });
                                iniciar_geral(cx);
                            }),
                    ),
            )
            .into_any_element()
    }

    /// O véu e os anéis, medidos e pintados no mesmo quadro; sobe a geração das âncoras depois de ler.
    fn sonda(&self, cx: &mut Context<Self>) -> AnyElement {
        let alvo = self.corrida.as_ref().map(|c| c.passo().id.clone());
        let ent = cx.entity();
        let p = palette(cx);
        canvas(
            move |_, _, cx| {
                let a = cx.default_global::<Ancoras>();
                let g = a.geracao;
                a.geracao += 1;
                let id = alvo?;
                let achados = a
                    .mapa
                    .get(&id)
                    .filter(|e| e.0 == g)
                    .map(|e| e.1.clone())
                    .unwrap_or_default();
                let mudou = {
                    let t = ent.read(cx);
                    t.medido.as_deref() != Some(id.as_str()) || t.alvos != achados
                };
                if mudou {
                    let guardar = achados.clone();
                    ent.update(cx, |t, cx| {
                        t.alvos = guardar;
                        t.medido = Some(id);
                        cx.notify();
                    });
                }
                Some(achados)
            },
            move |_, achados, window, _| {
                let Some(achados) = achados else {
                    return;
                };
                let vp = window.viewport_size();
                let (vw, vh) = (f32::from(vp.width), f32::from(vp.height));
                let caixa = |r: Ret| Bounds::new(point(px(r.x), px(r.y)), size(px(r.w), px(r.h)));
                for r in tours_vm::veu(tours_vm::uniao(&achados), vw, vh, FOLGA) {
                    window.paint_quad(fill(caixa(r), gpui::black().opacity(0.5)));
                }
                for r in &achados {
                    let mut q = outline(
                        caixa(Ret {
                            x: r.x - FOLGA,
                            y: r.y - FOLGA,
                            w: r.w + 2.0 * FOLGA,
                            h: r.h + 2.0 * FOLGA,
                        }),
                        p.primary,
                        gpui::BorderStyle::Solid,
                    );
                    q.border_widths = px(2.0).into();
                    window.paint_quad(q);
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element()
    }

    fn popover(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = self.corrida.as_ref()?;
        let passo: &Passo = c.passo();
        let p = palette(cx);
        let vp = window.viewport_size();
        let (vw, vh) = (f32::from(vp.width), f32::from(vp.height));
        let medido = self.medido.as_deref() == Some(passo.id.as_str());
        let faltando = medido && self.alvos.is_empty();
        let w = tours_vm::largura(vw);
        let alvo = if medido {
            tours_vm::uniao(&self.alvos)
        } else {
            None
        };
        let (x, y) = tours_vm::posicao(alvo, w, self.altura, vw, vh, passo.lado);
        let ent = cx.entity();

        let fechar = cx.entity();
        let mut caixa = div()
            .id("tour-popover")
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(w))
            .max_h(px((vh - 24.0).max(120.0)))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .p(px(16.0))
            .bg(p.popover)
            .text_color(p.fg)
            .border_t_2()
            .border_color(p.primary)
            .shadow(vec![p.dialog_shadow()])
            .child(
                canvas(
                    move |b, _, cx| {
                        let h = f32::from(b.size.height);
                        if (ent.read(cx).altura - h).abs() > 0.5 {
                            ent.update(cx, |t, cx| {
                                t.altura = h;
                                cx.notify();
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(FONT_HEADING)
                            .text_size(px(fonte::SECTION))
                            .whitespace_normal()
                            .child(SharedString::from(passo.titulo.clone())),
                    )
                    .child(
                        IconButton::new("tour-fechar", IconName::X, "Fechar o tour")
                            .on_click(move |_, _, cx| fechar.update(cx, |v, cx| v.fechar(cx))),
                    ),
            )
            .child(
                div()
                    .text_size(px(fonte::BODY))
                    .text_color(p.muted_fg)
                    .whitespace_normal()
                    .child(SharedString::from(passo.corpo.clone())),
            );
        if faltando && let Some(f) = &passo.fallback {
            caixa = caixa.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .text_size(px(fonte::BODY))
                    .whitespace_normal()
                    .child(
                        Icon::new(IconName::TriangleAlert)
                            .size(px(16.0))
                            .color(p.warn),
                    )
                    .child(div().flex_1().child(SharedString::from(f.clone()))),
            );
        }
        if let Some(cmd) = &passo.comando {
            caixa = caixa.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .pl(px(10.0))
                    .bg(p.card)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(FONT_MONO)
                            .text_size(px(fonte::META))
                            .whitespace_normal()
                            .child(SharedString::from(cmd.clone())),
                    )
                    .child(
                        CopyButton::new("tour-copiar", SharedString::from(cmd.clone()))
                            .label("Copiar o comando")
                            .icon_only(),
                    ),
            );
        }
        if let Some(r) = &passo.referencia {
            let doc = cx.entity();
            caixa = caixa.child(
                div().flex().child(
                    Button::new("tour-referencia", format!("Documentação: {r}"))
                        .kind(ButtonKind::Link)
                        .size(ButtonSize::Xs)
                        .icon(IconName::BookOpen)
                        .on_click(move |_, _, cx| doc.update(cx, |v, cx| v.abrir_referencia(cx))),
                ),
            );
        }
        let barras = (0..c.passos.len()).map(|i| {
            div()
                .h(px(2.0))
                .flex_1()
                .bg(if i <= c.indice { p.fg } else { p.border_strong })
        });
        caixa = caixa.child(
            div()
                .flex()
                .items_center()
                .gap(px(12.0))
                .child(div().flex().flex_1().gap(px(2.0)).children(barras))
                .child(
                    div()
                        .text_size(px(fonte::META))
                        .text_color(p.muted_fg)
                        .child(c.contagem()),
                ),
        );
        let mut botoes = div().flex().items_center().gap(px(8.0)).pt(px(4.0));
        if !c.ultimo() {
            let pular = cx.entity();
            botoes = botoes.child(
                Button::new("tour-pular", "Pular")
                    .kind(ButtonKind::Ghost)
                    .size(ButtonSize::Xs)
                    .on_click(move |_, _, cx| pular.update(cx, |v, cx| v.fechar(cx))),
            );
        }
        botoes = botoes.child(div().flex_1());
        if c.indice > 0 {
            let voltar = cx.entity();
            botoes = botoes.child(
                Button::new("tour-voltar", "Voltar")
                    .size(ButtonSize::Xs)
                    .on_click(move |_, _, cx| voltar.update(cx, |v, cx| v.anterior(cx))),
            );
        }
        let seguir = cx.entity();
        botoes = botoes.child(
            Button::new(
                "tour-proximo",
                if c.ultimo() { "Concluir" } else { "Próximo" },
            )
            .primary()
            .size(ButtonSize::Xs)
            .on_click(move |_, _, cx| seguir.update(cx, |v, cx| v.proximo(cx))),
        );
        Some(caixa.child(botoes).into_any_element())
    }

    fn faixa_previa(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.previa.as_ref()?;
        let p = palette(cx);
        Some(
            div()
                .absolute()
                .top(px(8.0))
                .left_0()
                .w_full()
                .flex()
                .justify_center()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .px(px(12.0))
                        .py(px(6.0))
                        .bg(p.popover)
                        .text_color(p.fg)
                        .text_size(px(fonte::LABEL))
                        .border_t_2()
                        .border_color(p.info)
                        .child(Icon::new(IconName::Eye).size(px(14.0)).color(p.info))
                        .child("Dados de exemplo do tour: nada é gravado nem executado."),
                )
                .into_any_element(),
        )
    }
}

/// `$XDG_STATE_HOME/hades-panel/hades-tour-pages.json`, ou `~/.local/state/...`.
pub fn arquivo_progresso(env: &Env) -> Option<PathBuf> {
    let base = env
        .get("XDG_STATE_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            env.get("HOME")
                .filter(|s| !s.is_empty())
                .map(|h| PathBuf::from(h).join(".local/state"))
        })?;
    Some(
        base.join("hades-panel")
            .join(format!("{CHAVE_PROGRESSO}.json")),
    )
}

/// `POST /api/onboard {op: tour, value}`: `bash $D/onboard.sh tour seen|skip`, fora da thread da interface.
fn gravar_tour_geral(env: Env, v: Visto, cx: &mut App) {
    cx.background_executor()
        .spawn(async move {
            let Ok(e) = panel_env(env) else {
                return;
            };
            let data = e.data().to_path_buf();
            // falha não derruba nada: o onboarding oferece o tour de novo
            let _ = std::process::Command::new("bash")
                .arg(data.join("onboard.sh"))
                .args(["tour", v.verbo()])
                .env("HADES_DATA", &data)
                .stdin(std::process::Stdio::null())
                .output();
        })
        .detach();
}

impl Render for Tours {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // a sonda vai sempre: é ela que sobe a geração das âncoras a cada quadro
        let raiz = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .child(self.sonda(cx));
        if let Some(pop) = self.popover(window, cx) {
            let faixa = self.faixa_previa(cx);
            return raiz.occlude().children(faixa).child(pop);
        }
        if self.oferta {
            return raiz.child(self.oferta(cx));
        }
        raiz
    }
}
