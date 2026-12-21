//! O plugin do projeto no app (o `loadPlugin` e o `GET /api/plugin` do web): lê `$D/plugin/plugin.json` e o fonte dos
//! scripts do painel web uma vez, fora da thread da interface, e entrega ao `PanelView` as páginas do trilho, os
//! comandos da paleta, os diálogos e as ações do plugin. A regra pura está em `crate::plugin_vm` (o que é nativo e o
//! que é só script está explicado lá).
//!
//! # Como uma página usa
//!
//! - "Dados" da Visão geral (o `PLUGIN.dialogs.data` do web): `if plugins::tem_dialogo("data", cx) { botão que chama
//!   plugins::carregar_dados(cx) }`. O mesmo diálogo está na paleta como "Carregar dados" (grupo Ambiente).
//! - Outro diálogo do plugin: `plugins::abrir_dialogo("<id>", "Título", cx)`.
//! - Ações do plugin: `plugins::acoes(cx)` (nomes) e `casca::lancar(Pedido::new(nome), cx)`.
//!
//! Diálogo declarado em `panel.dialogs[]` vira formulário nativo; diálogo só de script abre um aviso com "Abrir no
//! painel web" e o lançador genérico das ações do plugin (`k=v` como no CLI).

use std::path::Path;

use gpui::{
    AnyElement, App, AppContext, Context, Entity, Global, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
    div, px,
};
use gpui_component::input::{InputEvent, InputState};
use hades_core::Env;
use hades_ui::components::{
    Align, Button, ButtonSize, Card, DataTable, EmptyState, MarkdownView, PageHeader, Select,
    SelectOption, Switch, TextField,
};
use hades_ui::icons::IconName;
use hades_ui::palette;
use hades_ui::tokens::{FONT_HEADING, FONT_MONO, size};
use serde_json::Value;

use crate::acoes::Pedido;
use crate::casca::{self, ComandoPagina};
use crate::navegacao;
use crate::plugin_vm::{
    self, Campo, Destino, DialogoDecl, GrupoTrilho, Manifesto, PaginaPlugin, Rota, RunFlag,
    TipoCampo, ValorCampo, Vista,
};
use crate::telas::{panel_env, recarga_periodica};
use crate::vm::{self, Tarefa};

/// Dono dos comandos do plugin na paleta.
const DONO: &str = "plugin";
/// O diálogo de dados (`PLUGIN.dialogs.data`).
pub const DADOS: &str = "data";

// ------------------------------------------------------------------ leitura

/// Lê `$D/plugin/plugin.json` e o fonte dos scripts (`$D/plugin/panel/ui/<nome>.js`). Bloqueia: executor de fundo.
pub fn ler_manifesto(data: &Path) -> Manifesto {
    let dir = data.join("plugin");
    let Some(v) = std::fs::read_to_string(dir.join("plugin.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .filter(Value::is_object)
    else {
        return Manifesto::default();
    };
    let m = Manifesto::de(&v);
    let fontes: Vec<String> = m
        .scripts
        .iter()
        .filter_map(|s| std::fs::read_to_string(dir.join("panel").join("ui").join(s)).ok())
        .collect();
    m.com_fontes(fontes.iter().map(String::as_str))
}

/// `GET <painel>/api/plugin/<rota>` pelo `curl`, no painel local. Bloqueia: executor de fundo.
pub fn buscar_rota(base: &str, rota: &str) -> Result<Value, String> {
    let url = format!("{}/api/plugin/{rota}", base.trim_end_matches('/'));
    let out = std::process::Command::new("curl")
        .args(["-sS", "--max-time", "30", "-H", "Accept: application/json"])
        .args(["-w", "\n%{http_code}"])
        .arg(&url)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("curl não encontrado no PATH: {e}"))?;
    plugin_vm::resposta_rota(&String::from_utf8_lossy(&out.stdout))
}

/// A URL do painel web (`hades panel service url`), se ele responde no endereço local.
fn url_painel() -> Option<String> {
    crate::argos::url_painel().filter(|u| u.starts_with("http"))
}

// ------------------------------------------------------------------ API

struct PluginsGlobal(Entity<Plugins>);

impl Global for PluginsGlobal {}

fn plugins(cx: &App) -> Option<Entity<Plugins>> {
    cx.try_global::<PluginsGlobal>().map(|g| g.0.clone())
}

fn com(cx: &mut App, f: impl FnOnce(&mut Plugins, &mut Context<Plugins>)) {
    if let Some(p) = plugins(cx) {
        p.update(cx, f);
    }
}

/// Cria a entidade (lê o manifesto em segundo plano) e a deixa no global; o `PanelView` chama uma vez.
pub fn instalar(env: Env, cx: &mut App) -> Entity<Plugins> {
    let e = cx.new(|cx| Plugins::new(env, cx));
    cx.set_global(PluginsGlobal(e.clone()));
    e
}

/// Ids das páginas do núcleo (o plugin não as troca no app).
fn nucleo() -> Vec<&'static str> {
    vm::paginas().map(|p| p.id).collect()
}

/// As páginas do plugin que entram no trilho.
pub fn paginas(cx: &App) -> Vec<PaginaPlugin> {
    plugins(cx).map_or_else(Vec::new, |p| {
        p.read(cx)
            .manifesto
            .paginas_validas(&nucleo())
            .into_iter()
            .cloned()
            .collect()
    })
}

/// Os passos ligáveis do `run-hades` que o plugin declara (`panel.runFlags`).
pub fn run_flags(cx: &App) -> Vec<RunFlag> {
    plugins(cx).map_or_else(Vec::new, |p| p.read(cx).manifesto.run_flags.clone())
}

pub fn pagina(id: &str, cx: &App) -> Option<PaginaPlugin> {
    paginas(cx).into_iter().find(|p| p.id == id)
}

/// A página do plugin com o rótulo clicado no trilho.
pub fn por_rotulo(rotulo: &str, cx: &App) -> Option<PaginaPlugin> {
    paginas(cx).into_iter().find(|p| p.rotulo == rotulo)
}

/// Id e rótulo do grupo no web (`CORE_GROUPS`) para cada título do trilho do app.
fn apelidos(titulo: &str) -> Vec<String> {
    let a: &[&str] = match titulo {
        "Ambiente" => &["ambiente"],
        "Loop" => &["loop"],
        "Operação" => &["operacao"],
        vm::FERRAMENTAS => &["hades", "Hades"],
        "Sistema" => &["sistema"],
        _ => &[],
    };
    a.iter().map(|s| (*s).to_owned()).collect()
}

/// Os grupos do trilho do núcleo (`vm::GRUPOS`) com as páginas do plugin encaixadas; cada id é de página do núcleo
/// (`vm::por_id`) ou do plugin ([`pagina`]).
pub fn grupos_trilho(cx: &App) -> Vec<GrupoTrilho> {
    let base = vm::GRUPOS
        .iter()
        .map(|(t, ps)| GrupoTrilho {
            titulo: (*t).to_owned(),
            apelidos: apelidos(t),
            ids: ps.iter().map(|p| p.id.to_owned()).collect(),
        })
        .collect();
    let ps = paginas(cx);
    plugin_vm::encaixar(base, &ps.iter().collect::<Vec<_>>())
}

/// Nomes das ações do plugin (`panel.actions`).
pub fn acoes(cx: &App) -> Vec<String> {
    plugins(cx).map_or_else(Vec::new, |p| p.read(cx).manifesto.acoes.clone())
}

/// O plugin tem o diálogo `id` (declarado ou registrado por script).
pub fn tem_dialogo(id: &str, cx: &App) -> bool {
    plugins(cx).is_some_and(|p| p.read(cx).manifesto.tem_dialogo(id))
}

/// Abre o diálogo `id` do plugin: o formulário nativo se declarado, senão o aviso de script com o lançador genérico.
pub fn abrir_dialogo(id: &str, titulo: &str, cx: &mut App) {
    let (id, titulo) = (id.to_owned(), titulo.to_owned());
    com(cx, move |v, cx| v.abrir(id, titulo, cx));
}

/// "Carregar dados" (o diálogo `data` do plugin), para a paleta e o botão "Dados" da Visão geral.
pub fn carregar_dados(cx: &mut App) {
    abrir_dialogo(DADOS, "Carregar dados", cx);
}

/// A URL do painel web, se já lida (para "Abrir no painel web").
pub fn url_web(cx: &App) -> Option<String> {
    plugins(cx).and_then(|p| p.read(cx).url.clone())
}

// ------------------------------------------------------------------ a entidade

enum Entrada {
    Texto(Option<(Entity<InputState>, Subscription)>),
    Bool(bool),
    Escolha(String),
}

enum Aberto {
    Declarado {
        d: DialogoDecl,
        entradas: Vec<Entrada>,
        erro: Option<String>,
    },
    Script {
        id: String,
        titulo: String,
        acao: Option<String>,
        args: Option<(Entity<InputState>, Subscription)>,
        erro: Option<String>,
    },
}

pub struct Plugins {
    env: Env,
    manifesto: Manifesto,
    url: Option<String>,
    aberto: Option<Aberto>,
}

impl Plugins {
    fn new(env: Env, cx: &mut Context<Self>) -> Self {
        let v = Self {
            env,
            manifesto: Manifesto::default(),
            url: None,
            aberto: None,
        };
        v.carregar(cx);
        v
    }

    fn carregar(&self, cx: &mut Context<Self>) {
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let m = cx
                .background_executor()
                .spawn(async move {
                    panel_env(env)
                        .map(|e| ler_manifesto(e.data()))
                        .unwrap_or_default()
                })
                .await;
            let precisa_url =
                !m.paginas.is_empty() || !m.rotas.is_empty() || !m.dialogos_script.is_empty();
            let _ = this.update(cx, |v, cx| {
                v.manifesto = m;
                v.registrar_comandos(cx);
                cx.notify();
            });
            if precisa_url {
                let url = cx.background_executor().spawn(async { url_painel() }).await;
                let _ = this.update(cx, |v, cx| {
                    v.url = url;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Os comandos do plugin e o "Carregar dados" na paleta (`pluginCommand`, `app.tsx:1755,1764`).
    fn registrar_comandos(&self, cx: &mut Context<Self>) {
        let mut cmds = Vec::new();
        if self.manifesto.tem_dialogo(DADOS) {
            cmds.push(ComandoPagina::new(
                "dados",
                "Ambiente",
                "Carregar dados",
                IconName::DatabaseZap,
                |_, cx| carregar_dados(cx),
            ));
        }
        for (i, c) in self.manifesto.comandos.iter().enumerate() {
            let rotulo = c.rotulo.clone();
            let destino = c.destino.clone();
            cmds.push(ComandoPagina::new(
                format!("c{i}"),
                c.grupo.clone(),
                c.rotulo.clone(),
                c.icone,
                move |_, cx| executar(&destino, &rotulo, cx),
            ));
        }
        if cmds.is_empty() {
            casca::limpar_comandos(DONO, cx);
        } else {
            casca::registrar_comandos(DONO, cmds, cx);
        }
    }

    fn abrir(&mut self, id: String, titulo: String, cx: &mut Context<Self>) {
        self.aberto = Some(match self.manifesto.dialogo(&id) {
            Some(d) => Aberto::Declarado {
                entradas: d
                    .campos
                    .iter()
                    .map(|c| match &c.tipo {
                        TipoCampo::Booleano => Entrada::Bool(c.padrao_bool()),
                        TipoCampo::Escolha(_) => Entrada::Escolha(c.padrao_texto()),
                        _ => Entrada::Texto(None),
                    })
                    .collect(),
                d: d.clone(),
                erro: None,
            },
            None => Aberto::Script {
                acao: self.manifesto.acoes.first().cloned(),
                id,
                titulo,
                args: None,
                erro: None,
            },
        });
        cx.notify();
    }

    fn fechar(&mut self, cx: &mut Context<Self>) {
        self.aberto = None;
        cx.notify();
    }

    /// Lança o pedido do diálogo aberto; erro de campo fica no diálogo.
    fn enviar(&mut self, cx: &mut Context<Self>) {
        let pedido = match self.aberto.as_mut() {
            Some(Aberto::Declarado { d, entradas, erro }) => {
                let valores: Vec<ValorCampo> = entradas
                    .iter()
                    .map(|e| match e {
                        Entrada::Bool(b) => ValorCampo::Bool(*b),
                        Entrada::Escolha(s) => ValorCampo::Texto(s.clone()),
                        Entrada::Texto(c) => ValorCampo::Texto(
                            c.as_ref()
                                .map(|(c, _)| c.read(cx).value().to_string())
                                .unwrap_or_default(),
                        ),
                    })
                    .collect();
                match plugin_vm::pedido_do_dialogo(d, &valores) {
                    Ok(p) => p,
                    Err(e) => {
                        *erro = Some(e);
                        cx.notify();
                        return;
                    }
                }
            }
            Some(Aberto::Script {
                acao, args, erro, ..
            }) => {
                let Some(a) = acao.clone() else {
                    return;
                };
                let t = args
                    .as_ref()
                    .map(|(c, _)| c.read(cx).value().to_string())
                    .unwrap_or_default();
                match plugin_vm::args_de_texto(&a, &t) {
                    Ok(p) => p,
                    Err(e) => {
                        *erro = Some(e);
                        cx.notify();
                        return;
                    }
                }
            }
            None => return,
        };
        self.aberto = None;
        cx.notify();
        casca::lancar(pedido, cx);
    }

    fn campo_texto(
        window: &mut Window,
        cx: &mut Context<Self>,
        valor: String,
        dica: String,
    ) -> (Entity<InputState>, Subscription) {
        let c = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(dica)
                .default_value(valor)
        });
        let s = cx.subscribe(&c, |_, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                cx.notify();
            }
        });
        (c, s)
    }

    /// Cria os campos de texto que ainda não existem (precisam da janela).
    fn preparar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.aberto.as_mut() {
            Some(Aberto::Declarado { d, entradas, .. }) => {
                let campos = d.campos.clone();
                for (c, e) in campos.iter().zip(entradas.iter_mut()) {
                    if let Entrada::Texto(t @ None) = e {
                        *t = Some(Self::campo_texto(
                            window,
                            cx,
                            c.padrao_texto(),
                            c.dica.clone().unwrap_or_default(),
                        ));
                    }
                }
            }
            Some(Aberto::Script { args: a @ None, .. }) => {
                *a = Some(Self::campo_texto(
                    window,
                    cx,
                    String::new(),
                    "k=v k2=v2".into(),
                ));
            }
            _ => {}
        }
    }

    fn campo(&self, i: usize, c: &Campo, e: &Entrada, cx: &mut Context<Self>) -> AnyElement {
        let alvo = cx.entity();
        match (e, &c.tipo) {
            (Entrada::Bool(b), _) => Switch::new(("plugin-campo", i), *b)
                .label(c.rotulo.clone())
                .on_change(move |v, _, cx| {
                    alvo.update(cx, |p, cx| {
                        if let Some(Aberto::Declarado { entradas, .. }) = p.aberto.as_mut()
                            && let Some(Entrada::Bool(b)) = entradas.get_mut(i)
                        {
                            *b = v;
                            cx.notify();
                        }
                    });
                })
                .into_any_element(),
            (Entrada::Escolha(s), TipoCampo::Escolha(o)) => Select::new(
                ("plugin-campo", i),
                o.iter()
                    .map(|(v, r)| SelectOption::new(v.clone(), r.clone())),
            )
            .label(c.rotulo.clone())
            .value(s.clone())
            .on_change(move |v, _, cx| {
                let v = v.to_string();
                alvo.update(cx, |p, cx| {
                    if let Some(Aberto::Declarado { entradas, .. }) = p.aberto.as_mut()
                        && let Some(Entrada::Escolha(s)) = entradas.get_mut(i)
                    {
                        *s = v;
                        cx.notify();
                    }
                });
            })
            .into_any_element(),
            (Entrada::Texto(Some((estado, _))), _) => TextField::new(estado)
                .label(if c.obrigatorio {
                    format!("{} *", c.rotulo)
                } else {
                    c.rotulo.clone()
                })
                .into_any_element(),
            _ => div().into_any_element(),
        }
    }

    fn dialogo(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.preparar(window, cx);
        let p = palette(cx);
        let aberto = self.aberto.as_ref()?;
        let fechar = cx.entity();
        let enviar = cx.entity();
        let mut corpo = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .w(px(480.0))
            .p(px(20.0))
            .bg(p.card)
            .border_t_2()
            .border_color(p.primary)
            .shadow(vec![p.dialog_shadow()])
            .text_color(p.fg);
        let titulo = |t: &str| {
            div()
                .font_family(FONT_HEADING)
                .text_size(px(size::SECTION))
                .child(SharedString::from(t.to_owned()))
        };
        let nota = |t: String| {
            div()
                .text_size(px(size::LABEL))
                .text_color(p.muted_fg)
                .whitespace_normal()
                .child(SharedString::from(t))
        };
        let (rotulo, pode, erro) = match aberto {
            Aberto::Declarado { d, entradas, erro } => {
                corpo = corpo.child(titulo(&d.titulo));
                if let Some(desc) = &d.descricao {
                    corpo = corpo.child(nota(desc.clone()));
                }
                for (i, (c, e)) in d.campos.iter().zip(entradas).enumerate() {
                    corpo = corpo.child(self.campo(i, c, e, cx));
                    if let Some(h) = &c.dica
                        && !matches!(c.tipo, TipoCampo::Texto | TipoCampo::Numero)
                    {
                        corpo = corpo.child(nota(h.clone()));
                    }
                }
                (d.rotulo.clone(), true, erro.clone())
            }
            Aberto::Script {
                id,
                titulo: t,
                acao,
                args,
                erro,
            } => {
                corpo = corpo.child(titulo(t)).child(nota(format!(
                    "Este diálogo é do plugin do projeto: um script do painel web (registerDialog('{id}')), que o app nativo não roda. Abra-o no painel web ou lance uma ação do plugin direto."
                )));
                if let Some(url) = self.url.clone() {
                    corpo = corpo.child(
                        div().flex().child(
                            Button::new("plugin-abrir-web", "Abrir no painel web")
                                .size(ButtonSize::Xs)
                                .icon(IconName::ExternalLink)
                                .on_click(move |_, _, cx| {
                                    cx.open_url(&format!("{url}/#/overview"))
                                }),
                        ),
                    );
                }
                let acoes = self.manifesto.acoes.clone();
                if acoes.is_empty() {
                    corpo = corpo.child(nota("O plugin não declara ações (panel.actions).".into()));
                } else {
                    let alvo = cx.entity();
                    corpo = corpo.child(
                        Select::new(
                            "plugin-acao",
                            acoes
                                .iter()
                                .map(|a| SelectOption::new(a.clone(), a.clone())),
                        )
                        .label("Ação do plugin")
                        .value(acao.clone().unwrap_or_default())
                        .on_change(move |v, _, cx| {
                            let v = v.to_string();
                            alvo.update(cx, |p, cx| {
                                if let Some(Aberto::Script { acao, .. }) = p.aberto.as_mut() {
                                    *acao = Some(v);
                                    cx.notify();
                                }
                            });
                        }),
                    );
                    if let Some((estado, _)) = args {
                        corpo = corpo.child(
                            TextField::new(estado).label("Argumentos (k=v, separados por espaço)"),
                        );
                    }
                    if let Some(a) = acao {
                        corpo = corpo.child(
                            div()
                                .font_family(FONT_MONO)
                                .text_size(px(size::META))
                                .text_color(p.muted_fg)
                                .child(format!("hades panel action {a} …")),
                        );
                    }
                }
                ("Lançar".to_owned(), acao.is_some(), erro.clone())
            }
        };
        if let Some(e) = erro {
            corpo = corpo.child(
                div()
                    .text_size(px(size::LABEL))
                    .text_color(p.bad)
                    .child(SharedString::from(e)),
            );
        }
        let mut ok = Button::new("plugin-enviar", rotulo).primary();
        ok = if pode {
            ok.on_click(move |_, _, cx| enviar.update(cx, |v, cx| v.enviar(cx)))
        } else {
            ok.disabled("Sem ação do plugin")
        };
        corpo = corpo.child(
            div()
                .flex()
                .justify_end()
                .gap(px(8.0))
                .child(
                    Button::new("plugin-cancelar", "Cancelar")
                        .on_click(move |_, _, cx| fechar.update(cx, |v, cx| v.fechar(cx))),
                )
                .child(ok),
        );
        Some(
            div()
                .id("plugin-veu")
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

/// Roda o destino de um comando do plugin (`pluginCommand`).
fn executar(d: &Destino, rotulo: &str, cx: &mut App) {
    match d {
        Destino::Acao(p) => casca::lancar(p.clone(), cx),
        Destino::Url(u) => cx.open_url(u),
        Destino::Pagina(id) => navegacao::ir(id.clone(), cx),
        Destino::Dialogo(id) => abrir_dialogo(id, rotulo, cx),
    }
}

impl Render for Plugins {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.dialogo(window, cx) {
            Some(d) => div().absolute().top_0().left_0().size_full().child(d),
            None => div(),
        }
    }
}

// ------------------------------------------------------------------ página do plugin

/// A página de um plugin: o corpo dela é um script do painel web, então o app mostra o que é dado (as rotas GET do
/// plugin, como tabela, campos ou markdown), as ações do plugin e o atalho para a página no painel web.
pub struct PaginaPluginView {
    pagina: PaginaPlugin,
    nome: Option<String>,
    rotas: Vec<Rota>,
    acoes: Vec<String>,
    url: Option<String>,
    /// Por rota, na ordem de `rotas`: `None` enquanto lê.
    dados: Vec<Option<Result<Value, String>>>,
    sem_painel: bool,
    tarefa: Tarefa,
}

impl PaginaPluginView {
    pub fn new(pagina: PaginaPlugin, cx: &mut Context<Self>) -> Self {
        let (rotas, acoes, nome) = plugins(cx).map_or_else(
            || (Vec::new(), Vec::new(), None),
            |p| {
                let m = &p.read(cx).manifesto;
                (
                    m.rotas_da_pagina(&pagina.id).into_iter().cloned().collect(),
                    m.acoes.clone(),
                    m.nome.clone(),
                )
            },
        );
        let mut v = Self {
            dados: vec![None; rotas.len()],
            url: url_web(cx),
            pagina,
            nome,
            rotas,
            acoes,
            sem_painel: false,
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
        let rotas: Vec<String> = self.rotas.iter().map(|r| r.caminho.clone()).collect();
        let url = self.url.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    let url = url.or_else(url_painel);
                    let dados = url.as_deref().map(|u| {
                        rotas
                            .iter()
                            .map(|r| Some(buscar_rota(u, r)))
                            .collect::<Vec<_>>()
                    });
                    (url, dados)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if !v.tarefa.concluir(g) {
                    return;
                }
                let (url, dados) = r;
                v.sem_painel = url.is_none();
                v.url = url;
                if let Some(d) = dados {
                    v.dados = d;
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn cartao_rota(&self, i: usize, r: &Rota, cx: &Context<Self>) -> Card {
        let p = palette(cx);
        let card = Card::new()
            .title(format!("/api/plugin/{}", r.caminho))
            .meta(if r.local { "GET · só local" } else { "GET" });
        let corpo: AnyElement = match self.dados.get(i).cloned().flatten() {
            None => EmptyState::new("Lendo…").into_any_element(),
            Some(Err(e)) => EmptyState::new("A rota não respondeu")
                .hint(e)
                .into_any_element(),
            Some(Ok(v)) => vista(&plugin_vm::vista(&v), &p),
        };
        card.child(corpo)
    }
}

/// Desenha a vista de um JSON de rota.
fn vista(v: &Vista, p: &hades_ui::Palette) -> AnyElement {
    match v {
        Vista::Vazio => div()
            .text_size(px(size::BODY))
            .text_color(p.muted_fg)
            .child("Sem dados.")
            .into_any_element(),
        Vista::Texto(t) => MarkdownView::new(SharedString::from(t.clone())).into_any_element(),
        Vista::Tabela { colunas, linhas } => {
            let mut t = DataTable::new(
                colunas
                    .iter()
                    .map(|c| (SharedString::from(c.clone()), Align::Start)),
            );
            for l in linhas {
                t = t.row(l.iter().map(|c| SharedString::from(c.clone())));
            }
            t.into_any_element()
        }
        Vista::Campos { pares, blocos } => {
            let mut caixa = div().flex().flex_col().gap(px(6.0));
            for (k, val) in pares {
                caixa = caixa.child(
                    div()
                        .flex()
                        .gap(px(12.0))
                        .text_size(px(size::BODY))
                        .child(
                            div()
                                .w(px(180.0))
                                .flex_none()
                                .text_color(p.muted_fg)
                                .child(SharedString::from(k.clone())),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .whitespace_normal()
                                .child(SharedString::from(val.clone())),
                        ),
                );
            }
            for (k, b) in blocos {
                caixa = caixa.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .pt(px(8.0))
                        .child(
                            div()
                                .text_size(px(size::LABEL))
                                .text_color(p.muted_fg)
                                .child(SharedString::from(k.clone())),
                        )
                        .child(vista(b, p)),
                );
            }
            caixa.into_any_element()
        }
    }
}

impl Render for PaginaPluginView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let mut cabeca = PageHeader::new(self.pagina.rotulo.clone())
            .description(self.pagina.descricao.clone())
            .meta(match &self.nome {
                Some(n) => format!("plugin {n}"),
                None => "plugin do projeto".to_owned(),
            })
            .meta_icon(IconName::Puzzle);
        if let Some(url) = self.url.clone() {
            let id = self.pagina.id.clone();
            cabeca = cabeca.action(
                Button::new("plugin-pagina-web", "Abrir no painel web")
                    .size(ButtonSize::Xs)
                    .icon(IconName::ExternalLink)
                    .on_click(move |_, _, cx| cx.open_url(&format!("{url}/#/{id}"))),
            );
        }
        let script = self
            .pagina
            .script
            .clone()
            .unwrap_or_else(|| "sem script".into());
        let mut pagina = div()
            .id("pagina-plugin")
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(24.0))
            .p(px(24.0))
            .child(cabeca)
            .child(
                div()
                    .text_size(px(size::BODY))
                    .text_color(p.muted_fg)
                    .whitespace_normal()
                    .child(format!(
                        "O desenho desta página é um script do painel web ({script}), que o app nativo não roda. Aqui ficam os dados das rotas do plugin e as ações dele; a página completa abre no painel web."
                    )),
            );
        if self.sem_painel {
            pagina = pagina.child(
                EmptyState::new("Painel web fora do ar")
                    .hint("As rotas do plugin rodam no host do painel web (panel/api.ts). Suba-o com hades panel service start."),
            );
        } else if self.rotas.is_empty() {
            pagina = pagina.child(
                EmptyState::new("O plugin não declara rotas GET")
                    .hint("panel.routes do plugin.json"),
            );
        } else {
            let cards: Vec<Card> = self
                .rotas
                .iter()
                .enumerate()
                .map(|(i, r)| self.cartao_rota(i, r, cx))
                .collect();
            pagina = pagina.children(cards);
        }
        if !self.acoes.is_empty() {
            let botoes = self.acoes.iter().enumerate().map(|(i, a)| {
                let a = a.clone();
                Button::new(("plugin-acao-lancar", i), a.clone())
                    .size(ButtonSize::Xs)
                    .icon(IconName::Play)
                    .on_click(move |_, _, cx| casca::lancar(Pedido::new(a.clone()), cx))
            });
            pagina = pagina.child(
                Card::new()
                    .title("Ações do plugin")
                    .meta("hades panel action <nome>")
                    .child(div().flex().flex_wrap().gap(px(8.0)).children(botoes)),
            );
        }
        pagina
    }
}
