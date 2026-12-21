//! Iniciar o loop de revisão pelo painel: as regras de `parseLoopArgs` (`lib/review-loop.ts`) para validar antes de
//! chamar o CLI, o job que roda `hades review --loop …` desacoplado do painel e o que a tela mostra do loop em curso
//! (com que opções subiu, lidas do `/proc` do processo que segura o lock, e o job do painel que o lançou).
//! O CLI continua o validador final: o painel nunca reimplementa o loop, só monta o comando.

use std::sync::LazyLock;

use hades_core::config::config_value;
use regex::Regex;
use serde_json::{Value, json};

use crate::PanelEnv;
use crate::jobs::{self, NovoJob, shlex_join};
use crate::leitura::{PanelError, cwd, read_json};
use crate::revisoes::{loop_running, pasta_loop};
use crate::vivo::Vivo;

const MS_MINUTO: f64 = 60_000.0;
const MS_HORA: f64 = 3_600_000.0;
const EVERY_MIN_MS: f64 = MS_MINUTO;
const EVERY_MAX_MS: f64 = 24.0 * MS_HORA;
/// `MAX_PR_NUMBER` (`review-loop.ts`): teto de `--pr` e de `--max`.
pub const PR_MAX: u64 = 10_000_000;
/// `MINUTES_PER_DAY`: teto de `--rounds`.
pub const RODADAS_MAX: u64 = 1440;
/// `DEFAULT_EVERY_MIN` (`commands/review-loop.ts`).
pub const EVERY_PADRAO_MIN: u64 = 30;
/// A ação dos jobs do loop em `panel-jobs/<id>.json`.
pub const ACAO_JOB: &str = "review-loop";
/// Quantos jobs, dos mais novos, procurar pelo do loop (`REVIEW_JOBS_MAX` das revisões).
const JOBS_MAX: usize = 60;

const BOOLEANAS: [&str; 6] = [
    "--deep",
    "--dry-run",
    "--no-post",
    "--drafts",
    "--skip-reviewed",
    "--terminals",
];
const COM_VALOR: [&str; 8] = [
    "--every", "--author", "--pr", "--max", "--until", "--rounds", "--note", "--wt",
];

static LOGIN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9](?:[A-Za-z0-9-]{0,38})$").expect("regex"));
static RELOGIO: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([01][0-9]|2[0-3]):([0-5][0-9])$").expect("regex"));
static COM_FUSO: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(Z|[+-][0-9]{2}:[0-9]{2})$").expect("regex"));
static DURACAO: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([0-9]+)([mhd])$").expect("regex"));

/// O `LoopOptions` do CLI, sem resolver o `--until` (que depende do relógio e do fuso de quem roda).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpcoesLoop {
    pub every_ms: u64,
    pub author: Option<String>,
    pub prs: Vec<u64>,
    pub max: Option<u64>,
    pub deep: bool,
    pub until: Option<String>,
    pub rounds: Option<u64>,
    pub post: bool,
    pub dry_run: bool,
    pub note: Option<String>,
    pub wt: Option<String>,
    pub drafts: bool,
    pub skip_reviewed: bool,
    pub terminals: bool,
}

/// O `LoopArgError` do CLI: a flag e a mensagem (as mesmas do CLI, sem o prefixo da flag).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ErroLoop {
    pub flag: String,
    pub mensagem: String,
}

impl ErroLoop {
    fn new(flag: &str, mensagem: impl Into<String>) -> Self {
        Self {
            flag: flag.to_owned(),
            mensagem: mensagem.into(),
        }
    }
}

impl std::fmt::Display for ErroLoop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.flag.is_empty() {
            f.write_str(&self.mensagem)
        } else {
            write!(f, "{}: {}", self.flag, self.mensagem)
        }
    }
}

/// `/^\d+$/` seguido de `Number(text)`: só dígitos ASCII, lido como o JS lê (sem estourar).
fn numero_js(t: &str) -> Option<f64> {
    (!t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()))
        .then(|| t.parse::<f64>().ok())
        .flatten()
}

/// `parseEvery`: `30m`, `2h`, `1d`, de 1 min a 24 h; devolve os ms.
pub fn duracao(t: &str) -> Result<u64, String> {
    let Some(m) = DURACAO.captures(t) else {
        return Err(format!("'{t}' não é uma duração (use 30m, 2h, 1d)"));
    };
    let unidade = match &m[2] {
        "m" => MS_MINUTO,
        "h" => MS_HORA,
        _ => 24.0 * MS_HORA,
    };
    let ms = numero_js(&m[1]).unwrap_or(f64::INFINITY) * unidade;
    if !(EVERY_MIN_MS..=EVERY_MAX_MS).contains(&ms) {
        return Err(format!("'{t}' fora de 1m..24h"));
    }
    Ok(ms as u64)
}

/// `positiveInt`: inteiro de 1 a `teto`.
pub fn inteiro(t: &str, teto: u64) -> Result<u64, String> {
    match numero_js(t) {
        Some(n) if n >= 1.0 && n <= teto as f64 => Ok(n as u64),
        _ => Err(format!("'{t}' fora de 1..{teto}")),
    }
}

/// `parseUntil` sem o relógio: `HH:MM` (no fuso de quem roda; já passada vale amanhã) ou um instante ISO com fuso.
pub fn horario(t: &str) -> Result<(), String> {
    if RELOGIO.is_match(t) {
        return Ok(());
    }
    if !COM_FUSO.is_match(t) {
        return Err(format!(
            "'{t}' precisa de HH:MM ou de um instante ISO com fuso (Z ou ±hh:mm)"
        ));
    }
    t.parse::<jiff::Timestamp>()
        .map(|_| ())
        .map_err(|_| format!("'{t}' não é uma data válida"))
}

/// O login de `--author`.
pub fn login(t: &str) -> Result<(), String> {
    if LOGIN.is_match(t) {
        Ok(())
    } else {
        Err(format!("'{t}' não é um login do GitHub"))
    }
}

/// `parseLoopArgs` (`lib/review-loop.ts`), na mesma ordem de checagem: o primeiro erro, como o CLI o diria.
/// `every_padrao_min` é o `HADES_REVIEW_LOOP_EVERY_MIN` já resolvido ([`intervalo_padrao`]).
pub fn analisar(args: &[String], every_padrao_min: u64) -> Result<OpcoesLoop, ErroLoop> {
    let mut valores: Vec<(&'static str, String)> = Vec::new();
    let mut flags: Vec<&'static str> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let raw = args[i].as_str();
        let eq = if raw.starts_with("--") {
            raw.find('=')
        } else {
            None
        };
        let flag = match eq {
            Some(e) if e > 0 => &raw[..e],
            _ => raw,
        };
        if flag == "--loop" {
        } else if let Some(f) = BOOLEANAS.iter().find(|f| **f == flag) {
            flags.push(f);
        } else if let Some(f) = COM_VALOR.iter().find(|f| **f == flag) {
            let valor = match eq {
                Some(e) if e > 0 => Some(raw[e + 1..].to_owned()),
                _ => {
                    i += 1;
                    args.get(i).cloned()
                }
            };
            match valor {
                Some(v) if !v.starts_with("--") => valores.push((f, v)),
                _ => return Err(ErroLoop::new(f, "faltou o valor")),
            }
        } else {
            return Err(ErroLoop::new("", format!("argumento desconhecido: {raw}")));
        }
        i += 1;
    }
    let um = |f: &str| {
        valores
            .iter()
            .rev()
            .find(|(k, _)| *k == f)
            .map(|(_, v)| v.clone())
    };
    let tem = |f: &str| flags.contains(&f);
    let author = um("--author");
    let mut prs = Vec::new();
    for (_, v) in valores.iter().filter(|(k, _)| *k == "--pr") {
        let n = inteiro(v, PR_MAX).map_err(|m| ErroLoop::new("--pr", m))?;
        if !prs.contains(&n) {
            prs.push(n);
        }
    }
    if author.is_some() && !prs.is_empty() {
        return Err(ErroLoop::new(
            "",
            "--author e --pr não se combinam: o escopo é um ou outro",
        ));
    }
    if let Some(a) = &author {
        login(a).map_err(|m| ErroLoop::new("--author", m))?;
    }
    let every_ms = match um("--every") {
        Some(e) => duracao(&e).map_err(|m| ErroLoop::new("--every", m))?,
        None => every_padrao_min * MS_MINUTO as u64,
    };
    let max = um("--max")
        .map(|m| inteiro(&m, PR_MAX).map_err(|e| ErroLoop::new("--max", e)))
        .transpose()?;
    let until = um("--until");
    if let Some(u) = &until {
        horario(u).map_err(|m| ErroLoop::new("--until", m))?;
    }
    let rounds = um("--rounds")
        .map(|r| inteiro(&r, RODADAS_MAX).map_err(|e| ErroLoop::new("--rounds", e)))
        .transpose()?;
    Ok(OpcoesLoop {
        every_ms,
        author,
        prs,
        max,
        deep: tem("--deep"),
        until,
        rounds,
        post: !tem("--no-post"),
        dry_run: tem("--dry-run"),
        note: um("--note"),
        wt: um("--wt"),
        drafts: tem("--drafts"),
        skip_reviewed: tem("--skip-reviewed"),
        terminals: tem("--terminals"),
    })
}

/// `HADES_REVIEW_LOOP_EVERY_MIN` como o CLI o lê: inteiro ≥ 1, senão 30.
pub fn intervalo_padrao(env: &PanelEnv) -> u64 {
    let raw = config_value(
        env.env(),
        &cwd(),
        "HADES_REVIEW_LOOP_EVERY_MIN",
        &EVERY_PADRAO_MIN.to_string(),
    );
    match moirai_core::jsnum::js_number(raw.trim()) {
        Some(n) if n.fract() == 0.0 && n >= 1.0 && n.is_finite() => n as u64,
        _ => EVERY_PADRAO_MIN,
    }
}

/// O que vem depois de `--loop` no `cmdline` do processo do loop (`\0` entre argumentos); `None` se não é um loop.
pub fn args_do_processo(cmdline: &[u8]) -> Option<Vec<String>> {
    let partes: Vec<String> = cmdline
        .split(|b| *b == 0)
        .map(|p| String::from_utf8_lossy(p).into_owned())
        .collect();
    let review = partes.iter().position(|p| p == "review")?;
    let i = partes[review..].iter().position(|p| p == "--loop")? + review;
    let mut resto: Vec<String> = partes[i + 1..].to_vec();
    while resto.last().is_some_and(String::is_empty) {
        resto.pop();
    }
    Some(resto)
}

/// O `args` opcional do `status.json`: só uma lista de textos vale.
fn args_do_status(v: Option<&Value>) -> Option<Vec<String>> {
    v?.as_array()?
        .iter()
        .map(|a| a.as_str().map(str::to_owned))
        .collect()
}

fn args_do_pid(pid: u64) -> Option<Vec<String>> {
    args_do_processo(&std::fs::read(format!("/proc/{pid}/cmdline")).ok()?)
}

/// O loop do repositório além do que `reviews_loop` lê: as opções com que subiu (só com ele vivo; do `args` do
/// `status.json` quando a skill o grava, senão do `/proc` do processo), o job mais novo
/// do painel que o lançou (com o estado) e o intervalo padrão do formulário.
pub fn detalhes(env: &PanelEnv, vivo: &dyn Vivo) -> Value {
    let status = pasta_loop(env, vivo)
        .filter(|d| d.join("loop.flock").exists() && loop_running(d))
        .and_then(|d| read_json(&d.join("status.json")));
    // o `args` do status.json (skill nova) vale mais; sem ele, o `/proc` do processo
    let args = status.as_ref().and_then(|s| {
        args_do_status(s.get("args"))
            .or_else(|| s.get("pid").and_then(Value::as_u64).and_then(args_do_pid))
    });
    let job = jobs::listar(env, vivo, JOBS_MAX)
        .into_iter()
        .find(|j| j.get("action").and_then(Value::as_str) == Some(ACAO_JOB));
    json!({
        "args": args,
        "job": job.as_ref().and_then(|j| j.get("id")).cloned(),
        "jobState": job.as_ref().and_then(|j| j.get("state")).cloned(),
        "everyDefault": intervalo_padrao(env),
    })
}

/// O título do job: o escopo e o intervalo.
pub fn titulo(o: &OpcoesLoop) -> String {
    let escopo = if let Some(a) = &o.author {
        format!("PRs de {a}")
    } else if !o.prs.is_empty() {
        o.prs
            .iter()
            .map(|n| format!("#{n}"))
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        "PRs pedidas a mim".to_owned()
    };
    let min = o.every_ms / 60_000;
    let cada = if min.is_multiple_of(60) {
        format!("a cada {} h", min / 60)
    } else {
        format!("a cada {min} min")
    };
    format!(
        "Loop de revisão · {escopo} · {cada}{}",
        if o.post { "" } else { " · sem publicar" }
    )
}

/// Lança `hades review --loop <args>` num job do painel (unit transitória: sobrevive ao painel; a saída fica no log
/// do job). Recusa o `--dry-run` (esse roda em primeiro plano) e um segundo loop no mesmo repositório.
pub fn iniciar(env: &PanelEnv, vivo: &dyn Vivo, args: &[String]) -> Result<String, PanelError> {
    let o = analisar(args, intervalo_padrao(env)).map_err(|e| PanelError::bad(e.to_string()))?;
    if o.dry_run {
        return Err(PanelError::bad(
            "--dry-run roda em primeiro plano, não num job",
        ));
    }
    if pasta_loop(env, vivo).is_some_and(|d| d.join("loop.flock").exists() && loop_running(&d)) {
        return Err(PanelError::bad(
            "já existe um loop de revisão rodando neste repositório",
        ));
    }
    let mut argv = vec!["hades".to_owned(), "review".into(), "--loop".into()];
    argv.extend(args.iter().cloned());
    jobs::lancar(
        env,
        &NovoJob {
            acao: ACAO_JOB.into(),
            titulo: titulo(&o),
            script: shlex_join(&argv),
            exclusivo: false,
        },
    )
}

#[cfg(test)]
#[path = "revisoes_loop_tests.rs"]
mod tests;
