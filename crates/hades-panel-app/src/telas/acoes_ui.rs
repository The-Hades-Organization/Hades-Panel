//! Botões das telas de gestão (`sistema_vm::Botao`): o desenho e a execução do [`Efeito`] (confirmação da casca antes,
//! IO no executor de fundo, aviso no toast e a releitura da tela no fim), mais o campo de busca e o QR.

use gpui::{App, AppContext, Context, Entity, IntoElement, ParentElement, Styled, Window, div, px};
use gpui_component::input::{InputEvent, InputState};
use hades_core::Env;
use hades_panel_core::gestao;
use hades_ui::Palette;
use hades_ui::components::{Button, ButtonKind, ButtonSize};
use serde_json::Value;

use super::panel_env;
use super::sistema_vm::{Botao, Efeito, Tipo};
use crate::casca;
use crate::casca_vm::{self, Aviso};
use crate::vm::Tom;

/// O botão da Hades-UI de um [`Botao`]; o clique fica com quem chama.
pub fn botao(id: impl Into<gpui::ElementId>, b: &Botao) -> Button {
    let mut x = Button::new(id, b.rotulo.clone())
        .size(ButtonSize::Xs)
        .kind(match b.tipo {
            Tipo::Primario => ButtonKind::Primary,
            Tipo::Secundario => ButtonKind::Secondary,
            Tipo::Fantasma => ButtonKind::Ghost,
            Tipo::Perigo => ButtonKind::GhostDestructive,
        });
    if let Some(i) = b.icone {
        x = x.icon(i);
    }
    x
}

type Depois = Box<dyn FnOnce(&mut App)>;

/// Executa o botão: pede a confirmação dele (se houver) e roda o efeito; `depois` roda quando o efeito termina (para
/// a tela reler).
pub fn disparar(b: &Botao, env: Env, window: &mut Window, cx: &mut App, depois: Depois) {
    let b = b.clone();
    match b.confirmacao.clone() {
        Some(c) => casca::confirmar(c, move |window, cx| rodar(b, env, window, cx, depois), cx),
        None => rodar(b, env, window, cx, depois),
    }
}

fn rodar(b: Botao, env: Env, window: &mut Window, cx: &mut App, depois: Depois) {
    match b.efeito {
        Efeito::Ir(id) => casca::ir(id, None, cx),
        Efeito::Tour(pagina) => tour(&pagina, window, cx),
        Efeito::Recarregar => depois(cx),
        efeito => {
            let aviso = b.aviso.clone();
            cx.spawn(async move |cx| {
                let r = cx
                    .background_executor()
                    .spawn(async move { executar(env, &efeito) })
                    .await;
                cx.update(|cx| {
                    match r {
                        Ok(v) => {
                            if let Some(job) = v.get("job").and_then(Value::as_str) {
                                let titulo = aviso.unwrap_or_else(|| "Execução iniciada".into());
                                casca::avisar(Aviso::new(Tom::Ocupado, titulo).job(job), cx);
                            } else if let Some(a) = aviso {
                                casca::avisar(Aviso::new(Tom::Ok, a), cx);
                            }
                        }
                        Err(e) => casca::avisar(
                            Aviso::new(Tom::Ruim, "Não foi possível salvar").detalhe(e),
                            cx,
                        ),
                    }
                    depois(cx);
                });
            })
            .detach();
        }
    }
}

/// O IO do efeito; bloqueia.
fn executar(env: Env, efeito: &Efeito) -> Result<Value, String> {
    let e = panel_env(env)?;
    match efeito {
        Efeito::Qualidade(q) => gestao::qualidade(&e, q),
        Efeito::Extensao { ligar, nome } => gestao::extensao(&e, *ligar, nome),
        Efeito::Onboard(o) => gestao::onboard(&e, o),
        Efeito::Ir(_) | Efeito::Tour(_) | Efeito::Recarregar => Ok(Value::Null),
    }
    .map_err(|e| e.message)
}

/// Dono e id do comando de tour de uma página na paleta: quem faz os tours registra
/// `casca::registrar_comandos(TOUR, vec![ComandoPagina::new("<página>", …)])`.
pub const TOUR: &str = "tour";

/// O tour da página, se alguém registrou o comando; senão avisa.
pub fn tour(pagina: &str, window: &mut Window, cx: &mut App) {
    let id = casca_vm::id_comando(TOUR, pagina);
    match casca::casca(cx).and_then(|c| c.read(cx).comando(&id)) {
        Some(rodar) => rodar(window, cx),
        None => casca::avisar(
            Aviso::new(Tom::Aviso, "Tour indisponível")
                .detalhe("Esta versão do painel ainda não tem o tour desta página."),
            cx,
        ),
    }
}

/// Um campo de texto da tela, criado na primeira render (precisa da janela); cada mudança redesenha a tela.
pub fn campo<V: 'static>(
    slot: &mut Option<Entity<InputState>>,
    dica: &str,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Entity<InputState> {
    if let Some(e) = slot {
        return e.clone();
    }
    let dica = dica.to_owned();
    let e = cx.new(|cx| InputState::new(window, cx).placeholder(dica));
    cx.subscribe(&e, |_, _, ev: &InputEvent, cx| {
        if matches!(ev, InputEvent::Change) {
            cx.notify();
        }
    })
    .detach();
    *slot = Some(e.clone());
    e
}

/// O texto atual de um campo (vazio antes de ele existir).
pub fn valor(slot: &Option<Entity<InputState>>, cx: &App) -> String {
    slot.as_ref()
        .map(|e| e.read(cx).value().to_string())
        .unwrap_or_default()
}

/// O QR desenhado em quadrados: os módulos escuros em preto sobre branco, com a margem de dois módulos.
pub fn qr(matriz: &[Vec<bool>], lado: f32) -> impl IntoElement {
    let n = matriz.len().max(1) + 4;
    let m = lado / n as f32;
    div()
        .size(px(lado))
        .flex_none()
        .bg(gpui::white())
        .p(px(m * 2.0))
        .flex()
        .flex_col()
        .children(matriz.iter().map(move |l| {
            div()
                .flex()
                .h(px(m))
                .children(l.iter().map(move |&e| div().w(px(m)).h(px(m)).when_dark(e)))
        }))
}

trait Escuro {
    fn when_dark(self, e: bool) -> Self;
}

impl Escuro for gpui::Div {
    fn when_dark(self, e: bool) -> Self {
        if e { self.bg(gpui::black()) } else { self }
    }
}

/// Uma linha de texto meta.
pub fn meta(p: &Palette, t: impl Into<gpui::SharedString>) -> gpui::Div {
    div()
        .text_size(px(hades_ui::tokens::size::META))
        .text_color(p.muted_fg)
        .child(t.into())
}
