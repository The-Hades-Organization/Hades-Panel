//! Jobs do painel (`panel/jobs.ts`): cada ação lançada vira uma unit transitória `<prefixo>-pjob-<id>` com o log, o
//! `.rc` e os metadados em `$D/logs/panel-jobs`. Aqui ficam a lista (`jobs.list`), a leitura de um job, o
//! `jobs.stop` da rota `POST /api/job/stop` (`server.ts:702-707`) e o `jobs.launch` das rotas que viram job sem passar
//! por `hades panel action` (onboarding e plugins).

use std::path::{Path, PathBuf};

use hades_core::config::unit_prefix;
use hades_core::fsx::read_text;
use serde_json::{Map, Value};

use crate::PanelEnv;
use crate::leitura::{PanelError, json_files};
use crate::vivo::Vivo;

/// `LIST_DEFAULT` (`jobs.ts:13`).
pub const LISTA_PADRAO: usize = 20;

/// `jobs.dir`: `$D/logs/panel-jobs`.
pub fn pasta(env: &PanelEnv) -> PathBuf {
    env.data().join("logs").join("panel-jobs")
}

/// `jobs.unit`: `HADES_JOB_UNIT`, senão `<prefixo>-pjob`.
pub fn unidade(env: &PanelEnv) -> String {
    env.env()
        .get("HADES_JOB_UNIT")
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{}-pjob", unit_prefix(env.env(), env.data())))
}

/// O id que a rota aceita (`/^[\w-]+$/`).
pub fn id_valido(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn mtime_s(path: &Path) -> Option<f64> {
    let m = std::fs::metadata(path).ok()?.modified().ok()?;
    let d = m.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(d.as_secs_f64())
}

/// Um `<id>.json` com o estado: `.rc` presente dá `ok`/`falhou`, `rc` e `ended`; sem `.rc`, `rodando` se a unit
/// está ativa (com a `fase` declarada) e `interrompido` se não.
fn ler(dir: &Path, unit: &str, nome: &str, vivo: &dyn Vivo) -> Option<Value> {
    let mut meta: Map<String, Value> = match serde_json::from_str(&read_text(&dir.join(nome))?) {
        Ok(Value::Object(m)) => m,
        _ => return None,
    };
    let id = meta.get("id").and_then(Value::as_str)?.to_owned();
    let rc_file = dir.join(format!("{id}.rc"));
    let rc = read_text(&rc_file).unwrap_or_default().trim().to_owned();
    if !rc.is_empty() {
        let estado = if rc == "0" { "ok" } else { "falhou" };
        meta.insert("state".into(), estado.into());
        let numero = rc
            .strip_prefix('-')
            .unwrap_or(&rc)
            .chars()
            .all(|c| c.is_ascii_digit());
        let rc_v = match rc.parse::<i64>() {
            Ok(n) if numero => Value::from(n),
            _ => Value::from(rc),
        };
        meta.insert("rc".into(), rc_v);
        if let Some(t) = mtime_s(&rc_file) {
            meta.insert("ended".into(), Value::from(t));
        }
    } else {
        let rodando = vivo.unit_ativa(&format!("{unit}-{id}"));
        let estado = if rodando { "rodando" } else { "interrompido" };
        meta.insert("state".into(), estado.into());
        let fase = read_text(&dir.join(format!("{id}.phase")))
            .unwrap_or_default()
            .trim()
            .to_owned();
        if rodando && !fase.is_empty() {
            meta.insert("fase".into(), fase.into());
        }
    }
    Some(Value::Object(meta))
}

/// `jobs.list(n)`: os `n` mais novos, do mais novo ao mais velho; metadado ilegível fica de fora.
pub fn listar(env: &PanelEnv, vivo: &dyn Vivo, n: usize) -> Vec<Value> {
    let dir = pasta(env);
    let unit = unidade(env);
    let mut nomes = json_files(&dir);
    nomes.reverse();
    nomes
        .iter()
        .take(n)
        .filter_map(|nome| ler(&dir, &unit, nome, vivo))
        .collect()
}

/// Um job pelo id, com o estado como em [`listar`]; `None` quando o id é inválido ou o job não existe.
pub fn job(env: &PanelEnv, vivo: &dyn Vivo, id: &str) -> Option<Value> {
    if !id_valido(id) {
        return None;
    }
    ler(&pasta(env), &unidade(env), &format!("{id}.json"), vivo)
}

/// `POST /api/job/stop`: para a unit do job (`systemctl --user stop`; o script recebe SIGTERM). Id fora do formato é
/// recusado como a rota recusa; o código de saída do gerenciador não muda a resposta, como em `jobs.stop`.
pub fn parar(env: &PanelEnv, vivo: &dyn Vivo, id: &str) -> Result<(), PanelError> {
    if !id_valido(id) {
        return Err(PanelError::bad("job inválido"));
    }
    vivo.parar_unit(&format!("{}-{id}", unidade(env)));
    Ok(())
}

/// `SHLEX_SAFE` (`exec.ts:43`).
fn shlex_seguro(c: char) -> bool {
    c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c)
}

/// `shlexQuote` (`exec.ts:46-49`).
pub fn shlex_quote(arg: &str) -> String {
    if arg.is_empty() {
        return "''".into();
    }
    if arg.chars().all(shlex_seguro) {
        return arg.to_owned();
    }
    format!("'{}'", arg.replace('\'', "'\"'\"'"))
}

/// `shlexJoin` (`exec.ts:51`).
pub fn shlex_join<S: AsRef<str>>(args: &[S]) -> String {
    args.iter()
        .map(|a| shlex_quote(a.as_ref()))
        .collect::<Vec<_>>()
        .join(" ")
}

/// `RC_LAUNCH_FAILED` (`jobs.ts:14`).
const RC_FALHOU_LANCAR: &str = "127";

/// O que lançar: o `launch(action, title, script, exclusive)` de `jobs.ts:52`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NovoJob {
    pub acao: String,
    pub titulo: String,
    pub script: String,
    pub exclusivo: bool,
}

/// `localStamp(d)-<4 hex>` (`jobs.ts:43,53`).
pub fn novo_id(carimbo_local: &str, aleatorio: [u8; 2]) -> String {
    format!("{carimbo_local}-{:02x}{:02x}", aleatorio[0], aleatorio[1])
}

/// `transientArgv` do systemd (`service-manager-systemd.ts:165-173`).
pub fn argv_transiente(
    unit: &str,
    workdir: &Path,
    stdout: &Path,
    env: &[(String, String)],
    argv: &[String],
) -> Vec<String> {
    let mut out: Vec<String> = ["systemd-run", "--user", "--quiet", "--collect"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    out.push(format!("--unit={unit}"));
    out.push(format!("--working-directory={}", workdir.display()));
    out.push("-p".into());
    out.push(format!("StandardOutput=append:{}", stdout.display()));
    out.push("-p".into());
    out.push(format!("StandardError=append:{}", stdout.display()));
    for (k, v) in env {
        out.push("-E".into());
        out.push(format!("{k}={v}"));
    }
    out.extend(argv.iter().cloned());
    out
}

/// `instanceEnv` (`systemd-run-env.ts:23-31`): PATH, HOME e as variáveis da instância, mais `HADES_PANEL_JOB`.
pub fn ambiente_do_job(env: &PanelEnv, id: &str, path: &str) -> Vec<(String, String)> {
    let inst = crate::amostra::Instancia::de(env);
    let w = crate::leitura::worktree(env);
    [
        ("PATH", path.to_owned()),
        ("NO_COLOR", "1".to_owned()),
        ("TERM", "dumb".to_owned()),
        ("HOME", env.env().home().to_string_lossy().into_owned()),
        ("HADES_ID", inst.id),
        ("HU", inst.hu),
        ("HSLICE", inst.slice),
        ("HPROJ", inst.project),
        ("HADES_WT", w.to_string_lossy().into_owned()),
        ("HADES_DATA", env.data().to_string_lossy().into_owned()),
        ("HADES_PANEL_JOB", id.to_owned()),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v))
    .collect()
}

/// O metadado `<id>.json` como o `pyJsonDumps` grava (`jobs.ts:56-57`).
fn meta_json(id: &str, j: &NovoJob, inicio_s: f64, cwd: &Path) -> String {
    let s = |v: &str| Value::from(v).to_string();
    format!(
        "{{\"id\": {}, \"action\": {}, \"title\": {}, \"cmd\": {}, \"exclusive\": {}, \"started\": {}, \"cwd\": {}}}",
        s(id),
        s(&j.acao),
        s(&j.titulo),
        s(&j.script),
        j.exclusivo,
        crate::leitura::js_num(inicio_s),
        s(&cwd.to_string_lossy()),
    )
}

/// Carimbo local `YYYYMMDD-HHMMSS` do agora do painel (`HADES_NOW` nas fixtures), no fuso `TZ` ou no do sistema.
fn carimbo(env: &PanelEnv, agora_ms: i64) -> String {
    let tz = env
        .env()
        .get("TZ")
        .and_then(|n| jiff::tz::TimeZone::get(n.trim_start_matches(':')).ok())
        .unwrap_or_else(jiff::tz::TimeZone::system);
    jiff::Timestamp::from_millisecond(agora_ms)
        .map(|t| t.to_zoned(tz).strftime("%Y%m%d-%H%M%S").to_string())
        .unwrap_or_else(|_| "00000000-000000".into())
}

/// `jobs.launch` (`jobs.ts:52-70`): grava o metadado e o cabeçalho do log, sobe a unit transitória e devolve o id. Se
/// o `systemd-run` falha, o job fica com `.rc` 127 e o erro no log, como no web. Bloqueia: chame fora da interface.
pub fn lancar(env: &PanelEnv, j: &NovoJob) -> Result<String, PanelError> {
    let dir = pasta(env);
    std::fs::create_dir_all(&dir)
        .map_err(|e| PanelError::plain(format!("{}: {e}", dir.display())))?;
    let agora_ms = env.now_ms().unwrap_or_default();
    let mut aleatorio = [0u8; 2];
    getrandom::fill(&mut aleatorio).map_err(|e| PanelError::plain(e.to_string()))?;
    let id = novo_id(&carimbo(env, agora_ms), aleatorio);
    let log = dir.join(format!("{id}.log"));
    let rc = dir.join(format!("{id}.rc"));
    let escrever = |p: &Path, t: &str| {
        std::fs::write(p, t).map_err(|e| PanelError::plain(format!("{}: {e}", p.display())))
    };
    escrever(
        &dir.join(format!("{id}.json")),
        &meta_json(&id, j, agora_ms as f64 / 1000.0, env.data()),
    )?;
    escrever(&log, &format!("$ {}\n", j.script))?;
    let embrulhado = format!(
        "{}\nrc=$?; echo $rc > {}; exit $rc",
        j.script,
        shlex_quote(&rc.to_string_lossy())
    );
    let path = std::env::var("PATH").unwrap_or_default();
    let argv = argv_transiente(
        &format!("{}-{id}", unidade(env)),
        env.data(),
        &log,
        &ambiente_do_job(env, &id, &path),
        &["/bin/bash".into(), "-c".into(), embrulhado],
    );
    let saida = std::process::Command::new("timeout")
        .arg("30")
        .args(&argv)
        .stdin(std::process::Stdio::null())
        .output();
    let falha = match saida {
        Ok(o) if o.status.success() => None,
        Ok(o) => Some(String::from_utf8_lossy(&o.stderr).into_owned()),
        Err(e) => Some(e.to_string()),
    };
    if let Some(erro) = falha {
        escrever(&rc, RC_FALHOU_LANCAR)?;
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(&log)
            .map_err(|e| PanelError::plain(e.to_string()))?;
        use std::io::Write;
        let _ = writeln!(f, "{} falhou: {erro}", argv[0]);
    }
    Ok(id)
}

/// `envBusy` (`server.ts:343-347`), só pela parte dos jobs: o título do job exclusivo rodando, se houver.
pub fn ocupado(env: &PanelEnv, vivo: &dyn Vivo) -> Option<String> {
    listar(env, vivo, LISTA_PADRAO).into_iter().find_map(|j| {
        (j["state"] == "rodando" && crate::leitura::truthy(&j["exclusive"]))
            .then(|| j["title"].as_str().unwrap_or_default().to_owned())
    })
}

#[cfg(test)]
#[path = "jobs_tests.rs"]
mod tests;
