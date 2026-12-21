//! Tela Plugins (`kit/panel/ui/pages/plugins.tsx`): os pacotes da Hades com o liga/desliga, adicionar por URL (prévia,
//! depois instalar), atualizar (prévia, depois aplicar) e remover com o nome digitado. A regra é do `plugins.sh`; o que
//! muda roda como execução exclusiva (`gestao::plugin`), e a lista é relida quando a execução termina.

use std::time::Duration;

use gpui::{
    AnyElement, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled, Window,
    div, px,
};
use gpui_component::input::InputState;
use hades_core::Env;
use hades_panel_core::gestao::{self, Plugin};
use hades_panel_core::vivo::Sistema;
use hades_panel_core::{ambiente, jobs};
use hades_ui::components::{
    Button, ButtonKind, ButtonSize, Card, EmptyState, MarkdownView, Page, PageHeader, Sheet,
    StatusBadge, Switch, TextField,
};
use hades_ui::palette;
use hades_ui::tokens::{FONT_MONO, size};
use serde_json::Value;

use super::acoes_ui;
use super::plugins_vm::{Codigo, Lista, Pacote, PreviaAdicionar, PreviaAtualizar, Recusa};
use super::{panel_env, tone};
use crate::casca;
use crate::casca_vm::Aviso;
use crate::confirmacao::Confirmacao;
use crate::tours::{self, Ancorar, ancora};
use crate::vm::{Tarefa, Tom};

const DESCRICAO: &str = "Listar, adicionar, atualizar, ligar e desligar plugins";
/// Releitura do job lançado por esta página, até ele terminar.
const VIGIA: Duration = Duration::from_secs(3);

struct Leitura {
    lista: Lista,
    /// O título do job exclusivo rodando (`envBusy`).
    ocupado: Option<String>,
}

fn ler(env: Env) -> Result<Leitura, String> {
    let e = panel_env(env)?;
    let v = ambiente::plugins_list(&e)?;
    Ok(Leitura {
        lista: Lista::de(&v),
        ocupado: jobs::ocupado(&e, &Sistema),
    })
}

/// Durante a prévia do tour as ações da página não saem: avisa e devolve `true`.
fn recusa_previa(cx: &mut gpui::App) -> bool {
    let ativa = tours::previa_ativa(cx);
    if ativa {
        casca::avisar(Aviso::new(Tom::Aviso, tours::RECUSA_PREVIA), cx);
    }
    ativa
}

fn rodar(env: Env, p: &Plugin) -> Result<Value, Recusa> {
    let e = panel_env(env).map_err(|erro| Recusa {
        codigo: "plugins_error".into(),
        erro,
    })?;
    gestao::plugin(&e, &Sistema, p).map_err(|x| Recusa {
        codigo: x.code.unwrap_or("plugins_error").into(),
        erro: x.message,
    })
}

#[derive(Default)]
struct Adicionar {
    previa: Option<Result<PreviaAdicionar, Recusa>>,
    buscando: bool,
    aplicando: bool,
}

struct Atualizar {
    nome: String,
    previa: Option<Result<PreviaAtualizar, Recusa>>,
    aplicando: bool,
}

pub struct PluginsView {
    env: Env,
    dados: Option<Result<Leitura, String>>,
    tarefa: Tarefa,
    adicionar: Option<Adicionar>,
    atualizar: Option<Atualizar>,
    url: Option<Entity<InputState>>,
    /// Um liga/desliga ou remoção em voo.
    lancando: bool,
}

impl PluginsView {
    pub fn new(env: Env, cx: &mut Context<Self>) -> Self {
        let mut v = Self {
            env,
            dados: None,
            tarefa: Tarefa::default(),
            adicionar: None,
            atualizar: None,
            url: None,
            lancando: false,
        };
        v.recarregar(cx);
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
                .spawn(async move { ler(env) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.tarefa.concluir(g) {
                    // erro numa releitura mantém a última lista
                    if r.is_ok() || !matches!(v.dados, Some(Ok(_))) {
                        v.dados = Some(r);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn ocupado(&self) -> Option<String> {
        match &self.dados {
            Some(Ok(l)) => l.ocupado.clone(),
            _ => None,
        }
    }

    /// Avisa, abre o acompanhamento do job e relê a lista quando ele terminar (`launched` do web).
    fn lancado(&mut self, r: Result<Value, Recusa>, titulo: String, cx: &mut Context<Self>) {
        self.lancando = false;
        match r.map(|v| v["job"].as_str().map(str::to_owned)) {
            Ok(Some(job)) => {
                casca::avisar(
                    Aviso::new(Tom::Ocupado, "Execução iniciada")
                        .detalhe(titulo)
                        .job(job.clone()),
                    cx,
                );
                self.vigiar(job, cx);
                self.recarregar(cx);
            }
            Ok(None) => self.recarregar(cx),
            Err(e) => casca::avisar(
                Aviso::new(Tom::Ruim, "Não foi possível").detalhe(e.erro),
                cx,
            ),
        }
        cx.notify();
    }

    fn vigiar(&mut self, job: String, cx: &mut Context<Self>) {
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(VIGIA).await;
                let (env, id) = (env.clone(), job.clone());
                let estado = cx
                    .background_executor()
                    .spawn(async move {
                        panel_env(env).ok().and_then(|e| {
                            jobs::job(&e, &Sistema, &id)
                                .and_then(|j| j["state"].as_str().map(str::to_owned))
                        })
                    })
                    .await;
                if estado.as_deref() == Some("rodando") {
                    continue;
                }
                let _ = this.update(cx, |v, cx| {
                    if estado.as_deref() == Some("ok") {
                        casca::avisar(
                            Aviso::new(Tom::Ok, "Plugins atualizados").detalhe(
                                "Páginas e rotas novas do plugin valem no painel web depois de recarregar.",
                            ),
                            cx,
                        );
                    }
                    v.recarregar(cx);
                });
                break;
            }
        })
        .detach();
    }

    fn lancar(&mut self, p: Plugin, titulo: String, cx: &mut Context<Self>) {
        if recusa_previa(cx) {
            return;
        }
        self.lancando = true;
        cx.notify();
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { rodar(env, &p) })
                .await;
            let _ = this.update(cx, |v, cx| v.lancado(r, titulo, cx));
        })
        .detach();
    }

    fn alternar(&mut self, nome: String, ligar: bool, cx: &mut Context<Self>) {
        if recusa_previa(cx) {
            return;
        }
        let c = if ligar {
            Confirmacao::new(format!("Ligar {nome}?"))
                .detalhe(
                    "Reinstala o kit com o plugin (post-install.sh incluído) e reinicia o painel.",
                )
                .rotulo("Ligar")
        } else {
            Confirmacao::new(format!("Desligar {nome}?"))
                .detalhe("Tira o plugin da pasta de dados e reinicia o painel. Pacote e chaves ficam; reinstalar não religa.")
                .rotulo("Desligar")
                .perigo()
        };
        let ent = cx.entity().downgrade();
        casca::confirmar(
            c,
            move |_, cx| {
                let _ = ent.update(cx, |v, cx| {
                    let (p, t) = if ligar {
                        (Plugin::Ligar(nome.clone()), format!("Ligando {nome}"))
                    } else {
                        (Plugin::Desligar(nome.clone()), format!("Desligando {nome}"))
                    };
                    v.lancar(p, t, cx);
                });
            },
            cx,
        );
    }

    fn remover(&mut self, nome: String, cx: &mut Context<Self>) {
        if recusa_previa(cx) {
            return;
        }
        let c = Confirmacao::new(format!("Remover {nome}?"))
            .detalhe("Desliga o plugin (se for o ativo) e apaga o pacote. As configurações salvas ficam.\n\nPacote com mudança local ou commit não publicado é recusado.")
            .rotulo("Remover")
            .perigo()
            .digitar(nome.clone());
        let ent = cx.entity().downgrade();
        casca::confirmar(
            c,
            move |_, cx| {
                let _ = ent.update(cx, |v, cx| {
                    v.lancar(
                        Plugin::Remover {
                            nome: nome.clone(),
                            confirma: nome.clone(),
                        },
                        format!("Removendo {nome}"),
                        cx,
                    )
                });
            },
            cx,
        );
    }

    fn previa_adicionar(&mut self, cx: &mut Context<Self>) {
        let url = acoes_ui::valor(&self.url, cx).trim().to_owned();
        if url.is_empty() || recusa_previa(cx) {
            return;
        }
        let a = self.adicionar.get_or_insert_with(Adicionar::default);
        a.buscando = true;
        a.previa = None;
        cx.notify();
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { rodar(env, &Plugin::PreviaAdicionar(url)) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if let Some(a) = v.adicionar.as_mut() {
                    a.buscando = false;
                    a.previa = Some(r.map(|x| PreviaAdicionar::de(&x)));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn instalar(&mut self, cx: &mut Context<Self>) {
        let Some(a) = self.adicionar.as_mut() else {
            return;
        };
        let Some(Ok(p)) = &a.previa else {
            return;
        };
        let pedido = Plugin::Adicionar {
            id: p.id.clone(),
            commit: p.commit.clone(),
        };
        let titulo = format!("Adicionando {}", p.nome);
        a.aplicando = true;
        cx.notify();
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { rodar(env, &pedido) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if r.is_ok() {
                    v.adicionar = None;
                } else if let Some(a) = v.adicionar.as_mut() {
                    a.aplicando = false;
                }
                v.lancado(r, titulo, cx);
            });
        })
        .detach();
    }

    fn abrir_atualizar(&mut self, nome: String, cx: &mut Context<Self>) {
        if recusa_previa(cx) {
            return;
        }
        self.atualizar = Some(Atualizar {
            nome: nome.clone(),
            previa: None,
            aplicando: false,
        });
        cx.notify();
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let n = nome.clone();
            let r = cx
                .background_executor()
                .spawn(async move { rodar(env, &Plugin::PreviaAtualizar(n)) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if let Some(a) = v.atualizar.as_mut().filter(|a| a.nome == nome) {
                    a.previa = Some(r.map(|x| PreviaAtualizar::de(&x)));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn aplicar_atualizacao(&mut self, cx: &mut Context<Self>) {
        let Some(a) = self.atualizar.as_mut() else {
            return;
        };
        let Some(Ok(p)) = &a.previa else {
            return;
        };
        let pedido = Plugin::Atualizar {
            nome: a.nome.clone(),
            commit: p.alvo.clone(),
        };
        let titulo = format!("Atualizando {}", a.nome);
        a.aplicando = true;
        cx.notify();
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { rodar(env, &pedido) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if r.is_ok() {
                    v.atualizar = None;
                } else if let Some(a) = v.atualizar.as_mut() {
                    a.aplicando = false;
                }
                v.lancado(r, titulo, cx);
            });
        })
        .detach();
    }

    fn pacote(&self, i: usize, p: &Pacote, travado: bool, cx: &mut Context<Self>) -> AnyElement {
        let pal = palette(cx);
        let linha = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .py(px(12.0))
            .border_b_1()
            .border_color(pal.border);
        let nome = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_baseline()
            .gap(px(8.0))
            .child(
                div()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(p.nome.clone()),
            )
            .child(acoes_ui::meta(&pal, p.origem.clone()));
        if let Some(e) = &p.erro {
            return linha
                .child(div().flex().items_center().gap(px(8.0)).child(nome).child(
                    StatusBadge::new("não deu para ler o pacote", tone(Tom::Ruim)),
                ))
                .child(acoes_ui::meta(&pal, e.clone()))
                .into_any_element();
        }
        // os passos de um pacote apontam para o primeiro da lista
        let primeiro = i == 0;
        let nome = if primeiro {
            nome.ancora_tour("plugins-pacote")
        } else {
            nome
        };
        let mut estado = div().flex().items_center().gap(px(12.0));
        if primeiro {
            estado = estado.ancora_tour("plugins-estado-pacote");
        }
        if let Some((palavra, tom)) = &p.estado {
            estado = estado.child(StatusBadge::new(palavra.clone(), tone(*tom)));
        }
        if p.meu {
            let ent = cx.entity();
            let n = p.nome.clone();
            estado = estado.child(
                Switch::new(("pk-chave", i), p.ativo)
                    .label(if p.ativo { "Desligar" } else { "Ligar" })
                    .disabled(travado)
                    .on_change(move |on, _, cx| {
                        let n = n.clone();
                        ent.update(cx, |v, cx| v.alternar(n, on, cx));
                    }),
            );
        }
        let topo = div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .child(nome)
            .child(estado);
        let nucleo_cor = match p.nucleo.1 {
            Tom::Ruim => pal.bad,
            Tom::Aviso => pal.warn,
            _ => pal.muted_fg,
        };
        let mut l = linha.child(topo).child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(8.0))
                .text_size(px(size::META))
                .child(
                    div()
                        .font_family(FONT_MONO)
                        .text_color(pal.muted_fg)
                        .child(p.fonte.clone()),
                )
                .child(div().text_color(nucleo_cor).child(p.nucleo.0.clone())),
        );
        if !p.avisos.is_empty() || p.perfil_invalido.is_some() {
            let mut avisos = div()
                .ancora_tour("plugins-avisos")
                .flex()
                .flex_wrap()
                .gap(px(12.0))
                .text_size(px(size::META));
            for (t, tom) in &p.avisos {
                avisos = avisos.child(
                    div()
                        .text_color(if *tom == Tom::Aviso {
                            pal.warn
                        } else {
                            pal.info
                        })
                        .child(t.clone()),
                );
            }
            if let Some(e) = &p.perfil_invalido {
                avisos = avisos.child(StatusBadge::new(
                    format!("perfil inválido: {e}"),
                    tone(Tom::Ruim),
                ));
            }
            l = l.child(avisos);
        }
        l = l.child(div().text_size(px(size::BODY)).child(p.acrescenta.clone()));
        let mut acoes = div().flex().flex_wrap().items_center().gap(px(6.0));
        if primeiro {
            acoes = acoes.ancora_tour("plugins-acoes");
        }
        if !p.grupos.is_empty() {
            acoes = acoes.child(acoes_ui::meta(&pal, "Configurar:"));
            for (gi, g) in p.grupos.iter().enumerate() {
                let g2 = g.clone();
                acoes = acoes.child(
                    Button::new(("pk-cfg", i * 100 + gi), g.clone())
                        .kind(ButtonKind::Link)
                        .size(ButtonSize::Xs)
                        .on_click(move |_, _, cx| casca::ir("config", Some(g2.clone()), cx)),
                );
            }
        }
        acoes = acoes.child(div().flex_1());
        if p.git {
            let ent = cx.entity();
            let n = p.nome.clone();
            let mut b = Button::new(
                ("pk-atualizar", i),
                if p.atras > 0 {
                    "Atualizar"
                } else {
                    "Buscar atualização"
                },
            )
            .size(ButtonSize::Xs)
            .icon(hades_ui::IconName::RefreshCw);
            b = if travado {
                b.disabled("Execução exclusiva em andamento")
            } else {
                b.on_click(move |_, _, cx| {
                    let n = n.clone();
                    ent.update(cx, |v, cx| v.abrir_atualizar(n, cx));
                })
            };
            acoes = acoes.child(b);
        }
        let ent = cx.entity();
        let n = p.nome.clone();
        let mut b = Button::new(("pk-remover", i), "Remover")
            .size(ButtonSize::Xs)
            .kind(ButtonKind::GhostDestructive)
            .icon(hades_ui::IconName::Trash2);
        b = if travado {
            b.disabled("Execução exclusiva em andamento")
        } else {
            b.on_click(move |_, _, cx| {
                let n = n.clone();
                ent.update(cx, |v, cx| v.remover(n, cx));
            })
        };
        l.child(acoes.child(b)).into_any_element()
    }

    fn codigo(c: &Codigo, cx: &Context<Self>) -> AnyElement {
        let pal = palette(cx);
        let corpo: AnyElement = match &c.texto {
            Some(t) => {
                MarkdownView::new(SharedString::from(format!("```\n{t}\n```"))).into_any_element()
            }
            None => acoes_ui::meta(&pal, "Grande demais para a prévia: confira no repositório.")
                .into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(
                        div()
                            .font_family(FONT_MONO)
                            .text_size(px(size::META))
                            .child(c.caminho.clone()),
                    )
                    .child(acoes_ui::meta(&pal, c.meta.clone())),
            )
            .child(corpo)
            .into_any_element()
    }

    fn recusa(r: &Recusa, cx: &Context<Self>) -> AnyElement {
        let pal = palette(cx);
        div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .p(px(12.0))
            .bg(pal.card)
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .text_color(pal.bad)
                    .child("Recusado")
                    .child(
                        div()
                            .font_family(FONT_MONO)
                            .text_color(pal.muted_fg)
                            .child(r.codigo.clone()),
                    ),
            )
            .child(div().text_color(pal.muted_fg).child(r.erro.clone()))
            .into_any_element()
    }

    fn sheet_adicionar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Sheet> {
        self.adicionar.as_ref()?;
        let campo = acoes_ui::campo(
            &mut self.url,
            "https://github.com/<dono>/<plugin> ou git@github.com:<dono>/<plugin>",
            window,
            cx,
        );
        let a = self.adicionar.as_ref()?;
        let pal = palette(cx);
        let ent = cx.entity();
        let mut previa = Button::new("pk-previa", "Ver prévia")
            .icon(hades_ui::IconName::ScanSearch)
            .loading(a.buscando);
        previa = if acoes_ui::valor(&self.url, cx).trim().is_empty() {
            previa.disabled("Cole a URL do repositório")
        } else {
            previa.on_click(move |_, _, cx| ent.update(cx, |v, cx| v.previa_adicionar(cx)))
        };
        let mut corpo = div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .px(px(24.0))
            .py(px(20.0))
            .child(acoes_ui::meta(
                &pal,
                "Clonado fora da pasta de pacotes, sem hooks. Nada roda antes de você conferir a prévia e confirmar o commit.",
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().flex_1().child(TextField::new(&campo)))
                    .child(previa),
            );
        let mut pode = false;
        let mut rotulo = "Instalar".to_owned();
        match &a.previa {
            None => {}
            Some(Err(r)) => corpo = corpo.child(Self::recusa(r, cx)),
            Some(Ok(p)) => {
                if let Some(r) = &p.recusa {
                    corpo = corpo.child(Self::recusa(r, cx));
                }
                if !p.nome.is_empty() {
                    let mut cab = div().flex().flex_wrap().gap(px(8.0)).child(
                        div()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(p.nome.clone()),
                    );
                    cab = cab.child(acoes_ui::meta(&pal, p.nucleo.0.clone()));
                    if let Some(e) = &p.efeito {
                        cab = cab.child(acoes_ui::meta(&pal, format!("· {e}")));
                    }
                    corpo = corpo
                        .child(cab)
                        .children(p.linhas.iter().map(|l| acoes_ui::meta(&pal, l.clone())))
                        .child(
                            div()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .child("O que vai executar"),
                        );
                    if p.executa.is_empty() {
                        corpo = corpo.child(acoes_ui::meta(
                            &pal,
                            "Nada (sem post-install.sh, panel/ nem doctor.sh).",
                        ));
                    }
                    for c in &p.executa {
                        corpo = corpo.child(Self::codigo(c, cx));
                    }
                    if let Some(o) = &p.outros {
                        corpo = corpo.child(acoes_ui::meta(
                            &pal,
                            format!("Também vão para a pasta de dados: {o}"),
                        ));
                    }
                    corpo = corpo
                        .child(
                            div()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .child("O que acrescenta"),
                        )
                        .child(div().child(p.acrescenta.clone()));
                }
                pode = p.pode();
                rotulo = p.botao.clone();
            }
        }
        let ent = cx.entity();
        let mut instalar = Button::new("pk-instalar", rotulo)
            .primary()
            .icon(hades_ui::IconName::ShieldCheck)
            .loading(a.aplicando);
        instalar = if pode && self.ocupado().is_none() {
            instalar.on_click(move |_, _, cx| ent.update(cx, |v, cx| v.instalar(cx)))
        } else {
            instalar.disabled("Veja a prévia antes")
        };
        let fechar = cx.entity();
        Some(
            Sheet::new("pk-adicionar", "Adicionar plugin")
                .width(760.0)
                .footer(instalar)
                .on_close(move |_, cx| {
                    fechar.update(cx, |v, cx| {
                        v.adicionar = None;
                        cx.notify();
                    })
                })
                .child(corpo),
        )
    }

    fn sheet_atualizar(&self, cx: &mut Context<Self>) -> Option<Sheet> {
        let a = self.atualizar.as_ref()?;
        let pal = palette(cx);
        let mut corpo = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .px(px(24.0))
            .py(px(20.0))
            .child(acoes_ui::meta(
                &pal,
                "Mostra o que muda no que executa. Só aplica com a sua confirmação; depois reinstala e reinicia o painel.",
            ));
        let mut pode = false;
        let mut alvo = String::new();
        match &a.previa {
            None => corpo = corpo.child(EmptyState::new("Buscando novidades no repositório…")),
            Some(Err(r)) => corpo = corpo.child(Self::recusa(r, cx)),
            Some(Ok(p)) => {
                if let Some(r) = &p.recusa {
                    corpo = corpo.child(Self::recusa(r, cx));
                }
                if let Some(t) = &p.em_dia {
                    corpo = corpo.child(div().text_color(pal.ok).child(t.clone()));
                }
                if let Some((r, muda)) = &p.resumo {
                    corpo = corpo
                        .child(
                            div()
                                .text_color(if *muda { pal.warn } else { pal.fg })
                                .child(r.clone()),
                        )
                        .child(MarkdownView::new(SharedString::from(format!(
                            "```\n{}\n```",
                            p.commits
                        ))));
                    if !p.stat.is_empty() {
                        corpo = corpo.child(MarkdownView::new(SharedString::from(format!(
                            "```\n{}\n```",
                            p.stat
                        ))));
                    }
                    if let Some(d) = &p.diff {
                        corpo = corpo
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .child("Diff do que executa"),
                            )
                            .child(MarkdownView::new(SharedString::from(format!(
                                "```diff\n{d}\n```"
                            ))));
                    }
                }
                pode = p.pode();
                alvo = super::plugins_vm::curto(&p.alvo);
            }
        }
        let ent = cx.entity();
        let footer: AnyElement = if pode {
            let mut b = Button::new("pk-aplicar", format!("Aplicar {alvo}"))
                .primary()
                .icon(hades_ui::IconName::Download)
                .loading(a.aplicando);
            b = if self.ocupado().is_some() {
                b.disabled("Execução exclusiva em andamento")
            } else {
                b.on_click(move |_, _, cx| ent.update(cx, |v, cx| v.aplicar_atualizacao(cx)))
            };
            b.into_any_element()
        } else {
            div().into_any_element()
        };
        let fechar = cx.entity();
        Some(
            Sheet::new("pk-atualizar", format!("Atualizar {}", a.nome))
                .width(760.0)
                .footer(footer)
                .on_close(move |_, cx| {
                    fechar.update(cx, |v, cx| {
                        v.atualizar = None;
                        cx.notify();
                    })
                })
                .child(corpo),
        )
    }
}

impl Render for PluginsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let ocupado = self.ocupado();
        let travado = ocupado.is_some() || self.lancando;
        let ent = cx.entity();
        let mut adicionar = Button::new("pk-adicionar-abrir", "Adicionar por URL")
            .primary()
            .icon(hades_ui::IconName::PackagePlus);
        adicionar = if travado {
            adicionar.disabled("Execução exclusiva em andamento")
        } else {
            adicionar.on_click(move |_, _, cx| {
                ent.update(cx, |v, cx| {
                    v.adicionar = Some(Adicionar::default());
                    cx.notify();
                })
            })
        };
        let header = ancora(
            "tour-plugins",
            PageHeader::new("Plugins")
                .description(DESCRICAO)
                .action(ancora("plugins-adicionar", adicionar))
                .action(tours::botao("plugins", cx)),
        );
        // a prévia do tour (dados de exemplo no formato de /api/plugins) no lugar da leitura, enquanto ele roda
        let previa = tours::previa("plugins", cx).map(|v| {
            Ok(Leitura {
                lista: Lista::de(&v["list"]),
                ocupado: None,
            })
        });
        let corpo: Vec<AnyElement> = match previa.as_ref().or(self.dados.as_ref()) {
            None => vec![EmptyState::new("Lendo os plugins…").into_any_element()],
            Some(Err(e)) => vec![
                EmptyState::new("Não deu para listar os plugins")
                    .hint(e.clone())
                    .into_any_element(),
            ],
            Some(Ok(l)) => {
                let l = &l.lista;
                let mut out = vec![
                    ancora(
                        "plugins-estado",
                        super::ui::linha_de_estado(&p, &l.principal, &l.resto),
                    )
                    .into_any_element(),
                ];
                let mut card = Card::new().title("Pacotes").meta(l.resumo.clone());
                if let Some(quem) = &ocupado {
                    card = card.child(acoes_ui::meta(
                        &p,
                        format!("Execução exclusiva em andamento ({quem}); as ações voltam quando acabar."),
                    ));
                }
                if l.pacotes.is_empty() {
                    card = card.child(
                        EmptyState::new("Nenhum plugin na pasta de pacotes.")
                            .hint("O núcleo roda sem plugin. Adicione o do seu projeto pela URL."),
                    );
                }
                let linhas: Vec<AnyElement> = l
                    .pacotes
                    .iter()
                    .enumerate()
                    .map(|(i, pk)| self.pacote(i, pk, travado, cx))
                    .collect();
                out.push(ancora("plugins-pacotes", card.children(linhas)).into_any_element());
                out.push(
                    acoes_ui::meta(
                        &p,
                        "Um plugin por instalação: o pacote cujo identity.repo é o remote do worktree; os outros só ficam guardados. Linha de comando: plugins.sh list | add <url> | update <nome> | enable | disable | remove <nome> --confirm <nome>.",
                    )
                    .ancora_tour("plugins-comando")
                    .into_any_element(),
                );
                out
            }
        };
        let sheet = self
            .sheet_adicionar(window, cx)
            .or_else(|| self.sheet_atualizar(cx));
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .flex()
            .child(Page::new("plugins").header(header).children(corpo))
            .children(sheet)
    }
}
