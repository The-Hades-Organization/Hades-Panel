//! Tela Logs (`kit/panel/ui/pages/logs.tsx`): as categorias (serviços, builds, processos pelo journalctl, containers
//! pelo `docker logs` e documentos), o filtro da lista, o log escolhido seguindo ao vivo e, para o serviço parado, o
//! botão de subir (`svc op=start`).

use std::time::Duration;

use gpui::{
    AnyElement, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use gpui_component::input::InputState;
use hades_core::Env;
use hades_panel_core::{amostra, logs};
use hades_ui::components::{
    Button, ButtonSize, Card, CopyButton, Dot, EmptyState, LogView, Page, PageHeader, TextField,
};
use hades_ui::palette;
use hades_ui::tokens::{FONT_MONO, size};
use serde_json::Value;

use super::acoes_ui;
use super::logs_vm::{self, CATEGORIAS, Categoria, Logs};
use super::{panel_env, recarga_periodica, tone};
use crate::acoes::Pedido;
use crate::casca;
use crate::tours::{self, Ancorar, ancora};
use crate::vm::Tarefa;

const DESCRICAO: &str = "Serviços, builds, processos, containers e documentos do ambiente";
/// Linhas lidas de cada log (`LogViewer` do web).
const LINHAS: &str = "400";
/// Releitura do log aberto enquanto segue.
const SEGUIR: Duration = Duration::from_secs(3);

struct Fontes {
    amostra: Value,
    logs: Logs,
}

fn ler_fontes(env: Env) -> Result<Fontes, String> {
    let e = panel_env(env)?;
    let a = amostra::snapshot(&e);
    let arquivos = logs::log_files_json(&e);
    Ok(Fontes {
        logs: Logs::de(&a, &arquivos),
        amostra: a,
    })
}

fn ler_log(env: Env, src: &str, containers: &[String]) -> Result<String, String> {
    let e = panel_env(env)?;
    logs::read_log(&e, src, LINHAS, None, containers)
        .map(|v| v["text"].as_str().unwrap_or_default().to_owned())
        .map_err(|e| e.message)
}

pub struct LogsView {
    env: Env,
    fontes: Option<Result<Fontes, String>>,
    tarefa: Tarefa,
    categoria: Categoria,
    escolhida: Option<String>,
    filtro: Option<Entity<InputState>>,
    busca: Option<Entity<InputState>>,
    /// O log aberto: a fonte e o texto (ou o erro).
    texto: Option<(String, Result<String, String>)>,
    seguir: bool,
    geracao: u64,
}

impl LogsView {
    pub fn new(env: Env, cx: &mut Context<Self>) -> Self {
        let mut v = Self {
            env,
            fontes: None,
            tarefa: Tarefa::default(),
            categoria: Categoria::Svc,
            escolhida: None,
            filtro: None,
            busca: None,
            texto: None,
            seguir: true,
            geracao: 0,
        };
        v.recarregar(cx);
        recarga_periodica(cx, Self::recarregar);
        Self::acompanhar(cx);
        v
    }

    fn recarregar(&mut self, cx: &mut Context<Self>) {
        let Some(g) = self.tarefa.iniciar() else {
            return;
        };
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { ler_fontes(env) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.tarefa.concluir(g) {
                    let primeira = v.fontes.is_none();
                    v.fontes = Some(r);
                    if primeira {
                        v.ler_atual(cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// A categoria mostrada, a lista filtrada e a fonte aberta.
    fn estado(&self, cx: &gpui::App) -> Option<(Categoria, Vec<logs_vm::Item>, Option<String>)> {
        let Some(Ok(f)) = &self.fontes else {
            return None;
        };
        let c = f.logs.categoria(self.categoria);
        let lista = f.logs.filtrados(c, &acoes_ui::valor(&self.filtro, cx));
        let atual = logs_vm::atual(self.escolhida.as_deref(), c, &lista);
        Some((c, lista, atual))
    }

    fn ler_atual(&mut self, cx: &mut Context<Self>) {
        let Some((_, _, Some(src))) = self.estado(cx) else {
            return;
        };
        let containers = match &self.fontes {
            Some(Ok(f)) => f.logs.containers.clone(),
            _ => Vec::new(),
        };
        self.geracao += 1;
        let g = self.geracao;
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let s = src.clone();
            let r = cx
                .background_executor()
                .spawn(async move { ler_log(env, &s, &containers) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.geracao == g {
                    v.texto = Some((src, r));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Relê o log aberto a cada 3 s enquanto segue e a tela não está congelada.
    fn acompanhar(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(SEGUIR).await;
                let vivo = this.update(cx, |v, cx| {
                    if v.seguir && !casca::congelado(cx) {
                        v.ler_atual(cx);
                    }
                });
                if vivo.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn escolher_categoria(&mut self, c: Categoria, window: &mut Window, cx: &mut Context<Self>) {
        self.categoria = c;
        self.escolhida = None;
        if let Some(f) = &self.filtro {
            f.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.texto = None;
        self.ler_atual(cx);
        cx.notify();
    }

    fn escolher(&mut self, src: String, cx: &mut Context<Self>) {
        self.escolhida = Some(src);
        self.texto = None;
        self.ler_atual(cx);
        cx.notify();
    }

    fn aside(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let Some((c, lista, atual)) = self.estado(cx) else {
            return div().into_any_element();
        };
        let Some(Ok(f)) = &self.fontes else {
            return div().into_any_element();
        };
        let categorias = div()
            .flex()
            .flex_col()
            .children(CATEGORIAS.iter().map(|&k| {
                let ent = cx.entity();
                let n = f.logs.da(k).len();
                let ativa = k == c;
                div()
                    .id(SharedString::from(format!("log-cat-{}", k.rotulo())))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(12.0))
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(p.border)
                    .cursor_pointer()
                    .when_ativa(ativa, p.accent)
                    .hover(|s| s.bg(p.hover))
                    .on_click(move |_, window, cx| {
                        ent.update(cx, |v, cx| v.escolher_categoria(k, window, cx))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().text_size(px(size::BODY)).child(k.rotulo()))
                            .child(acoes_ui::meta(&p, k.descricao()).truncate()),
                    )
                    .child(acoes_ui::meta(&p, n.to_string()))
            }));
        let total = f.logs.da(c).len();
        let filtro = acoes_ui::campo(
            &mut self.filtro,
            &format!("Filtrar {}…", c.rotulo().to_lowercase()),
            window,
            cx,
        );
        let q = acoes_ui::valor(&self.filtro, cx);
        let itens: Vec<AnyElement> = if lista.is_empty() {
            let t = if q.is_empty() {
                c.vazio().to_owned()
            } else {
                format!("Nada com \"{q}\".")
            };
            vec![EmptyState::new(t).into_any_element()]
        } else {
            lista
                .iter()
                .map(|i| {
                    let ent = cx.entity();
                    let src = i.src.clone();
                    let ativo = atual.as_deref() == Some(i.src.as_str());
                    let mut l = div()
                        .id(SharedString::from(format!("log-{}", i.src)))
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .px(px(12.0))
                        .py(px(6.0))
                        .border_b_1()
                        .border_color(p.border)
                        .cursor_pointer()
                        .when_ativa(ativo, p.accent)
                        .hover(|s| s.bg(p.hover))
                        .on_click(move |_, _, cx| {
                            let src = src.clone();
                            ent.update(cx, |v, cx| v.escolher(src, cx))
                        });
                    if let Some((tom, _)) = i.ponto {
                        l = l.child(Dot::new(
                            SharedString::from(format!("log-ponto-{}", i.src)),
                            tone(tom),
                        ));
                    }
                    l = l.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(FONT_MONO)
                            .text_size(px(size::META))
                            .text_color(if ativo { p.fg } else { p.muted_fg })
                            .child(i.rotulo.clone()),
                    );
                    // a palavra do estado, para quem não vê a cor do ponto (o ativo fica só no ponto)
                    if i.desligado {
                        l = l.child(acoes_ui::meta(&p, "desligado"));
                    } else if let Some((_, palavra)) = i.ponto.filter(|(_, w)| *w != "ativo") {
                        l = l.child(acoes_ui::meta(&p, palavra));
                    }
                    if i.erros > 0 {
                        l = l.child(
                            div()
                                .text_size(px(size::META))
                                .text_color(p.bad)
                                .child(format!("{} err", i.erros)),
                        );
                    }
                    l.into_any_element()
                })
                .collect()
        };
        let resumo = if q.is_empty() {
            total.to_string()
        } else {
            format!("{} de {total}", lista.len())
        };
        div()
            .w(px(300.0))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(ancora("logs-categorias", Card::new().child(categorias)))
            .child(ancora(
                "logs-lista",
                Card::new()
                    .title(c.rotulo())
                    .meta(resumo)
                    .child(ancora("logs-filtro", TextField::new(&filtro)))
                    .child(
                        div()
                            .id("log-lista")
                            .max_h(px(420.0))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .children(itens),
                    ),
            ))
            .into_any_element()
    }

    fn leitor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let Some((_, lista, Some(src))) = self.estado(cx) else {
            return Card::new()
                .child(EmptyState::new("Escolha um log."))
                .into_any_element();
        };
        let rotulo = lista
            .iter()
            .find(|i| i.src == src)
            .map_or_else(|| src.clone(), |i| i.rotulo.clone());
        let busca = acoes_ui::campo(&mut self.busca, "Buscar no log", window, cx);
        let (texto, erro) = match &self.texto {
            Some((s, Ok(t))) if *s == src => (t.clone(), None),
            Some((s, Err(e))) if *s == src => (String::new(), Some(e.clone())),
            _ => (String::new(), None),
        };
        let alvo = cx.entity();
        let mut caixa = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .ancora_tour("logs-leitor");
        if let Some(Ok(f)) = &self.fontes
            && let Some((frase, subir)) = logs_vm::parado(&f.amostra, &src)
        {
            let mut linha = div()
                .flex()
                .items_center()
                .gap(px(12.0))
                .ancora_tour("logs-subir")
                .child(acoes_ui::meta(&p, frase));
            if let Some(nome) = subir {
                linha = linha.child(
                    Button::new("log-subir", format!("Subir {nome}"))
                        .size(ButtonSize::Xs)
                        .icon(hades_ui::IconName::Play)
                        .on_click(move |_, _, cx| {
                            casca::lancar(
                                Pedido::new("svc")
                                    .op("start")
                                    .lista("targets", [nome.clone()]),
                                cx,
                            )
                        }),
                );
            }
            caixa = caixa.child(linha);
        }
        if let Some(e) = erro {
            caixa = caixa.child(div().text_color(p.bad).text_size(px(size::META)).child(e));
        }
        let mut topo = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            // a busca fica no cabeçalho do `LogView` (`.search`), não repetida aqui
            .child(div().flex_1())
            .child(acoes_ui::meta(&p, src.clone()).font_family(FONT_MONO));
        if !texto.is_empty() {
            topo = topo.child(
                CopyButton::new("log-copiar", SharedString::from(texto.clone()))
                    .label("Copiar log")
                    .icon_only(),
            );
        }
        caixa
            .child(topo)
            .child(
                div().flex_1().min_h(px(480.0)).child(
                    LogView::new(
                        SharedString::from(format!("log-{src}")),
                        SharedString::from(texto),
                    )
                    .title(rotulo)
                    .search(&busca)
                    .follow(self.seguir)
                    .on_follow(move |seguir, _, cx| {
                        alvo.update(cx, |v, cx| {
                            v.seguir = seguir;
                            cx.notify();
                        })
                    }),
                ),
            )
            .into_any_element()
    }
}

/// Destaque do item escolhido (`item-ativo` do web).
trait Ativa {
    fn when_ativa(self, ativa: bool, cor: gpui::Hsla) -> Self;
}

impl<T: Styled> Ativa for T {
    fn when_ativa(self, ativa: bool, cor: gpui::Hsla) -> Self {
        if ativa { self.bg(cor) } else { self }
    }
}

impl Render for LogsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = ancora(
            "tour-logs",
            PageHeader::new("Logs")
                .description(DESCRICAO)
                .action(tours::botao("logs", cx)),
        );
        let corpo: AnyElement = match &self.fontes {
            None => EmptyState::new("Lendo os logs…").into_any_element(),
            Some(Err(e)) => EmptyState::new("Sem dados do Hades")
                .hint(e.clone())
                .into_any_element(),
            Some(Ok(_)) => div()
                .flex()
                .items_start()
                .gap(px(24.0))
                .child(self.aside(window, cx))
                .child(self.leitor(window, cx))
                .into_any_element(),
        };
        Page::new("logs").header(header).child(corpo)
    }
}
