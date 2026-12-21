//! Rota `rtk-trust` (`rtkTrustState` de `panel/routes-core.ts:183` sobre `lib/rtk-trust.ts`): worktrees de agente com
//! o filtro do rtk gerado pela Hades e ainda não confiado (ou alterado depois de confiado). Só lê; o `rtk trust` é do
//! dono e nunca roda aqui.

use std::collections::HashSet;
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

use hades_core::fsx::read_text;
use hades_core::proc::{RunOptions, run, which};
use hades_core::work::{WorkOptions, agent_files, load_work_env, read_json};
use regex::Regex;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::PanelEnv;
use crate::leitura::worktree;

/// `FILTERS_REL` e `GENERATED_MARK` (`lib/rtk-filters.ts:13-14`).
pub const FILTERS_REL: &str = ".rtk/filters.toml";
pub const GENERATED_MARK: &str = "# Gerado pela Hades (hades rtk apply).";
pub const TRUST_SHOWN_MAX: usize = 5;
const LIST_TIMEOUT: Duration = Duration::from_secs(10);

static SAFE_PATH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_./:@%+=,-]+$").expect("regex"));
static SHA: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"sha256:([0-9a-f]{64})").expect("regex"));

/// Uma worktree com o filtro sem confiança: `nao-confiado` ou `alterado`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NaoConfiada {
    pub dir: String,
    pub state: String,
}

fn quote(path: &str) -> String {
    if SAFE_PATH.is_match(path) {
        path.to_owned()
    } else {
        format!("'{}'", path.replace('\'', "'\\''"))
    }
}

/// `trustCommand`: o que o dono cola no terminal para confiar a worktree.
pub fn trust_command(dir: &str) -> String {
    format!("cd {} && rtk trust", quote(dir))
}

/// A confiança a partir da saída de `rtk trust --list` (`trustState`, `rtk-filters.ts:227`): o sha256 gravado na
/// linha seguinte à do arquivo contra o do texto atual.
pub fn estado_da_listagem(listing: &str, file: &str, real: &str, text: &str) -> &'static str {
    let linhas: Vec<&str> = listing.split('\n').collect();
    let at = linhas.iter().position(|l| {
        let l = l.trim();
        l.starts_with(&format!("{file} ")) || l.starts_with(&format!("{real} "))
    });
    let Some(at) = at else {
        return "nao-confiado";
    };
    let gravado = linhas
        .get(at + 1)
        .and_then(|l| SHA.captures(l))
        .map(|c| c[1].to_owned());
    let atual: String = Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if gravado.as_deref() == Some(atual.as_str()) {
        "confiado"
    } else {
        "alterado"
    }
}

fn trust_state(dir: &str, rtk: &Path) -> &'static str {
    let file = Path::new(dir).join(FILTERS_REL);
    let Some(text) = read_text(&file) else {
        return "";
    };
    let listing = run(
        &rtk.to_string_lossy(),
        &["trust", "--list"],
        &RunOptions {
            cwd: Some(dir.into()),
            timeout: Some(LIST_TIMEOUT),
            ..RunOptions::default()
        },
    )
    .stdout;
    let real = std::fs::canonicalize(&file).unwrap_or_else(|_| file.clone());
    estado_da_listagem(
        &listing,
        &file.to_string_lossy(),
        &real.to_string_lossy(),
        &text,
    )
}

/// `untrustedWorktrees`: só o arquivo que a Hades gerou conta; `estado_de` entra por parâmetro para o teste.
pub fn nao_confiadas(dirs: &[String], estado_de: &dyn Fn(&str) -> String) -> Vec<NaoConfiada> {
    let mut vistos = HashSet::new();
    let mut out = Vec::new();
    for dir in dirs {
        if !vistos.insert(dir.clone()) || !Path::new(dir).is_dir() {
            continue;
        }
        let gerado = read_text(&Path::new(dir).join(FILTERS_REL))
            .is_some_and(|t| t.starts_with(GENERATED_MARK));
        if !gerado {
            continue;
        }
        let state = estado_de(dir);
        if state == "nao-confiado" || state == "alterado" {
            out.push(NaoConfiada {
                dir: dir.clone(),
                state,
            });
        }
    }
    out
}

/// O corpo da rota a partir da lista (`trustSummary` + `trustCommand`).
pub fn resumo(lista: &[NaoConfiada]) -> Value {
    let shown: Vec<Value> = lista
        .iter()
        .take(TRUST_SHOWN_MAX)
        .map(|w| json!({ "dir": w.dir, "state": w.state, "command": trust_command(&w.dir) }))
        .collect();
    json!({
        "available": true,
        "count": lista.len(),
        "more": lista.len().saturating_sub(TRUST_SHOWN_MAX),
        "shown": shown,
    })
}

/// `registeredWorktrees(env.worktree)`: as pastas dos agentes do registro visto do worktree do ambiente.
fn registradas(env: &PanelEnv) -> Vec<String> {
    let opts = WorkOptions {
        skill_ok: true,
        cwd: Some(worktree(env)),
        ..WorkOptions::default()
    };
    let Ok(work) = load_work_env(&opts, env.env()) else {
        return Vec::new();
    };
    agent_files(&work)
        .iter()
        .filter_map(|f| read_json(f))
        .filter_map(|a| {
            a.get("worktree")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        })
        .collect()
}

/// `GET /api/rtk-trust`. Sem `rtk` no PATH, `available: false`. Roda `git` e `rtk trust --list` por worktree: chame
/// no executor de fundo.
pub fn rtk_trust_state(env: &PanelEnv) -> Value {
    let path = env.env().get("PATH").unwrap_or_default().to_owned();
    let Some(rtk) = which("rtk", &path) else {
        return json!({ "available": false, "count": 0, "more": 0, "shown": [] });
    };
    let lista = nao_confiadas(&registradas(env), &|d| trust_state(d, &rtk).to_owned());
    resumo(&lista)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::teste_vivo::{sandbox, write};

    #[test]
    fn comando_com_aspas_quando_preciso() {
        assert_eq!(trust_command("/a/b"), "cd /a/b && rtk trust");
        assert_eq!(trust_command("/a b/c'd"), "cd '/a b/c'\\''d' && rtk trust");
    }

    #[test]
    fn estado_pela_listagem() {
        let sha: String = Sha256::digest(b"x")
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let l = format!("/w/.rtk/filters.toml (trusted)\n  sha256:{sha}\n");
        assert_eq!(
            estado_da_listagem(&l, "/w/.rtk/filters.toml", "/r", "x"),
            "confiado"
        );
        assert_eq!(
            estado_da_listagem(&l, "/w/.rtk/filters.toml", "/r", "y"),
            "alterado"
        );
        assert_eq!(
            estado_da_listagem("", "/w/.rtk/filters.toml", "/r", "x"),
            "nao-confiado"
        );
    }

    #[test]
    fn so_o_filtro_gerado_conta() {
        let h = sandbox("rtk-trust");
        let (a, b, c) = (h.join("a"), h.join("b"), h.join("c"));
        write(&a.join(FILTERS_REL), &format!("{GENERATED_MARK}\n[x]"));
        write(&b.join(FILTERS_REL), "# do dono\n");
        write(&c.join(FILTERS_REL), &format!("{GENERATED_MARK}\n"));
        let dirs: Vec<String> = [&a, &b, &c, &a, &h.join("nada")]
            .iter()
            .map(|d| d.to_string_lossy().into_owned())
            .collect();
        let c_s = c.to_string_lossy().into_owned();
        let lista = nao_confiadas(&dirs, &|d| {
            if d == c_s { "confiado" } else { "alterado" }.to_owned()
        });
        assert_eq!(lista.len(), 1);
        assert_eq!(lista[0].state, "alterado");
        let v = resumo(&lista);
        assert_eq!(v["count"], json!(1));
        assert_eq!(v["more"], json!(0));
        assert!(
            v["shown"][0]["command"]
                .as_str()
                .unwrap()
                .ends_with("&& rtk trust")
        );
    }
}
