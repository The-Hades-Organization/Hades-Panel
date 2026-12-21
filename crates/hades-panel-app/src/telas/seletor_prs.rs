//! Seletor de PRs (`PrPicker` de `kit/panel/ui/app.tsx:1391-1525`) das páginas Revisões e Branch e PRs e do diálogo
//! Subir Hades: filtro de autor (Minhas, Todas, recentes ou outro login), busca no título, rascunhos, recarregar do
//! GitHub, a página de PRs com caixa de marcar e a paginação. A consulta (`gh api`) roda no executor de fundo pelo
//! `hades_panel_core::github`, com o cache de 5 min do web.
//!
//! A seleção fica aqui; quem usa lê [`SeletorPrs::selecionadas`] e assina [`EventoSeletor`] para redesenhar.

use std::collections::{BTreeMap, BTreeSet};

use gpui::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
    div, px,
};
use gpui_component::input::{Input, InputEvent, InputState};
use hades_core::Env;
use hades_panel_core::github::{self, Consulta, Processo};
use hades_ui::components::{
    Button, ButtonKind, ButtonSize, EmptyState, Select, SelectOption, Skeleton, Switch,
};
use hades_ui::icons::{Icon, IconName};
use hades_ui::tokens::{FONT_MONO, size};
use hades_ui::{Palette, palette};

use super::panel_env;
use super::seletor_prs_vm::{
    Autores, POR_PAGINA, PaginaPrs, autor_digitado, erro_gh, marca, opcoes_autor, vazio,
};
use crate::vm::Tarefa;

/// O seletor avisa quem o usa quando a seleção ou a lista visível muda.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventoSeletor {
    Mudou,
}

pub struct SeletorPrs {
    env: Env,
    autor: String,
    autores: Autores,
    texto: String,
    rascunhos: bool,
    pagina: u32,
    dados: Option<PaginaPrs>,
    erro: Option<String>,
    tarefa: Tarefa,
    sel: BTreeSet<u64>,
    aplicadas: BTreeSet<u64>,
    no_conjunto: BTreeSet<u64>,
    /// Títulos já vistos, para quem mostra a PR fora da lista (a trança da Branch e PRs).
    vistos: BTreeMap<u64, String>,
    campos: Option<(Entity<InputState>, Entity<InputState>)>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<EventoSeletor> for SeletorPrs {}

fn agora_s() -> f64 {
    hades_core::journal::now_ms() as f64 / 1000.0
}

impl SeletorPrs {
    pub fn new(env: Env, cx: &mut Context<Self>) -> Self {
        let mut v = Self {
            env,
            autor: "@me".into(),
            autores: Autores::default(),
            texto: String::new(),
            rascunhos: false,
            pagina: 1,
            dados: None,
            erro: None,
            tarefa: Tarefa::default(),
            sel: BTreeSet::new(),
            aplicadas: BTreeSet::new(),
            no_conjunto: BTreeSet::new(),
            vistos: BTreeMap::new(),
            campos: None,
            _subs: Vec::new(),
        };
        v.carregar(false, cx);
        v.ler_autores(cx);
        v
    }

    pub fn selecionadas(&self) -> Vec<u64> {
        self.sel.iter().copied().collect()
    }

    pub fn visiveis(&self) -> Vec<u64> {
        self.dados
            .as_ref()
            .map(PaginaPrs::numeros)
            .unwrap_or_default()
    }

    pub fn titulo(&self, n: u64) -> Option<&str> {
        self.vistos.get(&n).map(String::as_str)
    }

    fn mudou(&mut self, cx: &mut Context<Self>) {
        cx.emit(EventoSeletor::Mudou);
        cx.notify();
    }

    pub fn alternar(&mut self, n: u64, cx: &mut Context<Self>) {
        if !self.sel.remove(&n) {
            self.sel.insert(n);
        }
        self.mudou(cx);
    }

    /// "Marcar todas": junta as visíveis à seleção.
    pub fn marcar_todas(&mut self, cx: &mut Context<Self>) {
        self.sel.extend(self.visiveis());
        self.mudou(cx);
    }

    pub fn limpar(&mut self, cx: &mut Context<Self>) {
        self.sel.clear();
        self.mudou(cx);
    }

    pub fn definir_selecao(&mut self, sel: BTreeSet<u64>, cx: &mut Context<Self>) {
        if self.sel != sel {
            self.sel = sel;
            self.mudou(cx);
        }
    }

    /// As marcas da Branch e PRs: na branch e no conjunto (`prs.list`).
    pub fn definir_marcas(
        &mut self,
        aplicadas: BTreeSet<u64>,
        no_conjunto: BTreeSet<u64>,
        cx: &mut Context<Self>,
    ) {
        if self.aplicadas != aplicadas || self.no_conjunto != no_conjunto {
            self.aplicadas = aplicadas;
            self.no_conjunto = no_conjunto;
            cx.notify();
        }
    }

    fn consulta(&self, refresh: bool) -> Consulta {
        Consulta {
            author: self.autor.clone(),
            page: self.pagina,
            per: POR_PAGINA,
            text: self.texto.clone(),
            drafts: self.rascunhos,
            refresh,
        }
    }

    /// Consulta o GitHub (ou o cache) no executor de fundo; mudar o filtro descarta a consulta em voo.
    pub fn carregar(&mut self, refresh: bool, cx: &mut Context<Self>) {
        self.tarefa.invalidar();
        let Some(g) = self.tarefa.iniciar() else {
            return;
        };
        self.erro = None;
        let (env, c) = (self.env.clone(), self.consulta(refresh));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    panel_env(env).and_then(|e| {
                        github::prs(&e, &Processo, &c, agora_s()).map_err(|e| e.message)
                    })
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if !v.tarefa.concluir(g) {
                    return;
                }
                match r {
                    Ok(x) => {
                        let p = PaginaPrs::de(&x, agora_s());
                        for i in &p.itens {
                            v.vistos.insert(i.numero, i.titulo.clone());
                        }
                        v.erro = p.erro.clone();
                        v.dados = Some(p);
                    }
                    Err(e) => v.erro = Some(e),
                }
                v.mudou(cx);
            });
        })
        .detach();
    }

    fn ler_autores(&mut self, cx: &mut Context<Self>) {
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    panel_env(env).map(|e| github::authors_json(&e, &Processo, agora_s()))
                })
                .await;
            if let Ok(v) = r {
                let _ = this.update(cx, |s, cx| {
                    s.autores = Autores::de(&v);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn trocar_autor(&mut self, autor: String, cx: &mut Context<Self>) {
        self.autor = autor;
        self.pagina = 1;
        self.carregar(false, cx);
        self.ler_autores(cx);
    }

    fn ir_pagina(&mut self, pagina: u32, cx: &mut Context<Self>) {
        self.pagina = pagina.max(1);
        self.carregar(false, cx);
    }

    fn garantir_campos(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.campos.is_some() {
            return;
        }
        let autor = cx.new(|cx| InputState::new(window, cx).placeholder("outro autor (Enter)"));
        let busca =
            cx.new(|cx| InputState::new(window, cx).placeholder("Buscar no título (Enter)"));
        self._subs.push(cx.subscribe_in(
            &autor,
            window,
            |v: &mut Self, campo, e: &InputEvent, window, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    let t = campo.read(cx).value().to_string();
                    if let Some(a) = autor_digitado(&t) {
                        campo.update(cx, |s, cx| s.set_value("", window, cx));
                        v.trocar_autor(a, cx);
                    }
                }
            },
        ));
        self._subs.push(
            cx.subscribe(&busca, |v: &mut Self, campo, e: &InputEvent, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    v.texto = campo.read(cx).value().to_string();
                    v.pagina = 1;
                    v.carregar(false, cx);
                }
            }),
        );
        self.campos = Some((autor, busca));
    }

    fn filtros(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let opcoes: Vec<SelectOption> = opcoes_autor(&self.autor, &self.autores)
            .into_iter()
            .map(|(v, l)| SelectOption::new(v, l))
            .collect();
        let ent = cx.entity();
        let autor = Select::new("prs-autor", opcoes)
            .value(self.autor.clone())
            .on_change(move |v, _, cx| {
                let v = v.to_string();
                ent.update(cx, |s, cx| s.trocar_autor(v, cx));
            });
        let campo = |e: &Entity<InputState>| {
            div()
                .px(px(8.0))
                .h(px(32.0))
                .flex()
                .items_center()
                .bg(p.popover)
                .shadow(vec![Palette::baseline(p.line, 2.0)])
                .child(div().flex_1().child(Input::new(e).appearance(false)))
        };
        let (c_autor, c_busca) = self.campos.clone().expect("campos criados no render");
        let ent = cx.entity();
        let rascunhos = Switch::new("prs-rascunhos", self.rascunhos)
            .label("rascunhos")
            .on_change(move |on, _, cx| {
                ent.update(cx, |s, cx| {
                    s.rascunhos = on;
                    s.pagina = 1;
                    s.carregar(false, cx);
                })
            });
        let ent = cx.entity();
        let recarregar = Button::new("prs-recarregar", "Recarregar do GitHub")
            .size(ButtonSize::Xs)
            .icon(IconName::RefreshCw)
            .loading(self.tarefa.carregando() && self.dados.is_some())
            .on_click(move |_, _, cx| ent.update(cx, |s, cx| s.carregar(true, cx)));
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().w(px(180.0)).child(autor))
                    .child(campo(&c_autor).w(px(176.0))),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(12.0))
                    .child(campo(&c_busca).flex_1().min_w(px(200.0)))
                    .child(rascunhos)
                    .child(recarregar),
            )
            .into_any_element()
    }

    fn lista(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let carregando = self.tarefa.carregando();
        if let (Some(e), None) = (&self.erro, &self.dados) {
            let ent = cx.entity();
            return div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .py(px(12.0))
                .child(Icon::new(IconName::CircleX).color(p.bad))
                .child(div().text_size(px(size::BODY)).child(erro_gh(e)))
                .child(
                    div()
                        .font_family(FONT_MONO)
                        .text_size(px(size::META))
                        .text_color(p.muted_fg)
                        .child(SharedString::from(e.clone())),
                )
                .child(
                    Button::new("prs-tentar", "Tentar de novo")
                        .size(ButtonSize::Xs)
                        .icon(IconName::RefreshCw)
                        .loading(carregando)
                        .on_click(move |_, _, cx| ent.update(cx, |s, cx| s.carregar(true, cx))),
                )
                .into_any_element();
        }
        let Some(d) = &self.dados else {
            return div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .children((0..4).map(|i| Skeleton::new(("prs-sk", i as usize)).height(36.0)))
                .into_any_element();
        };
        if d.itens.is_empty() {
            let (t, h) = vazio(&self.texto, self.rascunhos);
            let mut e = EmptyState::new(t);
            if let Some(h) = h {
                e = e.hint(h);
            }
            return e.into_any_element();
        }
        let linhas = d.itens.iter().map(|pr| {
            let on = self.sel.contains(&pr.numero);
            let n = pr.numero;
            let ent = cx.entity();
            let caixa = div()
                .mt(px(2.0))
                .size(px(16.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .bg(if on { p.primary } else { p.popover })
                .shadow(vec![Palette::baseline(
                    if on { p.primary } else { p.line },
                    2.0,
                )])
                .children(on.then(|| {
                    Icon::new(IconName::Check)
                        .size(px(12.0))
                        .color(p.primary_fg)
                }));
            let mut meta = pr.meta();
            if let Some(m) = marca(n, &self.aplicadas, &self.no_conjunto) {
                meta = format!("{m} · {meta}");
            }
            let url = pr.url.clone();
            div()
                .id(("pr", n as usize))
                .flex()
                .items_start()
                .gap(px(12.0))
                .py(px(10.0))
                .px(px(8.0))
                .border_b_1()
                .border_color(p.border)
                .cursor_pointer()
                .when_selected(on, p)
                .hover(|s| s.bg(p.hover))
                .on_click(move |_, _, cx| ent.update(cx, |s, cx| s.alternar(n, cx)))
                .child(caixa)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .flex()
                                .gap(px(8.0))
                                .text_size(px(size::BODY))
                                .child(div().font_family(FONT_MONO).child(format!("#{n}")))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .child(SharedString::from(pr.titulo.clone())),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(size::META))
                                .text_color(p.muted_fg)
                                .truncate()
                                .child(meta),
                        ),
                )
                .children((!url.is_empty()).then(|| {
                    Button::new(("pr-gh", n as usize), "")
                        .kind(ButtonKind::Ghost)
                        .size(ButtonSize::Icon)
                        .icon(IconName::ExternalLink)
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            cx.open_url(&url);
                        })
                }))
        });
        div()
            .id("prs-lista")
            .max_h(px(520.0))
            .overflow_y_scroll()
            .border_t_1()
            .border_color(p.border)
            .children(linhas)
            .into_any_element()
    }

    fn paginacao(&self, p: &Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let total = self.dados.as_ref()?.paginas();
        if total <= 1 {
            return None;
        }
        let pg = self.pagina;
        let ir = |id: &'static str,
                  rotulo: &'static str,
                  alvo: u32,
                  ok: bool,
                  cx: &mut Context<Self>| {
            let ent = cx.entity();
            let b = Button::new(id, rotulo).size(ButtonSize::Xs);
            if ok {
                b.on_click(move |_, _, cx| ent.update(cx, |s, cx| s.ir_pagina(alvo, cx)))
            } else {
                b.disabled("")
            }
        };
        Some(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .text_size(px(size::META))
                        .text_color(p.muted_fg)
                        .child(format!("Página {pg} de {total}")),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(4.0))
                        .child(ir("prs-primeira", "Primeira", 1, pg > 1, cx))
                        .child(ir(
                            "prs-anterior",
                            "Anterior",
                            pg.saturating_sub(1),
                            pg > 1,
                            cx,
                        ))
                        .child(ir("prs-proxima", "Próxima", pg + 1, pg < total, cx)),
                )
                .into_any_element(),
        )
    }
}

/// Fundo da linha marcada (`item-ativo` do web).
trait Selecionada: Sized {
    fn when_selected(self, on: bool, p: &Palette) -> Self;
}

impl Selecionada for gpui::Stateful<gpui::Div> {
    fn when_selected(self, on: bool, p: &Palette) -> Self {
        if on { self.bg(p.accent) } else { self }
    }
}

impl Render for SeletorPrs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.garantir_campos(window, cx);
        let p = palette(cx);
        let resumo = match &self.dados {
            Some(d) => d.resumo(&self.autor, self.autores.me.as_deref()),
            None if self.tarefa.carregando() => "Consultando o GitHub…".into(),
            None => String::new(),
        };
        let aviso = self
            .dados
            .as_ref()
            .and(self.erro.as_ref())
            .map(|e| erro_gh(e));
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(self.filtros(&p, cx))
            .child(
                div()
                    .text_size(px(size::META))
                    .text_color(p.muted_fg)
                    .child(resumo),
            )
            .children(aviso.map(|a| div().text_size(px(size::META)).text_color(p.warn).child(a)))
            .child(self.lista(&p, cx))
            .children(self.paginacao(&p, cx))
    }
}

/// Cria o seletor como entidade de quem o usa, já assinando a mudança (redesenha quem assina).
pub fn criar<V: 'static>(env: Env, cx: &mut Context<V>) -> (Entity<SeletorPrs>, Subscription) {
    let e = cx.new(|cx| SeletorPrs::new(env, cx));
    let s = cx.subscribe(&e, |_, _, _: &EventoSeletor, cx| cx.notify());
    (e, s)
}

/// A seleção atual de um seletor.
pub fn selecao(e: &Entity<SeletorPrs>, cx: &App) -> Vec<u64> {
    e.read(cx).selecionadas()
}
