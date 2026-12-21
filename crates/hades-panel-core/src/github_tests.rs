use std::cell::RefCell;

use serde_json::json;

use super::*;
use crate::teste_vivo::{panel, sandbox, write};

/// Executor falso: responde por comando e guarda o que rodou.
struct Falso {
    remote: String,
    gh: RefCell<Vec<RunResult>>,
    rodados: RefCell<Vec<Vec<String>>>,
}

fn ok(stdout: &str) -> RunResult {
    RunResult {
        status: 0,
        stdout: stdout.into(),
        stderr: String::new(),
        timed_out: false,
    }
}

impl Executor for Falso {
    fn rodar(&self, cmd: &str, args: &[&str], _: Option<&Path>, _: Duration) -> RunResult {
        let mut linha = vec![cmd.to_owned()];
        linha.extend(args.iter().map(|a| (*a).to_owned()));
        self.rodados.borrow_mut().push(linha);
        if cmd == "git" {
            return ok(&self.remote);
        }
        self.gh.borrow_mut().remove(0)
    }
}

fn falso(gh: Vec<RunResult>) -> Falso {
    Falso {
        remote: "git@github.com:org/repo.git\n".into(),
        gh: RefCell::new(gh),
        rodados: RefCell::new(Vec::new()),
    }
}

const BUSCA: &str = r#"{"total_count": 2, "items": [
  {"number": 12, "title": "feat: x", "user": {"login": "ana"}, "draft": false, "updated_at": "2026-12-20T10:00:00Z",
   "created_at": "2026-12-19T10:00:00Z", "comments": 3, "html_url": "https://github.com/org/repo/pull/12",
   "labels": [{"name": "a", "color": "ff0000"}, {"name": "b"}, {"name": "c"}, {"name": "d"}, {"name": "e"}]}
]}"#;

#[test]
fn slug_do_remote() {
    assert_eq!(
        slug_de("git@github.com:org/repo.git").as_deref(),
        Some("org/repo")
    );
    assert_eq!(
        slug_de("https://github.com/org/repo\n").as_deref(),
        Some("org/repo")
    );
    assert_eq!(slug_de("https://gitlab.com/org/repo"), None);
}

#[test]
fn texto_e_query() {
    assert_eq!(limpar_texto("  fix: <x>!  "), "fix:  x");
    assert_eq!(limpar_texto(&"a".repeat(100)).len(), 80);
    assert_eq!(
        query_de("o/r", "@me", false, "fix"),
        "repo:o/r is:pr is:open author:@me draft:false fix"
    );
    assert_eq!(query_de("o/r", "", true, ""), "repo:o/r is:pr is:open");
    assert!(autor_valido("ana-b"));
    assert!(autor_valido(""));
    assert!(!autor_valido("a b"));
}

#[test]
fn busca_grava_cache_e_autor_recente() {
    let h = sandbox("github-busca");
    let env = panel(&h);
    let ex = falso(vec![ok(BUSCA)]);
    let c = Consulta {
        author: "ana".into(),
        ..Consulta::default()
    };
    let v = prs(&env, &ex, &c, 1000.0).unwrap();
    assert_eq!(v["fromCache"], json!(false));
    assert_eq!(v["total"], json!(2));
    assert_eq!(v["items"][0]["author"], json!("ana"));
    assert_eq!(v["items"][0]["labels"].as_array().unwrap().len(), 4);
    assert_eq!(v["items"][0]["labels"][1]["color"], json!(null));
    assert_eq!(authors(&env), vec!["ana".to_owned()]);
    let gh = &ex.rodados.borrow()[1];
    assert!(gh.contains(&"q=repo:org/repo is:pr is:open author:ana draft:false".to_owned()));
    assert!(gh.contains(&"per_page=15".to_owned()));

    // dentro do TTL: do cache, sem rodar o gh de novo
    let ex2 = falso(vec![]);
    let v2 = prs(&env, &ex2, &c, 1100.0).unwrap();
    assert_eq!(v2["fromCache"], json!(true));
    assert_eq!(v2["cachedAt"], json!(1000));
}

#[test]
fn sem_rede_devolve_o_cache_vencido() {
    let h = sandbox("github-stale");
    let env = panel(&h);
    let c = Consulta::default();
    prs(&env, &falso(vec![ok(BUSCA)]), &c, 1000.0).unwrap();
    let falha = RunResult {
        status: 1,
        stdout: String::new(),
        stderr: "HTTP 403: rate limit\n".into(),
        timed_out: false,
    };
    let v = prs(&env, &falso(vec![falha.clone()]), &c, 5000.0).unwrap();
    assert_eq!(v["stale"], json!(true));
    assert_eq!(v["error"], json!("HTTP 403: rate limit"));
    // sem cache: erro
    let h2 = sandbox("github-erro");
    let e = prs(&panel(&h2), &falso(vec![falha]), &c, 1.0).unwrap_err();
    assert_eq!(e.message, "gh api falhou: HTTP 403: rate limit");
}

#[test]
fn remote_fora_do_github_e_autor_invalido() {
    let h = sandbox("github-remote");
    let env = panel(&h);
    let mut ex = falso(vec![]);
    ex.remote = "https://gitlab.com/o/r".into();
    assert!(prs(&env, &ex, &Consulta::default(), 1.0).is_err());
    let ex = falso(vec![]);
    let c = Consulta {
        author: "a b".into(),
        ..Consulta::default()
    };
    assert_eq!(
        prs(&env, &ex, &c, 1.0).unwrap_err().message,
        "autor inválido"
    );
}

#[test]
fn login_do_gh_guardado() {
    let h = sandbox("github-me");
    let env = panel(&h);
    assert_eq!(
        me(&env, &falso(vec![ok("ana\n")]), 10.0).as_deref(),
        Some("ana")
    );
    // do cache, sem gh
    assert_eq!(me(&env, &falso(vec![]), 20.0).as_deref(), Some("ana"));
    write(&h.join("data/logs/panel-cache/github.json"), "{");
    assert_eq!(me(&env, &falso(vec![ok("")]), 30.0), None);
}
