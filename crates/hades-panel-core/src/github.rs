//! PRs abertas pelo `gh api` (`panel/github.ts`): a busca de issues filtra por autor e pagina no servidor do GitHub,
//! com cache em memória e em disco (`$D/logs/panel-cache/github.json`, o mesmo arquivo do painel web) por
//! [`GH_TTL_S`]. Rotas `GET /api/github/prs` e `GET /api/github/authors`.
//!
//! Tudo aqui bloqueia (rede, `gh`, `git`): chame no executor de fundo. O `gh` e o `git` entram por [`Executor`], para
//! o teste.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

use hades_core::atomic::write_file_atomic;
use hades_core::fsx::read_text;
use hades_core::jsonfmt::py_dumps;
use hades_core::proc::{RunOptions, RunResult, run};
use regex::Regex;
use serde_json::{Map, Value, json};

use crate::PanelEnv;
use crate::leitura::{PanelError, js_num, worktree};

pub const GH_TTL_S: f64 = 300.0;
const ME_TTL_S: f64 = 86_400.0;
const QUERIES_MAX: usize = 200;
const AUTHORS_MAX: usize = 12;
const TEXT_MAX: usize = 80;
const LABELS_MAX: usize = 4;
const TOTAL_MAX: f64 = 1000.0;
const ME_TIMEOUT: Duration = Duration::from_secs(15);
const SEARCH_TIMEOUT: Duration = Duration::from_secs(25);

static AUTHOR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(@me|[A-Za-z0-9-]{1,39})$").expect("regex"));
static FORA_DO_TEXTO: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[^\p{L}\p{N}_ #.:/-]").expect("regex"));
static SLUG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"github\.com[:/]([^/]+/[^/.]+)").expect("regex"));

/// Roda um comando e devolve a saída. O padrão é [`Processo`]; o teste injeta respostas.
pub trait Executor {
    fn rodar(&self, cmd: &str, args: &[&str], cwd: Option<&Path>, timeout: Duration) -> RunResult;
}

/// O executor de verdade: `hades_core::proc::run`.
pub struct Processo;

impl Executor for Processo {
    fn rodar(&self, cmd: &str, args: &[&str], cwd: Option<&Path>, timeout: Duration) -> RunResult {
        run(
            cmd,
            args,
            &RunOptions {
                cwd: cwd.map(Path::to_path_buf),
                timeout: Some(timeout),
                ..RunOptions::default()
            },
        )
    }
}

/// Os parâmetros de `GET /api/github/prs`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Consulta {
    /// `@me`, um login, ou vazio para todas.
    pub author: String,
    pub page: u32,
    pub per: u32,
    pub text: String,
    pub drafts: bool,
    pub refresh: bool,
}

impl Default for Consulta {
    fn default() -> Self {
        Self {
            author: "@me".into(),
            page: 1,
            per: 15,
            text: String::new(),
            drafts: false,
            refresh: false,
        }
    }
}

/// `owner/repo` de uma URL de remote do GitHub.
pub fn slug_de(url: &str) -> Option<String> {
    SLUG.captures(url.trim()).map(|c| c[1].to_owned())
}

/// O texto da busca como o web limpa: só letras, números e `_ #.:/-`, até 80 caracteres.
pub fn limpar_texto(text: &str) -> String {
    let limpo = FORA_DO_TEXTO.replace_all(text, " ");
    limpo
        .chars()
        .take(TEXT_MAX)
        .collect::<String>()
        .trim()
        .to_owned()
}

pub fn autor_valido(author: &str) -> bool {
    author.is_empty() || AUTHOR.is_match(author)
}

/// A query do `search/issues`.
pub fn query_de(repo: &str, author: &str, drafts: bool, text: &str) -> String {
    let mut q = format!("repo:{repo} is:pr is:open");
    if !author.is_empty() {
        q.push_str(&format!(" author:{author}"));
    }
    if !drafts {
        q.push_str(" draft:false");
    }
    if !text.is_empty() {
        q.push_str(&format!(" {text}"));
    }
    q
}

/// Os itens da resposta do GitHub no formato do painel (`number`, `title`, `author`, `draft`, `labels`...).
pub fn itens_de(body: &Value) -> Vec<Value> {
    body.get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|i| {
            let labels: Vec<Value> = i
                .get("labels")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .take(LABELS_MAX)
                .map(|l| json!({ "name": l.get("name").cloned().unwrap_or(Value::Null), "color": l.get("color").cloned().unwrap_or(Value::Null) }))
                .collect();
            json!({
                "number": i.get("number").cloned().unwrap_or(Value::Null),
                "title": i.get("title").cloned().unwrap_or(Value::Null),
                "author": i.pointer("/user/login").cloned().unwrap_or(Value::Null),
                "draft": i.get("draft").and_then(Value::as_bool).unwrap_or(false),
                "updatedAt": i.get("updated_at").cloned().unwrap_or(Value::Null),
                "createdAt": i.get("created_at").cloned().unwrap_or(Value::Null),
                "comments": i.get("comments").cloned().unwrap_or(json!(0)),
                "url": i.get("html_url").cloned().unwrap_or(Value::Null),
                "labels": labels,
            })
        })
        .collect()
}

/// O cache em disco (`Store` do web): consultas, autores recentes e o login.
#[derive(Clone, Debug, Default, PartialEq)]
struct Store {
    queries: Map<String, Value>,
    authors: Vec<String>,
    me: Option<(f64, String)>,
}

fn arquivo(env: &PanelEnv) -> PathBuf {
    env.data()
        .join("logs")
        .join("panel-cache")
        .join("github.json")
}

fn ler(env: &PanelEnv) -> Store {
    let Some(v) = read_text(&arquivo(env)).and_then(|t| serde_json::from_str::<Value>(&t).ok())
    else {
        return Store::default();
    };
    Store {
        queries: v
            .get("queries")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default(),
        authors: v
            .get("authors")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        me: v
            .get("me")
            .and_then(|m| Some((m.get("t")?.as_f64()?, m.get("login")?.as_str()?.to_owned()))),
    }
}

fn gravar(env: &PanelEnv, s: &Store) {
    let mut m = Map::new();
    m.insert("queries".into(), Value::Object(s.queries.clone()));
    m.insert("authors".into(), json!(s.authors));
    if let Some((t, login)) = &s.me {
        m.insert("me".into(), json!({ "t": js_num(*t), "login": login }));
    }
    let path = arquivo(env);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = write_file_atomic(&path, py_dumps(&Value::Object(m), None).as_bytes());
}

/// `me()`: o login do `gh`, guardado por um dia.
pub fn me(env: &PanelEnv, ex: &dyn Executor, agora_s: f64) -> Option<String> {
    let mut s = ler(env);
    if let Some((t, login)) = &s.me
        && agora_s - t < ME_TTL_S
    {
        return Some(login.clone());
    }
    let r = ex.rodar("gh", &["api", "user", "-q", ".login"], None, ME_TIMEOUT);
    let login = r.stdout.trim().to_owned();
    if login.is_empty() {
        return None;
    }
    s.me = Some((agora_s, login.clone()));
    gravar(env, &s);
    Some(login)
}

/// `authors()`: os autores consultados por último (sem `@me`).
pub fn authors(env: &PanelEnv) -> Vec<String> {
    ler(env).authors
}

/// `GET /api/github/authors`: `{me, recent}`.
pub fn authors_json(env: &PanelEnv, ex: &dyn Executor, agora_s: f64) -> Value {
    json!({ "me": me(env, ex, agora_s), "recent": authors(env) })
}

fn ultima_linha(r: &RunResult) -> Option<String> {
    let t = if r.stderr.trim().is_empty() {
        &r.stdout
    } else {
        &r.stderr
    };
    t.trim().lines().rfind(|l| !l.is_empty()).map(str::to_owned)
}

fn com_cache(v: &Value, t: f64, from_cache: bool) -> Value {
    let mut m = v.as_object().cloned().unwrap_or_default();
    m.insert("cachedAt".into(), js_num(t));
    m.insert("fromCache".into(), Value::Bool(from_cache));
    Value::Object(m)
}

/// `prs(opts)`: uma página de PRs abertas, do cache quando ainda vale; sem rede, o último resultado (vencido) com
/// `stale` e `error`.
pub fn prs(
    env: &PanelEnv,
    ex: &dyn Executor,
    c: &Consulta,
    agora_s: f64,
) -> Result<Value, PanelError> {
    let wt = worktree(env);
    let wt_s = wt.to_string_lossy().into_owned();
    let url = ex
        .rodar(
            "git",
            &["-C", &wt_s, "config", "--get", "remote.origin.url"],
            None,
            ME_TIMEOUT,
        )
        .stdout;
    let repo = slug_de(&url)
        .ok_or_else(|| PanelError::bad("remote origin do worktree não é do GitHub"))?;
    let author = c.author.trim();
    if !autor_valido(author) {
        return Err(PanelError::bad("autor inválido"));
    }
    let page = c.page.clamp(1, 50);
    let per = c.per.clamp(5, 50);
    let text = limpar_texto(&c.text);
    let query = query_de(&repo, author, c.drafts, &text);
    let key = format!("{query}|{page}|{per}");
    let mut s = ler(env);
    let hit = s.queries.get(&key).cloned();
    let hit_t = hit
        .as_ref()
        .and_then(|h| h.get("t"))
        .and_then(Value::as_f64);
    if let (Some(h), Some(t)) = (&hit, hit_t)
        && !c.refresh
        && agora_s - t < GH_TTL_S
    {
        return Ok(com_cache(&h["v"], t, true));
    }
    let (q, pp, pg) = (
        format!("q={query}"),
        format!("per_page={per}"),
        format!("page={page}"),
    );
    let r = ex.rodar(
        "gh",
        &[
            "api",
            "-X",
            "GET",
            "search/issues",
            "-f",
            &q,
            "-f",
            "sort=updated",
            "-f",
            "order=desc",
            "-f",
            &pp,
            "-f",
            &pg,
        ],
        Some(&wt),
        SEARCH_TIMEOUT,
    );
    if r.status != 0 || r.timed_out {
        let last = ultima_linha(&r);
        if let (Some(h), Some(t)) = (&hit, hit_t) {
            let mut v = com_cache(&h["v"], t, true);
            v["stale"] = Value::Bool(true);
            v["error"] = Value::String(last.unwrap_or_else(|| "gh falhou".into()));
            return Ok(v);
        }
        return Err(PanelError::bad(format!(
            "gh api falhou: {}",
            last.unwrap_or_else(|| format!("rc={}", r.status))
        )));
    }
    let body: Value =
        serde_json::from_str(&r.stdout).map_err(|_| PanelError::bad("gh api não devolveu JSON"))?;
    let total = body
        .get("total_count")
        .and_then(Value::as_f64)
        .unwrap_or(0.0)
        .min(TOTAL_MAX);
    let v = json!({
        "items": itens_de(&body),
        "total": js_num(total),
        "page": page,
        "per": per,
        "query": query,
    });
    s.queries
        .insert(key, json!({ "t": js_num(agora_s), "v": v.clone() }));
    if s.queries.len() > QUERIES_MAX {
        let mut ts: Vec<(String, f64)> = s
            .queries
            .iter()
            .map(|(k, q)| (k.clone(), q.get("t").and_then(Value::as_f64).unwrap_or(0.0)))
            .collect();
        ts.sort_by(|a, b| a.1.total_cmp(&b.1));
        for (k, _) in ts.iter().take(ts.len() - QUERIES_MAX) {
            s.queries.remove(k);
        }
    }
    if !author.is_empty() && author != "@me" {
        let mut nova = vec![author.to_owned()];
        nova.extend(
            s.authors
                .iter()
                .filter(|a| *a != author)
                .take(AUTHORS_MAX - 1)
                .cloned(),
        );
        s.authors = nova;
    }
    gravar(env, &s);
    Ok(com_cache(&v, agora_s, false))
}

#[cfg(test)]
#[path = "github_tests.rs"]
mod tests;
