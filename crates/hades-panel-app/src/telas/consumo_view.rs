//! Tela Consumo com entidade (`pages/usage.tsx`): a página de `consumo` relida de 15 em 15 s, as ações Recalcular
//! (`usage op=refresh`) e Gravar linha de base (`usage op=baseline`, com confirmação), e os cartões da Moirai
//! ("Estimado × real", acompanhamento × decisão, contexto fixo, reaproveitadas × novas) e do rtk.

use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{
    AnyElement, App, Context, IntoElement, ParentElement, Render, SharedString, Styled, Window,
    div, px, relative,
};
use hades_core::Env;
use hades_panel_core::{consumo, orquestracao, rtk};
use hades_ui::components::{Button, ButtonKind, ButtonSize, Card, Dot, StatusBadge};
use hades_ui::icons::IconName;
use hades_ui::tokens::{FONT_MONO, size};
use hades_ui::{Palette, Tone, palette};
use moirai_core::consumo::{CacheDeLinhas, CartoesDoConsumo, EstimadoReal};
use serde_json::Value;

use super::consumo::{Estado, tabela, tela};
use super::consumo_cartoes::{self as cartoes, FixoVm, PlanoVm, RtkVm};
use super::loop_::AoAbrir;
use super::ui::texto_meta;
use super::{Detalhe, detalhe_sheet, panel_env, tone};
use crate::acoes::Pedido;
use crate::casca;
use crate::confirmacao::Confirmacao;
use crate::vm::Tarefa;

/// Releitura do consumo e da Moirai (o `setInterval` de 15 s do web); o rtk a cada quatro voltas (60 s).
const RECARGA: Duration = Duration::from_secs(15);
const RTK_A_CADA: u32 = 4;
const DESCRICAO: &str = "Tokens por papel, agente e dia, e a linha de base";

struct Leitura {
    usage: Value,
    limites: Value,
    plano: EstimadoReal,
    cartoes: CartoesDoConsumo,
    rtk: Option<Value>,
}

pub struct ConsumoView {
    env: Env,
    usage: Option<Value>,
    limites: Value,
    plano: Option<EstimadoReal>,
    cartoes: Option<CartoesDoConsumo>,
    rtk: Option<Value>,
    erro: Option<String>,
    cache: Arc<Mutex<CacheDeLinhas>>,
    tarefa: Tarefa,
    voltas: u32,
    detalhe: Option<Detalhe>,
}

impl ConsumoView {
    pub fn new(env: Env, cx: &mut Context<Self>) -> Self {
        let mut v = Self {
            env,
            usage: None,
            limites: Value::Null,
            plano: None,
            cartoes: None,
            rtk: None,
            erro: None,
            cache: Arc::new(Mutex::new(CacheDeLinhas::default())),
            tarefa: Tarefa::default(),
            voltas: 0,
            detalhe: None,
        };
        v.recarregar(cx);
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(RECARGA).await;
                let tique = this.update(cx, |v, cx| {
                    if !casca::congelado(cx) {
                        v.recarregar(cx);
                    }
                });
                if tique.is_err() {
                    break;
                }
            }
        })
        .detach();
        v
    }

    fn recarregar(&mut self, cx: &mut Context<Self>) {
        let Some(g) = self.tarefa.iniciar() else {
            return;
        };
        let com_rtk = self.voltas.is_multiple_of(RTK_A_CADA);
        self.voltas = self.voltas.wrapping_add(1);
        let (env, cache) = (self.env.clone(), self.cache.clone());
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    let e = panel_env(env)?;
                    let usage = consumo::usage(&e, &hades_panel_core::vivo::Sistema);
                    let dias = consumo::dias_da_janela(&e, &usage["data"]);
                    let cartoes = {
                        let mut c = cache.lock().map_err(|_| "cache do consumo".to_owned())?;
                        consumo::cartoes_moirai(&e, dias, &mut c)
                    };
                    Ok::<_, String>(Leitura {
                        limites: consumo::limits(&e),
                        plano: orquestracao::moirai_routes(&e).estimado_real(),
                        rtk: com_rtk.then(|| rtk::rtk_trust_state(&e)),
                        usage,
                        cartoes,
                    })
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if !v.tarefa.concluir(g) {
                    return;
                }
                match r {
                    Ok(l) => {
                        v.usage = Some(l.usage);
                        v.limites = l.limites;
                        v.plano = Some(l.plano);
                        v.cartoes = Some(l.cartoes);
                        if l.rtk.is_some() {
                            v.rtk = l.rtk;
                        }
                        v.erro = None;
                    }
                    Err(e) => v.erro = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Relê logo depois de lançar uma ação (o `setTimeout(refresh)` do web).
    fn reler_em(cx: &mut App, alvo: gpui::WeakEntity<Self>, espera: Duration) {
        cx.spawn(async move |cx| {
            cx.background_executor().timer(espera).await;
            let _ = alvo.update(cx, |v, cx| v.recarregar(cx));
        })
        .detach();
    }

    fn acoes(&self, cx: &mut Context<Self>) -> AnyElement {
        let atualizando = self
            .usage
            .as_ref()
            .and_then(|u| u["refreshing"].as_bool())
            .unwrap_or(false);
        let (a1, a2) = (cx.entity().downgrade(), cx.entity().downgrade());
        div()
            .flex()
            .flex_wrap()
            .gap(px(8.0))
            .child(
                Button::new("consumo-recalcular", "Recalcular")
                    .size(ButtonSize::Xs)
                    .icon(IconName::RefreshCw)
                    .loading(atualizando)
                    .on_click(move |_, _, cx| {
                        let a = a1.clone();
                        casca::lancar_com(Pedido::new("usage").op("refresh"), cx, move |_, cx| {
                            Self::reler_em(cx, a, Duration::from_secs(2));
                        });
                    }),
            )
            .child(
                Button::new("consumo-baseline", "Gravar linha de base")
                    .kind(ButtonKind::Ghost)
                    .size(ButtonSize::Xs)
                    .icon(IconName::Flag)
                    .on_click(move |_, _, cx| {
                        let a = a2.clone();
                        let p = Pedido::new("usage").op("baseline").confirmar(
                            Confirmacao::new("Gravar a janela atual como linha de base?")
                                .detalhe("As próximas comparações usam estes números.")
                                .rotulo("Gravar"),
                        );
                        casca::lancar_com(p, cx, move |_, cx| {
                            Self::reler_em(cx, a, Duration::from_secs(2));
                        });
                    }),
            )
            .into_any_element()
    }

    fn extras(&self, p: &Palette, dias: u32) -> Vec<AnyElement> {
        let mut out = Vec::new();
        if let Some(c) = &self.cartoes {
            if let Some(a) = &c.acompanhamento {
                let (resumo, linhas) = cartoes::acompanhamento(a, dias);
                out.push(
                    Card::new()
                        .title("Orquestrador: acompanhamento × decisão")
                        .meta(resumo)
                        .description("Acompanhamento é o despertar de wait/watch, a leitura de pane e agent list/status, sem escrita nem decisão. Cada despertar relê o contexto inteiro.")
                        .child(tabela(
                            p,
                            &["Grupo", "Turnos", "% dos turnos", "Contexto médio (tokens)", "Custo (US$)"],
                            linhas.into_iter(),
                        ))
                        .into_any_element(),
                );
            }
            if let Some(f) = &c.contexto_fixo {
                out.push(fixo_el(p, &cartoes::fixo(f, dias)).into_any_element());
            }
        }
        if let Some(r) = self.rtk.as_ref().and_then(cartoes::rtk) {
            out.push(rtk_el(p, &r).into_any_element());
        }
        if let Some((desc, planos)) = self.plano.as_ref().and_then(cartoes::estimado) {
            out.push(
                crate::tours::ancora("usage-estimado", estimado_el(p, &desc, &planos))
                    .into_any_element(),
            );
        }
        if let Some(r) = self
            .cartoes
            .as_ref()
            .and_then(|c| c.reaproveitamento.as_ref())
        {
            out.push(
                Card::new()
                    .title("Sessões reaproveitadas × novas")
                    .meta("reaproveitada: mais de uma fase na sessão do agente, ou ela seguiu depois do DONE")
                    .child(tabela(
                        p,
                        &["Sessão", "Unidades", "Sessões", "Turnos", "Custo (US$)"],
                        cartoes::reaproveitamento(r).into_iter(),
                    ))
                    .into_any_element(),
            );
        }
        out
    }
}

fn fixo_el(p: &Palette, f: &FixoVm) -> Card {
    let numeros = f.numeros.iter().map(|(r, v, d)| {
        div()
            .flex_1()
            .min_w(px(120.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(texto_meta(p, *r))
            .child(div().text_size(px(size::DISPLAY)).child(v.clone()))
            .children(d.clone().map(|d| texto_meta(p, d)))
    });
    let dias = f.dias.iter().map(|(dia, mediana, frac)| {
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .text_size(px(size::META))
            .child(div().w(px(48.0)).text_color(p.muted_fg).child(dia.clone()))
            .child(
                div()
                    .flex_1()
                    .h(px(6.0))
                    .bg(p.border)
                    .child(div().h_full().w(relative(*frac)).bg(p.fg)),
            )
            .child(
                div()
                    .w(px(48.0))
                    .flex()
                    .justify_end()
                    .child(mediana.clone()),
            )
    });
    let grupos = f.grupos.iter().map(|g| {
        div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .pt(px(8.0))
            .border_t_1()
            .border_color(p.border)
            .child(
                div()
                    .flex()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family(FONT_MONO)
                            .child(SharedString::from(g.repo.clone())),
                    )
                    .child(g.valor.clone()),
            )
            .child(texto_meta(p, g.meta.clone()))
            .children(g.partes.clone().map(|t| texto_meta(p, t)))
    });
    Card::new()
        .title("Contexto fixo")
        .meta(f.resumo.clone())
        .description("Contexto da primeira resposta de cada sessão (entrada + leitura + escrita de cache): o piso que todo turno seguinte relê. As partes em disco são estimativa por tamanho de arquivo, não tokens medidos.")
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(div().flex().flex_wrap().gap(px(16.0)).children(numeros))
                .child(texto_meta(p, f.metodo.clone()))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(texto_meta(p, "Mediana por dia (da primeira resposta)"))
                        .children(dias),
                )
                .child(div().flex().flex_col().gap(px(8.0)).children(grupos)),
        )
}

fn rtk_el(p: &Palette, r: &RtkVm) -> Card {
    let mut corpo = div().flex().flex_col().gap(px(8.0));
    if r.linhas.is_empty() {
        corpo = corpo.child(texto_meta(
            p,
            "Nenhuma worktree de agente com filtro gerado e não confiado.",
        ));
    } else {
        corpo = corpo.child(
            div()
                .text_size(px(size::BODY))
                .text_color(p.muted_fg)
                .child("O rtk ignora o .rtk/filters.toml até o dono rodar rtk trust na pasta: a saída do build e dos testes chega inteira ao agente."),
        );
        for (cmd, estado) in &r.linhas {
            corpo = corpo.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .pt(px(6.0))
                    .border_t_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .font_family(FONT_MONO)
                            .text_size(px(size::META))
                            .child(SharedString::from(cmd.clone())),
                    )
                    .child(texto_meta(p, *estado)),
            );
        }
        if let Some(m) = &r.mais {
            corpo = corpo.child(texto_meta(p, m.clone()));
        }
    }
    Card::new()
        .title("Resumidores (rtk)")
        .meta(r.resumo.clone())
        .child(corpo)
}

/// A faixa p25–p75 (banda), a mediana (traço) e o real (marcador na cor do limiar).
fn faixa_el(p: &Palette, l: &cartoes::LinhaEstimado) -> AnyElement {
    let Some(g) = l.faixa else {
        return texto_meta(p, "sem estimativa").into_any_element();
    };
    let cor_real = match l.tom_real {
        crate::vm::Tom::Ruim => p.bad,
        crate::vm::Tom::Aviso => p.warn,
        _ => p.ok,
    };
    let mut barra = div()
        .relative()
        .h(px(16.0))
        .w_full()
        .min_w(px(112.0))
        .child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .top(px(8.0))
                .h(px(1.0))
                .bg(p.border_strong),
        )
        .child(
            div()
                .absolute()
                .top(px(4.0))
                .h(px(8.0))
                .left(relative(g.banda_inicio as f32))
                .w(relative(g.banda_largura.min(1.0) as f32))
                .bg(p.fg.opacity(0.2)),
        );
    if let Some(m) = g.mediana {
        barra = barra.child(
            div()
                .absolute()
                .top(px(2.0))
                .h(px(12.0))
                .w(px(1.0))
                .left(relative(m as f32))
                .bg(p.fg),
        );
    }
    if let Some(r) = g.real {
        barra = barra.child(
            div()
                .absolute()
                .top_0()
                .h(px(16.0))
                .w(px(4.0))
                .left(relative(r as f32))
                .bg(cor_real),
        );
    }
    barra.into_any_element()
}

fn estimado_el(p: &Palette, desc: &str, planos: &[PlanoVm]) -> Card {
    let celula = |t: String| {
        div()
            .w(px(120.0))
            .flex()
            .justify_end()
            .text_size(px(size::BODY))
            .child(t)
    };
    let blocos = planos.iter().map(|pl| {
        let mut topo = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .text_size(px(size::META))
            .child(div().text_color(p.fg).child(pl.registro.clone()))
            .child(
                div()
                    .font_family(FONT_MONO)
                    .text_color(p.muted_fg)
                    .child(pl.arquivo.clone()),
            );
        if pl.alterado {
            topo = topo.child(StatusBadge::new(
                "plano alterado após a aprovação",
                Tone::Warn,
            ));
        }
        let cabeca = div()
            .flex()
            .gap(px(12.0))
            .pb(px(6.0))
            .border_b_1()
            .border_color(p.border_strong)
            .child(texto_meta(p, "Unidade").flex_1())
            .child(texto_meta(p, "Faixa e real").w(px(200.0)))
            .child(
                texto_meta(p, "Estimado p25–p75")
                    .w(px(160.0))
                    .flex()
                    .justify_end(),
            )
            .child(texto_meta(p, "Real").w(px(120.0)).flex().justify_end())
            .child(texto_meta(p, "% do p75").w(px(200.0)).flex().justify_end());
        let linhas = pl.linhas.iter().enumerate().map(|(i, l)| {
            let mut nome = div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .text_size(px(size::BODY));
            if l.trabalhando {
                nome = nome.child(Dot::new(("unidade-viva", i), Tone::Busy).pulse(true));
            }
            nome = nome.child(l.unidade.clone());
            let mut pct = div()
                .w(px(200.0))
                .flex()
                .justify_end()
                .items_center()
                .gap(px(6.0))
                .text_size(px(size::BODY))
                .child(l.pct.clone());
            if let Some((rotulo, tom)) = l.selo {
                pct = pct.child(StatusBadge::new(rotulo, tone(tom)));
            }
            div()
                .flex()
                .items_center()
                .gap(px(12.0))
                .py(px(6.0))
                .border_b_1()
                .border_color(p.border)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(nome)
                        .children(l.detalhe.clone().map(|d| texto_meta(p, d))),
                )
                .child(div().w(px(200.0)).child(faixa_el(p, l)))
                .child(
                    celula(l.estimado.clone())
                        .w(px(160.0))
                        .text_color(p.muted_fg),
                )
                .child(celula(l.real.clone()))
                .child(pct)
        });
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(topo)
            .child(cabeca)
            .children(linhas)
    });
    Card::new()
        .title("Estimado × real")
        .meta("faixa provável (p25–p75) por unidade")
        .description(desc.to_owned())
        .child(div().flex().flex_col().gap(px(24.0)).children(blocos))
}

impl Render for ConsumoView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let alvo = cx.entity();
        let abrir: AoAbrir = Rc::new(move |d, _, cx| {
            alvo.update(cx, |v, cx| {
                v.detalhe = Some(d);
                cx.notify();
            });
        });
        let estado = match (&self.usage, &self.erro) {
            (None, Some(_)) => None,
            (u, _) => Some(Estado::de(u.as_ref(), &self.limites)),
        };
        let dias = self
            .usage
            .as_ref()
            .and_then(|u| u["data"]["days"].as_f64())
            .map_or(7, |d| d as u32);
        let corpo = match estado {
            Some(e) => {
                let acoes = self.acoes(cx);
                tela(&e, DESCRICAO, abrir, Some(acoes), self.extras(&p, dias), cx)
            }
            None => hades_ui::components::EmptyState::new("Consumo indisponível")
                .hint(self.erro.clone().unwrap_or_default())
                .fill()
                .into_any_element(),
        };
        let fechar = cx.entity();
        let sheet = self.detalhe.as_ref().map(|d| {
            detalhe_sheet(d, cx, move |_, cx| {
                fechar.update(cx, |v, cx| {
                    v.detalhe = None;
                    cx.notify();
                })
            })
        });
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .flex()
            .child(corpo)
            .children(sheet)
    }
}
