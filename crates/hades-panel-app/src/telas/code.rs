//! Tela Branch e PRs (`kit/panel/ui/pages/code.tsx`): o que entra na hades/local (só a base × base + PRs, com o
//! seletor de PRs), a trança, salvar e salvar e atualizar (`select`), desfazer, os documentos da branch, o fetch da
//! base e o diálogo Atualizar. Lê o `branch` da amostra e os jobs no executor de fundo a cada 5 s.

use std::collections::BTreeSet;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, AppContext, Context, Entity, IntoElement, ParentElement, Render, SharedString,
    Styled, Subscription, Window, div, px,
};
use hades_core::Env;
use hades_panel_core::vivo::Sistema;
use hades_panel_core::{amostra, jobs};
use hades_ui::components::{
    Button, ButtonKind, ButtonSize, Card, CopyButton, EmptyState, Fio, Page, PageHeader, Segmented,
    StatusBadge,
};
use hades_ui::icons::IconName;
use hades_ui::tokens::{FONT_MONO, size};
use hades_ui::{Palette, Tone, palette};

use super::code_vm::{
    Branch, DOCUMENTOS, Modo, REFAZ, Selecao, linha_commit, linha_de_estado, motivo_trava,
    pedido_fetch, resumo_local, tranca,
};
use super::dialogos::{self, Dialogo};
use super::fundo::em_fundo;
use super::seletor_prs::{self, SeletorPrs};
use super::seletor_prs_vm::ago;
use super::ui::{linha_de_estado as linha_el, texto_meta};
use super::visao_geral_vm::ocupado;
use super::{panel_env, recarga_periodica};
use crate::casca;
use crate::tours::{self, Ancorar, ancora};
use crate::vm::Tarefa;

pub struct CodeView {
    env: Env,
    branch: Option<Branch>,
    erro: Option<String>,
    ocupado: bool,
    agora_s: f64,
    sel: Option<Selecao>,
    seletor: Entity<SeletorPrs>,
    _sub: Subscription,
    tarefa: Tarefa,
}

impl CodeView {
    pub fn new(env: Env, cx: &mut Context<Self>) -> Self {
        let seletor = cx.new(|cx| SeletorPrs::new(env.clone(), cx));
        let sub = cx.subscribe(
            &seletor,
            |v: &mut Self, s, _: &seletor_prs::EventoSeletor, cx| {
                v.do_seletor(&s, cx);
            },
        );
        let mut v = Self {
            env,
            branch: None,
            erro: None,
            ocupado: false,
            agora_s: 0.0,
            sel: None,
            seletor,
            _sub: sub,
            tarefa: Tarefa::default(),
        };
        v.recarregar(cx);
        recarga_periodica(cx, Self::recarregar);
        v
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
                    let s = amostra::snapshot(&e);
                    let j = jobs::listar(&e, &Sistema, jobs::LISTA_PADRAO);
                    (s, j)
                })
            },
            move |v, r, cx| {
                if !v.tarefa.concluir(g) {
                    return;
                }
                match r {
                    Ok((s, j)) => {
                        v.agora_s = s["t"].as_f64().unwrap_or(0.0);
                        v.ocupado = ocupado(&s, &j);
                        let b = Branch::de(&s["branch"]);
                        match v.sel.as_mut() {
                            Some(sel) => sel.acompanhar(&b),
                            None => v.sel = Some(Selecao::de(&b)),
                        }
                        v.seletor.update(cx, |x, cx| {
                            x.definir_marcas(b.aplicadas(), b.no_conjunto(), cx)
                        });
                        v.branch = Some(b);
                        v.erro = None;
                        v.empurrar(cx);
                    }
                    Err(e) => v.erro = Some(e),
                }
                cx.notify();
            },
        );
    }

    /// Leva a seleção ao seletor quando o dono não mexeu.
    fn empurrar(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = &self.sel {
            let alvo: BTreeSet<u64> = s.sel.clone();
            self.seletor.update(cx, |x, cx| x.definir_selecao(alvo, cx));
        }
    }

    fn do_seletor(&mut self, s: &Entity<SeletorPrs>, cx: &mut Context<Self>) {
        let (marcadas, titulos): (BTreeSet<u64>, Vec<(u64, String)>) = {
            let x = s.read(cx);
            let m: BTreeSet<u64> = x.selecionadas().into_iter().collect();
            let t = x
                .visiveis()
                .into_iter()
                .chain(m.iter().copied())
                .filter_map(|n| x.titulo(n).map(|t| (n, t.to_owned())))
                .collect();
            (m, t)
        };
        if let Some(sel) = self.sel.as_mut() {
            sel.vistos.extend(titulos);
            if sel.sel != marcadas {
                sel.sel = marcadas;
                sel.alterada = true;
            }
        }
        cx.notify();
    }

    fn desfazer(&mut self, cx: &mut Context<Self>) {
        if let (Some(s), Some(b)) = (self.sel.as_mut(), &self.branch) {
            s.desfazer(b);
        }
        self.empurrar(cx);
        cx.notify();
    }

    fn salvar(&mut self, aplicar: bool, cx: &mut Context<Self>) {
        let (Some(s), Some(b)) = (&self.sel, &self.branch) else {
            return;
        };
        let alvo = cx.entity().downgrade();
        casca::lancar_com(s.pedido(b, aplicar), cx, move |r, cx| {
            if matches!(r, Some(crate::acoes::Resultado::Lancada { .. })) {
                let _ = alvo.update(cx, |v, cx| {
                    if let Some(s) = v.sel.as_mut() {
                        s.alterada = false;
                    }
                    cx.notify();
                });
            }
        });
    }

    fn base(&self, p: &Palette, b: &Branch) -> Card {
        let fetch = Button::new("code-fetch", "Fetch da base")
            .kind(ButtonKind::Secondary)
            .size(ButtonSize::Xs)
            .icon(IconName::Download)
            .when(self.ocupado, |b| b.disabled("Ciclo em curso"))
            .on_click(|_, _, cx| casca::lancar(pedido_fetch(), cx));
        let mut corpo = div().flex().flex_col().gap(px(12.0));
        corpo = match (&b.base_sha, b.sha_curto()) {
            (Some(sha), Some(curto)) => corpo.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.0))
                            .text_size(px(size::META))
                            .text_color(p.muted_fg)
                            .child(div().font_family(FONT_MONO).child(b.base.clone()))
                            .child(div().font_family(FONT_MONO).text_color(p.fg).child(curto))
                            .child(
                                CopyButton::new("code-sha", sha.clone())
                                    .label("Copiar SHA da base")
                                    .icon_only(),
                            )
                            .children(b.base_data.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(size::BODY))
                            .child(b.base_assunto.clone()),
                    ),
            ),
            _ => corpo.child(
                EmptyState::new(format!("{} não encontrada.", b.base)).hint("Rode o Fetch."),
            ),
        };
        match b.novos {
            Some(0) => {
                corpo = corpo.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .pt(px(12.0))
                        .border_t_1()
                        .border_color(p.border)
                        .text_size(px(size::BODY))
                        .text_color(p.muted_fg)
                        .child(StatusBadge::new("em dia", Tone::Ok))
                        .child(format!("com a {}", b.nome_base)),
                );
            }
            Some(k) => {
                let atualizar =
                    (!b.cabecas_mudaram).then(|| self.botao_atualizar("code-atualizar-base"));
                corpo = corpo.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(12.0))
                        .pt(px(12.0))
                        .border_t_1()
                        .border_color(p.border)
                        .text_size(px(size::BODY))
                        .child(StatusBadge::new("atrás", Tone::Warn))
                        .child(div().flex_1().child(format!(
                            "{k} {} na {} que a hades/local ainda não tem.",
                            if k == 1 { "commit" } else { "commits" },
                            b.nome_base
                        )))
                        .children(atualizar),
                );
            }
            None => {}
        }
        Card::new()
            .title(format!("Base: {}", b.nome_base))
            .meta(format!(
                "último fetch {}",
                b.buscado_em
                    .map_or("nunca".into(), |t| ago(Some(self.agora_s - t)))
            ))
            .action(fetch)
            .child(corpo)
    }

    fn botao_atualizar(&self, id: &'static str) -> Button {
        Button::new(id, "Atualizar")
            .kind(ButtonKind::Secondary)
            .size(ButtonSize::Xs)
            .icon(IconName::RefreshCw)
            .when(self.ocupado, |b| b.disabled("Ciclo em curso"))
            .on_click(|_, _, cx| dialogos::abrir(Dialogo::Atualizar, cx))
    }

    fn selecao_card(&self, b: &Branch, s: &Selecao, cx: &mut Context<Self>) -> Card {
        let ent = cx.entity();
        let modos = Segmented::new(
            "code-modo",
            vec![
                SharedString::from(format!("Só {}", b.nome_base)),
                SharedString::from(format!("{} + PRs", b.nome_base)),
            ],
        )
        .selected(if s.modo == Modo::SoBase { 0 } else { 1 })
        .on_select(move |i, _, cx| {
            ent.update(cx, |v, cx| {
                if let Some(s) = v.sel.as_mut() {
                    s.trocar_modo(if i == 0 { Modo::SoBase } else { Modo::ComPrs });
                }
                cx.notify();
            })
        });
        let corpo: AnyElement = if s.modo == Modo::SoBase {
            EmptyState::new(format!("{} pura.", b.nome_base))
                .hint("Sem PRs por cima.")
                .into_any_element()
        } else {
            self.seletor.clone().into_any_element()
        };
        Card::new()
            .title("O que entra na branch")
            .action(modos)
            .child(corpo)
    }

    fn local_card(&self, p: &Palette, b: &Branch, s: &Selecao, cx: &mut Context<Self>) -> Card {
        let mut acoes = div().flex().items_center().gap(px(4.0));
        if s.alterada {
            let ent = cx.entity();
            acoes = acoes.child(
                Button::new("code-desfazer", "Desfazer")
                    .kind(ButtonKind::Ghost)
                    .size(ButtonSize::Xs)
                    .icon(IconName::Undo2)
                    .on_click(move |_, _, cx| ent.update(cx, |v, cx| v.desfazer(cx))),
            );
        }
        let fios = tranca(b, s);
        let mut lista = div().ancora_tour("code-tranca").flex().flex_col();
        for (i, f) in fios.into_iter().enumerate() {
            let alternar = f.numero.map(|n| {
                let ent = cx.entity();
                let parado = f.estado == hades_ui::components::FioState::Parado;
                Button::new(("code-fio", i), if parado { "Manter" } else { "Tirar" })
                    .kind(ButtonKind::Ghost)
                    .size(ButtonSize::Xs)
                    .icon(if parado { IconName::Undo2 } else { IconName::X })
                    .on_click(move |_, _, cx| {
                        ent.update(cx, |v, cx| {
                            v.seletor.update(cx, |x, cx| x.alternar(n, cx));
                        })
                    })
            });
            let parado = f.estado == hades_ui::components::FioState::Parado;
            lista = lista.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .py(px(6.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .text_size(px(size::BODY))
                            .child(
                                div()
                                    .font_family(FONT_MONO)
                                    .text_color(if parado { p.muted_fg } else { p.fg })
                                    .when(parado, |d| d.line_through())
                                    .child(f.rotulo),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(p.muted_fg)
                                    .child(f.titulo),
                            )
                            .child(
                                div()
                                    .text_size(px(size::META))
                                    .text_color(
                                        if f.estado == hades_ui::components::FioState::Medido {
                                            p.muted_fg
                                        } else {
                                            p.fg
                                        },
                                    )
                                    .child(f.nota),
                            )
                            .children(alternar),
                    )
                    .child(Fio::new(("code-fio-linha", i), f.estado)),
            );
        }
        let commit = div()
            .flex()
            .flex_wrap()
            .gap(px(8.0))
            .text_size(px(size::BODY))
            .child(div().flex().gap(px(4.0)).child("commit atual").child(
                div().font_family(FONT_MONO).child(if b.sha.is_empty() {
                    "sem commit".to_owned()
                } else {
                    b.sha.chars().take(10).collect()
                }),
            ))
            .children(linha_commit(b).into_iter().map(|(t, ruim)| {
                div()
                    .text_color(if ruim { p.warn } else { p.muted_fg })
                    .child(format!("· {t}"))
            }));
        let mut corpo = div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(lista)
            .child(commit);
        if b.cabecas_mudaram {
            corpo = corpo.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .text_size(px(size::BODY))
                    .child(hades_ui::components::Dot::new("code-cabecas", Tone::Warn))
                    .child(
                        div()
                            .flex_1()
                            .child("As PRs mudaram no GitHub desde o último build."),
                    )
                    .child(self.botao_atualizar("code-atualizar-prs")),
            );
        }
        let fichas = b.fichas();
        if s.modo == Modo::ComPrs && !fichas.is_empty() {
            corpo = corpo.child(texto_meta(
                p,
                format!(
                    "O prs.list também tem {}. Salvar troca por PRs marcadas: o que é dinâmico (como @me, que puxa toda PR nova sua) vira lista fixa, e PRs novas deixam de entrar sozinhas.",
                    fichas.join(" ")
                ),
            ));
        }
        let trava = motivo_trava(self.ocupado, s, b);
        let (e1, e2) = (cx.entity(), cx.entity());
        let mut salvar_atualizar = Button::new("code-salvar-atualizar", "Salvar e atualizar")
            .primary()
            .icon(IconName::RefreshCw)
            .on_click(move |_, _, cx| e1.update(cx, |v, cx| v.salvar(true, cx)));
        let mut salvar = Button::new("code-salvar", "Salvar")
            .kind(ButtonKind::Secondary)
            .icon(IconName::Save)
            .on_click(move |_, _, cx| e2.update(cx, |v, cx| v.salvar(false, cx)));
        if let Some(t) = &trava {
            salvar_atualizar = salvar_atualizar.disabled(t.clone());
            salvar = salvar.disabled(t.clone());
        }
        corpo = corpo.child(
            div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .pt(px(16.0))
                .border_t_1()
                .border_color(p.border)
                .child(
                    div()
                        .ancora_tour("code-salvar")
                        .flex()
                        .gap(px(8.0))
                        .child(salvar_atualizar)
                        .child(salvar),
                )
                .child(texto_meta(p, trava.unwrap_or_else(|| REFAZ.to_owned()))),
        );
        let docs =
            div()
                .flex()
                .flex_wrap()
                .gap(px(4.0))
                .children(DOCUMENTOS.iter().enumerate().map(|(i, (rotulo, src, _))| {
                    let (src, rotulo) = (*src, *rotulo);
                    Button::new(("code-doc", i), rotulo)
                        .kind(ButtonKind::Ghost)
                        .size(ButtonSize::Xs)
                        .icon(IconName::FileText)
                        .on_click(move |_, _, cx| casca::abrir_log(src, rotulo, cx))
                }));
        Card::new()
            .title("hades/local")
            .meta(resumo_local(b, s))
            .action(acoes)
            .child(
                corpo.child(
                    div()
                        .ancora_tour("code-documentos")
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(texto_meta(p, "Documentos da branch"))
                        .child(docs),
                ),
            )
    }
}

impl Render for CodeView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let cabeca = ancora(
            "tour-code",
            PageHeader::new("Branch e PRs")
                .description("A base do hades/local, as PRs incluídas e os conflitos do rebuild")
                .action(tours::botao("code", cx)),
        );
        let (Some(b), Some(s)) = (self.branch.clone(), self.sel.clone()) else {
            let vazio = match &self.erro {
                Some(e) => EmptyState::new("Sem leitura da branch").hint(e.clone()),
                None => EmptyState::new("Lendo a branch…"),
            };
            return Page::new("code").child(cabeca).child(vazio.fill());
        };
        let (principal, resto) = linha_de_estado(&b, &s);
        Page::new("code")
            .child(cabeca)
            .child(linha_el(&p, &principal, &resto))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_start()
                    .gap(px(24.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(420.0))
                            .child(ancora("code-selecao", self.selecao_card(&b, &s, cx))),
                    )
                    .child(
                        div()
                            .w(px(440.0))
                            .flex()
                            .flex_col()
                            .gap(px(24.0))
                            .child(ancora("code-local", self.local_card(&p, &b, &s, cx)))
                            .child(ancora("code-base", self.base(&p, &b))),
                    ),
            )
    }
}
