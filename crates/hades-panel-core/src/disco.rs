//! Rotas `disk` e `disk/preview` (`diskStatus` e `diskPreview` de `panel/routes-misc.ts:154-180`): o `clean.sh` do
//! `$D` mede as categorias do disco e simula a limpeza. O cache de 60 s do web fica na tela.

use std::time::Duration;

use hades_core::proc::{RunOptions, run};
use serde_json::{Value, json};

use crate::PanelEnv;
use crate::leitura::{PanelError, js_num};

const DISK_TIMEOUT: Duration = Duration::from_secs(60);

/// O `int()` do Python, com a mensagem do `ValueError`.
fn py_int(text: &str) -> Result<i64, PanelError> {
    text.trim()
        .parse::<i64>()
        .map_err(|_| PanelError::bad(format!("invalid literal for int() with base 10: '{text}'")))
}

/// `clean.sh status --tsv` em `{cats, timer}`: `@timer<TAB>estado<TAB>última` e uma linha de 7 campos por categoria.
pub fn status_de(raw: &str, agora_s: f64) -> Result<Value, PanelError> {
    let mut cats = Vec::new();
    let mut timer = json!({ "state": "desligado", "last": "-" });
    for line in raw.split('\n') {
        let f: Vec<&str> = line.split('\t').collect();
        if f[0] == "@timer" && f.len() >= 3 {
            timer = json!({ "state": f[1], "last": f[2] });
        } else if f.len() >= 7 {
            let n = |s: &str| py_int(if s.is_empty() { "0" } else { s });
            cats.push(json!({
                "id": f[0], "mode": f[1], "bytes": n(f[2])?, "reclaim": n(f[3])?, "items": n(f[4])?,
                "label": f[5], "detail": f[6],
            }));
        }
    }
    Ok(json!({ "cats": cats, "timer": timer, "at": js_num(agora_s) }))
}

fn clean(env: &PanelEnv, args: &[&str]) -> String {
    let script = env.data().join("clean.sh");
    let script = script.to_string_lossy();
    let mut argv = vec![script.as_ref()];
    argv.extend_from_slice(args);
    run(
        "bash",
        &argv,
        &RunOptions {
            timeout: Some(DISK_TIMEOUT),
            ..RunOptions::default()
        },
    )
    .stdout
}

/// `GET /api/disk`. Roda o `clean.sh` (até 60 s): chame no executor de fundo.
pub fn disk_status(env: &PanelEnv) -> Result<Value, PanelError> {
    let agora = env.now_ms().map_or(0.0, |ms| ms as f64 / 1000.0);
    status_de(&clean(env, &["status", "--tsv"]), agora)
}

/// Os argumentos da prévia de `op` (`run`, `rotate` ou `yes` de uma categoria conhecida).
pub fn argv_previa(op: &str, cat: &str, conhecidas: &[String]) -> Result<Vec<String>, PanelError> {
    Ok(match op {
        "run" => vec!["run".into(), "--dry-run".into()],
        "rotate" => vec!["rotate".into(), "--dry-run".into()],
        "yes" if conhecidas.iter().any(|c| c == cat) => vec!["list".into(), cat.into()],
        _ => return Err(PanelError::bad("prévia desconhecida")),
    })
}

/// `GET /api/disk/preview?op=&cat=`: o que a limpeza tiraria, sem tirar.
pub fn disk_preview(env: &PanelEnv, op: &str, cat: &str) -> Result<Value, PanelError> {
    let conhecidas: Vec<String> = disk_status(env)?["cats"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["id"].as_str().map(str::to_owned))
        .collect();
    let argv = argv_previa(op, cat, &conhecidas)?;
    let args: Vec<&str> = argv.iter().map(String::as_str).collect();
    Ok(json!({ "text": clean(env, &args) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_do_tsv() {
        let raw =
            "@timer\tativo\t2026-12-20\nlogs\tseguro\t2048\t1024\t3\tLogs\tlogs/*.log\nlixo\n";
        let v = status_de(raw, 10.0).unwrap();
        assert_eq!(v["timer"], json!({"state": "ativo", "last": "2026-12-20"}));
        assert_eq!(v["cats"][0]["bytes"], json!(2048));
        assert_eq!(v["cats"][0]["label"], json!("Logs"));
        assert_eq!(v["cats"].as_array().unwrap().len(), 1);
        let ruim = status_de("x\tseguro\tabc\t0\t0\tX\tx", 0.0).unwrap_err();
        assert_eq!(
            ruim.message,
            "invalid literal for int() with base 10: 'abc'"
        );
        assert_eq!(
            status_de("", 0.0).unwrap()["timer"]["state"],
            json!("desligado")
        );
    }

    #[test]
    fn previa_so_de_op_conhecida() {
        let c = vec!["imagens".to_owned()];
        assert_eq!(argv_previa("run", "", &c).unwrap(), ["run", "--dry-run"]);
        assert_eq!(
            argv_previa("yes", "imagens", &c).unwrap(),
            ["list", "imagens"]
        );
        assert!(argv_previa("yes", "outra", &c).is_err());
        assert!(argv_previa("rm", "", &c).is_err());
    }
}
