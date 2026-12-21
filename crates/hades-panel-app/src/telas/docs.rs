//! Tela Documentação (`kit/panel/ui/pages/docs.tsx`): o grupo escolhido, os documentos dele, os tópicos do documento
//! aberto com o filtro e a navegação por âncora (o tópico rola a leitura até a seção dele).

use gpui::{
    AnyElement, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use gpui_component::input::InputState;
use hades_core::Env;
use hades_panel_core::docs;
use hades_ui::components::{Card, EmptyState, MarkdownView, PageHeader, Segmented, TextField};
use hades_ui::palette;
use hades_ui::tokens::{FONT_MONO, size};

use super::acoes_ui;
use super::docs_vm::{self, COM_FILTRO, Indice, Topico};
use super::panel_env;
use crate::tours::{self, Ancorar, ancora};

const DESCRICAO: &str = "SKILL.md, referências e changelog";

struct Documento {
    id: String,
    secoes: Vec<String>,
    topicos: Vec<Topico>,
}

pub struct DocsView {
    env: Env,
    indice: Option<Result<Indice, String>>,
    grupo: String,
    escolhido: Option<String>,
    doc: Option<Result<Documento, String>>,
    filtro: Option<Entity<InputState>>,
    rolagem: ScrollHandle,
    ativo: Option<String>,
}

impl DocsView {
    pub fn new(env: Env, cx: &mut Context<Self>) -> Self {
        let v = Self {
            env: env.clone(),
            indice: None,
            grupo: "Visão geral".into(),
            escolhido: None,
            doc: None,
            filtro: None,
            rolagem: ScrollHandle::new(),
            ativo: None,
        };
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    let e = panel_env(env)?;
                    let home = e.env().home().to_string_lossy().into_owned();
                    Ok::<_, String>(Indice::de(&docs::docs_index(&e), &home))
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.indice = Some(r);
                v.abrir_atual(cx);
                cx.notify();
            });
        })
        .detach();
        v
    }

    fn atual(&self) -> Option<String> {
        let Some(Ok(i)) = &self.indice else {
            return None;
        };
        docs_vm::documento(i.grupo(&self.grupo)?, self.escolhido.as_deref())
    }

    fn abrir_atual(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.atual() else {
            self.doc = None;
            return;
        };
        if matches!(&self.doc, Some(Ok(d)) if d.id == id) {
            return;
        }
        self.doc = None;
        self.ativo = None;
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let alvo = id.clone();
            let r = cx
                .background_executor()
                .spawn(async move {
                    let e = panel_env(env)?;
                    let v = docs::doc_text(&e, &alvo).map_err(|e| e.message)?;
                    let (secoes, topicos) = docs_vm::secoes(v["text"].as_str().unwrap_or_default());
                    Ok(Documento {
                        id: alvo,
                        secoes,
                        topicos,
                    })
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.atual().as_deref() == Some(id.as_str()) {
                    v.doc = Some(r);
                    v.rolagem.scroll_to_item(0);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn escolher_grupo(&mut self, titulo: String, window: &mut Window, cx: &mut Context<Self>) {
        self.grupo = titulo;
        self.escolhido = None;
        self.limpar_filtro(window, cx);
        self.abrir_atual(cx);
        cx.notify();
    }

    fn escolher_doc(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.escolhido = Some(id);
        self.limpar_filtro(window, cx);
        self.abrir_atual(cx);
        cx.notify();
    }

    fn limpar_filtro(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(f) = &self.filtro {
            f.update(cx, |s, cx| s.set_value("", window, cx));
        }
    }

    /// Navegação por âncora: rola a leitura até a seção do tópico.
    fn ir(&mut self, t: &Topico, cx: &mut Context<Self>) {
        self.rolagem.scroll_to_top_of_item(t.secao);
        self.ativo = Some(t.id.clone());
        cx.notify();
    }

    fn lista(&self, id: &'static str) -> gpui::Stateful<gpui::Div> {
        div().id(id).flex().flex_col().overflow_y_scroll()
    }

    fn aside(&mut self, i: &Indice, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let atual = self.atual();
        let mut aside = div()
            .w(px(272.0))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .min_h_0();
        if let Some(g) = i.grupo(&self.grupo).filter(|g| g.itens.len() > 1) {
            let itens = g.itens.iter().map(|it| {
                let ent = cx.entity();
                let id = it.id.clone();
                let ativo = atual.as_deref() == Some(it.id.as_str());
                div()
                    .id(SharedString::from(format!("doc-{}", it.id)))
                    .px(px(12.0))
                    .py(px(6.0))
                    .cursor_pointer()
                    .text_size(px(size::BODY))
                    .text_color(if ativo { p.fg } else { p.muted_fg })
                    .when_sel(ativo, p.accent)
                    .hover(|s| s.bg(p.hover))
                    .on_click(move |_, window, cx| {
                        let id = id.clone();
                        ent.update(cx, |v, cx| v.escolher_doc(id, window, cx))
                    })
                    .child(it.titulo.clone())
            });
            aside = aside.child(ancora(
                "docs-documentos",
                Card::new()
                    .title("Documentos")
                    .meta(g.itens.len().to_string())
                    .child(self.lista("docs-lista").max_h(px(300.0)).children(itens)),
            ));
        }
        let mut topicos = Card::new().title("Neste documento");
        match &self.doc {
            Some(Ok(d)) => {
                topicos = topicos.meta(d.topicos.len().to_string());
                if d.topicos.len() > COM_FILTRO {
                    let campo = acoes_ui::campo(
                        &mut self.filtro,
                        "Filtrar tópicos deste documento…",
                        window,
                        cx,
                    );
                    topicos = topicos.child(TextField::new(&campo));
                }
                let Some(Ok(d)) = &self.doc else {
                    return aside.into_any_element();
                };
                let q = acoes_ui::valor(&self.filtro, cx);
                let mostrados = docs_vm::filtrar(&d.topicos, &q);
                if mostrados.is_empty() {
                    topicos = topicos.child(acoes_ui::meta(
                        &p,
                        if d.topicos.is_empty() {
                            "Documento sem tópicos."
                        } else {
                            "Nenhum tópico com esse nome."
                        },
                    ));
                }
                let linhas = mostrados.into_iter().cloned().map(|t| {
                    let ent = cx.entity();
                    let ativo = self.ativo.as_deref() == Some(t.id.as_str());
                    let nivel3 = t.nivel == 3;
                    let rotulo = t.titulo.clone();
                    div()
                        .id(SharedString::from(format!("topico-{}-{}", t.secao, t.id)))
                        .pl(px(if nivel3 { 24.0 } else { 12.0 }))
                        .pr(px(8.0))
                        .py(px(5.0))
                        .cursor_pointer()
                        .text_size(px(if nivel3 { size::META } else { size::BODY }))
                        .text_color(if ativo { p.fg } else { p.muted_fg })
                        .when_sel(ativo, p.accent)
                        .hover(|s| s.bg(p.hover))
                        .on_click(move |_, _, cx| {
                            let t = t.clone();
                            ent.update(cx, |v, cx| v.ir(&t, cx))
                        })
                        .child(rotulo)
                });
                topicos = topicos.child(self.lista("topicos").max_h(px(520.0)).children(linhas));
            }
            _ => topicos = topicos.child(acoes_ui::meta(&p, "Lendo…")),
        }
        aside
            .child(ancora("docs-topicos", topicos))
            .into_any_element()
    }

    fn leitura(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let Some(id) = self.atual() else {
            return EmptyState::new("Nenhum documento neste grupo").into_any_element();
        };
        match &self.doc {
            None => EmptyState::new("Lendo o documento…").into_any_element(),
            Some(Err(e)) => EmptyState::new(format!("Não foi possível abrir {id}"))
                .hint(e.clone())
                .into_any_element(),
            Some(Ok(d)) => div()
                .id("doc-leitura")
                .track_scroll(&self.rolagem)
                .flex_1()
                .min_w_0()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .pr(px(16.0))
                .child(
                    div()
                        .font_family(FONT_MONO)
                        .text_size(px(size::META))
                        .text_color(p.muted_fg)
                        .child(d.id.clone()),
                )
                .children(d.secoes.iter().map(|s| {
                    div()
                        .max_w(px(760.0))
                        .child(MarkdownView::new(SharedString::from(s.clone())))
                }))
                .into_any_element(),
        }
    }
}

trait Selecionado {
    fn when_sel(self, sim: bool, cor: gpui::Hsla) -> Self;
}

impl<T: Styled> Selecionado for T {
    fn when_sel(self, sim: bool, cor: gpui::Hsla) -> Self {
        if sim { self.bg(cor) } else { self }
    }
}

impl Render for DocsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let mut header = PageHeader::new("Documentação")
            .description(DESCRICAO)
            .action(tours::botao("docs", cx));
        let corpo: AnyElement = match &self.indice {
            None => EmptyState::new("Lendo a documentação…").into_any_element(),
            Some(Err(e)) => EmptyState::new("Não foi possível ler a documentação")
                .hint(e.clone())
                .into_any_element(),
            Some(Ok(i)) => {
                let i = i.clone();
                header = header.meta(i.origem.clone());
                let sel = i
                    .grupos
                    .iter()
                    .position(|g| Some(g) == i.grupo(&self.grupo))
                    .unwrap_or(0);
                let titulos: Vec<String> = i.grupos.iter().map(|g| g.titulo.clone()).collect();
                let ent = cx.entity();
                let grupos = Segmented::new(
                    "docs-grupos",
                    i.grupos.iter().map(|g| {
                        if g.itens.len() > 1 {
                            format!("{} {}", g.titulo, g.itens.len())
                        } else {
                            g.titulo.clone()
                        }
                    }),
                )
                .selected(sel)
                .on_select(move |ix, window, cx| {
                    if let Some(t) = titulos.get(ix).cloned() {
                        ent.update(cx, |v, cx| v.escolher_grupo(t, window, cx));
                    }
                });
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(20.0))
                    .child(ancora("docs-grupos", grupos))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .gap(px(32.0))
                            .child(self.aside(&i, window, cx))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .min_h_0()
                                    .flex()
                                    .flex_col()
                                    .ancora_tour("docs-leitura")
                                    .child(self.leitura(cx)),
                            ),
                    )
                    .into_any_element()
            }
        };
        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(24.0))
            .px(px(32.0))
            .pt(px(28.0))
            .pb(px(24.0))
            .bg(p.bg)
            .text_color(p.fg)
            .child(ancora("tour-docs docs-origem", header))
            .child(corpo)
    }
}
