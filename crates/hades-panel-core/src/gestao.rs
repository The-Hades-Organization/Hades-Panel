//! Ações das páginas de gestão que escrevem: Qualidade (`POST /api/quality`), Extensões (`POST /api/extensions`),
//! Onboarding (`POST /api/onboard`, `routes-misc.ts:272-308`), Plugins (`POST /api/plugins`, `plugins-page.ts`) e o
//! QR do ntfy (`GET /api/notify/qr`, `routes-misc.ts:193-199`). A regra fica nos scripts e no CLI da skill (`hades
//! quality`, `hades ext`, `onboard.sh`, `plugins.sh`); aqui só a fronteira que o servidor web fazia: validar os
//! argumentos, chamar o script e, quando a operação vira job, lançá-lo como o servidor lançava. Tudo bloqueia: chame
//! fora da thread da interface.

use std::process::{Command, Stdio};

use hades_core::fsx::read_text;
use serde_json::{Value, json};

use crate::PanelEnv;
use crate::jobs::{self, NovoJob, shlex_join};
use crate::leitura::{PanelError, config_values};
use crate::vivo::Vivo;

/// Código de saída do `timeout` quando o tempo esgota.
const ESGOTOU: i32 = 124;

struct Saida {
    status: Option<i32>,
    stdout: String,
    stderr: String,
}

fn rodar(env: &PanelEnv, segundos: u64, argv: &[String], extra: &[(&str, &str)]) -> Saida {
    let mut cmd = Command::new("timeout");
    cmd.arg(segundos.to_string())
        .args(argv)
        .env("HADES_DATA", env.data())
        .stdin(Stdio::null());
    for (k, v) in extra {
        cmd.env(k, v);
    }
    match cmd.output() {
        Ok(o) => Saida {
            status: o.status.code(),
            stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
        },
        Err(e) => Saida {
            status: None,
            stdout: String::new(),
            stderr: e.to_string(),
        },
    }
}

fn ultima_linha(t: &str) -> Option<&str> {
    t.trim().lines().rfind(|l| !l.trim().is_empty())
}

fn strs<S: AsRef<str>>(a: &[S]) -> Vec<String> {
    a.iter().map(|s| s.as_ref().to_owned()).collect()
}

// ------------------------------------------------------------------ Qualidade

/// O que a página Qualidade pede (`qualityAct`, `routes-core.ts:125-136`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Qualidade {
    /// Liga (`true`) ou desliga as regras `ids`.
    Regras(bool, Vec<String>),
    Grupo(bool, String),
    Pacote(bool, String),
    Todas(bool),
    /// Volta ao padrão (`ids` vazio: todas).
    Padrao(Vec<String>),
}

/// Os argumentos de `hades quality` para o pedido.
pub fn args_qualidade(q: &Qualidade) -> Vec<String> {
    let liga = |on: bool| if on { "on" } else { "off" }.to_owned();
    match q {
        Qualidade::Regras(on, ids) => [vec![liga(*on)], ids.clone()].concat(),
        Qualidade::Grupo(on, g) => vec![liga(*on), "--group".into(), g.clone()],
        Qualidade::Pacote(on, p) => vec![liga(*on), "--pack".into(), p.clone()],
        Qualidade::Todas(on) => vec![liga(*on), "--all".into()],
        Qualidade::Padrao(ids) => [vec!["reset".into()], ids.clone()].concat(),
    }
}

/// Roda `hades quality …` e devolve o estado novo (`quality_state`), como a rota devolve.
pub fn qualidade(env: &PanelEnv, q: &Qualidade) -> Result<Value, PanelError> {
    let argv = [strs(&["hades", "quality"]), args_qualidade(q)].concat();
    let s = rodar(env, 30, &argv, &[]);
    if s.status != Some(0) {
        let erro = ultima_linha(&s.stderr)
            .or(ultima_linha(&s.stdout))
            .unwrap_or("hades quality falhou");
        return Err(PanelError::bad(erro.to_owned()));
    }
    Ok(crate::qualidade::quality_state(env))
}

// ------------------------------------------------------------------ Extensões

/// `NAME` das extensões (`routes-ext.ts`): o `name` do manifesto.
pub fn nome_extensao_valido(n: &str) -> bool {
    let mut c = n.chars();
    c.next()
        .is_some_and(|p| p.is_ascii_lowercase() || p.is_ascii_digit())
        && n.len() <= 64
        && c.all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || x == '-' || x == '_')
}

/// `POST /api/extensions` pelo `hades ext enable|disable <nome> --json`.
pub fn extensao(env: &PanelEnv, ligar: bool, nome: &str) -> Result<Value, PanelError> {
    if !nome_extensao_valido(nome) {
        return Err(PanelError::bad("nome de extensão inválido"));
    }
    let op = if ligar { "enable" } else { "disable" };
    let s = rodar(env, 30, &strs(&["hades", "ext", op, nome, "--json"]), &[]);
    let v: Option<Value> = ultima_linha(&s.stdout).and_then(|l| serde_json::from_str(l).ok());
    match (s.status, v) {
        (Some(0), Some(v)) => Ok(v),
        (_, Some(v)) => Err(PanelError::bad(
            v["error"]
                .as_str()
                .or(v["message"].as_str())
                .unwrap_or("hades ext recusou")
                .to_owned(),
        )),
        _ => Err(PanelError::bad(
            ultima_linha(&s.stderr)
                .unwrap_or("hades ext falhou")
                .to_owned(),
        )),
    }
}

// ------------------------------------------------------------------ Onboarding

/// `ONBOARD_ACT_TIMEOUT_MS` (`routes-misc.ts:33`).
const ONBOARD_S: u64 = 20;

/// O que a página Onboarding pede (`onboardApply`, `routes-misc.ts:279-308`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Onboard {
    Escolher(Vec<String>),
    Pular(Vec<String>),
    Feito(String),
    Desfeito(String),
    Rodar(String),
    /// `tour seen|skip`.
    Tour(String),
}

/// O catálogo `onboard.tsv`: as features (`@nome`) e os passos (id → colunas).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Catalogo {
    pub features: Vec<String>,
    pub passos: Vec<Vec<String>>,
}

impl Catalogo {
    pub fn de(texto: &str) -> Self {
        let linhas: Vec<Vec<String>> = texto
            .split('\n')
            .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
            .map(|l| l.split('\t').map(str::to_owned).collect())
            .collect();
        Self {
            features: linhas
                .iter()
                .filter_map(|c| c.first()?.strip_prefix('@').map(str::to_owned))
                .collect(),
            passos: linhas
                .into_iter()
                .filter(|c| c.first().is_none_or(|x| !x.starts_with('@')) && c.len() > 4)
                .collect(),
        }
    }

    pub fn passo(&self, id: &str) -> Option<&[String]> {
        self.passos
            .iter()
            .find(|c| c.get(1).map(String::as_str) == Some(id))
            .map(Vec::as_slice)
    }
}

/// O que validar e chamar: os argumentos do `onboard.sh`, ou o job de `run`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanoOnboard {
    Script(Vec<String>),
    Job { titulo: String, passo: String },
}

/// A validação de `onboardApply` contra o catálogo, sem rodar nada.
pub fn plano_onboard(cat: &Catalogo, op: &Onboard) -> Result<PlanoOnboard, PanelError> {
    let features = |verbo: &str, nomes: &[String]| {
        if nomes.is_empty() || nomes.iter().any(|n| !cat.features.contains(n)) {
            return Err(PanelError::bad("feature fora do catálogo"));
        }
        Ok(PlanoOnboard::Script(
            [vec![verbo.to_owned()], nomes.to_vec()].concat(),
        ))
    };
    match op {
        Onboard::Tour(v) if v == "seen" || v == "skip" => {
            Ok(PlanoOnboard::Script(vec!["tour".into(), v.clone()]))
        }
        Onboard::Tour(_) => Err(PanelError::bad("tour: value deve ser seen ou skip")),
        Onboard::Escolher(n) => features("select", n),
        Onboard::Pular(n) => features("skip", n),
        Onboard::Feito(id) | Onboard::Desfeito(id) => {
            let passo = cat
                .passo(id)
                .ok_or_else(|| PanelError::bad("passo fora do catálogo"))?;
            if passo.get(4).map(String::as_str) != Some("manual") {
                return Err(PanelError::bad(
                    "só passo manual se marca à mão; os outros o painel mede",
                ));
            }
            let verbo = if matches!(op, Onboard::Feito(_)) {
                "done"
            } else {
                "undone"
            };
            Ok(PlanoOnboard::Script(vec![verbo.into(), id.clone()]))
        }
        Onboard::Rodar(id) => {
            let passo = cat
                .passo(id)
                .ok_or_else(|| PanelError::bad("passo fora do catálogo"))?;
            if passo.get(3).map(String::as_str) != Some("hades") {
                return Err(PanelError::bad(
                    "passo do dono: o onboarding só mostra o comando",
                ));
            }
            Ok(PlanoOnboard::Job {
                titulo: format!(
                    "Onboarding: {}",
                    passo.get(2).map(String::as_str).unwrap_or(id)
                ),
                passo: id.clone(),
            })
        }
    }
}

/// `POST /api/onboard`: `{ok: true}` ou `{job: <id>}` quando o passo vira execução.
pub fn onboard(env: &PanelEnv, op: &Onboard) -> Result<Value, PanelError> {
    let cat = Catalogo::de(&read_text(&env.data().join("onboard.tsv")).unwrap_or_default());
    let script = env.data().join("onboard.sh").to_string_lossy().into_owned();
    match plano_onboard(&cat, op)? {
        PlanoOnboard::Script(args) => {
            let argv = [vec!["bash".to_owned(), script], args].concat();
            let s = rodar(env, ONBOARD_S, &argv, &[]);
            if s.status == Some(ESGOTOU) {
                return Err(PanelError::bad("onboard.sh não respondeu"));
            }
            if s.status != Some(0) {
                return Err(PanelError::bad(
                    ultima_linha(&s.stderr)
                        .unwrap_or("onboard.sh falhou")
                        .to_owned(),
                ));
            }
            Ok(json!({ "ok": true }))
        }
        PlanoOnboard::Job { titulo, passo } => {
            let j = NovoJob {
                acao: "onboard".into(),
                titulo,
                script: shlex_join(&["bash", &script, "run", &passo]),
                exclusivo: false,
            };
            Ok(json!({ "job": jobs::lancar(env, &j)? }))
        }
    }
}

// ------------------------------------------------------------------ Plugins

/// `PACK_URL_MAX` e `CONFIRM_MAX` (`plugins-page.ts:16-17`).
pub const URL_MAX: usize = 300;
const CONFIRMA_MAX: usize = 64;
/// `LIST_TIMEOUT_MS`, `GIT_TIMEOUT_DEFAULT_S` e `PREVIEW_MARGIN_S` (`plugins-page.ts:20-22`).
const LISTA_S: u64 = 60;
const GIT_PADRAO_S: u64 = 120;
const MARGEM_S: u64 = 30;
/// `JOB_ENV` (`plugins-page.ts:19`).
const JOB_ENV: [&str; 6] = [
    "HADES_PACKS_ROOT",
    "HADES_SKILL_DIR",
    "HADES_WORK_ROOT",
    "SKIP_SYSTEMD",
    "SKIP_WORKTREE",
    "SKIP_DOCTOR",
];

/// O que a página Plugins pede (`act`, `plugins-page.ts:128-149`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plugin {
    PreviaAdicionar(String),
    PreviaAtualizar(String),
    Adicionar { id: String, commit: String },
    Atualizar { nome: String, commit: String },
    Ligar(String),
    Desligar(String),
    Remover { nome: String, confirma: String },
}

/// `PACK_NAME` (`plugins-page.ts:13`).
pub fn nome_pacote_valido(n: &str) -> bool {
    let mut c = n.chars();
    c.next()
        .is_some_and(|p| p.is_ascii_lowercase() || p.is_ascii_digit())
        && n.len() <= 64
        && c.all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || "._-".contains(x))
}

fn hex(n: &str, tam: usize) -> bool {
    n.len() == tam
        && n.chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

fn recusa(codigo: &str, msg: impl Into<String>) -> PanelError {
    PanelError {
        message: msg.into(),
        code: Some(match codigo {
            "invalid_url" => "invalid_url",
            "busy" => "busy",
            "git_timeout" => "git_timeout",
            _ => "plugins_bad_request",
        }),
    }
}

/// O plano de uma operação que muda estado (`plan`, `plugins-page.ts:88-107`): o título do job e os argumentos do
/// `plugins.sh`. Prévia não tem plano.
pub fn plano_plugin(p: &Plugin) -> Result<Option<(String, Vec<String>)>, PanelError> {
    let nome_ok = |n: &str| {
        nome_pacote_valido(n)
            .then_some(())
            .ok_or_else(|| recusa("", "nome do pacote inválido"))
    };
    let sha_ok = |s: &str| {
        hex(s, 40)
            .then_some(())
            .ok_or_else(|| recusa("", "commit inválido"))
    };
    let curto = |s: &str| s.chars().take(12).collect::<String>();
    Ok(Some(match p {
        Plugin::PreviaAdicionar(url) => {
            if url.is_empty() || url.chars().count() > URL_MAX {
                return Err(recusa(
                    "invalid_url",
                    format!("URL vazia ou com mais de {URL_MAX} caracteres"),
                ));
            }
            return Ok(None);
        }
        Plugin::PreviaAtualizar(n) => {
            nome_ok(n)?;
            return Ok(None);
        }
        Plugin::Adicionar { id, commit } => {
            if !hex(id, 16) {
                return Err(recusa("", "id da prévia inválido"));
            }
            sha_ok(commit)?;
            (
                format!("Plugins: adicionar {}", curto(commit)),
                strs(&["add", "--apply", id, "--commit", commit]),
            )
        }
        Plugin::Atualizar { nome, commit } => {
            nome_ok(nome)?;
            sha_ok(commit)?;
            (
                format!("Plugins: atualizar {nome} para {}", curto(commit)),
                strs(&["update", nome, "--apply", "--commit", commit]),
            )
        }
        Plugin::Ligar(n) | Plugin::Desligar(n) => {
            nome_ok(n)?;
            let (op, verbo) = if matches!(p, Plugin::Ligar(_)) {
                ("enable", "ligar")
            } else {
                ("disable", "desligar")
            };
            (format!("Plugins: {verbo} {n}"), strs(&[op, n]))
        }
        Plugin::Remover { nome, confirma } => {
            nome_ok(nome)?;
            if confirma.chars().count() > CONFIRMA_MAX {
                return Err(recusa("", "confirmação inválida"));
            }
            (
                format!("Plugins: remover {nome}"),
                strs(&["remove", nome, "--confirm", confirma]),
            )
        }
    }))
}

/// `cli` (`plugins-page.ts:61-80`): `plugins.sh <args> --json`, a última linha como objeto e se deu certo.
fn plugins_cli(
    env: &PanelEnv,
    args: &[String],
    segundos: u64,
) -> Result<(bool, Value), PanelError> {
    let script = env.data().join("plugins.sh").to_string_lossy().into_owned();
    let argv = [
        vec!["bash".to_owned(), script],
        args.to_vec(),
        vec!["--json".into()],
    ]
    .concat();
    let s = rodar(env, segundos, &argv, &[("HADES_PANEL_JOB", "painel")]);
    if s.status == Some(ESGOTOU) {
        return Err(recusa(
            "git_timeout",
            "a operação passou do tempo (HADES_PLUGIN_GIT_TIMEOUT)",
        ));
    }
    let falhou = || PanelError::plain("o plugins.sh falhou (detalhe no log do painel)");
    let v: Value = ultima_linha(&s.stdout)
        .and_then(|l| serde_json::from_str(l).ok())
        .filter(Value::is_object)
        .ok_or_else(falhou)?;
    Ok((s.status == Some(0) && v["ok"] == true, v))
}

/// `previewTimeoutMs` (`plugins-page.ts:52-57`), em segundos.
pub fn teto_previa(valor: Option<&str>) -> u64 {
    valor
        .filter(|v| !v.trim().is_empty())
        .map_or(Some(GIT_PADRAO_S), |v| v.trim().parse::<u64>().ok())
        .unwrap_or(GIT_PADRAO_S)
        + MARGEM_S
}

/// O script do job (`jobScript`, `plugins-page.ts:109-112`).
pub fn script_plugin(
    script: &str,
    args: &[String],
    ambiente: &dyn Fn(&str) -> Option<String>,
) -> String {
    let vars: Vec<String> = JOB_ENV
        .iter()
        .filter_map(|k| {
            ambiente(k)
                .filter(|v| !v.is_empty())
                .map(|v| format!("{k}={v}"))
        })
        .collect();
    let mut argv = vec!["env".to_owned()];
    argv.extend(vars);
    argv.push("bash".into());
    argv.push(script.to_owned());
    argv.extend(args.iter().cloned());
    shlex_join(&argv)
}

/// `POST /api/plugins` (`plugins-page.ts:128-149` e `server.ts:383-391`): a prévia volta na hora (com `ok: false`,
/// `code` e `error` quando o script recusa); o que muda é conferido com `--check`, recusado com o ambiente ocupado e
/// lançado como job exclusivo, com o id em `job`.
pub fn plugin(env: &PanelEnv, vivo: &dyn Vivo, p: &Plugin) -> Result<Value, PanelError> {
    let teto = || {
        teto_previa(
            config_values(env)
                .get("HADES_PLUGIN_GIT_TIMEOUT")
                .map(String::as_str),
        )
    };
    let Some((titulo, args)) = plano_plugin(p)? else {
        let args = match p {
            Plugin::PreviaAdicionar(url) => strs(&["add", url]),
            Plugin::PreviaAtualizar(n) => strs(&["update", n]),
            _ => unreachable!("só prévia não tem plano"),
        };
        return Ok(plugins_cli(env, &args, teto())?.1);
    };
    let checar = [args.clone(), vec!["--check".into()]].concat();
    let (ok, out) = plugins_cli(env, &checar, LISTA_S)?;
    if !ok {
        return Err(PanelError::bad(
            out["error"].as_str().unwrap_or("recusado").to_owned(),
        ));
    }
    if let Some(quem) = jobs::ocupado(env, vivo) {
        return Err(recusa("busy", format!("ambiente ocupado: {quem}")));
    }
    let script = env.data().join("plugins.sh").to_string_lossy().into_owned();
    let j = NovoJob {
        acao: "plugins".into(),
        titulo,
        script: script_plugin(&script, &args, &|k| std::env::var(k).ok()),
        exclusivo: true,
    };
    let id = jobs::lancar(env, &j)?;
    let mut out = out;
    if let Some(m) = out.as_object_mut() {
        m.insert("job".into(), Value::from(id));
    }
    Ok(out)
}

// ------------------------------------------------------------------ Notificações

/// As chaves `HADES_NOTIFY_EV_*` fixadas por variável do ambiente do painel (`events[].pinnedByEnv` do
/// `notify.sh status`, `config.tsx:272`): mudar no painel não tem efeito.
pub fn eventos_fixados(notify: &Value) -> Vec<String> {
    notify["events"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["pinnedByEnv"] == true)
        .filter_map(|e| e["event"].as_str())
        .map(|e| format!("HADES_NOTIFY_EV_{}", e.to_uppercase()))
        .collect()
}

/// O QR do endereço de assinatura do ntfy (`notifyQr`): os módulos escuros, linha a linha, sem margem. O web usa o
/// `qrencode`; aqui a matriz vem do `qrcode` e o app desenha.
pub fn qr(texto: &str) -> Result<Vec<Vec<bool>>, String> {
    let code = qrcode::QrCode::new(texto.as_bytes()).map_err(|e| e.to_string())?;
    let w = code.width();
    let cores = code.to_colors();
    Ok(cores
        .chunks(w)
        .map(|l| l.iter().map(|c| *c == qrcode::Color::Dark).collect())
        .collect())
}

#[cfg(test)]
#[path = "gestao_tests.rs"]
mod tests;
