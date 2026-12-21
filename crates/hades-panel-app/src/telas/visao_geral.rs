//! Ações e cartões da Visão geral (`kit/panel/ui/pages/overview.tsx` e `TunnelCard` de `app.tsx:1201`) que ficam
//! abaixo do estado e das leituras do `PanelView`: os botões do ciclo (subir, atualizar, pausar ou retomar) e o
//! STATUS.md, "Agora" com as execuções do painel, "Atenção", os endereços, o túnel público, o diagnóstico e o disco.
//!
//! O snapshot vem do `PanelView` ([`VisaoGeralExtra::definir`]); jobs e `doctor.json` são relidos aqui a cada 5 s e o
//! disco (`clean.sh status`, lento) na abertura e depois de cada limpeza.

use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, AppContext, Context, EventEmitter, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
    relative,
};
use hades_core::Env;
use hades_panel_core::vivo::Sistema;
use hades_panel_core::{config, disco, jobs};
use hades_ui::components::{
    Button, ButtonKind, ButtonSize, Card, CopyButton, Dot, EmptyState, Fio, Skeleton,
};
use hades_ui::icons::IconName;
use hades_ui::tokens::{FONT_MONO, size};
use hades_ui::{Palette, palette};
use serde_json::Value;

use super::dialogos::{self, Dialogo};
use super::fundo::em_fundo;
use super::visao_geral_vm::{
    Ciclo, Disco, ItemAtencao, LinhaAgora, agora, atencao, botoes_ciclo, confirmacao_limpeza,
    diagnostico, disco as disco_vm, enderecos, ocupado, pedido_pausa, pedido_tunel, previa,
    resumo_enderecos, sem_esquema, tunel,
};
use super::{panel_env, recarga_periodica, tone};
use crate::acoes::Pedido;
use crate::casca;
use crate::tours::{Ancorar, ancora};
use crate::vm::{Tarefa, Tom};

/// Pedido do `VisaoGeralExtra` ao `PanelView`: ir a uma página (`queue`, `herdr`, `logs`).
pub enum EventoVisao {
    Ir(&'static str),
}

pub struct VisaoGeralExtra {
    env: Env,
    snapshot: Value,
    agora_s: f64,
    jobs: Vec<Value>,
    doctor: Value,
    disco: Option<Result<Value, String>>,
    lendo_disco: bool,
    tarefa: Tarefa,
}

impl EventEmitter<EventoVisao> for VisaoGeralExtra {}

impl VisaoGeralExtra {
    pub fn new(env: Env, cx: &mut Context<Self>) -> Self {
        let mut v = Self {
            env,
            snapshot: Value::Null,
            agora_s: 0.0,
            jobs: Vec::new(),
            doctor: Value::Null,
            disco: None,
            lendo_disco: false,
            tarefa: Tarefa::default(),
        };
        v.recarregar(cx);
        v.ler_disco(cx);
        recarga_periodica(cx, Self::recarregar);
        v
    }

    /// O snapshot da última amostra do `PanelView`.
    pub fn definir(&mut self, snapshot: &Value, cx: &mut Context<Self>) {
        self.snapshot = snapshot.clone();
        cx.notify();
    }

    fn recarregar(&mut self, cx: &mut Context<Self>) {
        let Some(g) = self.tarefa.iniciar() else {
            return;
        };
        let env = self.env.clone();
        em_fundo(
            cx,
            move || {
                panel_env(env).map(|e| {
                    let agora = e.now_ms().map_or(0.0, |ms| ms as f64 / 1000.0);
                    let j = jobs::listar(&e, &Sistema, jobs::LISTA_PADRAO);
                    let d = config::doctor_json(&e).unwrap_or(Value::Null);
                    (agora, j, d)
                })
            },
            move |v, r, cx| {
                if !v.tarefa.concluir(g) {
                    return;
                }
                if let Ok((agora, j, d)) = r {
                    v.agora_s = agora;
                    v.jobs = j;
                    v.doctor = d;
                    cx.notify();
                }
            },
        );
    }

    fn ler_disco(&mut self, cx: &mut Context<Self>) {
        if self.lendo_disco {
            return;
        }
        self.lendo_disco = true;
        let env = self.env.clone();
        em_fundo(
            cx,
            move || panel_env(env).and_then(|e| disco::disk_status(&e).map_err(|e| e.message)),
            |v, r, cx| {
                v.lendo_disco = false;
                v.disco = Some(r);
                cx.notify();
            },
        );
    }

    fn reler_depois(&self, espera: Duration, disco: bool, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(espera).await;
            let _ = this.update(cx, |v, cx| {
                v.recarregar(cx);
                if disco {
                    v.ler_disco(cx);
                }
            });
        })
        .detach();
    }

    /// Uma limpeza: lê a prévia (`/api/disk/preview`) e confirma com ela no detalhe.
    fn limpar(&mut self, op: &'static str, cat: Option<String>, cx: &mut Context<Self>) {
        let Some(Ok(raw)) = &self.disco else {
            return;
        };
        let d = disco_vm(raw);
        let categoria = cat
            .as_ref()
            .and_then(|c| d.categorias.iter().find(|x| &x.id == c))
            .cloned()
            .or_else(|| d.categorias.first().cloned());
        let Some(categoria) = categoria else {
            return;
        };
        let livre = d.livre;
        let env = self.env.clone();
        let cat_previa = cat.clone().unwrap_or_default();
        em_fundo(
            cx,
            move || {
                panel_env(env)
                    .and_then(|e| disco::disk_preview(&e, op, &cat_previa).map_err(|e| e.message))
            },
            move |_, r, cx| {
                let texto = match r {
                    Ok(x) => previa(x["text"].as_str().unwrap_or_default()),
                    Err(e) => format!("(sem prévia: {e})"),
                };
                let mut c = confirmacao_limpeza(op, &categoria, livre);
                c.detalhe = Some(format!("{}\n\n{texto}", c.detalhe.unwrap_or_default()));
                let mut p = Pedido::new("clean").op(op).confirmar(c);
                if let Some(cat) = cat {
                    p = p.arg("cat", cat);
                }
                let alvo = cx.entity().downgrade();
                casca::lancar_com(p, cx, move |r, cx| {
                    if r.is_some() {
                        let _ = alvo
                            .update(cx, |v, cx| v.reler_depois(Duration::from_secs(4), true, cx));
                    }
                });
            },
        );
    }

    fn ciclo(&self, p: &Palette) -> AnyElement {
        let (ordem, primario) = botoes_ciclo(&self.snapshot);
        let preso = ocupado(&self.snapshot, &self.jobs);
        let botoes = ordem.into_iter().map(|c| {
            let icone = match c {
                Ciclo::Subir => IconName::Rocket,
                Ciclo::Atualizar => IconName::RefreshCw,
                Ciclo::Pausa(true) => IconName::Play,
                Ciclo::Pausa(false) => IconName::Pause,
            };
            let mut b = Button::new(
                SharedString::from(format!("ciclo-{}", c.rotulo())),
                c.rotulo(),
            )
            .size(ButtonSize::Md)
            .icon(icone)
            .kind(if Some(c) == primario {
                ButtonKind::Primary
            } else {
                ButtonKind::Secondary
            })
            .on_click(move |_, _, cx| match c {
                Ciclo::Subir => dialogos::abrir(Dialogo::Subir, cx),
                Ciclo::Atualizar => dialogos::abrir(Dialogo::Atualizar, cx),
                Ciclo::Pausa(pausado) => casca::lancar(pedido_pausa(pausado), cx),
            });
            if preso {
                b = b.disabled("Uma ação exclusiva está rodando");
            }
            b
        });
        let quando = self.snapshot["statusAt"]
            .as_f64()
            .map(|t| super::seletor_prs_vm::ago(Some(self.agora_s - t)));
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .children(botoes)
            .child(div().flex_1())
            .child(
                Button::new("status-ver", "STATUS.md")
                    .kind(ButtonKind::Ghost)
                    .size(ButtonSize::Md)
                    .icon(IconName::FileText)
                    .on_click(|_, _, cx| casca::abrir_log("doc:STATUS.md", "STATUS.md", cx)),
            )
            .children(quando.map(|q| {
                div()
                    .text_size(px(size::META))
                    .text_color(p.muted_fg)
                    .child(q)
            }))
            .child(
                Button::new("status-regerar", "Regerar")
                    .kind(ButtonKind::Ghost)
                    .size(ButtonSize::Md)
                    .icon(IconName::FileCog)
                    .on_click(|_, _, cx| casca::lancar(Pedido::new("status"), cx)),
            )
            .into_any_element()
    }

    fn agora_el(&self, p: &Palette, cx: &mut Context<Self>) -> Card {
        let (resumo, linhas) = agora(&self.snapshot, &self.jobs, self.agora_s);
        let mut corpo = div().flex().flex_col();
        if linhas.is_empty() {
            corpo = corpo.child(
                div()
                    .py(px(8.0))
                    .text_size(px(size::BODY))
                    .text_color(p.muted_fg)
                    .child("Nada rodando nem na fila."),
            );
        }
        for (i, l) in linhas.into_iter().enumerate() {
            corpo = corpo.child(self.linha_agora(p, i, l, cx));
        }
        Card::new().title("Agora").meta(resumo).child(corpo)
    }

    fn linha_agora(
        &self,
        p: &Palette,
        i: usize,
        l: LinhaAgora,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ent = cx.entity();
        let (job, pagina) = (l.job.clone(), l.pagina);
        div()
            .id(("agora", i))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .py(px(8.0))
            .border_b_1()
            .border_color(p.border)
            .cursor_pointer()
            .hover(|s| s.bg(p.hover))
            .on_click(move |_, _, cx| {
                if let Some(j) = &job {
                    casca::abrir_job(j.clone(), cx);
                } else if let Some(pg) = pagina {
                    ent.update(cx, |_, cx| cx.emit(EventoVisao::Ir(pg)));
                }
            })
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(8.0))
                    .text_size(px(size::BODY))
                    .child(
                        div()
                            .text_size(px(size::META))
                            .text_color(p.muted_fg)
                            .child(l.tipo),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(if l.falhou { p.bad } else { p.fg })
                            .child(l.nome),
                    )
                    .child(
                        div()
                            .text_size(px(size::META))
                            .text_color(p.muted_fg)
                            .child(l.quando),
                    ),
            )
            .child(Fio::new(("agora-fio", i), l.fio))
            .child(
                div()
                    .text_size(px(size::META))
                    .text_color(if l.falhou { p.bad } else { p.muted_fg })
                    .child(l.quem),
            )
            .into_any_element()
    }

    fn atencao_el(&self, p: &Palette, itens: Vec<ItemAtencao>, cx: &mut Context<Self>) -> Card {
        let n = itens.len();
        let mut corpo = div().flex().flex_col().gap(px(8.0));
        if itens.is_empty() {
            corpo = corpo.child(
                div()
                    .text_size(px(size::BODY))
                    .text_color(p.muted_fg)
                    .child("Nada pede sua ação agora."),
            );
        }
        for (i, it) in itens.into_iter().enumerate() {
            let ir = it.ir.map(|(pg, rotulo)| {
                let ent = cx.entity();
                Button::new(("atencao-ir", i), rotulo)
                    .kind(ButtonKind::Ghost)
                    .size(ButtonSize::Xs)
                    .on_click(move |_, _, cx| ent.update(cx, |_, cx| cx.emit(EventoVisao::Ir(pg))))
            });
            corpo = corpo.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(size::BODY))
                    .child(Dot::new(("atencao-dot", i), tone(it.tom)))
                    .child(div().flex_1().min_w_0().child(it.texto))
                    .children(it.quando.map(|q| {
                        div()
                            .text_size(px(size::META))
                            .text_color(p.muted_fg)
                            .child(q)
                    }))
                    .children(it.copiar.map(|c| {
                        CopyButton::new(("atencao-copiar", i), c)
                            .label("Copiar o comando")
                            .icon_only()
                    }))
                    .children(ir),
            );
        }
        Card::new()
            .title("Atenção")
            .meta(if n == 0 {
                "nada pendente".to_owned()
            } else {
                format!("{n} {}", if n == 1 { "item" } else { "itens" })
            })
            .child(corpo)
    }

    fn enderecos_el(&self, p: &Palette) -> Card {
        let e = enderecos(&self.snapshot);
        let resumo = resumo_enderecos(&self.snapshot, &e);
        let mut corpo = div().flex().flex_col().gap(px(6.0));
        for (i, x) in e.into_iter().enumerate() {
            let alvo = x.url.clone().or_else(|| x.addr.clone());
            let link = x.url.clone();
            corpo = corpo.child(
                div()
                    .id(("endereco", i))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(size::BODY))
                    .when_some(link, |d, u| {
                        d.cursor_pointer()
                            .hover(|s| s.bg(p.hover))
                            .on_click(move |_, _, cx| cx.open_url(&u))
                    })
                    .child(Dot::new(("endereco-dot", i), tone(x.tom)))
                    .child(div().w(px(160.0)).truncate().child(x.nome))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(FONT_MONO)
                            .text_size(px(size::META))
                            .text_color(p.muted_fg)
                            .child(alvo.map_or("—".into(), |a| sem_esquema(&a))),
                    ),
            );
        }
        Card::new().title("Endereços").meta(resumo).child(corpo)
    }

    fn tunel_el(&self, p: &Palette) -> Card {
        let t = tunel(&self.snapshot);
        let unidade = t.unidade.clone();
        let mut acoes = div().flex().flex_wrap().gap(px(8.0));
        if t.ativo {
            acoes = acoes
                .child(
                    Button::new("tunel-url", "Reler URL")
                        .kind(ButtonKind::Secondary)
                        .size(ButtonSize::Md)
                        .icon(IconName::RefreshCw)
                        .on_click(|_, _, cx| casca::lancar(pedido_tunel("url", None), cx)),
                )
                .child(
                    Button::new("tunel-parar", "Parar")
                        .kind(ButtonKind::GhostDestructive)
                        .size(ButtonSize::Md)
                        .icon(IconName::CircleStop)
                        .on_click(|_, _, cx| casca::lancar(pedido_tunel("stop", None), cx)),
                );
        } else {
            let porta = t.porta.clone();
            let mut b = Button::new("tunel-publicar", "Publicar")
                .size(ButtonSize::Md)
                .icon(IconName::Earth)
                .on_click(move |_, _, cx| {
                    casca::lancar(pedido_tunel("start", porta.as_deref()), cx)
                });
            if t.porta.is_none() {
                b = b.disabled("Defina HADES_TUNNEL_PORT nas Configurações");
            }
            acoes = acoes.child(b);
        }
        acoes = acoes.child(
            Button::new("tunel-log", "Log")
                .kind(ButtonKind::Ghost)
                .size(ButtonSize::Md)
                .icon(IconName::ScrollText)
                .on_click(move |_, _, cx| {
                    casca::abrir_log(format!("unit:{unidade}"), unidade.clone(), cx)
                }),
        );
        let url = t.url.clone().map(|u| {
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(FONT_MONO)
                        .text_size(px(size::META))
                        .child(u.clone()),
                )
                .child(
                    CopyButton::new("tunel-copiar", u)
                        .label("Copiar a URL")
                        .icon_only(),
                )
        });
        Card::new()
            .title("Túnel público")
            .meta(if t.ativo { "no ar" } else { "parado" })
            .description(t.descricao)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .text_color(p.fg)
                    .children(url)
                    .child(acoes),
            )
    }

    fn diagnostico_el(&self, p: &Palette) -> Card {
        let d = diagnostico(&self.doctor, self.agora_s);
        let mut corpo = div().flex().flex_col().gap(px(6.0));
        for (i, it) in d.itens.iter().enumerate() {
            corpo = corpo.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .text_size(px(size::BODY))
                            .child(Dot::new(("diag", i), tone(it.tom)))
                            .child(
                                div()
                                    .w(px(96.0))
                                    .text_size(px(size::META))
                                    .text_color(p.muted_fg)
                                    .child(it.grupo.clone()),
                            )
                            .child(div().flex_1().min_w_0().child(it.msg.clone())),
                    )
                    .children(it.fix.clone().map(|f| {
                        div()
                            .pl(px(112.0))
                            .font_family(FONT_MONO)
                            .text_size(px(size::META))
                            .text_color(p.muted_fg)
                            .child(f)
                    })),
            );
        }
        let rodando = self
            .jobs
            .iter()
            .any(|j| j["action"] == "doctor" && j["state"] == "rodando");
        Card::new()
            .title("Diagnóstico")
            .meta(d.resumo.clone())
            .status(hades_ui::components::StatusBadge::new(
                match d.tom {
                    Tom::Ok => "ok",
                    Tom::Aviso => "avisos",
                    Tom::Ruim => "erros",
                    _ => "sem leitura",
                },
                tone(d.tom),
            ))
            .action(
                Button::new("doctor", "Rodar")
                    .kind(ButtonKind::Secondary)
                    .size(ButtonSize::Xs)
                    .icon(IconName::Stethoscope)
                    .loading(rodando)
                    .on_click(|_, _, cx| casca::lancar(Pedido::new("doctor"), cx)),
            )
            .child(
                div()
                    .id("diag-lista")
                    .max_h(px(320.0))
                    .overflow_y_scroll()
                    .child(corpo),
            )
    }

    fn disco_el(&self, p: &Palette, cx: &mut Context<Self>) -> Card {
        let base = Card::new().title("Disco");
        let d: Disco = match &self.disco {
            None => {
                return base
                    .meta("lendo…")
                    .child(Skeleton::new("disco-sk").height(64.0));
            }
            Some(Err(e)) => return base.meta("sem leitura").description(e.clone()),
            Some(Ok(v)) => disco_vm(v),
        };
        let mut corpo = div().flex().flex_col().gap(px(10.0));
        for (i, c) in d.categorias.iter().enumerate() {
            let cor = match c.libera.1 {
                Tom::Ok => p.ok,
                Tom::Aviso => p.warn,
                _ => p.muted_fg,
            };
            let apagar = c.apagar.then(|| {
                let ent = cx.entity();
                let id = c.id.clone();
                Button::new(("disco-apagar", i), "Apagar…")
                    .kind(ButtonKind::Ghost)
                    .size(ButtonSize::Xs)
                    .icon(IconName::Trash2)
                    .on_click(move |_, _, cx| {
                        let id = id.clone();
                        ent.update(cx, |v, cx| v.limpar("yes", Some(id), cx))
                    })
            });
            corpo = corpo.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .text_size(px(size::BODY))
                            .child(div().flex_1().min_w_0().truncate().child(c.rotulo.clone()))
                            .child(
                                div()
                                    .text_size(px(size::META))
                                    .text_color(cor)
                                    .child(c.libera.0.clone()),
                            )
                            .child(
                                div()
                                    .w(px(72.0))
                                    .flex()
                                    .justify_end()
                                    .child(c.tamanho.clone()),
                            )
                            .children(apagar),
                    )
                    .child(
                        div()
                            .h(px(4.0))
                            .bg(p.border)
                            .child(div().h_full().w(relative(c.fracao)).bg(p.fg)),
                    )
                    .child(
                        div()
                            .truncate()
                            .font_family(FONT_MONO)
                            .text_size(px(size::META))
                            .text_color(p.muted_fg)
                            .child(c.detalhe.clone()),
                    ),
            );
        }
        let (e1, e2) = (cx.entity(), cx.entity());
        let acoes = div()
            .flex()
            .gap(px(8.0))
            .child(
                Button::new("disco-rotacionar", "Rotacionar logs")
                    .kind(ButtonKind::Ghost)
                    .size(ButtonSize::Xs)
                    .icon(IconName::RotateCw)
                    .on_click(move |_, _, cx| e1.update(cx, |v, cx| v.limpar("rotate", None, cx))),
            )
            .child({
                let mut b = Button::new("disco-limpar", "Limpar")
                    .kind(ButtonKind::Secondary)
                    .size(ButtonSize::Xs)
                    .icon(IconName::Trash2)
                    .loading(self.lendo_disco)
                    .on_click(move |_, _, cx| e2.update(cx, |v, cx| v.limpar("run", None, cx)));
                if d.livre <= 0.0 {
                    b = b.disabled("Nada a liberar");
                }
                b
            });
        base.meta(d.resumo.clone())
            .action(acoes)
            .child(corpo)
            .note(d.rodape.clone())
    }
}

impl Render for VisaoGeralExtra {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        if self.snapshot.is_null() {
            return EmptyState::new("Lendo o estado do Hades…").into_any_element();
        }
        let e = enderecos(&self.snapshot);
        let itens = atencao(&self.snapshot, &e);
        let coluna = |a: gpui::Div, b: gpui::Div| {
            div()
                .flex_1()
                .min_w(px(320.0))
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(a)
                .child(b)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(ancora("overview-estado", self.ciclo(&p)))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(16.0))
                    .child(coluna(
                        ancora("overview-agora", self.agora_el(&p, cx)),
                        ancora("overview-atencao", self.atencao_el(&p, itens, cx)),
                    ))
                    .child(
                        coluna(
                            ancora("overview-enderecos", self.enderecos_el(&p)),
                            div().child(self.tunel_el(&p)),
                        )
                        .ancora_tour("overview-ambiente"),
                    ),
            )
            .child(
                div()
                    .ancora_tour("overview-ambiente")
                    .flex()
                    .flex_wrap()
                    .gap(px(16.0))
                    .child(
                        div()
                            .ancora_tour("overview-diagnostico")
                            .flex_1()
                            .min_w(px(320.0))
                            .child(self.diagnostico_el(&p)),
                    )
                    .child(
                        div()
                            .ancora_tour("overview-disco")
                            .flex_1()
                            .min_w(px(320.0))
                            .child(self.disco_el(&p, cx)),
                    ),
            )
            .into_any_element()
    }
}

pub fn criar(env: Env, cx: &mut App) -> gpui::Entity<VisaoGeralExtra> {
    cx.new(|cx| VisaoGeralExtra::new(env, cx))
}
