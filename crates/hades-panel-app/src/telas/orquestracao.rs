//! Tela Orquestração (`kit/panel/ui/pages/orchestration.tsx`): agentes do orquestrador, perguntas ao dono,
//! consolidações e decisões autônomas. Brief, perguntas, relatório e o terminal do agente (últimas 160 linhas) abrem
//! num `Sheet`; "Publicar" gera a página offline do plano aprovado pelo Minos e mostra o comando de publicação.

use gpui::{
    AnyElement, Context, IntoElement, ParentElement, Render, SharedString, Styled, Window, div, px,
};
use hades_core::Env;
use hades_panel_core::orquestracao;
use hades_panel_core::vivo::Sistema;
use hades_ui::components::{
    Button, ButtonKind, ButtonSize, Card, CopyButton, EmptyState, Fio, MetaList, Page, PageHeader,
    StatusBadge,
};
use hades_ui::icons::IconName;
use hades_ui::tokens::{FONT_MONO, size};
use hades_ui::{Palette, palette};

use super::fundo::em_fundo;
use super::orquestracao_vm::{
    Agente, Orquestracao, Publicacao, rotulo_arquivo, tem_terminal, terminal_md,
};
use super::{Arquivo, arquivo_sheet, panel_env, recarga_periodica, tone};
use crate::casca;
use crate::casca_vm::Aviso;
use crate::tours::{self, Ancorar, ancora};
use crate::vm::{Tarefa, Tom};

const DESCRICAO: &str =
    "Agentes do orquestrador, perguntas ao dono, relatórios e PRs de consolidação";

pub struct OrquestracaoView {
    env: Env,
    dados: Option<Result<Orquestracao, String>>,
    tarefa: Tarefa,
    detalhe: Option<Arquivo>,
    gerando: bool,
    publicacao: Option<Publicacao>,
}

impl OrquestracaoView {
    pub fn new(env: Env, cx: &mut Context<Self>) -> Self {
        let mut v = Self {
            env,
            dados: None,
            tarefa: Tarefa::default(),
            detalhe: None,
            gerando: false,
            publicacao: None,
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
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    panel_env(env).map(|e| Orquestracao::de(&orquestracao::snapshot(&e, &Sistema)))
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.tarefa.concluir(g) {
                    v.dados = Some(r);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn abrir(&mut self, nome: String, arquivo: String, cx: &mut Context<Self>) {
        self.detalhe = Some(Arquivo::lendo(format!(
            "{} · {nome}",
            rotulo_arquivo(&arquivo)
        )));
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    panel_env(env).and_then(|e| {
                        orquestracao::file(&e, &nome, &arquivo).map_err(|e| e.message)
                    })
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

    /// O terminal do agente (`GET /api/orchestration/terminal`): as últimas 160 linhas do pane, sem ANSI.
    fn terminal(&mut self, nome: String, cx: &mut Context<Self>) {
        self.detalhe = Some(Arquivo::lendo(format!("{nome} · terminal")));
        let env = self.env.clone();
        em_fundo(
            cx,
            move || {
                panel_env(env).and_then(|e| {
                    orquestracao::terminal(&e, &nome)
                        .map(|v| (String::from("últimas 160 linhas"), terminal_md(&v)))
                        .map_err(|e| e.message)
                })
            },
            |v, r, cx| {
                if let Some(d) = v.detalhe.as_mut() {
                    d.leitura = Some(r);
                    cx.notify();
                }
            },
        );
    }

    /// "Publicar" (`POST /api/orchestration/publish`): gera a página offline do plano aprovado.
    fn publicar(&mut self, cx: &mut Context<Self>) {
        if self.gerando {
            return;
        }
        if tours::previa_ativa(cx) {
            casca::avisar(Aviso::new(Tom::Aviso, tours::RECUSA_PREVIA), cx);
            return;
        }
        self.gerando = true;
        cx.notify();
        let env = self.env.clone();
        em_fundo(
            cx,
            move || panel_env(env).map(|e| orquestracao::publicar_pagina(&e)),
            |v, r, cx| {
                v.gerando = false;
                match r {
                    Ok(x) => v.publicacao = Some(Publicacao::de(&x)),
                    Err(e) => casca::avisar(
                        Aviso::new(Tom::Ruim, "Não foi possível gerar a página").detalhe(e),
                        cx,
                    ),
                }
                cx.notify();
            },
        );
    }

    fn card_publicar(&self, cx: &mut Context<Self>) -> Card {
        let p = palette(cx);
        let ent = cx.entity();
        let botao = Button::new(
            "orq-publicar",
            if self.gerando {
                "Gerando…"
            } else {
                "Publicar"
            },
        )
        .size(ButtonSize::Xs)
        .icon(IconName::Upload)
        .loading(self.gerando)
        .on_click(move |_, _, cx| ent.update(cx, |v, cx| v.publicar(cx)));
        let mut corpo = div().flex().flex_col().gap(px(10.0)).child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(12.0))
                .child(botao)
                .children(match &self.publicacao {
                    Some(Publicacao::Gerada { arquivo, .. }) => Some(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(FONT_MONO)
                            .text_size(px(size::META))
                            .child(SharedString::from(arquivo.clone())),
                    ),
                    _ => None,
                }),
        );
        match &self.publicacao {
            Some(Publicacao::Gerada { comando, .. }) => {
                corpo = corpo.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .font_family(FONT_MONO)
                                .text_size(px(size::META))
                                .child(SharedString::from(comando.clone())),
                        )
                        .child(
                            CopyButton::new("orq-copiar", comando.clone())
                                .label("Copiar o comando de publicação")
                                .icon_only(),
                        ),
                );
            }
            Some(Publicacao::Recusada { mensagem, motivos }) => {
                corpo = corpo.child(texto(&p, mensagem.clone(), Some(Tom::Ruim)));
                for m in motivos {
                    corpo =
                        corpo.child(texto(&p, m.clone(), Some(Tom::Parado)).font_family(FONT_MONO));
                }
            }
            None => {}
        }
        Card::new()
            .title("Acompanhamento publicável")
            .meta("página do plano aprovado, com agentes, PRs e consumo")
            .description(
                "Gera o arquivo offline aqui. Para publicar no Artifact, peça à sessão do Claude: ela usa o comando abaixo e o Minos guarda o link.",
            )
            .child(corpo)
    }

    fn agente(&self, a: &Agente, i: usize, cx: &mut Context<Self>) -> Card {
        let p = palette(cx);
        let mut meta = MetaList::new().mono("Worktree", a.worktree.clone());
        if !a.ramo.is_empty() {
            meta = meta.mono("Branch", a.ramo.clone());
        }
        let mut card = Card::new()
            .object()
            .title(a.nome.clone())
            .meta(
                [a.modo.as_str(), a.card.as_deref().unwrap_or("")]
                    .iter()
                    .filter(|s| !s.is_empty())
                    .copied()
                    .collect::<Vec<_>>()
                    .join(" · "),
            )
            .status(StatusBadge::new(a.rotulo.clone(), tone(a.tom)));
        if let Some(t) = &a.titulo {
            card = card.description(t.clone());
        }
        let mut corpo = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(Fio::new(("fio", i), a.fio))
            .child(meta);
        if let Some((linha, t)) = a.perguntas() {
            corpo = corpo.child(texto(&p, linha, Some(t)));
        }
        let botoes = a.arquivos.iter().enumerate().map(|(j, arq)| {
            let ent = cx.entity();
            let (nome, arquivo) = (a.nome.clone(), arq.clone());
            Button::new(("arq", i * 16 + j), rotulo_arquivo(arq).to_owned())
                .kind(ButtonKind::Ghost)
                .size(ButtonSize::Xs)
                .on_click(move |_, _, cx| {
                    let (nome, arquivo) = (nome.clone(), arquivo.clone());
                    ent.update(cx, |v, cx| v.abrir(nome, arquivo, cx));
                })
        });
        let terminal = tem_terminal(a).then(|| {
            let ent = cx.entity();
            let nome = a.nome.clone();
            Button::new(("terminal", i), "Terminal")
                .kind(ButtonKind::Ghost)
                .size(ButtonSize::Xs)
                .icon(IconName::SquareTerminal)
                .on_click(move |_, _, cx| {
                    let nome = nome.clone();
                    ent.update(cx, |v, cx| v.terminal(nome, cx));
                })
        });
        card.child(
            corpo.child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(4.0))
                    .children(botoes)
                    .children(terminal),
            ),
        )
    }

    fn pagina(&self, o: &Orquestracao, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let p = palette(cx);
        let mut out: Vec<AnyElement> = Vec::new();
        let tom_linha = (o.abertas > 0).then_some(Tom::Aviso);
        out.push(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(texto(&p, o.linha.clone(), tom_linha))
                .child(texto(
                    &p,
                    format!("{} · autonomia {}", o.resto.join(" · "), o.autonomia),
                    Some(Tom::Parado),
                ))
                .into_any_element(),
        );
        let perguntas = o.perguntas();
        if !perguntas.is_empty() {
            let linhas = perguntas.iter().map(|(a, q)| {
                div()
                    .flex()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_color(p.muted_fg)
                            .child(SharedString::from(a.to_string())),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(SharedString::from(q.to_string())),
                    )
            });
            out.push(
                ancora(
                    "orchestration-perguntas",
                    Card::new()
                        .title("Perguntas ao dono")
                        .meta(crate::vm::plural(perguntas.len(), "aberta", "abertas"))
                        .child(div().flex().flex_col().gap(px(8.0)).children(linhas)),
                )
                .into_any_element(),
            );
        }
        out.push(ancora("orchestration-publicar", self.card_publicar(cx)).into_any_element());
        if o.ativos.is_empty() {
            out.push(EmptyState::new("Nenhum agente ativo").into_any_element());
        } else {
            // o passo "orchestration-agente" aponta para o primeiro cartão, como o web
            let cards: Vec<AnyElement> = o
                .ativos
                .iter()
                .enumerate()
                .map(|(i, a)| {
                    let c = self.agente(a, i, cx);
                    if i == 0 {
                        ancora("orchestration-agente", c).into_any_element()
                    } else {
                        c.into_any_element()
                    }
                })
                .collect();
            out.push(
                div()
                    .ancora_tour("orchestration-agentes")
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .children(cards)
                    .into_any_element(),
            );
        }
        if !o.consolidacoes.is_empty() {
            let linhas = o.consolidacoes.iter().map(|c| {
                let mut l = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .font_family(hades_ui::tokens::FONT_MONO)
                            .child(SharedString::from(c.branch.clone())),
                    )
                    .child(texto(&p, c.membros.clone(), Some(Tom::Parado)));
                if let Some((s, t)) = c.selo {
                    l = l.child(StatusBadge::new(s, tone(t)));
                }
                l.child(texto(&p, c.conferida.clone(), Some(Tom::Parado)))
            });
            out.push(
                ancora(
                    "orchestration-consolidacoes",
                    Card::new()
                        .title("Consolidações")
                        .child(div().flex().flex_col().gap(px(8.0)).children(linhas)),
                )
                .into_any_element(),
            );
        }
        if !o.decisoes.is_empty() {
            let linhas = o.decisoes.iter().map(|d| {
                let mut l = div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(SharedString::from(d.pergunta.clone()))
                    .child(SharedString::from(d.escolha.clone()));
                if let Some(a) = &d.alternativas {
                    l = l.child(texto(&p, a.clone(), Some(Tom::Parado)));
                }
                l.child(texto(&p, d.meta.clone(), Some(Tom::Parado)))
            });
            out.push(
                ancora(
                    "orchestration-decisoes",
                    Card::new()
                        .title("Decisões autônomas")
                        .child(div().flex().flex_col().gap(px(12.0)).children(linhas)),
                )
                .into_any_element(),
            );
        }
        if !o.encerrados.is_empty() {
            let linhas = o.encerrados.iter().map(|a| {
                div()
                    .flex()
                    .gap(px(12.0))
                    .child(SharedString::from(a.nome.clone()))
                    .child(texto(
                        &p,
                        [a.ramo.as_str(), a.fim]
                            .iter()
                            .filter(|s| !s.is_empty())
                            .copied()
                            .collect::<Vec<_>>()
                            .join(" · "),
                        Some(Tom::Parado),
                    ))
            });
            out.push(
                ancora(
                    "orchestration-encerrados",
                    Card::new()
                        .title("Encerrados")
                        .meta(crate::vm::plural(o.encerrados.len(), "agente", "agentes"))
                        .child(div().flex().flex_col().gap(px(6.0)).children(linhas)),
                )
                .into_any_element(),
            );
        }
        out
    }
}

fn texto(p: &Palette, s: impl Into<SharedString>, t: Option<Tom>) -> gpui::Div {
    let cor = match t {
        Some(Tom::Aviso) => p.warn,
        Some(Tom::Ruim) => p.bad,
        Some(Tom::Parado) => p.muted_fg,
        _ => p.fg,
    };
    div()
        .text_size(px(size::META))
        .text_color(cor)
        .child(s.into())
}

impl Render for OrquestracaoView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let header = ancora(
            "tour-orchestration",
            PageHeader::new("Orquestração")
                .description(DESCRICAO)
                .action(tours::botao("orchestration", cx)),
        );
        // a prévia do tour (dados de exemplo no formato de /api/orchestration) no lugar da leitura, enquanto ele roda
        let previa = tours::previa("orchestration", cx).map(|mut v| {
            if let Some(o) = v.as_object_mut() {
                o.entry("available")
                    .or_insert(serde_json::Value::Bool(true));
            }
            Ok(Orquestracao::de(&v))
        });
        let corpo: Vec<AnyElement> = match previa.as_ref().or(self.dados.as_ref()) {
            None => vec![EmptyState::new("Lendo a orquestração…").into_any_element()],
            Some(Err(e)) => vec![EmptyState::new("Sem dados do Hades").hint(e.clone()).into_any_element()],
            Some(Ok(o)) if !o.disponivel => vec![
                EmptyState::new("Nenhuma orquestração neste projeto")
                    .hint("O orquestrador grava os agentes em LOCKS/orchestration; nada foi registrado ainda.")
                    .into_any_element(),
            ],
            Some(Ok(o)) => {
                let o = o.clone();
                self.pagina(&o, cx)
            }
        };
        let fechar = cx.entity();
        let sheet = self.detalhe.as_ref().map(|d| {
            arquivo_sheet(
                "orq-arquivo",
                d,
                "O agente ainda não escreveu este arquivo.",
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
            .child(Page::new("orquestracao").header(header).children(corpo))
            .children(sheet)
    }
}
