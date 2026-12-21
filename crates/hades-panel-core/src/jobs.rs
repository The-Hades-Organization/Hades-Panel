//! Jobs do painel (`panel/jobs.ts`): cada ação lançada vira uma unit transitória `<prefixo>-pjob-<id>` com o log, o
//! `.rc` e os metadados em `$D/logs/panel-jobs`. Aqui ficam a lista (`jobs.list`), a leitura de um job e o
//! `jobs.stop` da rota `POST /api/job/stop` (`server.ts:702-707`).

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

#[cfg(test)]
#[path = "jobs_tests.rs"]
mod tests;
