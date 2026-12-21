//! Tela Revisões (`kit/panel/ui/pages/reviews.tsx`): as PRs (seletor com Marcar todas e Limpar) e o formulário
//! "Como revisar" no topo, lançando uma ação `review` por PR depois de uma confirmação só; em curso (com "Ver a
//! execução"), loop de revisão (com "Parar o loop") e histórico. O relatório abre num `Sheet`.

use gpui::{
    AnyElement, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, Window, div, px,
};
use hades_core::Env;
use hades_panel_core::leitura::worktree;
use hades_panel_core::revisoes;
use hades_panel_core::vivo::Sistema;
use hades_ui::components::{
    Button, ButtonKind, ButtonSize, Card, EmptyState, Fio, Page, PageHeader, Segmented,
    StatusBadge, Switch,
};
use hades_ui::icons::IconName;
use hades_ui::tokens::{FONT_MONO, size};
use hades_ui::{Palette, palette};

use super::fundo::{self, em_fundo};
use super::revisoes_vm::{
    COMANDOS, ESFORCOS, Formulario, Loop, MODELOS, Resultado, Revisao, Revisoes, aviso_lote,
    linha_selecao, resumo_lote,
};
use super::seletor_prs::{self, SeletorPrs};
use super::{Arquivo, arquivo_sheet, panel_env, recarga_periodica, tone};
use crate::casca::{self, ComandoPagina};
use crate::casca_vm::Aviso;
use crate::confirmacao::Confirmacao;
use crate::tours::{self, Ancorar, ancora};
use crate::vm::{Tarefa, Tom, plural};

const DESCRICAO: &str = "Revisões sobre PRs escolhidas; histórico das últimas 20";

pub struct RevisoesView {
    env: Env,
    dados: Option<Result<Revisoes, String>>,
    tarefa: Tarefa,
    detalhe: Option<Arquivo>,
    seletor: Entity<SeletorPrs>,
    _sub: Subscription,
    /// O formulário; `None` até a primeira leitura trazer os padrões.
    form: Option<Formulario>,
    lancando: bool,
}

impl RevisoesView {
    pub fn new(env: Env, cx: &mut Context<Self>) -> Self {
        let (seletor, _sub) = seletor_prs::criar(env.clone(), cx);
        let mut v = Self {
            env,
            dados: None,
            tarefa: Tarefa::default(),
            detalhe: None,
            seletor,
            _sub,
            form: None,
            lancando: false,
        };
        v.recarregar(cx);
        recarga_periodica(cx, Self::recarregar);
        let alvo = cx.entity().downgrade();
        casca::registrar_comandos(
            "reviews",
            vec![
                ComandoPagina::new(
                    "parar-loop",
                    "Revisões",
                    "Parar o loop de revisão",
                    IconName::CircleStop,
                    move |_, cx| {
                        if let Some(a) = alvo.upgrade() {
                            a.update(cx, |v, cx| v.parar_loop(cx));
                        }
                    },
                )
                .descricao("hades review loop stop"),
            ],
            cx,
        );
        v
    }

    fn rodando(&self) -> usize {
        match &self.dados {
            Some(Ok(r)) => r.em_curso.len(),
            _ => 0,
        }
    }

    fn max_paralelo(&self) -> usize {
        match &self.dados {
            Some(Ok(r)) => r.max_paralelo,
            _ => 0,
        }
    }

    /// Uma confirmação para o lote e uma ação `review` por PR (`launch`, `reviews.tsx:263-276`).
    fn lancar(&mut self, cx: &mut Context<Self>) {
        let Some(f) = self.form.clone() else {
            return;
        };
        let nums = seletor_prs::selecao(&self.seletor, cx);
        if nums.is_empty() || self.lancando || recusa_previa(cx) {
            return;
        }
        let lote = resumo_lote(nums.len(), self.max_paralelo(), self.rodando());
        let (titulo, detalhe) = f.confirmacao(&nums, lote.as_deref());
        let c = Confirmacao::new(titulo)
            .detalhe(detalhe)
            .rotulo(if f.publicar {
                "Revisar e publicar"
            } else {
                "Revisar"
            });
        let alvo = cx.entity().downgrade();
        casca::confirmar(
            c,
            move |_, cx| {
                let Some(a) = alvo.upgrade() else {
                    return;
                };
                a.update(cx, |v, cx| {
                    v.lancando = true;
                    cx.notify();
                    let pedidos = nums
                        .iter()
                        .map(|n| (format!("#{n}"), f.pedido(*n)))
                        .collect();
                    fundo::lancar_lote(pedidos, cx, move |v, ok, _, cx| {
                        v.lancando = false;
                        if ok > 0 {
                            let (t, d) = aviso_lote(ok, lote.as_deref());
                            casca::avisar(Aviso::new(Tom::Ocupado, t).detalhe(d), cx);
                            v.seletor.update(cx, |s, cx| s.limpar(cx));
                        }
                        v.recarregar(cx);
                        cx.notify();
                    });
                });
            },
            cx,
        );
    }

    /// "Parar o loop": `hades review loop stop` no worktree do ambiente.
    fn parar_loop(&mut self, cx: &mut Context<Self>) {
        if recusa_previa(cx) {
            return;
        }
        let env = self.env.clone();
        let c = Confirmacao::new("Parar o loop de revisão?")
            .detalhe("O loop encerra ao acordar; a revisão em curso termina antes.")
            .rotulo("Parar o loop")
            .perigo();
        let alvo = cx.entity().downgrade();
        casca::confirmar(
            c,
            move |_, cx| {
                let Some(a) = alvo.upgrade() else {
                    return;
                };
                a.update(cx, |_, cx| {
                    em_fundo(
                        cx,
                        move || {
                            let wt = panel_env(env).map(|e| worktree(&e))?;
                            let w = wt.to_string_lossy().into_owned();
                            fundo::hades(&["review", "loop", "stop", "--wt", &w], Some(wt))
                        },
                        |v, r, cx| {
                            let a = match r {
                                Ok(t) => Aviso::new(Tom::Ok, "Loop de revisão").detalhe(t),
                                Err(e) => Aviso::new(Tom::Ruim, "Não foi possível parar o loop")
                                    .detalhe(e),
                            };
                            casca::avisar(a, cx);
                            v.recarregar(cx);
                        },
                    );
                });
            },
            cx,
        );
    }

    fn recarregar(&mut self, cx: &mut Context<Self>) {
        let Some(g) = self.tarefa.iniciar() else {
            return;
        };
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    panel_env(env).map(|e| {
                        Revisoes::de(
                            &revisoes::reviews(&e, &Sistema),
                            &revisoes::reviews_loop(&e, &Sistema),
                        )
                    })
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.tarefa.concluir(g) {
                    if let (None, Ok(x)) = (&v.form, &r) {
                        v.form = Some(x.padrao.clone());
                    }
                    v.dados = Some(r);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn abrir(&mut self, id: String, titulo: String, cx: &mut Context<Self>) {
        self.detalhe = Some(Arquivo::lendo(titulo));
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    panel_env(env)
                        .and_then(|e| revisoes::review_report(&e, &id).map_err(|e| e.message))
                })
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

    fn historico(&self, r: &Revisao, i: usize, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let mut topo = div().flex().items_baseline().gap(px(12.0)).child(
            div()
                .font_family(FONT_MONO)
                .child(SharedString::from(r.pr.clone())),
        );
        if let Some(t) = &r.titulo {
            topo = topo.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(SharedString::from(t.clone())),
            );
        }
        if let Some(a) = &r.autor {
            topo = topo.child(meta(&p, a.clone(), None));
        }
        topo = topo.child(div().ml_auto().child(meta(&p, r.comecou.clone(), None)));
        let resultado = match &r.resultado {
            Resultado::Falhou(e) => div()
                .flex()
                .gap(px(8.0))
                .items_center()
                .child(StatusBadge::new("Falhou", tone(Tom::Ruim)))
                .children(e.clone().map(|e| meta(&p, e, None))),
            Resultado::Interrompida => {
                div().child(StatusBadge::new("Interrompida", tone(Tom::Parado)))
            }
            Resultado::Veredito {
                rotulo,
                tom,
                contagens,
            } => div()
                .flex()
                .gap(px(8.0))
                .items_center()
                .child(StatusBadge::new(*rotulo, tone(*tom)))
                .children(contagens.clone().map(|c| meta(&p, format!("· {c}"), None))),
        };
        let mut linha_meta = vec![r.como.clone(), r.publicacao.0.to_owned()];
        linha_meta.extend(r.meta.iter().cloned());
        let mut acoes = div().flex().gap(px(4.0));
        if r.relatorio {
            let ent = cx.entity();
            let (id, titulo) = (r.id.clone(), format!("Relatório de {} · {}", r.pr, r.como));
            acoes = acoes.child(
                Button::new(("relatorio", i), "Relatório")
                    .kind(ButtonKind::Ghost)
                    .size(ButtonSize::Xs)
                    .on_click(move |_, _, cx| {
                        let (id, titulo) = (id.clone(), titulo.clone());
                        ent.update(cx, |v, cx| v.abrir(id, titulo, cx));
                    }),
            );
        }
        if let Some(job) = r.job.clone() {
            acoes = acoes.child(
                Button::new(("execucao", i), "Execução")
                    .kind(ButtonKind::Ghost)
                    .size(ButtonSize::Xs)
                    .icon(IconName::SquareTerminal)
                    .on_click(move |_, _, cx| casca::abrir_job(job.clone(), cx)),
            );
        }
        if let Some(url) = r.url.clone() {
            acoes = acoes.child(
                Button::new(("github", i), "GitHub")
                    .kind(ButtonKind::Ghost)
                    .size(ButtonSize::Xs)
                    .icon(IconName::ExternalLink)
                    .on_click(move |_, _, cx| cx.open_url(&url)),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .py(px(12.0))
            .border_b_1()
            .border_color(p.border)
            .child(topo)
            .child(resultado)
            .child(meta(&p, linha_meta.join(" · "), r.publicacao.1))
            .child(acoes)
    }
}

/// Durante a prévia do tour as ações da página não saem: avisa e devolve `true`.
fn recusa_previa(cx: &mut gpui::App) -> bool {
    let ativa = tours::previa_ativa(cx);
    if ativa {
        casca::avisar(Aviso::new(Tom::Aviso, tours::RECUSA_PREVIA), cx);
    }
    ativa
}

fn meta(p: &Palette, s: impl Into<SharedString>, t: Option<Tom>) -> gpui::Div {
    let cor = match t {
        Some(Tom::Aviso) => p.warn,
        Some(Tom::Ruim) => p.bad,
        _ => p.muted_fg,
    };
    div()
        .text_size(px(size::META))
        .text_color(cor)
        .child(s.into())
}

fn em_curso(p: &Palette, lista: &[Revisao]) -> Card {
    let linhas = lista.iter().enumerate().map(|(i, r)| {
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .py(px(8.0))
            .child(
                div()
                    .flex()
                    .gap(px(12.0))
                    .child(
                        div()
                            .font_family(FONT_MONO)
                            .child(SharedString::from(r.pr.clone())),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(SharedString::from(
                                r.titulo.clone().unwrap_or_else(|| r.como.clone()),
                            )),
                    )
                    .child(meta(p, format!("começou {}", r.comecou), None)),
            )
            .child(Fio::new(("curso", i), r.fio))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child({
                        let fase = meta(
                            p,
                            format!("{} · {} · {}", r.fase, r.como, r.publicacao.0),
                            None,
                        )
                        .flex_1()
                        .min_w_0();
                        if i == 0 {
                            fase.ancora_tour("reviews-fase")
                        } else {
                            fase
                        }
                    })
                    .children(r.job.clone().map(|job| {
                        Button::new(("ver-execucao", i), "Ver a execução")
                            .kind(ButtonKind::Ghost)
                            .size(ButtonSize::Xs)
                            .icon(IconName::SquareTerminal)
                            .on_click(move |_, _, cx| casca::abrir_job(job.clone(), cx))
                    })),
            )
    });
    Card::new()
        .title("Em curso")
        .meta(plural(lista.len(), "sessão", "sessões"))
        .child(div().flex().flex_col().children(linhas))
}

fn loop_card(p: &Palette, l: &Loop, parar: Option<AnyElement>) -> Card {
    let rodadas = l.rodadas.iter().map(|r| {
        div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .py(px(6.0))
            .child(SharedString::from(r.titulo.clone()))
            .child(meta(p, r.resumo.clone(), None))
    });
    let mut c = Card::new()
        .title("Loop de revisão")
        .status(StatusBadge::new(
            SharedString::from(l.estado.clone()),
            tone(l.tom),
        ));
    if !l.detalhe.is_empty() {
        c = c.description(l.detalhe.clone());
    }
    if let Some(b) = parar {
        c = c.action(b);
    }
    c.child(div().flex().flex_col().children(rodadas))
}

/// Rótulo e grupo de um `Segmented`: o índice do valor atual.
fn indice<T>(itens: &[T], atual: &str, valor: impl Fn(&T) -> &str) -> usize {
    itens.iter().position(|i| valor(i) == atual).unwrap_or(0)
}

fn opcao(
    p: &Palette,
    rotulo: &'static str,
    controle: impl IntoElement,
    dica: Option<String>,
) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(size::LABEL))
                .text_color(p.muted_fg)
                .child(rotulo),
        )
        .child(controle)
        .children(dica.map(|d| meta(p, d, None)))
}

impl RevisoesView {
    fn card_prs(&self, cx: &mut Context<Self>) -> Card {
        let n = seletor_prs::selecao(&self.seletor, cx).len();
        let (s1, s2) = (self.seletor.clone(), self.seletor.clone());
        let visiveis = !self.seletor.read(cx).visiveis().is_empty();
        let marcar = Button::new("rev-marcar", "Marcar todas")
            .kind(ButtonKind::Ghost)
            .size(ButtonSize::Xs);
        let marcar = if visiveis {
            marcar.on_click(move |_, _, cx| s1.update(cx, |s, cx| s.marcar_todas(cx)))
        } else {
            marcar.disabled("Nenhuma PR na lista")
        };
        let limpar = Button::new("rev-limpar", "Limpar")
            .kind(ButtonKind::Ghost)
            .size(ButtonSize::Xs);
        let limpar = if n > 0 {
            limpar.on_click(move |_, _, cx| s2.update(cx, |s, cx| s.limpar(cx)))
        } else {
            limpar.disabled("Nada marcado")
        };
        let mut c = Card::new()
            .title("PRs")
            .action(div().flex().gap(px(8.0)).child(marcar).child(limpar));
        if n > 0 {
            c = c.meta(plural(n, "selecionada", "selecionadas"));
        }
        c.child(self.seletor.clone())
    }

    fn card_como(&self, f: &Formulario, cx: &mut Context<Self>) -> Card {
        let p = palette(cx);
        let nums = seletor_prs::selecao(&self.seletor, cx);
        let (max, rodando) = (self.max_paralelo(), self.rodando());
        let ent = cx.entity();
        let set = move |cx: &mut gpui::App, muda: Box<dyn FnOnce(&mut Formulario)>| {
            ent.update(cx, |v, cx| {
                if let Some(f) = v.form.as_mut() {
                    muda(f);
                }
                cx.notify();
            })
        };
        let (s1, s2, s3, s4) = (set.clone(), set.clone(), set.clone(), set);
        let cmd = Segmented::new("rev-cmd", COMANDOS.iter().map(|(_, r, _)| *r))
            .selected(indice(&COMANDOS, &f.cmd, |c| c.0))
            .on_select(move |i, _, cx| {
                s1(cx, Box::new(move |f| f.cmd = COMANDOS[i].0.into()));
            });
        let modelo = Segmented::new("rev-modelo", MODELOS.iter().map(|(_, r)| *r))
            .selected(indice(&MODELOS, &f.modelo, |m| m.0))
            .on_select(move |i, _, cx| {
                s2(cx, Box::new(move |f| f.modelo = MODELOS[i].0.into()));
            });
        let esforco = Segmented::new("rev-esforco", ESFORCOS.iter().map(|(_, r)| *r))
            .selected(indice(&ESFORCOS, &f.esforco, |e| e.0))
            .on_select(move |i, _, cx| {
                s3(cx, Box::new(move |f| f.esforco = ESFORCOS[i].0.into()));
            });
        let publicar = Switch::new("rev-publicar", f.publicar)
            .label("Publicar nas PRs")
            .on_change(move |on, _, cx| s4(cx, Box::new(move |f| f.publicar = on)));
        let ent = cx.entity();
        let rotulo = f.rotulo(nums.len());
        let botao = Button::new("rev-lancar", rotulo)
            .primary()
            .icon(if f.publicar {
                IconName::Send
            } else {
                IconName::ScanSearch
            })
            .loading(self.lancando);
        let botao = if nums.is_empty() {
            botao.disabled("Marque as PRs na lista")
        } else {
            botao.on_click(move |_, _, cx| ent.update(cx, |v, cx| v.lancar(cx)))
        };
        let mut sel = div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .text_size(px(size::BODY))
            .child(linha_selecao(&nums, max));
        if let Some(l) = resumo_lote(nums.len(), max, rodando) {
            sel = sel.child(meta(&p, l, None));
        }
        Card::new().title("Como revisar").child(
            div()
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(opcao(&p, "Comando", cmd, Some(f.dica_cmd().into())))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(24.0))
                        .child(opcao(
                            &p,
                            "Modelo",
                            modelo,
                            Some("Opus é mais profundo e mais caro; Sonnet, mais rápido.".into()),
                        ))
                        .child(opcao(
                            &p,
                            "Esforço",
                            esforco,
                            Some("Quanto mais alto, mais a sessão investiga e mais custa.".into()),
                        )),
                )
                .child(meta(
                    &p,
                    "Padrões em Configurações → Revisão de PR alheia.",
                    None,
                ))
                .child(opcao(
                    &p,
                    "Publicar nas PRs",
                    publicar,
                    Some(
                        "Um review por PR, só comentário, in-line. Desligado: o relatório fica só aqui."
                            .into(),
                    ),
                ))
                .child(sel)
                .child(botao),
        )
    }
}

impl Render for RevisoesView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let header = ancora(
            "tour-reviews",
            PageHeader::new("Revisões")
                .description(DESCRICAO)
                .action(tours::botao("reviews", cx)),
        );
        // a prévia do tour (dados de exemplo no formato de /api/reviews) no lugar da leitura, enquanto ele roda
        let previa = tours::previa("reviews", cx).map(|v| {
            let mut r = Revisoes::de(&v, &serde_json::Value::Null);
            // o exemplo do tour não traz maxParallel: vale o teto real (senão "até 0 em paralelo")
            if r.max_paralelo == 0 {
                r.max_paralelo = match &self.dados {
                    Some(Ok(real)) if real.max_paralelo > 0 => real.max_paralelo,
                    _ => 3,
                };
            }
            Ok(r)
        });
        let corpo: Vec<AnyElement> = match previa.or_else(|| self.dados.clone()) {
            None => vec![EmptyState::new("Lendo as revisões…").into_any_element()],
            Some(Err(e)) => vec![
                EmptyState::new("Sem dados do Hades")
                    .hint(e)
                    .into_any_element(),
            ],
            Some(Ok(r)) => {
                let mut out = vec![meta(&p, r.linha.clone(), None).into_any_element()];
                let como = Some(self.form.clone().unwrap_or_else(|| r.padrao.clone()))
                    .map(|f| self.card_como(&f, cx));
                out.push(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_start()
                        .gap(px(24.0))
                        .child(
                            div()
                                .ancora_tour("reviews-prs")
                                .flex_1()
                                .min_w(px(420.0))
                                .child(self.card_prs(cx)),
                        )
                        .children(como.map(|c| {
                            div()
                                .ancora_tour("reviews-como")
                                .w(px(360.0))
                                .flex_none()
                                .child(c)
                        }))
                        .into_any_element(),
                );
                if !r.em_curso.is_empty() {
                    out.push(ancora("reviews-curso", em_curso(&p, &r.em_curso)).into_any_element());
                }
                if let Some(l) = &r.loop_ {
                    let parar = (l.tom != Tom::Parado).then(|| {
                        let ent = cx.entity();
                        Button::new("rev-parar-loop", "Parar o loop")
                            .kind(ButtonKind::GhostDestructive)
                            .size(ButtonSize::Xs)
                            .icon(IconName::CircleStop)
                            .on_click(move |_, _, cx| ent.update(cx, |v, cx| v.parar_loop(cx)))
                            .into_any_element()
                    });
                    out.push(ancora("reviews-loop", loop_card(&p, l, parar)).into_any_element());
                }
                if r.historico.is_empty() {
                    out.push(
                        EmptyState::new("Nenhuma revisão ainda")
                            .hint("As revisões lançadas pelo painel ou pelo /hades aparecem aqui.")
                            .into_any_element(),
                    );
                } else {
                    let linhas: Vec<AnyElement> = r
                        .historico
                        .iter()
                        .enumerate()
                        .map(|(i, x)| {
                            let l = self.historico(x, i, cx);
                            if i == 0 {
                                ancora("reviews-linha", l).into_any_element()
                            } else {
                                l.into_any_element()
                            }
                        })
                        .collect();
                    out.push(
                        ancora(
                            "reviews-historico",
                            Card::new()
                                .title("Histórico")
                                .meta(plural(r.historico.len(), "revisão", "revisões"))
                                .child(div().flex().flex_col().children(linhas)),
                        )
                        .into_any_element(),
                    );
                }
                out
            }
        };
        let fechar = cx.entity();
        let sheet = self.detalhe.as_ref().map(|d| {
            arquivo_sheet(
                "rev-relatorio",
                d,
                "A sessão falhou ou não terminou.",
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
            .child(Page::new("revisoes").header(header).children(corpo))
            .children(sheet)
    }
}
