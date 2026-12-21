//! Página Claude (`pages/claude.tsx`): as conversas à esquerda, a conversa aberta ao vivo à direita e o compositor
//! embaixo; o modo Terminal abre o Claude Code de verdade no PTY do app. O estado é o mesmo do painel web
//! (`$D/claude`, `hades_panel_core::chat`); a conversa aberta é lida por offset a cada 250 ms, como o SSE do web.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

use gpui::{
    AnyElement, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    PathPromptOptions, Render, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Window, div, px,
};
use gpui_component::input::{InputEvent, Textarea, TextareaState};
use hades_core::Env;
use hades_panel_core::{PanelEnv, chat, config};
use hades_ui::components::{
    Button, ButtonKind, ButtonSize, Card, Confirm, CopyButton, Dot, EmptyState, MarkdownView,
    PageHeader, Segmented, Toast,
};
use hades_ui::icons::{Icon, IconName};
use hades_ui::tokens::{FONT_MONO, size};
use hades_ui::{Palette, Tone, palette};

use super::claude_vm::{Anexo, Conversa, Item, Sessao, Visao, ha, kb, usd4};
use super::panel_env;
use super::terminal::TerminalView;
use crate::tours::{self, Ancorar, ancora};
use crate::vm::Tarefa;

/// `loadOv` a cada 4 s.
const RECARGA: Duration = Duration::from_secs(4);
/// `POLL_MS` do stream do chat.
const FLUXO: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Modo {
    Chat,
    Terminal,
}

pub struct ClaudeView {
    env: Env,
    visao: Option<Result<Visao, String>>,
    tarefa: Tarefa,
    sid: Option<String>,
    conversa: Conversa,
    offset: u64,
    /// Geração do fluxo aberto: trocar de conversa encerra o laço anterior.
    fluxo: u64,
    compositor: Option<Entity<TextareaState>>,
    enviando: bool,
    anexos: Vec<Anexo>,
    rascunho: Option<String>,
    modo: Modo,
    terminal: Option<Entity<TerminalView>>,
    /// Sessão do Claude Code a retomar no modo terminal.
    retomar: Option<String>,
    /// Ferramentas abertas, pelo índice do item.
    abertas: HashSet<usize>,
    apagar: Option<Sessao>,
    aviso: Option<(Tone, String, Option<String>)>,
    rolagem: ScrollHandle,
}

fn chat_de(e: &PanelEnv) -> chat::Chat<'_> {
    chat::Chat::new(e)
}

/// Leitor do fluxo sem ler o catálogo de configuração a cada volta.
fn leitor(e: &PanelEnv) -> chat::Chat<'_> {
    chat::Chat::com(e, Box::new(chat::Sistema), HashMap::new())
}

fn agora_s() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

impl ClaudeView {
    pub fn new(env: Env, cx: &mut Context<Self>) -> Self {
        let v = Self {
            env,
            visao: None,
            tarefa: Tarefa::default(),
            sid: None,
            conversa: Conversa::default(),
            offset: 0,
            fluxo: 0,
            compositor: None,
            enviando: false,
            anexos: Vec::new(),
            rascunho: None,
            modo: Modo::Chat,
            terminal: None,
            retomar: None,
            abertas: HashSet::new(),
            apagar: None,
            aviso: None,
            rolagem: ScrollHandle::new(),
        };
        cx.spawn(async move |this, cx| {
            loop {
                if this.update(cx, |v, cx| v.recarregar(cx)).is_err() {
                    break;
                }
                cx.background_executor().timer(RECARGA).await;
            }
        })
        .detach();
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
                .spawn(async move { panel_env(env).map(|e| Visao::de(&chat_de(&e).overview())) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.tarefa.concluir(g) {
                    v.visao = Some(r);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn avisar(&mut self, tom: Tone, titulo: impl Into<String>, desc: Option<String>) {
        self.aviso = Some((tom, titulo.into(), desc));
    }

    /// Abre o fluxo da conversa `sid` a partir de `de` (`open` do web).
    fn abrir_fluxo(&mut self, sid: String, de: u64, cx: &mut Context<Self>) {
        self.fluxo += 1;
        let geracao = self.fluxo;
        self.offset = de;
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let (env2, sid2) = (env.clone(), sid.clone());
            let inicio = cx
                .background_executor()
                .spawn(async move { panel_env(env2).ok().and_then(|e| leitor(&e).abrir(&sid2)) })
                .await;
            // 404: a conversa sumiu do registro
            let Some(delta_de) = inicio else {
                return;
            };
            loop {
                let Ok(off) = this.update(cx, |v, _| (v.fluxo == geracao).then_some(v.offset))
                else {
                    break;
                };
                let Some(off) = off else {
                    break;
                };
                let (env2, sid2) = (env.clone(), sid.clone());
                let passo = cx
                    .background_executor()
                    .spawn(async move {
                        panel_env(env2)
                            .ok()
                            .map(|e| leitor(&e).passo(&sid2, off, delta_de))
                    })
                    .await;
                let Some(passo) = passo else {
                    break;
                };
                let tinha = !passo.eventos.is_empty();
                let fim = passo.fim;
                let vivo = this.update(cx, |v, cx| {
                    if v.fluxo != geracao {
                        return false;
                    }
                    let h = &v.rolagem;
                    let perto = h.max_offset().y + h.offset().y < px(80.0);
                    for (_, e) in &passo.eventos {
                        v.conversa.aplicar(e);
                    }
                    v.offset = passo.offset;
                    if tinha && perto {
                        v.rolagem.scroll_to_bottom();
                    }
                    if fim {
                        v.recarregar(cx);
                    }
                    cx.notify();
                    true
                });
                if !matches!(vivo, Ok(true)) || fim {
                    break;
                }
                if !tinha {
                    cx.background_executor().timer(FLUXO).await;
                }
            }
        })
        .detach();
    }

    fn escolher(&mut self, id: String, cx: &mut Context<Self>) {
        self.anexos.clear();
        self.rascunho = None;
        self.modo = Modo::Chat;
        self.abertas.clear();
        self.conversa = Conversa::default();
        self.sid = Some(id.clone());
        self.abrir_fluxo(id, 0, cx);
        self.rolagem.scroll_to_bottom();
        cx.notify();
    }

    fn nova(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fluxo += 1;
        self.sid = None;
        self.anexos.clear();
        self.rascunho = None;
        self.abertas.clear();
        self.conversa = Conversa::default();
        self.modo = Modo::Chat;
        if let Some(c) = &self.compositor {
            c.update(cx, |s, cx| s.set_value("", window, cx));
        }
        cx.notify();
    }

    fn ocupado(&self) -> bool {
        let rodando = self
            .visao
            .as_ref()
            .and_then(|v| v.as_ref().ok())
            .zip(self.sid.as_deref())
            .and_then(|(v, s)| v.sessao(s))
            .is_some_and(|s| s.rodando);
        self.conversa.rodando || rodando
    }

    fn enviar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.compositor.clone() else {
            return;
        };
        let texto = c.read(cx).value().trim().to_owned();
        if texto.is_empty() || self.enviando || self.ocupado() {
            return;
        }
        self.enviando = true;
        let (env, sid) = (self.env.clone(), self.sid.clone());
        let rascunho = self.rascunho.clone().filter(|_| sid.is_none());
        let arquivos: Vec<String> = self.anexos.iter().map(|a| a.arquivo.clone()).collect();
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let (sid2, texto2) = (sid.clone(), texto.clone());
            let r = cx
                .background_executor()
                .spawn(async move {
                    let e = panel_env(env).map_err(|m| chat::ErroChat {
                        mensagem: m,
                        ocupado: false,
                    })?;
                    chat_de(&e).enviar(sid2.as_deref(), &texto2, rascunho.as_deref(), &arquivos)
                })
                .await;
            let _ = this.update_in(cx, |v, window, cx| {
                v.enviando = false;
                match r {
                    Ok(id) => {
                        c.update(cx, |s, cx| s.set_value("", window, cx));
                        v.anexos.clear();
                        v.rascunho = None;
                        v.rolagem.scroll_to_bottom();
                        if sid.is_none() {
                            v.sid = Some(id.clone());
                            v.conversa = Conversa::default();
                            v.abrir_fluxo(id, 0, cx);
                        } else {
                            let de = v.offset;
                            v.abrir_fluxo(id, de, cx);
                        }
                        v.recarregar(cx);
                    }
                    Err(e) => v.avisar(Tone::Bad, "Falha ao enviar", Some(e.mensagem)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn parar(&mut self, cx: &mut Context<Self>) {
        let Some(sid) = self.sid.clone() else {
            return;
        };
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    panel_env(env).and_then(|e| chat_de(&e).parar(&sid).map_err(|e| e.mensagem))
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if let Err(e) = r {
                    v.avisar(Tone::Bad, "Falha ao parar", Some(e));
                }
                v.recarregar(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn apagar_confirmado(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.apagar.take() else {
            return;
        };
        let env = self.env.clone();
        let id = s.id.clone();
        cx.spawn_in(window, async move |this, cx| {
            let id2 = id.clone();
            let r = cx
                .background_executor()
                .spawn(async move {
                    panel_env(env).and_then(|e| chat_de(&e).apagar(&id2).map_err(|e| e.mensagem))
                })
                .await;
            let _ = this.update_in(cx, |v, window, cx| {
                match r {
                    Ok(()) => {
                        if v.sid.as_deref() == Some(id.as_str()) {
                            v.nova(window, cx);
                        }
                    }
                    Err(e) => v.avisar(Tone::Bad, "Falha ao apagar", Some(e)),
                }
                v.recarregar(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn ligar(&mut self, cx: &mut Context<Self>) {
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    panel_env(env).and_then(|e| {
                        config::save_validated(&config::store(&e), &[("HADES_CHAT", "1")], &[])
                            .map(|_| ())
                            .map_err(|e| e.to_string())
                    })
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if let Err(e) = r {
                    v.avisar(Tone::Bad, "Falha ao ligar", Some(e));
                }
                v.recarregar(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn anexar(&mut self, cx: &mut Context<Self>) {
        let escolha = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Anexar".into()),
        });
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(caminhos))) = escolha.await else {
                return;
            };
            for caminho in caminhos {
                let Ok(id) = this.update(cx, |v, _| v.sid.clone().or_else(|| v.rascunho.clone()))
                else {
                    return;
                };
                let (env2, c2) = (env.clone(), caminho.clone());
                let r = cx
                    .background_executor()
                    .spawn(async move {
                        panel_env(env2).and_then(|e| {
                            chat_de(&e)
                                .anexar(id.as_deref(), &c2)
                                .map_err(|r| r.mensagem)
                        })
                    })
                    .await;
                let nome = caminho
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let _ = this.update(cx, |v, cx| {
                    match r {
                        Ok(resp) => {
                            let (a, id, rascunho) = Anexo::de(&resp);
                            if rascunho {
                                v.rascunho = Some(id);
                            }
                            v.anexos.push(a);
                        }
                        Err(e) => {
                            v.avisar(Tone::Bad, "Anexo recusado", Some(format!("{nome}: {e}")))
                        }
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Abre o Claude Code no terminal (`TermMode`), retomando `retomar` quando houver.
    fn abrir_terminal(&mut self, retomar: Option<String>, cx: &mut Context<Self>) {
        self.modo = Modo::Terminal;
        self.retomar = retomar.clone();
        if let Some(t) = self.terminal.take() {
            t.update(cx, |t, cx| t.encerrar(cx));
        }
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let r: Result<(Vec<String>, PathBuf), String> = cx
                .background_executor()
                .spawn(async move {
                    panel_env(env).and_then(|e| {
                        chat_de(&e)
                            .terminal(retomar.as_deref())
                            .map_err(|e| e.mensagem)
                    })
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                match r {
                    Ok((argv, pasta)) => {
                        v.terminal = Some(cx.new(|cx| TerminalView::pty(argv, pasta, cx)));
                    }
                    Err(e) => v.avisar(Tone::Warn, "Não abri o Claude Code", Some(e)),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn fechar_terminal(&mut self, cx: &mut Context<Self>) {
        if let Some(t) = self.terminal.take() {
            t.update(cx, |t, cx| t.encerrar(cx));
        }
        cx.notify();
    }

    fn garantir_compositor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.compositor.is_some() {
            return;
        }
        let c = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 7)
                .submit_on_enter(true)
                .placeholder("Mensagem para o Claude")
        });
        cx.subscribe_in(&c, window, |v: &mut Self, _, e: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { shift: false, .. } = e {
                v.enviar(window, cx);
            }
        })
        .detach();
        self.compositor = Some(c);
    }

    fn lista(&self, v: &Visao, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let agora = agora_s();
        let nova = cx.entity();
        let linhas = v.sessoes.iter().enumerate().map(|(i, s)| {
            let on = self.sid.as_deref() == Some(s.id.as_str());
            let escolhe = cx.entity();
            let apaga = cx.entity();
            let id = s.id.clone();
            let sessao = s.clone();
            let mut meta = Vec::new();
            if s.rodando {
                meta.push("respondendo".to_owned());
            } else if s.remota {
                meta.push("pelo acesso remoto".to_owned());
            }
            meta.push(ha(s.atualizada, agora));
            meta.push(usd4(s.custo));
            let mut apagar = Button::new(("apagar", i), "")
                .kind(ButtonKind::Ghost)
                .size(ButtonSize::Icon)
                .icon(IconName::Trash2);
            apagar = if s.rodando {
                apagar.disabled("Pare a resposta antes")
            } else {
                apagar.on_click(move |_, _, cx| {
                    let s = sessao.clone();
                    apaga.update(cx, |v, cx| {
                        v.apagar = Some(s);
                        cx.notify();
                    });
                })
            };
            div()
                .id(("conversa", i))
                .flex()
                .items_center()
                .gap(px(4.0))
                .pl(px(8.0))
                .py(px(6.0))
                .border_b_1()
                .border_color(p.border)
                .when_on(on, |d| d.bg(p.hover))
                .hover(|d| d.bg(p.hover))
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    let id = id.clone();
                    escolhe.update(cx, |v, cx| v.escolher(id, cx));
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(div().truncate().child(SharedString::from(s.titulo.clone())))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(px(size::META))
                                .text_color(p.muted_fg)
                                .children(s.rodando.then(|| Dot::new(("viva", i), Tone::Busy)))
                                .child(meta.join(" · ")),
                        ),
                )
                .child(apagar)
        });
        let resumo = match (v.sessoes.len(), v.respondendo()) {
            (0, _) => String::new(),
            (_, r) if r > 0 => format!("{r} respondendo"),
            (n, _) => n.to_string(),
        };
        let corpo: AnyElement = if v.sessoes.is_empty() {
            EmptyState::new("Nenhuma conversa ainda")
                .hint("A primeira mensagem abre uma.")
                .into_any_element()
        } else {
            div()
                .id("conversas")
                .flex()
                .flex_col()
                .overflow_y_scroll()
                .children(linhas)
                .into_any_element()
        };
        Card::new()
            .title("Conversas")
            .meta(resumo)
            .action(
                Button::new("nova", "Nova")
                    .size(ButtonSize::Xs)
                    .icon(IconName::Plus)
                    .on_click(move |_, window, cx| {
                        nova.update(cx, |v, cx| v.nova(window, cx));
                    }),
            )
            .child(corpo)
            .into_any_element()
    }

    fn item(
        &self,
        i: usize,
        it: &Item,
        cur: Option<&Sessao>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        match it {
            Item::Usuario { texto, remoto } => div()
                .flex()
                .flex_col()
                .items_end()
                .gap(px(4.0))
                .child(
                    div()
                        .max_w(px(560.0))
                        .px(px(14.0))
                        .py(px(10.0))
                        .bg(p.muted)
                        .child(SharedString::from(texto.clone())),
                )
                .children(remoto.then(|| meta(&p, "pelo acesso remoto")))
                .into_any_element(),
            Item::Assistente { texto, sub } => {
                let mut d = div()
                    .min_w_0()
                    .child(MarkdownView::new(SharedString::from(texto.clone())));
                if *sub {
                    d = d
                        .ml(px(16.0))
                        .pl(px(12.0))
                        .border_l_1()
                        .border_color(p.border)
                        .text_color(p.muted_fg);
                }
                d.into_any_element()
            }
            Item::Ferramenta {
                nome,
                entrada,
                sub,
                resultado,
                ..
            } => {
                let aberta = self.abertas.contains(&i);
                let alterna = cx.entity();
                let (icone, cor) = match resultado {
                    None => (IconName::Wrench, p.busy),
                    Some(r) if r.negada => (IconName::ShieldAlert, p.bad),
                    Some(r) if r.erro => (IconName::CircleX, p.bad),
                    Some(_) => (IconName::Check, p.ok),
                };
                let mut caixa = div().flex().flex_col().bg(p.popover).child(
                    div()
                        .id(("ferramenta", i))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .px(px(12.0))
                        .py(px(6.0))
                        .cursor_pointer()
                        .hover(|d| d.bg(p.hover))
                        .on_click(move |_, _, cx| {
                            alterna.update(cx, |v, cx| {
                                if !v.abertas.remove(&i) {
                                    v.abertas.insert(i);
                                }
                                cx.notify();
                            });
                        })
                        .child(
                            Icon::new(if aberta {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .color(p.muted_fg),
                        )
                        .child(div().flex_none().child(SharedString::from(nome.clone())))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_family(FONT_MONO)
                                .text_size(px(size::META))
                                .text_color(p.muted_fg)
                                .child(SharedString::from(entrada.clone())),
                        )
                        .child(
                            div()
                                .text_size(px(size::META))
                                .text_color(cor)
                                .child(Item::estado_ferramenta(resultado.as_ref())),
                        )
                        .child(Icon::new(icone).color(cor)),
                );
                if *sub {
                    caixa = caixa.ml(px(16.0));
                }
                if resultado.as_ref().is_some_and(|r| r.erro || r.negada) {
                    caixa = caixa.border_l_2().border_color(p.bad);
                }
                if aberta {
                    let saida = resultado.as_ref().map(|r| {
                        if r.texto.is_empty() {
                            "(sem saída)".to_owned()
                        } else {
                            r.texto.clone()
                        }
                    });
                    caixa = caixa.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .px(px(12.0))
                            .py(px(10.0))
                            .border_t_1()
                            .border_color(p.border)
                            .child(
                                div()
                                    .font_family(FONT_MONO)
                                    .text_size(px(size::META))
                                    .child(SharedString::from(entrada.clone())),
                            )
                            .children(saida.map(|s| bloco_term(&p, s, p.term_fg))),
                    );
                }
                caixa.into_any_element()
            }
            Item::Aviso(t) => faixa(&p, IconName::TriangleAlert, p.warn, t.clone()),
            Item::Stderr(t) => bloco_term(&p, t.clone(), p.term_mute),
            Item::Fim { rc, parada } => div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .text_size(px(size::META))
                .text_color(p.muted_fg)
                .child(Icon::new(IconName::OctagonX).color(p.muted_fg))
                .child(Item::texto_fim(*rc, *parada))
                .into_any_element(),
            Item::Resultado(r) => {
                let mut col = div().flex().flex_col().gap(px(8.0));
                if !r.recusas.is_empty() {
                    let n = r.recusas.len();
                    let titulo = format!(
                        "O Claude não pôde rodar {}. Peça outro caminho ou rode você no terminal.",
                        if n == 1 {
                            "uma ferramenta".to_owned()
                        } else {
                            format!("{n} ferramentas")
                        }
                    );
                    let mut corpo = div().flex().flex_col().gap(px(4.0)).child(titulo).children(
                        r.recusas.iter().map(|(f, e)| {
                            div()
                                .truncate()
                                .font_family(FONT_MONO)
                                .text_size(px(size::META))
                                .text_color(p.muted_fg)
                                .child(format!("{f} · {e}"))
                        }),
                    );
                    if let Some(sc) = cur
                        .and_then(|s| s.sessao_claude.clone())
                        .filter(|_| !self.ocupado())
                    {
                        let abre = cx.entity();
                        corpo = corpo.child(
                            div().pt(px(4.0)).child(
                                Button::new(("aprovar", i), "Abrir no terminal para aprovar")
                                    .size(ButtonSize::Xs)
                                    .icon(IconName::SquareTerminal)
                                    .on_click(move |_, _, cx| {
                                        let sc = sc.clone();
                                        abre.update(cx, |v, cx| v.abrir_terminal(Some(sc), cx));
                                    }),
                            ),
                        );
                    }
                    col = col.child(faixa_el(
                        &p,
                        IconName::ShieldAlert,
                        p.bad,
                        corpo.into_any_element(),
                    ));
                }
                if !r.ok {
                    col = col.child(faixa(&p, IconName::CircleX, p.bad, r.erro()));
                }
                let copia = self.conversa.texto_do_turno(i);
                col.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .pt(px(4.0))
                        .border_t_1()
                        .border_color(p.border)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .font_family(FONT_MONO)
                                .text_size(px(size::META))
                                .text_color(p.muted_fg)
                                .child(r.linha()),
                        )
                        .children((!copia.is_empty()).then(|| {
                            CopyButton::new(("copiar", i), copia).label("Copiar a resposta")
                        })),
                )
                .into_any_element()
            }
        }
    }

    fn conversa_el(&self, v: &Visao, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let cur = self.sid.as_deref().and_then(|s| v.sessao(s)).cloned();
        let ocupado = self.ocupado();
        let mut col = div()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .w_full()
            .max_w(px(720.0))
            .mx_auto();
        if self.conversa.itens.is_empty() && self.conversa.ao_vivo.is_empty() {
            col = col.child(intro(&p, v));
        }
        for (i, it) in self.conversa.itens.iter().enumerate() {
            col = col.child(self.item(i, it, cur.as_ref(), cx));
        }
        if !self.conversa.ao_vivo.is_empty() {
            col = col.child(MarkdownView::new(SharedString::from(
                self.conversa.ao_vivo.clone(),
            )));
        }
        if ocupado && self.conversa.ao_vivo.is_empty() {
            col = col.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(size::META))
                    .text_color(p.muted_fg)
                    .child(Dot::new("pensando", Tone::Busy).pulse(true))
                    .child("pensando…"),
            );
        }
        div()
            .id("transcricao")
            .ancora_tour("claude-conversa")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.rolagem)
            .px(px(16.0))
            .py(px(20.0))
            .child(col)
            .into_any_element()
    }

    fn compositor_el(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let ocupado = self.ocupado();
        let Some(c) = self.compositor.clone() else {
            return div().into_any_element();
        };
        let chips = self.anexos.iter().enumerate().map(|(i, a)| {
            let tira = cx.entity();
            let arquivo = a.arquivo.clone();
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .px(px(8.0))
                .py(px(4.0))
                .bg(p.popover)
                .text_size(px(size::META))
                .child(Icon::new(IconName::Paperclip).color(p.muted_fg))
                .child(
                    div()
                        .font_family(FONT_MONO)
                        .child(SharedString::from(a.nome.clone())),
                )
                .child(div().text_color(p.muted_fg).child(kb(a.bytes)))
                .child(
                    Button::new(("tirar", i), "")
                        .kind(ButtonKind::Ghost)
                        .size(ButtonSize::Icon)
                        .icon(IconName::X)
                        .on_click(move |_, _, cx| {
                            let arquivo = arquivo.clone();
                            tira.update(cx, |v, cx| {
                                v.anexos.retain(|x| x.arquivo != arquivo);
                                cx.notify();
                            });
                        }),
                )
        });
        let anexa = cx.entity();
        let mut clipe = Button::new("anexar", "")
            .size(ButtonSize::Icon)
            .icon(IconName::Paperclip);
        clipe = if ocupado {
            clipe.disabled("Espere a resposta terminar")
        } else {
            clipe.on_click(move |_, _, cx| anexa.update(cx, |v, cx| v.anexar(cx)))
        };
        let acao = if ocupado {
            let para = cx.entity();
            Button::new("parar", "Parar")
                .kind(ButtonKind::Destructive)
                .icon(IconName::Square)
                .on_click(move |_, _, cx| para.update(cx, |v, cx| v.parar(cx)))
        } else {
            let envia = cx.entity();
            Button::new("enviar", "Enviar")
                .primary()
                .icon(IconName::SendHorizontal)
                .loading(self.enviando)
                .on_click(move |_, window, cx| envia.update(cx, |v, cx| v.enviar(window, cx)))
        };
        div()
            .ancora_tour("claude-envio")
            .flex()
            .flex_col()
            .gap(px(8.0))
            .px(px(16.0))
            .py(px(12.0))
            .border_t_1()
            .border_color(p.border)
            .children(
                (!self.anexos.is_empty())
                    .then(|| div().flex().flex_wrap().gap(px(6.0)).children(chips)),
            )
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(8.0))
                    .child(clipe)
                    .child(div().flex_1().min_w_0().child(Textarea::new(&c)))
                    .child(acao),
            )
            .child(meta(&p, "Enter envia, Shift Enter quebra a linha."))
            .into_any_element()
    }

    fn terminal_el(&self, v: &Visao, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let conhecidas: Vec<&Sessao> = v
            .sessoes
            .iter()
            .filter(|s| s.sessao_claude.is_some())
            .collect();
        let rotulo = self
            .retomar
            .as_deref()
            .and_then(|r| {
                conhecidas
                    .iter()
                    .find(|s| s.sessao_claude.as_deref() == Some(r))
            })
            .map_or_else(|| "Nova sessão".to_owned(), |s| s.titulo.clone());
        let mut barra = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(12.0))
            .px(px(16.0))
            .py(px(10.0))
            .border_b_1()
            .border_color(p.border)
            .child(meta(
                &p,
                format!("Pasta: {}", v.clone.as_deref().unwrap_or("repositório")),
            ))
            .child(meta(&p, format!("Sessão: {rotulo}")));
        if let Some(t) = &self.terminal {
            let fecha = cx.entity();
            let saiu = t.read(cx).saiu();
            barra = barra.child(
                Button::new("encerrar", if saiu { "Fechar" } else { "Encerrar" })
                    .size(ButtonSize::Xs)
                    .icon(IconName::X)
                    .on_click(move |_, _, cx| fecha.update(cx, |v, cx| v.fechar_terminal(cx))),
            );
        } else {
            let abre = cx.entity();
            let r = self.retomar.clone();
            barra = barra.child(
                Button::new("abrir-claude", "Abrir o Claude Code")
                    .size(ButtonSize::Xs)
                    .primary()
                    .icon(IconName::SquareTerminal)
                    .on_click(move |_, _, cx| {
                        let r = r.clone();
                        abre.update(cx, |v, cx| v.abrir_terminal(r, cx));
                    }),
            );
            // escolher a sessão a retomar: a nova ou uma das conversas com sessão do Claude Code
            let mut opcoes = vec![(None, "Nova sessão".to_owned())];
            opcoes.extend(
                conhecidas
                    .iter()
                    .map(|s| (s.sessao_claude.clone(), s.titulo.clone())),
            );
            for (i, (sc, titulo)) in opcoes.into_iter().enumerate().take(8) {
                let marca = cx.entity();
                let on = sc == self.retomar;
                barra = barra.child(
                    Button::new(("retomar", i), titulo)
                        .kind(if on {
                            ButtonKind::Secondary
                        } else {
                            ButtonKind::Ghost
                        })
                        .size(ButtonSize::Xs)
                        .on_click(move |_, _, cx| {
                            let sc = sc.clone();
                            marca.update(cx, |v, cx| {
                                v.retomar = sc;
                                cx.notify();
                            });
                        }),
                );
            }
        }
        barra = barra.child(meta(&p, "auto mode · aprovações no próprio terminal"));
        let corpo: AnyElement = match &self.terminal {
            Some(t) => div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(t.clone())
                .into_any_element(),
            None => EmptyState::new("Escolha a sessão e abra o Claude Code aqui.")
                .fill()
                .into_any_element(),
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(barra)
            .child(corpo)
            .into_any_element()
    }

    fn secao(&self, v: &Visao, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let cur = self.sid.as_deref().and_then(|s| v.sessao(s)).cloned();
        let ocupado = self.ocupado();
        let modo = cx.entity();
        let mut cab = div()
            .ancora_tour("claude-cabecalho")
            .flex()
            .items_center()
            .gap(px(12.0))
            .min_h(px(56.0))
            .px(px(16.0))
            .py(px(10.0))
            .border_b_1()
            .border_color(p.border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(size::SECTION))
                            .child(SharedString::from(cur.as_ref().map_or_else(
                                || "Nova conversa".to_owned(),
                                |s| s.titulo.clone(),
                            ))),
                    )
                    .child(meta(
                        &p,
                        format!(
                            "{} · {}",
                            v.clone.as_deref().unwrap_or("repositório"),
                            v.como()
                        ),
                    )),
            )
            .child(ancora(
                "claude-modo",
                Segmented::new("modo", ["Chat", "Terminal"])
                    .selected(usize::from(self.modo == Modo::Terminal))
                    .on_select(move |i, _, cx| {
                        modo.update(cx, |v, cx| {
                            v.modo = if i == 1 { Modo::Terminal } else { Modo::Chat };
                            cx.notify();
                        });
                    }),
            ));
        if self.modo == Modo::Chat
            && let Some(sc) = cur.as_ref().and_then(|s| s.sessao_claude.clone())
        {
            let abre = cx.entity();
            let mut b = Button::new("continuar", "Continuar no terminal")
                .size(ButtonSize::Xs)
                .icon(IconName::SquareTerminal);
            b = if ocupado {
                b.disabled("Espere a resposta terminar")
            } else {
                b.on_click(move |_, _, cx| {
                    let sc = sc.clone();
                    abre.update(cx, |v, cx| v.abrir_terminal(Some(sc), cx));
                })
            };
            cab = cab.child(b);
        }
        if ocupado {
            cab = cab.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(Dot::new("respondendo", Tone::Busy).pulse(true))
                    .child("respondendo"),
            );
        } else if v.ativas > 0 {
            cab = cab.child(meta(
                &p,
                format!("{} de {} conversas respondendo agora", v.ativas, v.max),
            ));
        }
        let mut sec = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(p.card)
            .child(cab);
        sec = match self.modo {
            Modo::Terminal => sec.child(self.terminal_el(v, cx)),
            Modo::Chat => sec
                .child(self.conversa_el(v, cx))
                .child(self.compositor_el(cx)),
        };
        sec.into_any_element()
    }
}

fn meta(p: &Palette, t: impl Into<SharedString>) -> gpui::Div {
    div()
        .text_size(px(size::META))
        .text_color(p.muted_fg)
        .child(t.into())
}

fn bloco_term(p: &Palette, t: String, cor: gpui::Hsla) -> AnyElement {
    div()
        .max_h(px(288.0))
        .overflow_hidden()
        .p(px(10.0))
        .bg(p.term)
        .text_color(cor)
        .font_family(FONT_MONO)
        .text_size(px(size::META))
        .child(SharedString::from(t))
        .into_any_element()
}

/// Aviso, recusa e erro: o ícone carrega o tom; a faixa é um filete.
fn faixa(p: &Palette, icone: IconName, cor: gpui::Hsla, t: String) -> AnyElement {
    faixa_el(
        p,
        icone,
        cor,
        div().child(SharedString::from(t)).into_any_element(),
    )
}

fn faixa_el(p: &Palette, icone: IconName, cor: gpui::Hsla, corpo: AnyElement) -> AnyElement {
    div()
        .flex()
        .items_start()
        .gap(px(10.0))
        .px(px(12.0))
        .py(px(10.0))
        .bg(p.popover)
        .border_l_2()
        .border_color(cor)
        .child(Icon::new(icone).color(cor))
        .child(div().flex_1().min_w_0().child(corpo))
        .into_any_element()
}

fn intro(p: &Palette, v: &Visao) -> AnyElement {
    div()
        .ancora_tour("claude-intro")
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(SharedString::from(format!(
            "Claude Code em {}, via claude -p em auto mode: roda no clone principal e executa comandos e edições \
             sem pedir confirmação. O hook hades guard continua barrando o que barra numa sessão interativa.",
            v.clone.as_deref().unwrap_or("repositório")
        )))
        .child(meta(p, "Enter envia, Shift Enter quebra a linha."))
        .into_any_element()
}

/// `when` só para booleano, sem puxar o trait `FluentBuilder`.
trait Quando: Sized {
    fn when_on(self, c: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if c { f(self) } else { self }
    }
}

impl<T: Styled> Quando for T {}

impl Render for ClaudeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.garantir_compositor(window, cx);
        let p = palette(cx);
        let corpo: AnyElement = match self.visao.clone() {
            None => EmptyState::new("Lendo as conversas…")
                .fill()
                .into_any_element(),
            Some(Err(e)) => EmptyState::new("Sem dados do Hades")
                .hint(e)
                .fill()
                .into_any_element(),
            Some(Ok(v)) if !v.ligado => {
                let liga = cx.entity();
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(12.0))
                    .p(px(24.0))
                    .child(
                        EmptyState::new("Conversa desligada.")
                            .hint("Ligue em Configurações → Sessão Claude."),
                    )
                    .child(ancora(
                        "claude-ligar",
                        Button::new("ligar", "Ligar a conversa")
                            .primary()
                            .icon(IconName::Power)
                            .on_click(move |_, _, cx| liga.update(cx, |v, cx| v.ligar(cx))),
                    ))
                    .into_any_element()
            }
            Some(Ok(v)) => div()
                .flex_1()
                .min_h_0()
                .flex()
                .gap(px(24.0))
                .p(px(24.0))
                .child(
                    div()
                        .ancora_tour("claude-conversas")
                        .w(px(288.0))
                        .flex_none()
                        .flex()
                        .flex_col()
                        .min_h_0()
                        .child(self.lista(&v, cx)),
                )
                .child(self.secao(&v, cx))
                .into_any_element(),
        };
        let mut raiz = div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .text_color(p.fg)
            .child(
                div().px(px(24.0)).pt(px(24.0)).child(ancora(
                    "tour-claude",
                    PageHeader::new("Claude")
                        .description("Conversa com o Claude Code no clone principal")
                        .action(tours::botao("claude", cx)),
                )),
            )
            .child(corpo);
        if let Some((tom, titulo, desc)) = &self.aviso {
            let fecha = cx.entity();
            let mut t =
                Toast::new("aviso-claude", *tom, titulo.clone()).on_close(move |_, _, cx| {
                    fecha.update(cx, |v, cx| {
                        v.aviso = None;
                        cx.notify();
                    });
                });
            if let Some(d) = desc {
                t = t.description(d.clone());
            }
            raiz = raiz.child(div().absolute().bottom(px(16.0)).right(px(16.0)).child(t));
        }
        if let Some(s) = &self.apagar {
            let (ok, nao) = (cx.entity(), cx.entity());
            raiz = raiz.child(
                Confirm::new("Apagar a conversa do registro?")
                    .detail("Sai só do registro do Hades; o transcript fica em ~/.claude/projects.")
                    .target(s.titulo.clone())
                    .confirm_label("Apagar")
                    .on_confirm(move |_, window, cx| {
                        ok.update(cx, |v, cx| v.apagar_confirmado(window, cx));
                    })
                    .on_cancel(move |_, _, cx| {
                        nao.update(cx, |v, cx| {
                            v.apagar = None;
                            cx.notify();
                        });
                    }),
            );
        }
        raiz
    }
}
