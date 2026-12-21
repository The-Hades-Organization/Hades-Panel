//! Navegar de qualquer lugar (o `go(id)` do contexto do web): `navegacao::ir("docs", cx)` abre a página do trilho
//! com esse id, ou a página de plugin com esse id. O `PanelView` instala o destino; a troca roda no fim do efeito
//! atual (`cx.defer`), então pode ser chamada de dentro de um `update` da própria janela.

use gpui::{App, Global};

type Ir = std::rc::Rc<dyn Fn(&str, &mut App)>;

struct Destino(Ir);

impl Global for Destino {}

/// O `PanelView` chama uma vez com o que faz a troca de página.
pub fn instalar(ir: impl Fn(&str, &mut App) + 'static, cx: &mut App) {
    cx.set_global(Destino(std::rc::Rc::new(ir)));
}

/// Abre a página `id` (do núcleo ou de plugin). Id desconhecido não faz nada.
pub fn ir(id: impl Into<String>, cx: &mut App) {
    let Some(f) = cx.try_global::<Destino>().map(|d| d.0.clone()) else {
        return;
    };
    let id = id.into();
    cx.defer(move |cx| f(&id, cx));
}
