//! Página Herdr (`pages/herdr.tsx`, `herdr-term.tsx`): sessões e a árvore workspace → aba → pane com filtro por estado
//! (link direto `--tela herdr?state=blocked`), o terminal do pane ao vivo e interativo, histórico, prompt e texto,
//! teclas e respostas rápidas, renomear agente, gerência da estrutura (criar, renomear, fechar, dividir, iniciar
//! agente), parar e apagar sessões, tamanho do pane e os terminais locais (cliente do herdr, shell na pasta).

use std::path::PathBuf;

use gpui::{
    AnyElement, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use gpui_component::input::{InputEvent, InputState};
use hades_core::Env;
use hades_panel_core::{PanelEnv, herdr, herdr_acoes};
use hades_ui::components::{
    Button, ButtonKind, ButtonSize, Card, Confirm, Dot, EmptyState, Page, PageHeader, Segmented,
    Select, SelectOption, Sheet, StatusBadge, TextField, Toast,
};
use hades_ui::icons::IconName;
use hades_ui::tokens::{FONT_MONO, size};
use hades_ui::{Tone, palette};
use serde_json::Value;

use super::herdr_vm::{self as hvm, Campo, Filtro, Formulario, Gerencia, HerdrVm, PaneVm};
use super::terminal::TerminalView;
use super::{panel_env, recarga_periodica, tone};
use crate::tours::{self, Ancorar, ancora};
use crate::vm::Tarefa;

/// Altura do terminal do pane e dos terminais locais.
const ALTURA_TERMINAL: f32 = 440.0;

/// Prefixo da busca de [`crate::casca::ir`] que abre um shell na pasta, na mesa (o "Abrir terminal" das Execuções).
pub const SHELL_EM: &str = "shell=";

/// O `?state=blocked&session=x` do `--tela herdr?…` (o link direto da web, `#/herdr?state=blocked`).
pub fn link_inicial() -> (Filtro, Option<String>) {
    let args: Vec<String> = std::env::args().collect();
    let q = args
        .iter()
        .position(|a| a == "--tela")
        .and_then(|i| args.get(i + 1))
        .and_then(|t| t.split_once('?'))
        .map(|(_, q)| q.to_owned())
        .unwrap_or_default();
    let valor = |k: &str| {
        q.split('&')
            .find_map(|kv| kv.strip_prefix(k)?.strip_prefix('='))
            .map(str::to_owned)
    };
    (
        valor("state").map_or(Filtro::Todos, |e| Filtro::de_link(&e)),
        valor("session").filter(|s| herdr_acoes::sessao_ok(s)),
    )
}

struct Campos {
    busca: Entity<InputState>,
    texto: Entity<InputState>,
    nome_agente: Entity<InputState>,
    confirmacao: Entity<InputState>,
}

/// O diálogo de gerência aberto: o que faz, o alvo e os campos.
struct Dialogo {
    g: Gerencia,
    alvo: String,
    /// Nome que a confirmação digitada pede (nas destrutivas).
    nome: Option<String>,
    rotulo: Entity<InputState>,
    pasta: Entity<InputState>,
    nome_agente: Entity<InputState>,
    args: Entity<InputState>,
    direcao: String,
    tipo: String,
    erro: Option<String>,
}

/// Leitura periódica: o overview e os processos do pane escolhido.
struct Leitura {
    vm: Result<HerdrVm, String>,
    procs: Vec<Value>,
    digitada: bool,
}

pub struct HerdrView {
    env: Env,
    dados: Option<Result<HerdrVm, String>>,
    tarefa: Tarefa,
    sessao: Option<String>,
    filtro: Filtro,
    busca: String,
    sel: Option<String>,
    terminal: Option<(String, Entity<TerminalView>)>,
    procs: Vec<Value>,
    ocupado: bool,
    aviso: Option<(Tone, String, Option<String>)>,
    campos: Option<Campos>,
    limpar_texto: bool,
    confirmar_tecla: Option<String>,
    dialogo: Option<Dialogo>,
    sessoes_aberta: bool,
    /// Sessão a parar (`true`) ou apagar (`false`), esperando confirmação.
    sessao_acao: Option<(String, bool)>,
    /// `HADES_CONFIRM_TYPED`: fechar e apagar pedem o nome digitado.
    digitada: bool,
    mesa: Vec<(String, Entity<TerminalView>)>,
    mesa_ativa: usize,
    historico: Option<Result<Entity<TerminalView>, String>>,
}

impl HerdrView {
    pub fn new(env: Env, cx: &mut Context<Self>) -> Self {
        let (filtro, sessao) = link_inicial();
        let mut v = Self {
            env,
            dados: None,
            tarefa: Tarefa::default(),
            sessao,
            filtro,
            busca: String::new(),
            sel: None,
            terminal: None,
            procs: Vec::new(),
            ocupado: false,
            aviso: None,
            campos: None,
            limpar_texto: false,
            confirmar_tecla: None,
            dialogo: None,
            sessoes_aberta: false,
            sessao_acao: None,
            digitada: true,
            mesa: Vec::new(),
            mesa_ativa: 0,
            historico: None,
        };
        if let Some(pasta) = crate::casca::tomar_busca("herdr", cx)
            .and_then(|b| b.strip_prefix(SHELL_EM).map(str::to_owned))
        {
            v.abrir_shell(pasta, cx);
        }
        v.recarregar(cx);
        recarga_periodica(cx, Self::recarregar);
        v
    }

    fn recarregar(&mut self, cx: &mut Context<Self>) {
        let Some(g) = self.tarefa.iniciar() else {
            return;
        };
        let (env, sessao, sel) = (self.env.clone(), self.sessao.clone(), self.sel.clone());
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    panel_env(env).map(|e| {
                        let v = herdr::overview(&e, sessao.as_deref());
                        let vm = hvm::de(&v);
                        let procs = match (&vm, sel) {
                            (Ok(vm), Some(p)) if vm.pane(&p).is_some() => {
                                herdr_acoes::processos(&e, &vm.sessao, &p)
                            }
                            _ => Vec::new(),
                        };
                        Leitura {
                            vm,
                            procs,
                            digitada: herdr_acoes::confirmacao_digitada(&e),
                        }
                    })
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if !v.tarefa.concluir(g) {
                    return;
                }
                match r {
                    Ok(l) => {
                        v.procs = l.procs;
                        v.digitada = l.digitada;
                        v.aplicar(l.vm, cx);
                    }
                    Err(e) => v.dados = Some(Err(e)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Guarda a leitura; sem pane escolhido (ou com o escolhido sumido), abre o que pede você primeiro.
    fn aplicar(&mut self, vm: Result<HerdrVm, String>, cx: &mut Context<Self>) {
        if let Ok(vm) = &vm {
            let some = self.sel.as_ref().is_none_or(|s| vm.pane(s).is_none());
            if some {
                self.sel = vm
                    .primeiro(self.filtro)
                    .or_else(|| vm.primeiro(Filtro::Todos));
            }
            self.sessao = Some(vm.sessao.clone()).filter(|s| !s.is_empty());
        }
        self.dados = Some(vm);
        self.garantir_terminal(cx);
    }

    fn vm(&self) -> Option<&HerdrVm> {
        self.dados.as_ref().and_then(|d| d.as_ref().ok())
    }

    fn pane_sel(&self) -> Option<PaneVm> {
        let s = self.sel.as_ref()?;
        self.vm()?.pane(s).cloned()
    }

    /// O terminal ao vivo segue o pane escolhido.
    fn garantir_terminal(&mut self, cx: &mut Context<Self>) {
        let (Some(sessao), Some(pane)) = (self.sessao.clone(), self.sel.clone()) else {
            self.terminal = None;
            return;
        };
        let chave = format!("{sessao}/{pane}");
        if self.terminal.as_ref().is_some_and(|(k, _)| *k == chave) {
            return;
        }
        let env = self.env.clone();
        let t = cx.new(|cx| TerminalView::herdr(env, sessao, pane, cx));
        self.terminal = Some((chave, t));
    }

    fn escolher(&mut self, id: String, cx: &mut Context<Self>) {
        self.sel = Some(id);
        self.procs.clear();
        self.garantir_terminal(cx);
        self.tarefa.invalidar();
        self.recarregar(cx);
        cx.notify();
    }

    fn avisar(&mut self, tom: Tone, titulo: impl Into<String>, detalhe: Option<String>) {
        self.aviso = Some((tom, titulo.into(), detalhe));
    }

    /// Roda uma escrita no herdr fora da interface; o resultado vira aviso e a lista é relida.
    fn executar(
        &mut self,
        ok: String,
        f: impl FnOnce(&PanelEnv) -> Result<Option<String>, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.ocupado = true;
        cx.notify();
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { panel_env(env).and_then(|e| f(&e)) })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.ocupado = false;
                match r {
                    Ok(criado) => {
                        v.avisar(Tone::Ok, ok, None);
                        if let Some(id) = criado.filter(|c| herdr_acoes::pane_ok(c)) {
                            v.sel = Some(id);
                        }
                    }
                    Err(e) => v.avisar(Tone::Bad, "O herdr não aceitou", Some(e)),
                }
                v.tarefa.invalidar();
                v.recarregar(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn agir(&mut self, acao: herdr_acoes::Acao, ok: &str, cx: &mut Context<Self>) {
        let (Some(sessao), Some(pane)) = (self.sessao.clone(), self.sel.clone()) else {
            return;
        };
        self.executar(
            ok.to_owned(),
            move |e| herdr_acoes::agir(e, &sessao, &pane, &acao).map(|()| None),
            cx,
        );
    }

    fn tecla(&mut self, t: &str, cx: &mut Context<Self>) {
        if hvm::tecla_perigosa(t) && self.confirmar_tecla.is_none() {
            self.confirmar_tecla = Some(t.to_owned());
            cx.notify();
            return;
        }
        self.confirmar_tecla = None;
        self.agir(
            herdr_acoes::Acao::Teclas(vec![t.to_owned()]),
            &format!("{} enviado", hvm::rotulo_tecla(t)),
            cx,
        );
    }

    fn enviar_texto(&mut self, prompt: bool, cx: &mut Context<Self>) {
        let Some(c) = &self.campos else { return };
        let t = c.texto.read(cx).value().to_string();
        if t.trim().is_empty() {
            return;
        }
        self.limpar_texto = true;
        if prompt {
            self.agir(herdr_acoes::Acao::Prompt(t), "Prompt enviado", cx);
        } else {
            self.agir(herdr_acoes::Acao::Texto(t), "Texto enviado", cx);
        }
    }

    fn renomear_agente(&mut self, cx: &mut Context<Self>) {
        let Some(c) = &self.campos else { return };
        let n = c.nome_agente.read(cx).value().to_string();
        let ok = if n.trim().is_empty() {
            "Nome removido"
        } else {
            "Agente renomeado"
        };
        self.agir(herdr_acoes::Acao::Renomear(n), ok, cx);
    }

    fn abrir_dialogo(
        &mut self,
        g: Gerencia,
        alvo: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let nome = self
            .vm()
            .and_then(|vm| hvm::nome_para_confirmar(vm, g, &alvo));
        let campo = |ph: &str, window: &mut Window, cx: &mut Context<Self>| {
            let ph = ph.to_owned();
            cx.new(|cx| InputState::new(window, cx).placeholder(ph))
        };
        let rotulo_ph = if g.rotulo_obrigatorio() {
            "Nome"
        } else {
            "Nome (opcional)"
        };
        self.dialogo = Some(Dialogo {
            g,
            alvo,
            nome,
            rotulo: campo(rotulo_ph, window, cx),
            pasta: campo("Pasta (opcional, dentro do home)", window, cx),
            nome_agente: campo("Nome do agente (minúsculas, números, _ e -)", window, cx),
            args: campo("Argumentos do agente (separados por espaço)", window, cx),
            direcao: "right".into(),
            tipo: "claude".into(),
            erro: None,
        });
        if let Some(c) = &self.campos {
            c.confirmacao
                .update(cx, |s, cx| s.set_value("", window, cx));
        }
        cx.notify();
    }

    fn confirmar_dialogo(&mut self, cx: &mut Context<Self>) {
        let Some(d) = &self.dialogo else { return };
        let Some(sessao) = self.sessao.clone() else {
            return;
        };
        let f = Formulario {
            rotulo: d.rotulo.read(cx).value().to_string(),
            pasta: d.pasta.read(cx).value().to_string(),
            direcao: d.direcao.clone(),
            nome: d.nome_agente.read(cx).value().to_string(),
            tipo: d.tipo.clone(),
            args: d.args.read(cx).value().to_string(),
        };
        let (g, alvo, nome) = (d.g, d.alvo.clone(), d.nome.clone());
        let confirmacao = self
            .campos
            .as_ref()
            .map(|c| c.confirmacao.read(cx).value().to_string())
            .unwrap_or_default();
        if g.destrutiva() && self.digitada && nome.as_deref() != Some(confirmacao.as_str()) {
            if let Some(d) = self.dialogo.as_mut() {
                d.erro = Some("Digite o nome para confirmar.".into());
            }
            cx.notify();
            return;
        }
        let pedido = hvm::admin(g, &alvo, &f);
        // sem a preferência de digitar, o nome vai pronto (o core confere igual à web)
        let confirmacao = if self.digitada {
            confirmacao
        } else {
            nome.unwrap_or_default()
        };
        self.dialogo = None;
        self.executar(
            format!("{}: feito", g.titulo()),
            move |e| herdr_acoes::admin(e, &sessao, &pedido, &confirmacao),
            cx,
        );
    }

    fn acao_sessao(&mut self, cx: &mut Context<Self>) {
        let Some((nome, parar)) = self.sessao_acao.take() else {
            return;
        };
        let confirmacao = self
            .campos
            .as_ref()
            .map(|c| c.confirmacao.read(cx).value().to_string())
            .unwrap_or_default();
        let confirmacao = if self.digitada {
            confirmacao
        } else {
            nome.clone()
        };
        let ok = if parar {
            "Sessão parada"
        } else {
            "Sessão apagada"
        };
        if self.sessao.as_deref() == Some(nome.as_str()) && !parar {
            self.sessao = None;
        }
        self.executar(
            ok.into(),
            move |e| herdr_acoes::sessao_acao(e, &nome, parar, &confirmacao).map(|()| None),
            cx,
        );
    }

    /// Abre um terminal local na mesa (cliente do herdr ou shell numa pasta).
    fn abrir_local(
        &mut self,
        titulo: String,
        argv: Vec<String>,
        cwd: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let t = cx.new(|cx| TerminalView::pty(argv, cwd, cx));
        self.mesa.push((titulo, t));
        self.mesa_ativa = self.mesa.len() - 1;
        cx.notify();
    }

    fn abrir_cliente(&mut self, cx: &mut Context<Self>) {
        let Some(sessao) = self.sessao.clone() else {
            return;
        };
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let bin = cx
                .background_executor()
                .spawn(async move {
                    panel_env(env).map(|e| hades_panel_core::orquestracao::herdr_bin(&e))
                })
                .await;
            let _ = this.update(cx, |v, cx| match bin {
                Ok(bin) => {
                    let argv = herdr_acoes::argv(&bin, Some(&sessao), &[]);
                    let home = std::env::var_os("HOME")
                        .map(PathBuf::from)
                        .unwrap_or_default();
                    v.abrir_local(format!("herdr · {sessao}"), argv, home, cx);
                }
                Err(e) => v.avisar(Tone::Bad, "O cliente do herdr não abriu", Some(e)),
            });
        })
        .detach();
    }

    fn abrir_shell(&mut self, pasta: String, cx: &mut Context<Self>) {
        let shell = std::env::var("SHELL")
            .ok()
            .filter(|s| s.starts_with('/'))
            .unwrap_or_else(|| "/bin/sh".into());
        let nome = super::cauda(&pasta);
        self.abrir_local(
            format!("shell · {nome}"),
            vec![shell],
            PathBuf::from(pasta),
            cx,
        );
    }

    fn abrir_historico(&mut self, cx: &mut Context<Self>) {
        let (Some(sessao), Some(pane)) = (self.sessao.clone(), self.sel.clone()) else {
            return;
        };
        self.historico = Some(Err("Lendo o histórico…".into()));
        cx.notify();
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    panel_env(env).and_then(|e| {
                        herdr_acoes::historico(&e, &sessao, &pane, herdr_acoes::HISTORICO_PADRAO)
                    })
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.historico = Some(r.map(|t| cx.new(|cx| TerminalView::ansi(&t, 200, cx))));
                cx.notify();
            });
        })
        .detach();
    }

    fn tamanho(&mut self, fixar: bool, cx: &mut Context<Self>) {
        let (Some(sessao), Some(pane)) = (self.sessao.clone(), self.sel.clone()) else {
            return;
        };
        let t = if fixar {
            let Some((cols, linhas)) = self
                .terminal
                .as_ref()
                .and_then(|(_, t)| t.read(cx).grade_visivel())
            else {
                return;
            };
            herdr_acoes::Tamanho::Fixar { cols, linhas }
        } else {
            herdr_acoes::Tamanho::Liberar
        };
        let ok = if fixar {
            "Tamanho do pane fixado à janela"
        } else {
            "Tamanho do pane liberado"
        };
        self.executar(
            ok.into(),
            move |e| herdr_acoes::tamanho(e, &sessao, &pane, t).map(|_| None),
            cx,
        );
    }

    fn garantir_campos(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.campos.is_none() {
            let busca = cx.new(|cx| {
                InputState::new(window, cx).placeholder("Filtrar por nome, caminho, título…")
            });
            cx.subscribe(&busca, |v: &mut Self, s, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    v.busca = s.read(cx).value().to_string();
                    cx.notify();
                }
            })
            .detach();
            let texto = cx.new(|cx| {
                InputState::new(window, cx).placeholder("Prompt ou texto para o terminal")
            });
            let nome_agente = cx
                .new(|cx| InputState::new(window, cx).placeholder("Nome do agente (vazio remove)"));
            let confirmacao = cx.new(|cx| InputState::new(window, cx).placeholder("Nome do alvo"));
            self.campos = Some(Campos {
                busca,
                texto,
                nome_agente,
                confirmacao,
            });
        }
        if std::mem::take(&mut self.limpar_texto)
            && let Some(c) = &self.campos
        {
            c.texto.update(cx, |s, cx| s.set_value("", window, cx));
        }
    }

    fn arvore(&self, vm: &HerdrVm, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let lista = vm.filtrada(self.filtro, &self.busca);
        if lista.is_empty() {
            return EmptyState::new("Nada com esse filtro").into_any_element();
        }
        let mut col = div().flex().flex_col().gap(px(14.0));
        for (wi, w) in lista.iter().enumerate() {
            let mut sec = div().flex().flex_col().gap(px(4.0));
            let (ent1, ent2, ent3) = (cx.entity(), cx.entity(), cx.entity());
            let (w1, w2, w3) = (w.id.clone(), w.id.clone(), w.id.clone());
            sec = sec.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(size::LABEL))
                            .child(SharedString::from(w.rotulo.clone())),
                    )
                    .child(
                        Button::new(("ws-aba", wi), "")
                            .icon(IconName::Plus)
                            .kind(ButtonKind::Ghost)
                            .size(ButtonSize::Xs)
                            .on_click(move |_, window, cx| {
                                let w = w1.clone();
                                ent1.update(cx, |v, cx| {
                                    v.abrir_dialogo(Gerencia::AbaCriar, w, window, cx)
                                });
                            }),
                    )
                    .child(
                        Button::new(("ws-ren", wi), "")
                            .icon(IconName::Pencil)
                            .kind(ButtonKind::Ghost)
                            .size(ButtonSize::Xs)
                            .on_click(move |_, window, cx| {
                                let w = w2.clone();
                                ent2.update(cx, |v, cx| {
                                    v.abrir_dialogo(Gerencia::WorkspaceRenomear, w, window, cx)
                                });
                            }),
                    )
                    .child(
                        Button::new(("ws-fechar", wi), "")
                            .icon(IconName::Trash2)
                            .kind(ButtonKind::GhostDestructive)
                            .size(ButtonSize::Xs)
                            .on_click(move |_, window, cx| {
                                let w = w3.clone();
                                ent3.update(cx, |v, cx| {
                                    v.abrir_dialogo(Gerencia::WorkspaceFechar, w, window, cx)
                                });
                            }),
                    ),
            );
            if !w.worktree.is_empty() {
                sec = sec.child(
                    div()
                        .font_family(FONT_MONO)
                        .text_size(px(size::META))
                        .text_color(p.muted_fg)
                        .truncate()
                        .child(SharedString::from(w.worktree.clone())),
                );
            }
            for a in &w.abas {
                sec = sec.child(
                    div()
                        .pt(px(4.0))
                        .text_size(px(size::META))
                        .text_color(p.muted_fg)
                        .child(SharedString::from(a.rotulo.clone())),
                );
                for pn in &a.panes {
                    let ativo = self.sel.as_deref() == Some(pn.id.as_str());
                    let (rotulo, tom) = hvm::estado(&pn.status);
                    let ent = cx.entity();
                    let id = pn.id.clone();
                    let detalhe = [pn.titulo.clone(), pn.cwd.clone()]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · ");
                    sec = sec.child(
                        div()
                            .id(SharedString::from(format!("pane-{}", pn.id)))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .px(px(8.0))
                            .py(px(6.0))
                            .cursor_pointer()
                            .when_some_bg(ativo.then_some(p.hover))
                            .hover(|s| s.bg(p.hover))
                            .border_l_2()
                            .border_color(if ativo { p.primary } else { p.border })
                            .on_click(move |_, _, cx| {
                                let id = id.clone();
                                ent.update(cx, |v, cx| v.escolher(id, cx));
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        Dot::new(
                                            SharedString::from(format!("dot-{}", pn.id)),
                                            tone(tom),
                                        )
                                        .pulse(pn.status == "blocked"),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .child(SharedString::from(pn.rotulo())),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(size::META))
                                            .text_color(if pn.status == "blocked" {
                                                p.fg
                                            } else {
                                                p.muted_fg
                                            })
                                            .child(rotulo),
                                    ),
                            )
                            .child(
                                div()
                                    .font_family(FONT_MONO)
                                    .text_size(px(size::META))
                                    .text_color(p.muted_fg)
                                    .truncate()
                                    .child(SharedString::from(detalhe)),
                            ),
                    );
                }
            }
            col = col.child(sec);
        }
        col.into_any_element()
    }

    fn detalhe(&self, pn: &PaneVm, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let Some(c) = &self.campos else {
            return div().into_any_element();
        };
        let (rotulo, tom) = hvm::estado(&pn.status);
        let mut col = div().flex().flex_col().gap(px(12.0)).min_w_0();
        let mut topo = div()
            .ancora_tour("herdr-terminal")
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(size::SECTION))
                    .child(SharedString::from(pn.rotulo())),
            );
        if !pn.agente.is_empty() && !pn.nome.is_empty() {
            topo = topo.child(
                div()
                    .text_color(p.muted_fg)
                    .child(SharedString::from(pn.agente.clone())),
            );
        }
        topo = topo
            .child(
                div()
                    .font_family(FONT_MONO)
                    .text_size(px(size::META))
                    .text_color(p.muted_fg)
                    .child(SharedString::from(pn.id.clone())),
            )
            .child(div().flex_1())
            .child(StatusBadge::new(rotulo, tone(tom)));
        col = col.child(topo);
        let mut meta = Vec::new();
        if !pn.titulo.is_empty() {
            meta.push(pn.titulo.clone());
        }
        if !pn.cwd.is_empty() {
            meta.push(pn.cwd.clone());
        }
        if let Some(fg) = self.procs.first() {
            let cmd = super::texto(&fg["cmd"]);
            let nome = if cmd.is_empty() {
                super::texto(&fg["name"])
            } else {
                cmd
            };
            let mais = if self.procs.len() > 1 {
                format!(" (+{})", self.procs.len() - 1)
            } else {
                String::new()
            };
            meta.push(format!(
                "primeiro plano: {nome} · pid {}{mais}",
                super::texto(&fg["pid"])
            ));
        }
        col = col.child(
            div()
                .ancora_tour("herdr-terminal")
                .flex()
                .flex_col()
                .gap(px(2.0))
                .font_family(FONT_MONO)
                .text_size(px(size::META))
                .text_color(p.muted_fg)
                .children(meta.into_iter().map(|m| div().truncate().child(m))),
        );
        if let Some((_, t)) = &self.terminal {
            col = col.child(
                div()
                    .flex()
                    .flex_col()
                    .h(px(ALTURA_TERMINAL))
                    .child(t.clone()),
            );
        }
        let ent = cx.entity();
        let barra_term = div()
            .flex()
            .flex_wrap()
            .gap(px(6.0))
            .child(ancora(
                "herdr-saida",
                self.botao(
                    "historico",
                    "Histórico (500 linhas)",
                    IconName::History,
                    ButtonKind::Secondary,
                    cx,
                    |v, _, cx| v.abrir_historico(cx),
                ),
            ))
            .child(self.botao(
                "fixar",
                "Fixar o tamanho à janela",
                IconName::Maximize2,
                ButtonKind::Ghost,
                cx,
                |v, _, cx| v.tamanho(true, cx),
            ))
            .child(self.botao(
                "liberar",
                "Liberar o tamanho",
                IconName::Minimize2,
                ButtonKind::Ghost,
                cx,
                |v, _, cx| v.tamanho(false, cx),
            ))
            .child(self.botao(
                "cliente",
                "Abrir o cliente do herdr",
                IconName::Server,
                ButtonKind::Secondary,
                cx,
                |v, _, cx| v.abrir_cliente(cx),
            ));
        let barra_term = if pn.cwd.starts_with('/') {
            let pasta = pn.cwd.clone();
            let e2 = ent.clone();
            barra_term.child(
                Button::new("shell", "Abrir terminal na pasta")
                    .icon(IconName::SquareTerminal)
                    .size(ButtonSize::Xs)
                    .on_click(move |_, _, cx| {
                        let pasta = pasta.clone();
                        e2.update(cx, |v, cx| v.abrir_shell(pasta, cx));
                    }),
            )
        } else {
            barra_term
        };
        col = col.child(barra_term);
        if pn.status == "blocked" {
            let mut rapidas = div()
                .ancora_tour("herdr-teclas")
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .child(div().text_size(px(size::META)).child("Espera por você:"));
            for n in ["1", "2", "3"] {
                let e = ent.clone();
                rapidas = rapidas.child(
                    Button::new(("rapida", n.as_bytes()[0] as usize), n)
                        .size(ButtonSize::Icon)
                        .on_click(move |_, _, cx| {
                            e.update(cx, |v, cx| {
                                v.agir(
                                    herdr_acoes::Acao::Texto(n.into()),
                                    &format!("{n} enviado"),
                                    cx,
                                )
                            });
                        }),
                );
            }
            for k in ["y", "n"] {
                let e = ent.clone();
                rapidas = rapidas.child(
                    Button::new(("rapida-k", k.as_bytes()[0] as usize), k)
                        .size(ButtonSize::Icon)
                        .on_click(move |_, _, cx| e.update(cx, |v, cx| v.tecla(k, cx))),
                );
            }
            col = col.child(rapidas);
        }
        col = col.child(ancora("herdr-enviar", TextField::new(&c.texto)));
        let mut envio = div()
            .ancora_tour("herdr-enviar")
            .flex()
            .flex_wrap()
            .gap(px(8.0));
        if pn.tem_agente() {
            envio = envio.child(self.botao(
                "prompt",
                "Enviar prompt",
                IconName::SendHorizontal,
                ButtonKind::Primary,
                cx,
                |v, _, cx| v.enviar_texto(true, cx),
            ));
        }
        envio = envio.child(self.botao(
            "texto",
            "Digitar sem Enter",
            IconName::Type,
            ButtonKind::Secondary,
            cx,
            |v, _, cx| v.enviar_texto(false, cx),
        ));
        col = col.child(envio);
        let mut teclas = div()
            .ancora_tour("herdr-teclas")
            .flex()
            .flex_wrap()
            .gap(px(6.0));
        for (i, k) in herdr_acoes::TECLAS_TELA.iter().enumerate() {
            let e = ent.clone();
            let kind = if hvm::tecla_perigosa(k) {
                ButtonKind::GhostDestructive
            } else {
                ButtonKind::Secondary
            };
            teclas = teclas.child(
                Button::new(("tecla", i), hvm::rotulo_tecla(k).to_owned())
                    .kind(kind)
                    .size(ButtonSize::Xs)
                    .on_click(move |_, _, cx| e.update(cx, |v, cx| v.tecla(k, cx))),
            );
        }
        col = col.child(teclas);
        let mut ger = div().flex().flex_wrap().gap(px(6.0));
        let mut op =
            |id: &'static str, rotulo: &'static str, icone, kind, g: Gerencia, alvo: String| {
                let e = ent.clone();
                ger = std::mem::replace(&mut ger, div()).child(
                    Button::new(id, rotulo)
                        .icon(icone)
                        .kind(kind)
                        .size(ButtonSize::Xs)
                        .on_click(move |_, window, cx| {
                            let a = alvo.clone();
                            e.update(cx, |v, cx| v.abrir_dialogo(g, a, window, cx));
                        }),
                );
            };
        if !pn.tem_agente() {
            op(
                "ag",
                "Iniciar agente",
                IconName::Play,
                ButtonKind::Secondary,
                Gerencia::AgenteIniciar,
                pn.id.clone(),
            );
        }
        op(
            "div",
            "Dividir",
            IconName::Columns2,
            ButtonKind::Secondary,
            Gerencia::PaneDividir,
            pn.id.clone(),
        );
        op(
            "renp",
            "Renomear painel",
            IconName::Pencil,
            ButtonKind::Secondary,
            Gerencia::PaneRenomear,
            pn.id.clone(),
        );
        op(
            "rena",
            "Renomear aba",
            IconName::Pencil,
            ButtonKind::Secondary,
            Gerencia::AbaRenomear,
            pn.aba.clone(),
        );
        op(
            "fecp",
            "Fechar painel",
            IconName::X,
            ButtonKind::GhostDestructive,
            Gerencia::PaneFechar,
            pn.id.clone(),
        );
        op(
            "feca",
            "Fechar aba",
            IconName::X,
            ButtonKind::GhostDestructive,
            Gerencia::AbaFechar,
            pn.aba.clone(),
        );
        col = col.child(ger);
        if pn.tem_agente() {
            col = col.child(
                div()
                    .ancora_tour("herdr-renomear")
                    .flex()
                    .items_end()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .child(TextField::new(&c.nome_agente).label("Nome do agente")),
                    )
                    .child(self.botao(
                        "renomear",
                        "Renomear",
                        IconName::Pencil,
                        ButtonKind::Secondary,
                        cx,
                        |v, _, cx| v.renomear_agente(cx),
                    )),
            );
        }
        let _ = window;
        col.into_any_element()
    }

    fn botao(
        &self,
        id: &'static str,
        rotulo: &'static str,
        icone: IconName,
        kind: ButtonKind,
        cx: &mut Context<Self>,
        f: fn(&mut Self, &mut Window, &mut Context<Self>),
    ) -> Button {
        let e = cx.entity();
        let b = Button::new(id, rotulo)
            .icon(icone)
            .kind(kind)
            .size(ButtonSize::Xs)
            .on_click(move |_, window, cx| e.update(cx, |v, cx| f(v, window, cx)));
        if self.ocupado { b.loading(true) } else { b }
    }

    fn mesa(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.mesa.is_empty() {
            return None;
        }
        let ativa = self.mesa_ativa.min(self.mesa.len() - 1);
        let (sel, fechar) = (cx.entity(), cx.entity());
        let titulos: Vec<String> = self
            .mesa
            .iter()
            .map(|(t, e)| {
                if e.read(cx).saiu() {
                    format!("{t} (saiu)")
                } else {
                    t.clone()
                }
            })
            .collect();
        let card = Card::new()
            .title("Terminais")
            .meta("rodam aqui no app; fechar encerra o processo")
            .action(ancora(
                "herdr-vivas",
                Button::new("mesa-fechar", "Fechar")
                    .icon(IconName::X)
                    .kind(ButtonKind::GhostDestructive)
                    .size(ButtonSize::Xs)
                    .on_click(move |_, _, cx| {
                        fechar.update(cx, |v, cx| {
                            let i = v.mesa_ativa.min(v.mesa.len().saturating_sub(1));
                            if i < v.mesa.len() {
                                let (_, t) = v.mesa.remove(i);
                                t.update(cx, |t, cx| t.encerrar(cx));
                            }
                            v.mesa_ativa = i.saturating_sub(1);
                            cx.notify();
                        });
                    }),
            ))
            .child(ancora(
                "herdr-abas",
                Segmented::new("mesa-abas", titulos)
                    .selected(ativa)
                    .on_select(move |i, _, cx| {
                        sel.update(cx, |v, cx| {
                            v.mesa_ativa = i;
                            cx.notify();
                        });
                    }),
            ))
            .child(
                div()
                    .ancora_tour("herdr-mesa")
                    .flex()
                    .flex_col()
                    .h(px(ALTURA_TERMINAL))
                    .child(self.mesa[ativa].1.clone()),
            );
        Some(card.into_any_element())
    }

    fn sheet_sessoes(&self, vm: &HerdrVm, cx: &mut Context<Self>) -> Sheet {
        let p = palette(cx);
        let fechar = cx.entity();
        let mut s = Sheet::new("herdr-sessoes", "Sessões do herdr")
            .meta("Cada sessão é um servidor herdr com seus workspaces; parar encerra todos os terminais dela.")
            .width(560.0)
            .on_close(move |_, cx| {
                fechar.update(cx, |v, cx| {
                    v.sessoes_aberta = false;
                    cx.notify();
                })
            });
        let linhas = vm.sessoes.iter().enumerate().map(|(i, x)| {
            let (e1, e2) = (cx.entity(), cx.entity());
            let (n1, n2) = (x.nome.clone(), x.nome.clone());
            let acao = if x.rodando {
                Button::new(("sess-parar", i), "Parar")
                    .icon(IconName::Power)
                    .kind(ButtonKind::Destructive)
                    .size(ButtonSize::Xs)
                    .on_click(move |_, window, cx| {
                        let n = n1.clone();
                        e1.update(cx, |v, cx| v.pedir_sessao(n, true, window, cx));
                    })
            } else {
                Button::new(("sess-apagar", i), "Apagar")
                    .icon(IconName::Trash2)
                    .kind(ButtonKind::Destructive)
                    .size(ButtonSize::Xs)
                    .on_click(move |_, window, cx| {
                        let n = n2.clone();
                        e2.update(cx, |v, cx| v.pedir_sessao(n, false, window, cx));
                    })
            };
            let detalhe = format!(
                "{} · {} trabalhando · {} esperam você{}",
                super::plural(x.agentes, "agente", "agentes"),
                x.trabalhando,
                x.bloqueados,
                if x.padrao { " · padrão" } else { "" }
            );
            div()
                .flex()
                .items_center()
                .gap(px(10.0))
                .py(px(10.0))
                .border_b_1()
                .border_color(p.border)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(SharedString::from(x.nome.clone()))
                        .child(
                            div()
                                .text_size(px(size::META))
                                .text_color(p.muted_fg)
                                .child(detalhe),
                        ),
                )
                .child(StatusBadge::new(
                    if x.rodando { "Rodando" } else { "Parada" },
                    if x.rodando { Tone::Ok } else { Tone::Neutral },
                ))
                .child(acao)
        });
        s = s.child(div().px(px(24.0)).py(px(12.0)).children(linhas));
        s
    }

    fn pedir_sessao(
        &mut self,
        nome: String,
        parar: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(c) = &self.campos {
            c.confirmacao
                .update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.sessao_acao = Some((nome, parar));
        cx.notify();
    }

    fn sheet_dialogo(&self, d: &Dialogo, cx: &mut Context<Self>) -> Sheet {
        let p = palette(cx);
        let (fechar, ok) = (cx.entity(), cx.entity());
        let mut corpo = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .px(px(24.0))
            .py(px(16.0))
            .child(div().text_color(p.muted_fg).child(d.g.descricao()));
        for campo in d.g.campos() {
            corpo = corpo.child(match campo {
                Campo::Rotulo => TextField::new(&d.rotulo).label("Nome").into_any_element(),
                Campo::Pasta => TextField::new(&d.pasta).label("Pasta").into_any_element(),
                Campo::Nome => TextField::new(&d.nome_agente)
                    .label("Nome do agente")
                    .into_any_element(),
                Campo::Args => TextField::new(&d.args)
                    .label("Argumentos")
                    .into_any_element(),
                Campo::Direcao => {
                    let e = cx.entity();
                    Select::new(
                        "dir",
                        [
                            SelectOption::new("right", "Para a direita"),
                            SelectOption::new("down", "Para baixo"),
                        ],
                    )
                    .label("Direção")
                    .value(d.direcao.clone())
                    .on_change(move |v, _, cx| {
                        let v = v.to_string();
                        e.update(cx, |s, cx| {
                            if let Some(d) = s.dialogo.as_mut() {
                                d.direcao = v;
                            }
                            cx.notify();
                        });
                    })
                    .into_any_element()
                }
                Campo::Tipo => {
                    let e = cx.entity();
                    Select::new(
                        "tipo",
                        herdr_acoes::TIPOS_AGENTE
                            .iter()
                            .map(|t| SelectOption::new(*t, *t)),
                    )
                    .label("Agente")
                    .value(d.tipo.clone())
                    .on_change(move |v, _, cx| {
                        let v = v.to_string();
                        e.update(cx, |s, cx| {
                            if let Some(d) = s.dialogo.as_mut() {
                                d.tipo = v;
                            }
                            cx.notify();
                        });
                    })
                    .into_any_element()
                }
            });
        }
        if d.g.destrutiva()
            && self.digitada
            && let (Some(nome), Some(c)) = (&d.nome, &self.campos)
        {
            corpo = corpo.child(
                TextField::new(&c.confirmacao)
                    .label(format!("Digite {nome} para confirmar"))
                    .error_opt(d.erro.clone()),
            );
        } else if let Some(e) = &d.erro {
            corpo = corpo.child(div().text_color(p.bad).child(SharedString::from(e.clone())));
        }
        let rotulo = if d.g.destrutiva() {
            "Fechar"
        } else {
            "Confirmar"
        };
        let kind = if d.g.destrutiva() {
            ButtonKind::Destructive
        } else {
            ButtonKind::Primary
        };
        Sheet::new("herdr-gerencia", d.g.titulo())
            .meta(SharedString::from(d.alvo.clone()))
            .width(520.0)
            .on_close(move |_, cx| {
                fechar.update(cx, |v, cx| {
                    v.dialogo = None;
                    cx.notify();
                })
            })
            .footer(
                Button::new("gerencia-ok", rotulo)
                    .kind(kind)
                    .on_click(move |_, _, cx| ok.update(cx, |v, cx| v.confirmar_dialogo(cx))),
            )
            .child(corpo)
    }

    fn sobreposicoes(
        &self,
        raiz: gpui::Stateful<gpui::Div>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let mut raiz = raiz;
        if self.sessoes_aberta
            && let Some(vm) = self.vm()
        {
            raiz = raiz.child(self.sheet_sessoes(vm, cx));
        }
        if let Some(d) = &self.dialogo {
            raiz = raiz.child(self.sheet_dialogo(d, cx));
        }
        if let Some(h) = &self.historico {
            let fechar = cx.entity();
            let corpo: AnyElement = match h {
                Ok(t) => div()
                    .flex()
                    .flex_col()
                    .h(px(640.0))
                    .px(px(16.0))
                    .py(px(12.0))
                    .child(t.clone())
                    .into_any_element(),
                Err(e) => EmptyState::new(SharedString::from(e.clone())).into_any_element(),
            };
            raiz = raiz.child(
                Sheet::new("herdr-historico", "Histórico do pane")
                    .meta(self.sel.clone().unwrap_or_default())
                    .width(980.0)
                    .on_close(move |_, cx| {
                        fechar.update(cx, |v, cx| {
                            v.historico = None;
                            cx.notify();
                        })
                    })
                    .child(corpo),
            );
        }
        if let Some((nome, parar)) = self.sessao_acao.clone() {
            let (ok, nao) = (cx.entity(), cx.entity());
            let titulo = if parar {
                format!("Parar a sessão {nome}?")
            } else {
                format!("Apagar a sessão {nome}?")
            };
            let detalhe = if parar {
                "Encerra o servidor herdr da sessão e todos os terminais dela, inclusive agentes trabalhando."
            } else {
                "Apaga a sessão parada do herdr (workspaces e layout salvos)."
            };
            let mut corpo = div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .px(px(24.0))
                .py(px(16.0))
                .child(detalhe);
            if self.digitada
                && let Some(c) = &self.campos
            {
                corpo = corpo.child(
                    TextField::new(&c.confirmacao).label(format!("Digite {nome} para confirmar")),
                );
            }
            raiz = raiz.child(
                Sheet::new("herdr-sessao-confirmar", titulo)
                    .width(480.0)
                    .on_close(move |_, cx| {
                        nao.update(cx, |v, cx| {
                            v.sessao_acao = None;
                            cx.notify();
                        })
                    })
                    .footer(
                        Button::new("sessao-ok", if parar { "Parar" } else { "Apagar" })
                            .kind(ButtonKind::Destructive)
                            .on_click(move |_, _, cx| ok.update(cx, |v, cx| v.acao_sessao(cx))),
                    )
                    .child(corpo),
            );
        }
        if let Some(t) = self.confirmar_tecla.clone() {
            let (ok, nao) = (cx.entity(), cx.entity());
            let alvo = self.pane_sel().map(|p| p.rotulo()).unwrap_or_default();
            let r = hvm::rotulo_tecla(&t).to_owned();
            raiz = raiz.child(
                Confirm::new(format!("Enviar {r} para {alvo}?"))
                    .detail(format!(
                        "{r} vai para o terminal de {alvo} e pode interromper o que ele faz."
                    ))
                    .confirm_label(format!("Enviar {r}"))
                    .on_confirm(move |_, _, cx| {
                        let t = t.clone();
                        ok.update(cx, |v, cx| v.tecla(&t, cx));
                    })
                    .on_cancel(move |_, _, cx| {
                        nao.update(cx, |v, cx| {
                            v.confirmar_tecla = None;
                            cx.notify();
                        })
                    }),
            );
        }
        if let Some((tom, titulo, detalhe)) = &self.aviso {
            let fechar = cx.entity();
            let mut t =
                Toast::new("herdr-aviso", *tom, titulo.clone()).on_close(move |_, _, cx| {
                    fechar.update(cx, |v, cx| {
                        v.aviso = None;
                        cx.notify();
                    })
                });
            if let Some(d) = detalhe {
                t = t.description(d.clone());
            }
            raiz = raiz.child(div().absolute().bottom(px(24.0)).right(px(16.0)).child(t));
        }
        raiz
    }
}

/// Fundo condicional sem quebrar a cadeia do builder.
trait FundoSe: Styled + Sized {
    fn when_some_bg(self, c: Option<gpui::Hsla>) -> Self {
        match c {
            Some(c) => self.bg(c),
            None => self,
        }
    }
}

impl<T: Styled> FundoSe for T {}

impl Render for HerdrView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.garantir_campos(window, cx);
        let p = palette(cx);
        let header = ancora(
            "tour-herdr",
            PageHeader::new("Herdr")
                .description(
                    "Workspaces e agentes do herdr: acompanhe a saída, mande prompt e teclas, gerencie as sessões",
                )
                .action(tours::botao("herdr", cx)),
        );
        let mut corpo: Vec<AnyElement> = Vec::new();
        match self.dados.clone() {
            None => corpo.push(EmptyState::new("Lendo o herdr…").into_any_element()),
            Some(Err(e)) => corpo.push(
                ancora(
                    "herdr-fora",
                    EmptyState::new("herdr não encontrado").hint(e),
                )
                .into_any_element(),
            ),
            Some(Ok(vm)) => {
                let (esperam, trabalham) = vm.contagem();
                let ent = cx.entity();
                corpo.push(resumo(&vm, esperam, trabalham, &p).into_any_element());
                let mut barra = div()
                    .flex()
                    .flex_wrap()
                    .items_end()
                    .gap(px(10.0))
                    .child(ancora(
                        "herdr-filtros",
                        Segmented::new(
                            "herdr-filtro",
                            [
                                "Todos".to_owned(),
                                format!("Esperando você ({esperam})"),
                                format!("Trabalhando ({trabalham})"),
                            ],
                        )
                        .selected(self.filtro.indice())
                        .on_select(move |i, _, cx| {
                            ent.update(cx, |v, cx| {
                                v.filtro = Filtro::de_indice(i);
                                cx.notify();
                            })
                        }),
                    ));
                if vm.sessoes.len() > 1 {
                    let ent = cx.entity();
                    barra = barra.child(
                        div().ancora_tour("herdr-sessoes").w(px(200.0)).child(
                            Select::new(
                                "herdr-sessao",
                                vm.sessoes
                                    .iter()
                                    .map(|s| SelectOption::new(s.nome.clone(), s.nome.clone())),
                            )
                            .value(vm.sessao.clone())
                            .on_change(move |s, _, cx| {
                                let s = s.to_string();
                                ent.update(cx, |v, cx| {
                                    v.sessao = Some(s);
                                    v.sel = None;
                                    v.terminal = None;
                                    v.tarefa.invalidar();
                                    v.recarregar(cx);
                                })
                            }),
                        ),
                    );
                }
                if let Some(c) = &self.campos {
                    barra = barra.child(
                        div()
                            .ancora_tour("herdr-filtros")
                            .w(px(280.0))
                            .child(TextField::new(&c.busca)),
                    );
                }
                let (e1, e2, e3) = (cx.entity(), cx.entity(), cx.entity());
                barra = barra
                    .child(div().flex_1())
                    .child(ancora(
                        "herdr-sessoes",
                        Button::new("sessoes", "Sessões")
                            .icon(IconName::Server)
                            .size(ButtonSize::Xs)
                            .on_click(move |_, _, cx| {
                                e1.update(cx, |v, cx| {
                                    v.sessoes_aberta = true;
                                    cx.notify();
                                })
                            }),
                    ))
                    .child(
                        Button::new("novo-ws", "Novo workspace")
                            .icon(IconName::Plus)
                            .size(ButtonSize::Xs)
                            .on_click(move |_, window, cx| {
                                e2.update(cx, |v, cx| {
                                    v.abrir_dialogo(
                                        Gerencia::WorkspaceCriar,
                                        String::new(),
                                        window,
                                        cx,
                                    )
                                })
                            }),
                    )
                    .child(
                        Button::new("atualizar", "Atualizar")
                            .icon(IconName::RefreshCw)
                            .kind(ButtonKind::Ghost)
                            .size(ButtonSize::Xs)
                            .on_click(move |_, _, cx| {
                                e3.update(cx, |v, cx| {
                                    v.tarefa.invalidar();
                                    v.recarregar(cx);
                                })
                            }),
                    );
                corpo.push(barra.into_any_element());
                if !vm.motivo.is_empty() {
                    corpo.push(
                        ancora(
                            "herdr-fora",
                            EmptyState::new(SharedString::from(vm.motivo.clone())).hint(
                                "Suba o servidor com `herdr server` ou abra o cliente do herdr.",
                            ),
                        )
                        .into_any_element(),
                    );
                }
                let lista = self.arvore(&vm, cx);
                let detalhe = match self.pane_sel() {
                    Some(pn) => self.detalhe(&pn, window, cx),
                    None => EmptyState::new("Escolha um terminal")
                        .hint("Os panes da sessão aparecem à esquerda.")
                        .into_any_element(),
                };
                corpo.push(
                    div()
                        .flex()
                        .gap(px(24.0))
                        .items_start()
                        .child(
                            div()
                                .ancora_tour("herdr-workspaces")
                                .w(px(320.0))
                                .flex_shrink_0()
                                .child(
                                    Card::new()
                                        .title("Workspaces")
                                        .meta("atualiza a cada 5 s")
                                        .child(lista),
                                ),
                        )
                        .child(
                            div()
                                .ancora_tour("herdr-detalhe")
                                .flex_1()
                                .min_w_0()
                                .child(detalhe),
                        )
                        .into_any_element(),
                );
                if let Some(m) = self.mesa(cx) {
                    corpo.push(m);
                }
            }
        }
        let raiz = div()
            .id("herdr-raiz")
            .relative()
            .flex_1()
            .min_w_0()
            .flex()
            .text_color(p.fg)
            .child(Page::new("herdr").header(header).children(corpo));
        self.sobreposicoes(raiz, cx)
    }
}

/// O resumo do topo (`herdr-estado`): quem espera, quem trabalha, agentes, terminais sem agente e a sessão aberta.
fn resumo(vm: &HerdrVm, esperam: usize, trabalham: usize, p: &hades_ui::Palette) -> gpui::Div {
    let agentes = vm.panes().filter(|pn| pn.tem_agente()).count();
    let sem = vm.panes().count() - agentes;
    let mut partes = vec![
        format!("{esperam} esperando você"),
        format!("{trabalham} trabalhando"),
        crate::vm::plural(agentes, "agente", "agentes"),
        crate::vm::plural(sem, "terminal sem agente", "terminais sem agente"),
    ];
    if !vm.sessao.is_empty() {
        partes.push(format!("sessão {}", vm.sessao));
    }
    div()
        .ancora_tour("herdr-estado")
        .text_size(px(size::META))
        .text_color(p.muted_fg)
        .child(partes.join(" · "))
}
