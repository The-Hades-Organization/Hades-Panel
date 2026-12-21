//! Ações da página Herdr (`panel/herdr-page.ts`): prompt, texto, teclas e renomear agente (`act`), parar e apagar
//! sessão (`sessionAct`), gerência da estrutura (`admin`), entrada direta e tamanho do pane pelo socket, histórico e o
//! quadro visível ao vivo. Toda ação valida o alvo contra a listagem atual do herdr; argumentos sempre em lista. O texto
//! digitado nunca vai ao log: só hora, ação e alvo (`$D/logs/panel-herdr.log`).

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;
use serde_json::{Map, Value, json};

use crate::PanelEnv;
use crate::herdr_socket::{self, ErroSocket};
use crate::leitura::config_values;
use crate::orquestracao::herdr_bin;

pub const TEMPO_CHAMADA: Duration = Duration::from_secs(8);
const TEMPO_ACAO: Duration = Duration::from_secs(20);
const TEMPO_SESSAO: Duration = Duration::from_secs(30);
const TEMPO_AGENTE: Duration = Duration::from_secs(60);
const TEMPO_HISTORICO: Duration = Duration::from_secs(10);
const TEMPO_QUADRO: Duration = Duration::from_secs(5);
pub const MAX_TECLAS: usize = 12;
pub const MAX_TEXTO: usize = 20_000;
const ROTULO_MAX: usize = 64;
const CAMINHO_MAX: usize = 4096;
const AGENTE_ARGS_MAX: usize = 16;
pub const HISTORICO_PADRAO: u32 = 500;
pub const HISTORICO_MAX: u32 = 2000;
/// Limites do `pane.set_size` do fork (`SIZE_LIMITS`).
pub const COLS: (u16, u16) = (4, 1000);
pub const LINHAS: (u16, u16) = (2, 500);
/// `AGENT_KINDS` (`lib/argos-roles.ts`).
pub const TIPOS_AGENTE: &[&str] = &["claude", "agy", "codex", "gemini"];
/// Teclas que a tela oferece, na ordem da web (`HERDR_KEYS`): rótulo e nome do contrato.
pub const TECLAS_TELA: &[&str] = &[
    "Enter", "Escape", "Ctrl+C", "Tab", "Up", "Down", "Left", "Right", "y", "n",
];

static NOME_SESSAO: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$").expect("regex"));
static ID_PANE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9]+:p[A-Za-z0-9]+$").expect("regex"));
static ROTULO_AGENTE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9][\w .-]{0,39}$").expect("regex"));
static NOME_AGENTE_NOVO: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z][a-z0-9_-]{0,31}$").expect("regex"));
static ARG_AGENTE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[\w@%+=:,./\[\]-]{1,200}$").expect("regex"));

pub fn sessao_ok(nome: &str) -> bool {
    NOME_SESSAO.is_match(nome)
}

pub fn pane_ok(id: &str) -> bool {
    ID_PANE.is_match(id)
}

/// Nome da tela → nome do herdr (`KEYS`), conferidos no `pane.send_input`; `None` é tecla fora da lista fechada.
pub fn tecla_herdr(nome: &str) -> Option<String> {
    if let Some(l) = nome.strip_prefix("Ctrl+")
        && l.len() == 1
        && l.as_bytes()[0].is_ascii_uppercase()
    {
        return Some(if l == "C" {
            "C-c".to_owned()
        } else {
            format!("ctrl+{}", l.to_ascii_lowercase())
        });
    }
    Some(
        match nome {
            "Enter" | "Escape" | "Tab" | "Up" | "Down" | "Left" | "Right" | "y" | "n"
            | "Backspace" => nome,
            "Shift+Tab" => "shift+tab",
            _ => return None,
        }
        .to_owned(),
    )
}

/// Resultado de uma chamada ao binário do herdr (`HerdrCall`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chamada {
    pub rc: i32,
    pub out: String,
    pub err: String,
}

/// `argv` do `createHerdr`: a sessão `default` não leva `--session`.
pub fn argv(bin: &str, sessao: Option<&str>, args: &[String]) -> Vec<String> {
    let mut v = vec![bin.to_owned()];
    if let Some(s) = sessao.filter(|s| *s != "default") {
        v.extend(["--session".to_owned(), s.to_owned()]);
    }
    v.extend(args.iter().cloned());
    v
}

/// `errorMessage`: o herdr devolve `{"error":{"message"}}` na saída de erro ou na padrão.
pub fn mensagem_de_erro(raw: &str) -> Option<String> {
    let v: Value = serde_json::from_str(raw).ok()?;
    v.pointer("/error/message")
        .and_then(Value::as_str)
        .filter(|m| !m.is_empty())
        .map(str::to_owned)
}

/// `call`: roda o herdr com teto de tempo; ausência e tempo esgotado viram `rc` 1.
pub fn chamar(e: &PanelEnv, sessao: Option<&str>, args: &[String], tempo: Duration) -> Chamada {
    let v = argv(&herdr_bin(e), sessao, args);
    let o = Command::new("timeout")
        .arg(tempo.as_secs().max(1).to_string())
        .args(&v)
        .stdin(Stdio::null())
        .output();
    let Ok(o) = o else {
        return Chamada {
            rc: 1,
            out: String::new(),
            err: "herdr indisponível".into(),
        };
    };
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    let rc = o.status.code().unwrap_or(1);
    if rc == 124 || rc == 127 {
        return Chamada {
            rc: 1,
            out: String::new(),
            err: if rc == 124 {
                "tempo esgotado".into()
            } else {
                stderr
            },
        };
    }
    let msg = mensagem_de_erro(&stderr).or_else(|| mensagem_de_erro(&out));
    let mut err = msg.unwrap_or_else(|| stderr.trim().to_owned());
    if err.is_empty() && rc != 0 {
        err = out.trim().to_owned();
    }
    Chamada { rc, out, err }
}

fn args(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

fn texto(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn linhas_de<'a>(v: &'a Value, k: &str) -> Vec<&'a Map<String, Value>> {
    v.get(k)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_object).collect())
        .unwrap_or_default()
}

/// `herdr session list --json` → `.sessions`.
pub fn sessoes(e: &PanelEnv) -> Vec<Map<String, Value>> {
    let c = chamar(
        e,
        None,
        &args(&["session", "list", "--json"]),
        TEMPO_CHAMADA,
    );
    if c.rc != 0 {
        return Vec::new();
    }
    crate::herdr::sessoes_de(&c.out)
}

/// `sessionOf`: a sessão pedida (vazia = `default`) tem de existir na listagem.
pub fn sessao_de(e: &PanelEnv, nome: &str) -> Result<String, String> {
    let s = if nome.is_empty() { "default" } else { nome };
    if sessoes(e).iter().any(|x| texto(x.get("name")) == s) {
        Ok(s.to_owned())
    } else {
        Err("sessão do herdr desconhecida".into())
    }
}

/// O retrato da sessão (`api snapshot`), ou `None` com o servidor fora do ar.
pub fn retrato(e: &PanelEnv, sessao: &str) -> Option<Value> {
    let c = chamar(e, Some(sessao), &args(&["api", "snapshot"]), TEMPO_CHAMADA);
    (c.rc == 0)
        .then(|| crate::herdr::snapshot_de(&c.out))
        .flatten()
}

/// `paneOf`: o pane tem de existir no retrato atual (nunca confia no ID vindo da tela).
pub fn pane_em(snap: Option<&Value>, pane: &str) -> Result<Map<String, Value>, String> {
    let Some(snap) = snap.filter(|_| pane_ok(pane)) else {
        return Err("painel inválido".into());
    };
    linhas_de(snap, "panes")
        .into_iter()
        .find(|p| texto(p.get("pane_id")) == pane)
        .cloned()
        .ok_or_else(|| "painel inexistente: atualize a lista".into())
}

/// `HADES_CONFIRM_TYPED`: só o "0" gravado desliga a confirmação digitada.
pub fn confirmacao_digitada(e: &PanelEnv) -> bool {
    config_values(e)
        .get("HADES_CONFIRM_TYPED")
        .is_none_or(|v| v != "0")
}

fn registrar(e: &PanelEnv, sessao: &str, acao: &str, alvo: &str, ok: bool) {
    let arq = e.data().join("logs").join("panel-herdr.log");
    let _ = std::fs::create_dir_all(arq.parent().unwrap_or(e.data()));
    let hora = jiff::Zoned::now().strftime("%Y-%m-%d %H:%M:%S").to_string();
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(arq)
    {
        let _ = writeln!(
            f,
            "{hora} acao={acao} alvo={alvo} sessao={sessao} origem=local {}",
            if ok { "ok" } else { "erro" }
        );
    }
}

/// O que `POST /api/herdr/act` faz.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Acao {
    /// `herdr agent prompt`: manda e aperta Enter; só em pane com agente.
    Prompt(String),
    /// `herdr pane send-text`: digita sem Enter.
    Texto(String),
    /// `herdr pane send-keys` com os nomes da tela (`KEYS`).
    Teclas(Vec<String>),
    /// `herdr agent rename`; vazio remove o nome.
    Renomear(String),
}

impl Acao {
    pub fn nome(&self) -> &'static str {
        match self {
            Self::Prompt(_) => "prompt",
            Self::Texto(_) => "text",
            Self::Teclas(_) => "keys",
            Self::Renomear(_) => "rename",
        }
    }
}

/// `actionArgv` mais as checagens de texto do `act`: decisão pura.
pub fn argv_acao(acao: &Acao, pane: &str, tem_agente: bool) -> Result<Vec<String>, String> {
    let checa = |t: &str| {
        if t.trim().is_empty() {
            Err("texto vazio".to_owned())
        } else if t.chars().count() > MAX_TEXTO {
            Err(format!("texto grande demais ({MAX_TEXTO} caracteres)"))
        } else {
            Ok(())
        }
    };
    Ok(match acao {
        Acao::Prompt(t) => {
            if !tem_agente {
                return Err("este painel não tem agente: use texto ou teclas".into());
            }
            checa(t)?;
            // `--` não funciona no agent prompt (medido): o espaço impede o texto de virar opção
            let t = if t.starts_with('-') {
                format!(" {t}")
            } else {
                t.clone()
            };
            vec!["agent".into(), "prompt".into(), pane.into(), t]
        }
        Acao::Texto(t) => {
            checa(t)?;
            vec!["pane".into(), "send-text".into(), pane.into(), t.clone()]
        }
        Acao::Teclas(ks) => {
            if ks.is_empty() || ks.len() > MAX_TECLAS {
                return Err("tecla inválida".into());
            }
            let mut v = vec!["pane".into(), "send-keys".into(), pane.into()];
            for k in ks {
                v.push(tecla_herdr(k).ok_or("tecla inválida")?);
            }
            v
        }
        Acao::Renomear(n) => {
            if !tem_agente {
                return Err("este painel não tem agente".into());
            }
            let n = n.trim();
            if n.is_empty() {
                vec![
                    "agent".into(),
                    "rename".into(),
                    pane.into(),
                    "--clear".into(),
                ]
            } else if ROTULO_AGENTE.is_match(n) {
                vec!["agent".into(), "rename".into(), pane.into(), n.into()]
            } else {
                return Err("nome inválido (até 40 letras, números, espaço, ponto, hífen)".into());
            }
        }
    })
}

/// `act`: valida sessão e pane, roda a CLI e registra.
pub fn agir(e: &PanelEnv, sessao: &str, pane: &str, acao: &Acao) -> Result<(), String> {
    let sessao = sessao_de(e, sessao)?;
    let info = pane_em(retrato(e, &sessao).as_ref(), pane)?;
    let tem_agente = info.get("agent").is_some_and(crate::leitura::truthy);
    let v = argv_acao(acao, pane, tem_agente)?;
    let c = chamar(e, Some(&sessao), &v, TEMPO_ACAO);
    registrar(e, &sessao, acao.nome(), pane, c.rc == 0);
    if c.rc != 0 {
        return Err(if c.err.is_empty() {
            "o herdr recusou".into()
        } else {
            c.err
        });
    }
    Ok(())
}

/// `sessionAct`: parar (`stop`) ou apagar (`delete`) uma sessão, com o nome digitado quando a preferência pede.
pub fn sessao_acao(e: &PanelEnv, nome: &str, parar: bool, confirmacao: &str) -> Result<(), String> {
    if !sessao_ok(nome) {
        return Err("ação inválida".into());
    }
    let lista = sessoes(e);
    let s = lista
        .iter()
        .find(|x| texto(x.get("name")) == nome)
        .ok_or("sessão do herdr desconhecida")?;
    if confirmacao_digitada(e) && confirmacao != nome {
        return Err("digite o nome da sessão para confirmar".into());
    }
    let rodando = s.get("running").and_then(Value::as_bool).unwrap_or(false);
    if !parar && rodando {
        return Err("pare a sessão antes de apagá-la".into());
    }
    if parar && !rodando {
        return Err("a sessão já está parada".into());
    }
    let trabalhando = if rodando {
        retrato(e, nome).map_or(0, |s| {
            linhas_de(&s, "agents")
                .iter()
                .filter(|a| texto(a.get("agent_status")) == "working")
                .count()
        })
    } else {
        0
    };
    let what = if parar { "stop" } else { "delete" };
    let c = chamar(e, None, &args(&["session", what, nome]), TEMPO_SESSAO);
    registrar(
        e,
        nome,
        &format!("sessao-{what}(working={trabalhando})"),
        nome,
        c.rc == 0,
    );
    if c.rc != 0 {
        return Err(if c.err.is_empty() {
            "o herdr recusou".into()
        } else {
            c.err
        });
    }
    Ok(())
}

/// Gerência da estrutura (`ADMIN_ACTIONS`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Admin {
    WorkspaceCriar {
        rotulo: String,
        cwd: String,
    },
    WorkspaceRenomear {
        workspace: String,
        rotulo: String,
    },
    WorkspaceFechar {
        workspace: String,
    },
    AbaCriar {
        workspace: String,
        rotulo: String,
    },
    AbaRenomear {
        aba: String,
        rotulo: String,
    },
    AbaFechar {
        aba: String,
    },
    PaneDividir {
        pane: String,
        direcao: String,
    },
    PaneRenomear {
        pane: String,
        rotulo: String,
    },
    PaneFechar {
        pane: String,
    },
    AgenteIniciar {
        pane: String,
        nome: String,
        tipo: String,
        args: Vec<String>,
    },
}

impl Admin {
    pub fn nome(&self) -> &'static str {
        match self {
            Self::WorkspaceCriar { .. } => "workspace-create",
            Self::WorkspaceRenomear { .. } => "workspace-rename",
            Self::WorkspaceFechar { .. } => "workspace-close",
            Self::AbaCriar { .. } => "tab-create",
            Self::AbaRenomear { .. } => "tab-rename",
            Self::AbaFechar { .. } => "tab-close",
            Self::PaneDividir { .. } => "pane-split",
            Self::PaneRenomear { .. } => "pane-rename",
            Self::PaneFechar { .. } => "pane-close",
            Self::AgenteIniciar { .. } => "agent-start",
        }
    }
}

/// `AdminPlan`: o argv do herdr, o alvo para o log e, nas destrutivas, o nome que a confirmação digitada pede.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanoAdmin {
    pub argv: Vec<String>,
    pub alvo: String,
    pub confirmar: Option<String>,
    pub tempo: Duration,
}

/// `adminLabel`: uma linha, aparada, sem controle e sem começar por `-`.
pub fn rotulo_admin(raw: &str, obrigatorio: bool) -> Result<Option<String>, String> {
    let r = raw.trim();
    if r.is_empty() {
        return if obrigatorio {
            Err("nome obrigatório".into())
        } else {
            Ok(None)
        };
    }
    if r.chars().count() > ROTULO_MAX || r.chars().any(char::is_control) || r.starts_with('-') {
        return Err(format!(
            "nome inválido (até {ROTULO_MAX} caracteres, uma linha, sem \"-\" no começo)"
        ));
    }
    Ok(Some(r.to_owned()))
}

/// `adminCwd`: absoluto, existente e dentro do home de quem roda o painel.
pub fn cwd_admin(raw: &str, home: &Path) -> Result<Option<String>, String> {
    let v = raw.trim();
    if v.is_empty() {
        return Ok(None);
    }
    if v.len() > CAMINHO_MAX || v.chars().any(char::is_control) || !v.starts_with('/') {
        return Err("pasta inválida: use um caminho absoluto".into());
    }
    let mut p = PathBuf::new();
    for c in Path::new(v).components() {
        match c {
            std::path::Component::ParentDir => {
                p.pop();
            }
            std::path::Component::CurDir => {}
            c => p.push(c),
        }
    }
    if p != home && !p.starts_with(home) {
        return Err("pasta fora do home".into());
    }
    if !p.is_dir() {
        return Err("a pasta não existe".into());
    }
    Ok(Some(p.to_string_lossy().into_owned()))
}

fn no_retrato<'a>(
    snap: &'a Value,
    lista: &str,
    chave: &str,
    id: &str,
    o_que: &str,
) -> Result<&'a Map<String, Value>, String> {
    linhas_de(snap, lista)
        .into_iter()
        .find(|r| r.get(chave).and_then(Value::as_str) == Some(id))
        .ok_or_else(|| format!("{o_que} inexistente: atualize a lista"))
}

/// `adminPlan`: decisão pura, valida contra o retrato da sessão e monta o argv (sem rodar nada).
pub fn plano_admin(a: &Admin, snap: &Value, home: &Path) -> Result<PlanoAdmin, String> {
    let tempo = TEMPO_ACAO;
    let s = |v: &[&str]| args(v);
    let nomeado = |r: &Map<String, Value>, k: &str| {
        let l = texto(r.get("label"));
        if l.is_empty() { texto(r.get(k)) } else { l }
    };
    let plano = |argv, alvo: &str, confirmar| PlanoAdmin {
        argv,
        alvo: alvo.to_owned(),
        confirmar,
        tempo,
    };
    Ok(match a {
        Admin::WorkspaceCriar { rotulo, cwd } => {
            let mut v = s(&["workspace", "create", "--no-focus"]);
            if let Some(l) = rotulo_admin(rotulo, false)? {
                v.extend(["--label".into(), l]);
            }
            if let Some(c) = cwd_admin(cwd, home)? {
                v.extend(["--cwd".into(), c]);
            }
            plano(v, "novo", None)
        }
        Admin::WorkspaceRenomear { workspace, rotulo } => {
            no_retrato(snap, "workspaces", "workspace_id", workspace, "workspace")?;
            let l = rotulo_admin(rotulo, true)?.unwrap_or_default();
            plano(s(&["workspace", "rename", workspace, &l]), workspace, None)
        }
        Admin::WorkspaceFechar { workspace } => {
            let w = no_retrato(snap, "workspaces", "workspace_id", workspace, "workspace")?;
            plano(
                s(&["workspace", "close", workspace]),
                workspace,
                Some(nomeado(w, "workspace_id")),
            )
        }
        Admin::AbaCriar { workspace, rotulo } => {
            no_retrato(snap, "workspaces", "workspace_id", workspace, "workspace")?;
            let mut v = s(&["tab", "create", "--workspace", workspace, "--no-focus"]);
            if let Some(l) = rotulo_admin(rotulo, false)? {
                v.extend(["--label".into(), l]);
            }
            plano(v, workspace, None)
        }
        Admin::AbaRenomear { aba, rotulo } => {
            no_retrato(snap, "tabs", "tab_id", aba, "aba")?;
            let l = rotulo_admin(rotulo, true)?.unwrap_or_default();
            plano(s(&["tab", "rename", aba, &l]), aba, None)
        }
        Admin::AbaFechar { aba } => {
            let t = no_retrato(snap, "tabs", "tab_id", aba, "aba")?;
            plano(s(&["tab", "close", aba]), aba, Some(nomeado(t, "tab_id")))
        }
        Admin::PaneDividir { pane, direcao } => {
            no_retrato(snap, "panes", "pane_id", pane, "painel")?;
            if direcao != "right" && direcao != "down" {
                return Err("direção inválida (right ou down)".into());
            }
            plano(
                s(&["pane", "split", pane, "--direction", direcao, "--no-focus"]),
                pane,
                None,
            )
        }
        Admin::PaneRenomear { pane, rotulo } => {
            no_retrato(snap, "panes", "pane_id", pane, "painel")?;
            let l = rotulo_admin(rotulo, true)?.unwrap_or_default();
            plano(s(&["pane", "rename", pane, &l]), pane, None)
        }
        Admin::PaneFechar { pane } => {
            no_retrato(snap, "panes", "pane_id", pane, "painel")?;
            let nome = linhas_de(snap, "agents")
                .into_iter()
                .find(|a| a.get("pane_id").and_then(Value::as_str) == Some(pane))
                .map(|a| texto(a.get("name")))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| pane.clone());
            plano(s(&["pane", "close", pane]), pane, Some(nome))
        }
        Admin::AgenteIniciar {
            pane,
            nome,
            tipo,
            args: extra,
        } => {
            let p = no_retrato(snap, "panes", "pane_id", pane, "painel")?;
            if !NOME_AGENTE_NOVO.is_match(nome) {
                return Err("nome do agente inválido (minúsculas, números, _ e -; até 32)".into());
            }
            if !TIPOS_AGENTE.contains(&tipo.as_str()) {
                return Err("tipo de agente desconhecido".into());
            }
            let agentes = linhas_de(snap, "agents");
            if p.get("agent").is_some_and(crate::leitura::truthy)
                || agentes
                    .iter()
                    .any(|a| a.get("pane_id").and_then(Value::as_str) == Some(pane))
            {
                return Err("este painel já tem agente".into());
            }
            if agentes
                .iter()
                .any(|a| a.get("name").and_then(Value::as_str) == Some(nome))
            {
                return Err("já existe um agente com esse nome".into());
            }
            if extra.len() > AGENTE_ARGS_MAX || extra.iter().any(|a| !ARG_AGENTE.is_match(a)) {
                return Err(format!(
                    "argumentos inválidos (até {AGENTE_ARGS_MAX}, sem espaço nem aspas)"
                ));
            }
            let mut v = s(&["agent", "start", nome, "--kind", tipo, "--pane", pane]);
            if !extra.is_empty() {
                v.push("--".into());
                v.extend(extra.iter().cloned());
            }
            PlanoAdmin {
                argv: v,
                alvo: pane.clone(),
                confirmar: None,
                tempo: TEMPO_AGENTE,
            }
        }
    })
}

/// `createdIdOf`: o ID do que o herdr acabou de criar, para a tela selecionar.
pub fn id_criado(out: &str) -> Option<String> {
    let v: Value = serde_json::from_str(out).ok()?;
    let r = v.get("result")?;
    [
        ("workspace", "workspace_id"),
        ("tab", "tab_id"),
        ("pane", "pane_id"),
    ]
    .iter()
    .find_map(|(k, id)| r.get(k)?.get(id)?.as_str().map(str::to_owned))
}

/// `admin`: plano validado, confirmação digitada nas destrutivas, execução e registro. Devolve o ID criado.
pub fn admin(
    e: &PanelEnv,
    sessao: &str,
    a: &Admin,
    confirmacao: &str,
) -> Result<Option<String>, String> {
    let sessao = sessao_de(e, sessao)?;
    let snap = retrato(e, &sessao).ok_or("servidor herdr desta sessão fora do ar")?;
    let home = e.env().home();
    let p = plano_admin(a, &snap, &home)?;
    if let Some(nome) = &p.confirmar
        && confirmacao_digitada(e)
        && confirmacao != nome
    {
        return Err("digite o nome para confirmar".into());
    }
    let c = chamar(e, Some(&sessao), &p.argv, p.tempo);
    let criado = (c.rc == 0).then(|| id_criado(&c.out)).flatten();
    registrar(
        e,
        &sessao,
        a.nome(),
        criado.as_deref().unwrap_or(&p.alvo),
        c.rc == 0,
    );
    if c.rc != 0 {
        return Err(if c.err.is_empty() {
            "o herdr recusou".into()
        } else {
            c.err
        });
    }
    Ok(criado)
}

/// Socket da API da sessão pela listagem atual; `None` se ela não existe ou está parada.
pub fn socket_de(e: &PanelEnv, sessao: &str) -> Option<PathBuf> {
    sessoes(e)
        .into_iter()
        .find(|s| {
            texto(s.get("name")) == sessao
                && s.get("running").and_then(Value::as_bool) == Some(true)
        })
        .and_then(|s| s.get("socket_path")?.as_str().map(PathBuf::from))
        .filter(|p| !p.as_os_str().is_empty())
}

/// `inputParams`: texto até `MAX_TEXTO`, teclas da lista fechada, ao menos um dos dois.
pub fn params_entrada(pane: &str, texto: &str, teclas: &[String]) -> Result<Value, String> {
    if texto.chars().count() > MAX_TEXTO {
        return Err(format!("texto grande demais ({MAX_TEXTO} caracteres)"));
    }
    if teclas.len() > MAX_TECLAS {
        return Err("tecla inválida".into());
    }
    let nomes = teclas
        .iter()
        .map(|k| tecla_herdr(k).ok_or_else(|| "tecla inválida".to_owned()))
        .collect::<Result<Vec<_>, _>>()?;
    if texto.is_empty() && nomes.is_empty() {
        return Err("nada a enviar: texto ou teclas".into());
    }
    let mut m = Map::new();
    m.insert("pane_id".into(), pane.into());
    if !texto.is_empty() {
        m.insert("text".into(), texto.into());
    }
    if !nomes.is_empty() {
        m.insert("keys".into(), nomes.into());
    }
    Ok(Value::Object(m))
}

/// Entrada direta pelo `pane.send_input` (`input`) num socket já resolvido. Sem registro por tecla: quem chama
/// registra a sessão de digitação uma vez (`registrar_entrada`).
pub fn entrada(socket: &Path, pane: &str, texto: &str, teclas: &[String]) -> Result<(), String> {
    if !pane_ok(pane) {
        return Err("painel inválido".into());
    }
    let p = params_entrada(pane, texto, teclas)?;
    herdr_socket::pedir(socket, "pane.send_input", &p, TEMPO_ACAO)
        .map(|_| ())
        .map_err(|e| {
            if e.mensagem.is_empty() {
                "o herdr recusou".into()
            } else {
                e.mensagem
            }
        })
}

/// Linha do log para a entrada direta (uma por envio, como o `input` da web).
pub fn registrar_entrada(e: &PanelEnv, sessao: &str, pane: &str, ok: bool) {
    registrar(e, sessao, "input", pane, ok);
}

/// Tamanho fixo do pane (`pane.set_size` do fork): fixar `cols`×`linhas` ou liberar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tamanho {
    Fixar { cols: u16, linhas: u16 },
    Liberar,
}

/// `sizeParams`.
pub fn params_tamanho(pane: &str, t: Tamanho) -> Result<Value, String> {
    match t {
        Tamanho::Liberar => Ok(json!({ "pane_id": pane, "release": true })),
        Tamanho::Fixar { cols, linhas } => {
            if !(COLS.0..=COLS.1).contains(&cols) {
                return Err(format!("cols fora de {} a {}", COLS.0, COLS.1));
            }
            if !(LINHAS.0..=LINHAS.1).contains(&linhas) {
                return Err(format!("rows fora de {} a {}", LINHAS.0, LINHAS.1));
            }
            Ok(json!({ "pane_id": pane, "cols": cols, "rows": linhas }))
        }
    }
}

/// `isUnsupportedMethod`: o herdr do sistema (0.8.2) não tem `pane.set_size`.
pub fn sem_set_size(e: &ErroSocket) -> bool {
    e.codigo == "unknown_method"
        || (e.codigo == "invalid_request"
            && e.mensagem.contains("`pane.set_size`")
            && e.mensagem.contains("unknown variant"))
}

/// `size`: fixa ou libera o tamanho do PTY do pane; devolve o pane como o herdr o informa.
pub fn tamanho(e: &PanelEnv, sessao: &str, pane: &str, t: Tamanho) -> Result<Value, String> {
    let sessao = sessao_de(e, sessao)?;
    pane_em(retrato(e, &sessao).as_ref(), pane)?;
    let p = params_tamanho(pane, t)?;
    let sock = socket_de(e, &sessao).ok_or("servidor herdr desta sessão fora do ar")?;
    let acao = if t == Tamanho::Liberar {
        "size-release"
    } else {
        "size"
    };
    match herdr_socket::pedir(&sock, "pane.set_size", &p, TEMPO_ACAO) {
        Ok(r) => {
            registrar(e, &sessao, acao, pane, true);
            Ok(r.get("pane").cloned().unwrap_or(Value::Object(r)))
        }
        Err(err) if sem_set_size(&err) => Err("este herdr não sabe fixar o tamanho do pane".into()),
        Err(err) => {
            registrar(e, &sessao, acao, pane, false);
            Err(err.mensagem)
        }
    }
}

/// `scrollbackLinesOf`: 1 a `HISTORICO_MAX`; acima disso é recusa, nunca truncamento.
pub fn linhas_historico(n: u32) -> Result<u32, String> {
    if (1..=HISTORICO_MAX).contains(&n) {
        Ok(n)
    } else {
        Err(format!("lines fora de 1 a {HISTORICO_MAX}"))
    }
}

/// `scrollback`: as últimas `linhas` do pane (`source: recent`), em ANSI.
pub fn historico(e: &PanelEnv, sessao: &str, pane: &str, linhas: u32) -> Result<String, String> {
    let linhas = linhas_historico(linhas)?;
    let sessao = sessao_de(e, sessao)?;
    pane_em(retrato(e, &sessao).as_ref(), pane)?;
    let n = linhas.to_string();
    let c = chamar(
        e,
        Some(&sessao),
        &args(&[
            "pane", "read", pane, "--source", "recent", "--format", "ansi", "--lines", &n,
        ]),
        TEMPO_HISTORICO,
    );
    if c.rc != 0 {
        return Err("o herdr não leu o histórico do painel".into());
    }
    Ok(c.out)
}

/// Processos em primeiro plano do pane (`pane process-info`), como o `read` da web: `{name, cmd, pid, cwd}`.
pub fn processos(e: &PanelEnv, sessao: &str, pane: &str) -> Vec<Value> {
    let c = chamar(
        e,
        Some(sessao),
        &args(&["pane", "process-info", "--pane", pane]),
        TEMPO_CHAMADA,
    );
    if c.rc != 0 {
        return Vec::new();
    }
    processos_de(&c.out)
}

pub fn processos_de(out: &str) -> Vec<Value> {
    serde_json::from_str::<Value>(out)
        .ok()
        .and_then(|v| {
            v.pointer("/result/process_info/foreground_processes")
                .and_then(Value::as_array)
                .cloned()
        })
        .unwrap_or_default()
        .iter()
        .map(|x| {
            json!({
                "name": x.get("name").cloned().unwrap_or(Value::Null),
                "cmd": x.get("cmdline").cloned().unwrap_or(Value::Null),
                "pid": x.get("pid").cloned().unwrap_or(Value::Null),
                "cwd": x.get("cwd").cloned().unwrap_or(Value::Null),
            })
        })
        .collect()
}

/// O quadro visível de um pane (`herdr-stream.ts` `readPane`): ANSI, grade e cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quadro {
    pub ansi: String,
    pub cols: u16,
    pub linhas: u16,
    /// Linha, coluna (base 0, na tela visível) e se aparece.
    pub cursor: Option<(u16, u16, bool)>,
}

/// O retângulo do pane no `pane.layout` (`applyLayout`): largura e altura.
pub fn grade_do_layout(layout: &Map<String, Value>, pane: &str) -> Option<(u16, u16)> {
    layout
        .get("layout")?
        .get("panes")?
        .as_array()?
        .iter()
        .find(|p| p.get("pane_id").and_then(Value::as_str) == Some(pane))
        .and_then(|p| {
            let r = p.get("rect")?;
            Some((
                u16::try_from(r.get("width")?.as_u64()?).ok()?,
                u16::try_from(r.get("height")?.as_u64()?).ok()?,
            ))
        })
}

/// `parseCursor`: qualquer forma fora do contrato vira ausente.
pub fn cursor_de(v: Option<&Value>) -> Option<(u16, u16, bool)> {
    let v = v?;
    Some((
        u16::try_from(v.get("row")?.as_u64()?).ok()?,
        u16::try_from(v.get("col")?.as_u64()?).ok()?,
        v.get("visible")?.as_bool()?,
    ))
}

/// Lê o quadro pelo socket: o tamanho vem do PTY fixado (`pane.get`) ou do layout; o texto do `pane.read` visible.
pub fn quadro(socket: &Path, pane: &str, grade: Option<(u16, u16)>) -> Result<Quadro, ErroSocket> {
    let (cols, linhas) = match grade {
        Some(g) => g,
        None => {
            let l = herdr_socket::pedir(
                socket,
                "pane.layout",
                &json!({ "pane_id": pane }),
                TEMPO_QUADRO,
            )?;
            grade_do_layout(&l, pane).ok_or_else(|| ErroSocket {
                codigo: "bad_reply".into(),
                mensagem: "pane fora do layout do herdr".into(),
            })?
        }
    };
    let r = herdr_socket::pedir(
        socket,
        "pane.read",
        &json!({ "pane_id": pane, "source": "visible", "format": "ansi", "strip_ansi": false }),
        TEMPO_QUADRO,
    )?;
    let ler = r.get("read");
    let ansi = ler
        .and_then(|l| l.get("text"))
        .and_then(Value::as_str)
        .ok_or_else(|| ErroSocket {
            codigo: "bad_reply".into(),
            mensagem: "pane.read sem texto".into(),
        })?
        .to_owned();
    Ok(Quadro {
        ansi,
        cols,
        linhas,
        cursor: cursor_de(ler.and_then(|l| l.get("cursor"))),
    })
}

#[cfg(test)]
#[path = "herdr_acoes_tests.rs"]
mod tests;
