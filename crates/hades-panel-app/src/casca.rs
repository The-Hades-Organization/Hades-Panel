//! A casca do painel: os serviços que qualquer tela usa sem conhecer a janela (`useApp` de `kit/panel/ui/app.tsx`):
//! lançar ações, confirmar com as travas do dono, avisar em toast, abrir a folha de um job ou de um log, interromper
//! um job, registrar comandos na paleta Ctrl K e saber se a tela está congelada.
//!
//! Tudo passa por funções livres sobre `&mut App`; a entidade [`Casca`] fica num global e é desenhada pelo
//! `PanelView` por cima da página. Nada aqui faz IO na thread da interface.
//!
//! # Como uma tela usa
//!
//! Lançar uma ação com argumentos (o CLI é `hades panel action <id> k=v ... --json`; veja [`crate::acoes::Pedido`]):
//!
//! ```ignore
//! use crate::acoes::Pedido;
//! use crate::confirmacao::Confirmacao;
//!
//! let p = Pedido::new("review")
//!     .arg("cmd", "review-pr")
//!     .arg("model", "opus")
//!     .arg("post", true)
//!     .lista("pr", ["123"])
//!     .confirmar(Confirmacao::new("Revisar a PR 123?").rotulo("Revisar"));
//! casca::lancar(p, cx); // confirma, roda fora da UI, avisa "Ação iniciada" com "Ver execução"
//! // ou, para saber o job: None se o dono cancelou
//! casca::lancar_com(p, cx, |r, cx| if let Some(Resultado::Lancada { job, .. }) = r { /* … */ });
//! ```
//!
//! Sem `.confirmar(..)` vale a confirmação do catálogo (`confirm` de `action-cli.ts:27-48`), com o rótulo da ação.
//!
//! Abrir a folha de um job (log ao vivo, copiar, Interromper): `casca::abrir_job(id, cx)`. Interromper direto (com a
//! confirmação perigosa do web): `casca::parar_job(id, titulo, cx)`. Para mostrar o log dentro da página, crie um
//! `Entity<crate::job_ao_vivo::JobAoVivo>` e renderize-o (é o que a página Execuções faz).
//!
//! Abrir um log ou documento numa folha: `casca::abrir_log("svc:api", "api", cx)` (as fontes de
//! `hades_panel_core::logs::read_log`).
//!
//! Confirmar outra coisa que não uma ação: `casca::confirmar(Confirmacao::new(..).perigo().digitar(nome), |window,
//! cx| { … }, cx)`. `perigo()` segura 1,2 s com `HADES_CONFIRM_HOLD` ligado; `digitar(nome)` pede o nome com
//! `HADES_CONFIRM_TYPED` ligado. As preferências são relidas da configuração a cada diálogo.
//!
//! Avisar: `casca::avisar(Aviso::new(Tom::Ok, "Salvo").detalhe("…"), cx)`; `.job(id)` põe "Ver execução".
//!
//! Comandos na paleta: no `new` da tela, `casca::registrar_comandos("reviews", vec![ComandoPagina::new("lancar",
//! "Revisões", "Lançar revisão", IconName::Play, |window, cx| { … })], cx)`. O dono é o id da página; a casca tira os
//! comandos dele quando o trilho sai da página. Comando de vida longa (fora de página) usa outro dono e
//! `casca::limpar_comandos` quando não valer mais.
//!
//! Recarga periódica: `crate::telas::recarga_periodica` já pula o tique quando a tela está congelada
//! ([`congelado`]); laço próprio deve consultar `casca::congelado(cx)` do mesmo jeito.

use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, Global, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Render, SharedString, StatefulInteractiveElement,
    Styled, Subscription, Window, div, px, relative,
};
use gpui_component::input::{Input, InputEvent, InputState};
use hades_core::Env;
use hades_panel_core::vivo::Sistema;
use hades_panel_core::{jobs, leitura, logs};
use hades_ui::components::{Button, ButtonKind, ButtonSize, LogView, PaletteItem, Sheet, Toast};
use hades_ui::icons::{Icon, IconName};
use hades_ui::palette;
use hades_ui::tokens::{FONT_HEADING, FONT_MONO, Palette, size};

use crate::acoes::{self, Acao, Pedido, Resultado};
use crate::casca_vm::{self, Aviso, Avisos, sem_interrogacao};
use crate::confirmacao::{Confirmacao, Prefs, Segurar};
use crate::job_ao_vivo::JobAoVivo;
use crate::jobs_vm::{JobVm, terminados};
use crate::telas::{panel_env, tone};
use crate::vm::Tom;

/// Releitura dos jobs para avisar quando um termina (o `refresh` de 3 s do web, aqui mais espaçado).
const JOBS_MS: u64 = 5000;
/// Releitura da folha de log aberta.
const LOG_MS: u64 = 3000;
/// Passo da animação de segurar.
const TIQUE_MS: u64 = 30;

type AoConfirmar = Box<dyn FnOnce(&mut Window, &mut App)>;
type AoCancelar = Box<dyn FnOnce(&mut App)>;
/// O que `lancar_com` chama no fim: o resultado, ou `None` quando o dono cancelou.
type Depois = Box<dyn FnOnce(Option<Resultado>, &mut App)>;
type Rodar = Rc<dyn Fn(&mut Window, &mut App)>;

/// Um comando que uma página põe na paleta Ctrl K enquanto está aberta.
#[derive(Clone)]
pub struct ComandoPagina {
    pub id: String,
    pub grupo: String,
    pub rotulo: String,
    pub icone: IconName,
    pub descricao: Option<String>,
    pub rodar: Rodar,
}

impl ComandoPagina {
    pub fn new(
        id: impl Into<String>,
        grupo: impl Into<String>,
        rotulo: impl Into<String>,
        icone: IconName,
        rodar: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            grupo: grupo.into(),
            rotulo: rotulo.into(),
            icone,
            descricao: None,
            rodar: Rc::new(rodar),
        }
    }

    pub fn descricao(mut self, d: impl Into<String>) -> Self {
        self.descricao = Some(d.into());
        self
    }
}

/// O que a casca avisa ao `PanelView`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventoCasca {
    /// Uma ação foi lançada ou um job parado: a amostra deve ser relida.
    Mudou,
    /// Uma tela pediu para abrir a página `id` (o `go` do web).
    Ir(String),
}

struct Aberta {
    c: Confirmacao,
    ao_confirmar: Option<AoConfirmar>,
    ao_cancelar: Option<AoCancelar>,
    segurar: Segurar,
    campo: Option<(Entity<InputState>, Subscription)>,
}

struct FolhaLog {
    src: String,
    titulo: String,
    texto: Option<Result<String, String>>,
    geracao: u64,
}

pub struct Casca {
    env: Env,
    acoes: Vec<Acao>,
    prefs: Prefs,
    confirmacao: Option<Aberta>,
    avisos: Avisos,
    folha_job: Option<Entity<JobAoVivo>>,
    folha_log: Option<FolhaLog>,
    geracao_log: u64,
    comandos: Vec<(String, ComandoPagina)>,
    congelado: bool,
    estados_jobs: HashMap<String, String>,
    relogio: Instant,
    busca: Option<(String, String)>,
}

struct CascaGlobal(Entity<Casca>);

impl Global for CascaGlobal {}

impl EventEmitter<EventoCasca> for Casca {}

/// A casca da janela, se já instalada.
pub fn casca(cx: &App) -> Option<Entity<Casca>> {
    cx.try_global::<CascaGlobal>().map(|g| g.0.clone())
}

/// Cria a casca e a deixa no global. O `PanelView` chama uma vez.
pub fn instalar(env: Env, cx: &mut App) -> Entity<Casca> {
    let e = cx.new(|cx| Casca::new(env, cx));
    cx.set_global(CascaGlobal(e.clone()));
    e
}

fn com(cx: &mut App, f: impl FnOnce(&mut Casca, &mut Context<Casca>)) {
    if let Some(c) = casca(cx) {
        c.update(cx, f);
    }
}

/// Lança a ação: confirma antes (a do pedido ou a do catálogo), roda o CLI fora da thread da interface e avisa.
pub fn lancar(p: Pedido, cx: &mut App) {
    lancar_com(p, cx, |_, _| {});
}

/// Como [`lancar`], chamando `depois` com o resultado (o id do job em `Resultado::Lancada`), ou `None` quando o dono
/// cancelou a confirmação.
pub fn lancar_com(
    p: Pedido,
    cx: &mut App,
    depois: impl FnOnce(Option<Resultado>, &mut App) + 'static,
) {
    let Some(c) = casca(cx) else {
        return;
    };
    c.update(cx, |v, cx| v.pedir(p, Box::new(depois), cx));
}

/// Pede a confirmação `c`; `ao_confirmar` roda só se o dono confirmar.
pub fn confirmar(
    c: Confirmacao,
    ao_confirmar: impl FnOnce(&mut Window, &mut App) + 'static,
    cx: &mut App,
) {
    com(cx, |v, cx| {
        v.abrir_confirmacao(c, Box::new(ao_confirmar), None, cx)
    });
}

/// Mostra um toast.
pub fn avisar(a: Aviso, cx: &mut App) {
    com(cx, |v, cx| v.avisar(a, cx));
}

/// Abre a folha do job `id`: estado, log ao vivo, copiar e Interromper.
pub fn abrir_job(id: impl Into<String>, cx: &mut App) {
    let id = id.into();
    com(cx, |v, cx| {
        let env = v.env.clone();
        v.folha_job = Some(cx.new(|cx| JobAoVivo::new(env, id, cx)));
        cx.notify();
    });
}

/// Interrompe o job depois da confirmação perigosa (`stopJob`, `app.tsx:1938-1941`).
pub fn parar_job(id: impl Into<String>, titulo: impl Into<String>, cx: &mut App) {
    let (id, titulo) = (id.into(), titulo.into());
    let c = Confirmacao::new("Interromper a execução?")
        .detalhe(format!(
            "{titulo}\n\nO script recebe SIGTERM. Um update.sh ou run-hades interrompido pode deixar serviços parados: rode de novo."
        ))
        .rotulo("Interromper")
        .perigo();
    confirmar(
        c,
        move |_, cx| com(cx, move |v, cx| v.parar(id, titulo, cx)),
        cx,
    );
}

/// Abre um log ou documento (`svc:<nome>`, `doc:STATUS.md`, `file:<x>.log`, `job:<id>`) numa folha relida a cada 3 s.
pub fn abrir_log(src: impl Into<String>, titulo: impl Into<String>, cx: &mut App) {
    let (src, titulo) = (src.into(), titulo.into());
    com(cx, |v, cx| v.abrir_log(src, titulo, cx));
}

/// Põe (ou troca) os comandos de `dono` na paleta.
pub fn registrar_comandos(dono: &str, comandos: Vec<ComandoPagina>, cx: &mut App) {
    let dono = dono.to_owned();
    com(cx, |v, cx| {
        v.comandos.retain(|(d, _)| *d != dono);
        v.comandos
            .extend(comandos.into_iter().map(|c| (dono.clone(), c)));
        cx.notify();
    });
}

/// Tira os comandos de `dono` da paleta.
pub fn limpar_comandos(dono: &str, cx: &mut App) {
    let dono = dono.to_owned();
    com(cx, |v, _| v.comandos.retain(|(d, _)| *d != dono));
}

/// Abre a página `id` do trilho (o "Abrir a página" do Onboarding). `busca` chega à tela de destino por
/// [`tomar_busca`] (o `#/config?q=` do web).
pub fn ir(id: impl Into<String>, busca: Option<String>, cx: &mut App) {
    let id = id.into();
    com(cx, |v, cx| {
        v.busca = busca.map(|b| (id.clone(), b));
        cx.emit(EventoCasca::Ir(id));
    });
}

/// A busca pedida para a página `id` por [`ir`], uma vez só.
pub fn tomar_busca(id: &str, cx: &mut App) -> Option<String> {
    let c = casca(cx)?;
    c.update(cx, |v, _| match v.busca.take() {
        Some((p, b)) if p == id => Some(b),
        outra => {
            v.busca = outra;
            None
        }
    })
}

/// A tela está congelada (o modo "frozen" do web): recargas periódicas pulam o tique.
pub fn congelado(cx: &App) -> bool {
    casca(cx).is_some_and(|c| c.read(cx).congelado)
}

/// Congela ou volta a atualizar.
pub fn congelar(sim: bool, cx: &mut App) {
    com(cx, |v, cx| {
        v.congelado = sim;
        cx.notify();
    });
}

impl Casca {
    fn new(env: Env, cx: &mut Context<Self>) -> Self {
        let v = Self {
            env,
            acoes: Vec::new(),
            prefs: Prefs::SEGURAS,
            confirmacao: None,
            avisos: Avisos::default(),
            folha_job: None,
            folha_log: None,
            geracao_log: 0,
            comandos: Vec::new(),
            congelado: false,
            estados_jobs: HashMap::new(),
            relogio: Instant::now(),
            busca: None,
        };
        v.carregar_acoes(cx);
        v.ler_prefs(cx);
        Self::vigiar_jobs(cx);
        v
    }

    /// O catálogo das ações (`hades panel action --list --json`); vazio enquanto lê ou com skill antiga.
    pub fn acoes(&self) -> &[Acao] {
        &self.acoes
    }

    /// Os itens dos comandos registrados pelas páginas.
    pub fn itens_paleta(&self) -> Vec<PaletteItem> {
        self.comandos
            .iter()
            .map(|(dono, c)| {
                let mut i = PaletteItem::new(
                    casca_vm::id_comando(dono, &c.id),
                    c.grupo.clone(),
                    c.rotulo.clone(),
                    c.icone,
                );
                if let Some(d) = &c.descricao {
                    i = i.desc(d.clone());
                }
                i
            })
            .collect()
    }

    /// O comando de página do id escolhido na paleta.
    pub fn comando(&self, id: &str) -> Option<Rodar> {
        let (dono, cid) = casca_vm::comando_pagina(id)?;
        self.comandos
            .iter()
            .find(|(d, c)| d == dono && c.id == cid)
            .map(|(_, c)| c.rodar.clone())
    }

    pub fn congelado(&self) -> bool {
        self.congelado
    }

    fn carregar_acoes(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async { acoes::listar() })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.acoes = r.unwrap_or_default();
                cx.notify();
            });
        })
        .detach();
    }

    /// Relê `HADES_CONFIRM_HOLD` e `HADES_CONFIRM_TYPED`; falha mantém as últimas.
    fn ler_prefs(&self, cx: &mut Context<Self>) {
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(
                    async move { panel_env(env).map(|e| Prefs::de(&leitura::config_values(&e))) },
                )
                .await;
            if let Ok(p) = r {
                let _ = this.update(cx, |v, cx| {
                    v.prefs = p;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn vigiar_jobs(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                let Ok((env, parado)) = this.update(cx, |v, _| (v.env.clone(), v.congelado)) else {
                    break;
                };
                if !parado {
                    let r = cx
                        .background_executor()
                        .spawn(async move {
                            panel_env(env).map(|e| {
                                jobs::listar(&e, &Sistema, jobs::LISTA_PADRAO)
                                    .iter()
                                    .map(JobVm::de)
                                    .collect::<Vec<_>>()
                            })
                        })
                        .await;
                    if let Ok(lista) = r
                        && this
                            .update(cx, |v, cx| {
                                for t in terminados(&mut v.estados_jobs, &lista) {
                                    v.avisar(
                                        Aviso::new(t.tom, t.titulo).detalhe(t.detalhe).job(t.id),
                                        cx,
                                    );
                                }
                            })
                            .is_err()
                    {
                        break;
                    }
                }
                cx.background_executor()
                    .timer(Duration::from_millis(JOBS_MS))
                    .await;
            }
        })
        .detach();
    }

    fn pedir(&mut self, mut p: Pedido, depois: Depois, cx: &mut Context<Self>) {
        // prévia do tour ligada: nada sai (o `post` do web recusa com `tour_preview`)
        if crate::tours::previa_ativa(cx) {
            let erro = crate::tours::RECUSA_PREVIA.to_owned();
            self.avisar(Aviso::new(Tom::Aviso, erro.clone()), cx);
            depois(
                Some(Resultado::Recusada {
                    erro,
                    codigo: "tour_preview".into(),
                }),
                cx,
            );
            return;
        }
        let c = p.confirmacao.take().or_else(|| {
            let a = self.acoes.iter().find(|a| a.id == p.id)?;
            a.pede_confirmacao(p.op_atual()).then(|| {
                let rotulo = match p.op_atual() {
                    Some(op) => format!("{}: {op}", a.rotulo),
                    None => a.rotulo.clone(),
                };
                Confirmacao::new(format!("{rotulo}?"))
                    .detalhe("A ação roda no ambiente local como um job do painel.")
                    .rotulo("Lançar")
            })
        });
        if !self.acoes.is_empty() && !self.acoes.iter().any(|a| a.id == p.id) {
            self.avisar(Aviso::new(Tom::Aviso, acoes::INDISPONIVEL), cx);
            depois(Some(Resultado::Indisponivel), cx);
            return;
        }
        match c {
            None => self.rodar(p, String::new(), depois, cx),
            Some(c) => {
                let titulo = sem_interrogacao(&c.titulo).to_owned();
                let depois = Rc::new(std::cell::RefCell::new(Some(depois)));
                let cancelar = depois.clone();
                self.abrir_confirmacao(
                    c,
                    Box::new(move |_, cx| {
                        if let Some(d) = depois.borrow_mut().take() {
                            com(cx, move |v, cx| v.rodar(p, titulo, d, cx));
                        }
                    }),
                    Some(Box::new(move |cx| {
                        if let Some(d) = cancelar.borrow_mut().take() {
                            d(None, cx);
                        }
                    })),
                    cx,
                );
            }
        }
    }

    /// Roda o CLI no executor de fundo; avisa e chama `depois` com o resultado.
    fn rodar(&mut self, p: Pedido, titulo: String, depois: Depois, cx: &mut Context<Self>) {
        let rotulo = if titulo.is_empty() {
            p.id.clone()
        } else {
            titulo
        };
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move { acoes::lancar(&p) })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.avisar(casca_vm::aviso_lancamento(&r, &rotulo), cx);
                cx.emit(EventoCasca::Mudou);
            });
            cx.update(|cx| depois(Some(r), cx));
        })
        .detach();
    }

    fn parar(&mut self, id: String, titulo: String, cx: &mut Context<Self>) {
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    panel_env(env)
                        .and_then(|e| jobs::parar(&e, &Sistema, &id).map_err(|e| e.message))
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                let a = match r {
                    Ok(()) => Aviso::new(Tom::Aviso, "Execução interrompida").detalhe(titulo),
                    Err(e) => Aviso::new(Tom::Ruim, "Falhou").detalhe(e),
                };
                v.avisar(a, cx);
                cx.emit(EventoCasca::Mudou);
            });
        })
        .detach();
    }

    fn avisar(&mut self, a: Aviso, cx: &mut Context<Self>) {
        let dura = Duration::from_millis(a.dura_ms());
        let id = self.avisos.push(a);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(dura).await;
            let _ = this.update(cx, |v, cx| {
                v.avisos.fechar(id);
                cx.notify();
            });
        })
        .detach();
    }

    fn abrir_confirmacao(
        &mut self,
        c: Confirmacao,
        ao_confirmar: AoConfirmar,
        ao_cancelar: Option<AoCancelar>,
        cx: &mut Context<Self>,
    ) {
        if let Some(velha) = self.confirmacao.take()
            && let Some(f) = velha.ao_cancelar
        {
            f(cx);
        }
        self.confirmacao = Some(Aberta {
            c,
            ao_confirmar: Some(ao_confirmar),
            ao_cancelar,
            segurar: Segurar::default(),
            campo: None,
        });
        self.ler_prefs(cx);
        cx.notify();
    }

    fn cancelar(&mut self, cx: &mut Context<Self>) {
        if let Some(a) = self.confirmacao.take()
            && let Some(f) = a.ao_cancelar
        {
            f(cx);
        }
        cx.notify();
    }

    fn confirmar_aberta(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(mut a) = self.confirmacao.take()
            && let Some(f) = a.ao_confirmar.take()
        {
            cx.notify();
            f(window, cx);
        }
    }

    fn agora_ms(&self) -> u64 {
        self.relogio.elapsed().as_millis() as u64
    }

    fn apertar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let agora = self.agora_ms();
        let Some(a) = self.confirmacao.as_mut() else {
            return;
        };
        a.segurar.apertar(agora);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(TIQUE_MS))
                    .await;
                let seguir = this.update_in(cx, |v, window, cx| {
                    let agora = v.agora_ms();
                    let Some(a) = v.confirmacao.as_ref() else {
                        return false;
                    };
                    if a.segurar.desde_ms.is_none() {
                        return false;
                    }
                    if a.segurar.completo(agora) {
                        v.confirmar_aberta(window, cx);
                        return false;
                    }
                    cx.notify();
                    true
                });
                if !matches!(seguir, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn soltar(&mut self, cx: &mut Context<Self>) {
        if let Some(a) = self.confirmacao.as_mut()
            && a.segurar.desde_ms.is_some()
        {
            a.segurar.soltar();
            cx.notify();
        }
    }

    fn abrir_log(&mut self, src: String, titulo: String, cx: &mut Context<Self>) {
        self.geracao_log += 1;
        let g = self.geracao_log;
        self.folha_log = Some(FolhaLog {
            src,
            titulo,
            texto: None,
            geracao: g,
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            loop {
                let Ok(Some((env, src))) = this.update(cx, |v, _| {
                    v.folha_log
                        .as_ref()
                        .filter(|f| f.geracao == g)
                        .map(|f| (v.env.clone(), f.src.clone()))
                }) else {
                    break;
                };
                let r = cx
                    .background_executor()
                    .spawn(async move {
                        panel_env(env).and_then(|e| {
                            logs::read_log(&e, &src, "200", None, &[])
                                .map(|v| v["text"].as_str().unwrap_or_default().to_owned())
                                .map_err(|e| e.message)
                        })
                    })
                    .await;
                let _ = this.update(cx, |v, cx| {
                    if let Some(f) = v.folha_log.as_mut().filter(|f| f.geracao == g) {
                        f.texto = Some(r);
                        cx.notify();
                    }
                });
                cx.background_executor()
                    .timer(Duration::from_millis(LOG_MS))
                    .await;
            }
        })
        .detach();
    }

    fn folha_job(&self, cx: &mut Context<Self>) -> Option<Sheet> {
        let job = self.folha_job.clone()?;
        let j = job.read(cx);
        let (titulo, meta) = (j.titulo(), j.meta());
        let rodando = j.job().is_some_and(JobVm::rodando);
        let id = j.id.clone();
        let fechar = cx.entity();
        let mut s = Sheet::new("folha-job", titulo.clone())
            .width(860.0)
            .meta(meta)
            .on_close(move |_, cx| {
                fechar.update(cx, |v, cx| {
                    v.folha_job = None;
                    cx.notify();
                });
            });
        if rodando {
            s = s.footer(
                Button::new("folha-job-parar", "Interromper")
                    .kind(ButtonKind::GhostDestructive)
                    .size(ButtonSize::Xs)
                    .icon(IconName::OctagonX)
                    .on_click(move |_, _, cx| parar_job(id.clone(), titulo.clone(), cx)),
            );
        }
        Some(s.child(div().h(px(560.0)).flex().child(job)))
    }

    fn folha_log(&self, cx: &mut Context<Self>) -> Option<Sheet> {
        let f = self.folha_log.as_ref()?;
        let fechar = cx.entity();
        let texto = match &f.texto {
            Some(Ok(t)) => t.clone(),
            Some(Err(e)) => e.clone(),
            None => String::new(),
        };
        Some(
            Sheet::new("folha-log", SharedString::from(f.titulo.clone()))
                .width(860.0)
                .meta(SharedString::from(f.src.clone()))
                .on_close(move |_, cx| {
                    fechar.update(cx, |v, cx| {
                        v.folha_log = None;
                        cx.notify();
                    });
                })
                .child(
                    div()
                        .h(px(560.0))
                        .flex()
                        .child(LogView::new("folha-log-texto", texto)),
                ),
        )
    }

    fn avisos(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.avisos.itens.is_empty() {
            return None;
        }
        let pilha = self.avisos.itens.iter().map(|(id, a)| {
            let fechar = cx.entity();
            let id = *id;
            let mut t = Toast::new(("aviso", id as usize), tone(a.tom), a.titulo.clone()).on_close(
                move |_, _, cx| {
                    fechar.update(cx, |v, cx| {
                        v.avisos.fechar(id);
                        cx.notify();
                    });
                },
            );
            if let Some(d) = &a.detalhe {
                t = t.description(d.clone());
            }
            let mut caixa = div().flex().flex_col().items_end().gap(px(4.0)).child(t);
            if let Some(job) = a.job.clone() {
                caixa = caixa.child(
                    Button::new(("aviso-ver", id as usize), "Ver execução")
                        .size(ButtonSize::Xs)
                        .icon(IconName::SquareTerminal)
                        .on_click(move |_, _, cx| abrir_job(job.clone(), cx)),
                );
            }
            caixa
        });
        Some(
            div()
                .absolute()
                .bottom(px(40.0))
                .right(px(16.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .children(pilha)
                .into_any_element(),
        )
    }

    fn dialogo(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let prefs = self.prefs;
        let agora = self.agora_ms();
        let a = self.confirmacao.as_mut()?;
        if a.c.nome_pedido(prefs).is_some() && a.campo.is_none() {
            let nome = a.c.nome.clone().unwrap_or_default();
            let campo = cx.new(|cx| InputState::new(window, cx).placeholder(nome));
            let sub = cx.subscribe(&campo, |_, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    cx.notify();
                }
            });
            campo.update(cx, |s, cx| s.focus(window, cx));
            a.campo = Some((campo, sub));
        }
        let a = self.confirmacao.as_ref()?;
        let p = palette(cx);
        let digitado = a
            .campo
            .as_ref()
            .map(|(c, _)| c.read(cx).value().to_string())
            .unwrap_or_default();
        let liberada = a.c.liberada(prefs, &digitado);
        let rotulo = a.c.rotulo_botao(prefs);

        let cancelar = cx.entity();
        let cancel = Button::new("confirmacao-cancelar", "Cancelar").on_click(move |_, _, cx| {
            cancelar.update(cx, |v, cx| v.cancelar(cx));
        });
        let ok: AnyElement = if !liberada {
            Button::new("confirmacao-ok", a.c.rotulo.clone())
                .kind(if a.c.perigo {
                    ButtonKind::Destructive
                } else {
                    ButtonKind::Primary
                })
                .disabled("Digite o nome para liberar")
                .into_any_element()
        } else if a.c.segura(prefs) {
            botao_segurar(&p, rotulo, a.segurar.progresso(agora), cx)
        } else {
            let alvo = cx.entity();
            Button::new("confirmacao-ok", rotulo)
                .kind(if a.c.perigo {
                    ButtonKind::Destructive
                } else {
                    ButtonKind::Primary
                })
                .on_click(move |_, window, cx| {
                    alvo.update(cx, |v, cx| v.confirmar_aberta(window, cx));
                })
                .into_any_element()
        };

        let mut corpo = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .w(px(440.0))
            .p(px(20.0))
            .bg(p.card)
            .border_t_2()
            .border_color(if a.c.perigo { p.bad } else { p.primary })
            .shadow(vec![p.dialog_shadow()])
            .text_color(p.fg)
            .child(
                div()
                    .font_family(FONT_HEADING)
                    .text_size(px(size::SECTION))
                    .child(SharedString::from(a.c.titulo.clone())),
            );
        if let Some(d) = a.c.detalhe_com(prefs) {
            corpo = corpo.child(
                div()
                    .text_size(px(size::LABEL))
                    .text_color(p.muted_fg)
                    .whitespace_normal()
                    .child(SharedString::from(d)),
            );
        }
        if let Some(alvo) = &a.c.alvo {
            corpo = corpo.child(
                div()
                    .px(px(10.0))
                    .py(px(7.0))
                    .bg(p.popover)
                    .font_family(FONT_MONO)
                    .text_size(px(size::META))
                    .child(SharedString::from(alvo.clone())),
            );
        }
        if let Some((campo, _)) = &a.campo
            && a.c.nome_pedido(prefs).is_some()
        {
            corpo = corpo.child(
                div()
                    .px(px(8.0))
                    .h(px(32.0))
                    .flex()
                    .items_center()
                    .bg(p.popover)
                    .font_family(FONT_MONO)
                    .shadow(vec![Palette::baseline(p.line, 2.0)])
                    .child(div().flex_1().child(Input::new(campo).appearance(false))),
            );
        }
        corpo = corpo.child(
            div()
                .flex()
                .justify_end()
                .gap(px(8.0))
                .child(cancel)
                .child(ok),
        );
        Some(
            div()
                .id("confirmacao-veu")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui::black().opacity(0.5))
                .occlude()
                .child(corpo)
                .into_any_element(),
        )
    }
}

/// O botão de segurar (`HoldConfirm`): o preenchimento cresce enquanto o botão está apertado; soltar ou sair zera.
fn botao_segurar(
    p: &Palette,
    rotulo: String,
    progresso: f32,
    cx: &mut Context<Casca>,
) -> AnyElement {
    div()
        .id("confirmacao-segurar")
        .relative()
        .h(px(36.0))
        .px(px(14.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .bg(p.danger_soft)
        .text_color(p.bad)
        .text_size(px(size::LABEL))
        .cursor_pointer()
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .h_full()
                .w(relative(progresso))
                .bg(p.bad.opacity(0.35)),
        )
        .child(Icon::new(IconName::Hand).size(px(14.0)).color(p.bad))
        .child(SharedString::from(rotulo))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|v, _, window, cx| v.apertar(window, cx)),
        )
        .on_mouse_up(MouseButton::Left, cx.listener(|v, _, _, cx| v.soltar(cx)))
        .on_mouse_up_out(MouseButton::Left, cx.listener(|v, _, _, cx| v.soltar(cx)))
        .on_hover(cx.listener(|v, dentro: &bool, _, cx| {
            if !*dentro {
                v.soltar(cx);
            }
        }))
        .into_any_element()
}

impl Render for Casca {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let log = self.folha_log(cx);
        let job = self.folha_job(cx);
        let avisos = self.avisos(cx);
        let dialogo = self.dialogo(window, cx);
        let vazio = log.is_none() && job.is_none() && avisos.is_none() && dialogo.is_none();
        if vazio {
            return div().into_any_element();
        }
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .children(log)
            .children(job)
            .children(avisos)
            .children(dialogo)
            .into_any_element()
    }
}
