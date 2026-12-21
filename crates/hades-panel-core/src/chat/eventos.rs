//! Uma linha do stream-json do `claude -p` (ou os marcadores `hds_user`/`hds_end` que o painel grava) vira eventos
//! compactos para a tela (`panel/chat-events.ts`). As variantes do provedor `agy` (`init`, `step_update` e o `result` dele)
//! não são lidas aqui: o app nativo só lança o `claude`.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value, json};

use crate::leitura::truthy;

static ANSI: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\x1b\[[0-9;?]*[A-Za-z]|\r").expect("regex ANSI"));
static NEGADA: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)denied|negad|not allowed|permission|auto mode|classifier|blocked|bloquead")
        .expect("regex de recusa")
});

const TOOL_RESULT_CUT: usize = 2000;
const TOOL_INPUT_CUT: usize = 300;
const NOTE_CUT: usize = 600;
const FAILURE_CUT: usize = 800;
const DENIED_SCAN: usize = 600;
const PATH_CUT: usize = 80;
const INPUT_KEYS: [&str; 8] = [
    "command",
    "file_path",
    "pattern",
    "path",
    "url",
    "query",
    "description",
    "prompt",
];
const TOKEN_FIELDS: [(&str, &str); 4] = [
    ("input", "inputTokens"),
    ("output", "outputTokens"),
    ("cacheRead", "cacheReadInputTokens"),
    ("cacheWrite", "cacheCreationInputTokens"),
];
const USAGE_FIELDS: [(&str, &str); 4] = [
    ("input", "input_tokens"),
    ("output", "output_tokens"),
    ("cacheRead", "cache_read_input_tokens"),
    ("cacheWrite", "cache_creation_input_tokens"),
];

/// Texto de string JSON sem escapar o que não é ASCII (`JSON.stringify` do JS).
fn js_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

/// `json.dumps(valor, ensure_ascii=False)` do Python: separadores ", " e ": ", texto em UTF-8 puro.
pub fn py_dumps_utf8(v: &Value) -> String {
    match v {
        Value::Array(a) => format!(
            "[{}]",
            a.iter().map(py_dumps_utf8).collect::<Vec<_>>().join(", ")
        ),
        Value::Object(m) => format!(
            "{{{}}}",
            m.iter()
                .map(|(k, v)| format!("{}: {}", js_str(k), py_dumps_utf8(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::String(s) => js_str(s),
        outro => outro.to_string(),
    }
}

/// `pyStr` (`panel/actions.ts`): texto como está, `None`/`True`/`False` como o Python; o resto em JSON.
fn py_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        Value::Number(n) => n.to_string(),
        outro => py_dumps_utf8(outro),
    }
}

/// Corta em `n` caracteres (pontos de código) e conta o que ficou de fora.
pub fn cortar(v: &Value, n: usize) -> String {
    let texto = match v {
        Value::String(s) => s.clone(),
        outro => py_dumps_utf8(outro),
    };
    let total = texto.chars().count();
    if total <= n {
        return texto;
    }
    let corte: String = texto.chars().take(n).collect();
    format!("{corte}… (+{} caracteres)", total - n)
}

fn cortar_txt(s: &str, n: usize) -> String {
    cortar(&Value::String(s.to_owned()), n)
}

/// Entrada de ferramenta resumida: o campo que diz o que ela faz, não o JSON inteiro.
pub fn entrada_ferramenta(input: &Value) -> String {
    let Some(m) = input.as_object() else {
        let v = if truthy(input) && !is_vazio(input) {
            input.clone()
        } else {
            Value::String(String::new())
        };
        return cortar(&v, TOOL_INPUT_CUT);
    };
    for k in INPUT_KEYS {
        let Some(v) = m.get(k).filter(|v| truthy(v) && !is_vazio(v)) else {
            continue;
        };
        let extra = match m.get("path") {
            Some(p) if k == "pattern" && truthy(p) => format!(" · {}", cortar(p, PATH_CUT)),
            _ => String::new(),
        };
        return cortar_txt(&py_str(v), TOOL_INPUT_CUT) + &extra;
    }
    cortar(input, TOOL_INPUT_CUT)
}

/// Lista ou objeto vazio é falso no `truthy` do chat (o do Python).
fn is_vazio(v: &Value) -> bool {
    match v {
        Value::Array(a) => a.is_empty(),
        Value::Object(m) => m.is_empty(),
        _ => false,
    }
}

fn verdade(v: Option<&Value>) -> bool {
    v.is_some_and(|v| truthy(v) && !is_vazio(v))
}

fn numero(v: Option<&Value>) -> f64 {
    v.and_then(Value::as_f64).unwrap_or(0.0)
}

fn num_js(n: f64) -> Value {
    crate::leitura::js_num(n)
}

/// Tokens de um `result`: a soma do `modelUsage` por modelo, senão o `usage`.
pub fn tokens_de(r: &Map<String, Value>) -> Value {
    let por_modelo: Vec<&Map<String, Value>> = r
        .get("modelUsage")
        .and_then(Value::as_object)
        .map(|m| m.values().filter_map(Value::as_object).collect())
        .unwrap_or_default();
    let mut out = Map::new();
    if !por_modelo.is_empty() {
        for (k, campo) in TOKEN_FIELDS {
            let s: f64 = por_modelo.iter().map(|m| numero(m.get(campo))).sum();
            out.insert(k.into(), num_js(s));
        }
    } else {
        let uso = r.get("usage").and_then(Value::as_object);
        for (k, campo) in USAGE_FIELDS {
            out.insert(k.into(), num_js(numero(uso.and_then(|u| u.get(campo)))));
        }
    }
    Value::Object(out)
}

fn conteudo(o: &Map<String, Value>) -> Vec<&Map<String, Value>> {
    o.get("message")
        .and_then(|m| m.get("content"))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_object).collect())
        .unwrap_or_default()
}

fn ou_nulo(m: &Map<String, Value>, k: &str) -> Value {
    m.get(k).cloned().unwrap_or(Value::Null)
}

fn assistente(o: &Map<String, Value>, sub: bool) -> Vec<Value> {
    let mut out = Vec::new();
    for c in conteudo(o) {
        match c.get("type").and_then(Value::as_str) {
            Some("text") => {
                let t = py_str(c.get("text").unwrap_or(&Value::String(String::new())));
                if !t.trim().is_empty() {
                    out.push(json!({"t": "text", "text": ou_nulo(c, "text"), "sub": sub}));
                }
            }
            Some("tool_use") => out.push(json!({
                "t": "tool", "id": ou_nulo(c, "id"), "name": ou_nulo(c, "name"),
                "input": entrada_ferramenta(c.get("input").unwrap_or(&Value::Null)), "sub": sub,
            })),
            _ => {}
        }
    }
    out
}

fn resultados_ferramenta(o: &Map<String, Value>, sub: bool) -> Vec<Value> {
    let mut out = Vec::new();
    for b in conteudo(o) {
        if b.get("type").and_then(Value::as_str) != Some("tool_result") {
            continue;
        }
        let corpo = match b.get("content") {
            Some(Value::Array(a)) => a
                .iter()
                .filter_map(Value::as_object)
                .map(|x| py_str(x.get("text").unwrap_or(&Value::String(String::new()))))
                .collect::<Vec<_>>()
                .join("\n"),
            Some(Value::String(s)) => s.clone(),
            _ => String::new(),
        };
        let texto = ANSI.replace_all(&corpo, "").into_owned();
        let erro = verdade(b.get("is_error"));
        let inicio: String = texto.chars().take(DENIED_SCAN).collect();
        out.push(json!({
            "t": "tool_result", "id": ou_nulo(b, "tool_use_id"), "text": cortar_txt(&texto, TOOL_RESULT_CUT),
            "error": erro, "denied": erro && NEGADA.is_match(&inicio), "sub": sub,
        }));
    }
    out
}

fn resultado(o: &Map<String, Value>) -> Value {
    let recusas: Vec<Value> = o
        .get("permission_denials")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .map(|d| {
                    let tool = d.get("tool_name").cloned().unwrap_or(Value::Null);
                    let input = entrada_ferramenta(d.get("tool_input").unwrap_or(&Value::Null));
                    json!({"tool": tool, "input": input})
                })
                .collect()
        })
        .unwrap_or_default();
    let erro = verdade(o.get("is_error"));
    let texto = if erro {
        let r = o
            .get("result")
            .filter(|r| verdade(Some(r)))
            .cloned()
            .unwrap_or(Value::String(String::new()));
        Value::String(cortar(&r, FAILURE_CUT))
    } else {
        Value::Null
    };
    json!({
        "t": "result", "ok": !erro, "subtype": ou_nulo(o, "subtype"), "cost": ou_nulo(o, "total_cost_usd"),
        "tokens": tokens_de(o), "ms": ou_nulo(o, "duration_ms"), "turns": ou_nulo(o, "num_turns"),
        "denials": recusas, "text": texto,
    })
}

/// Eventos da tela de uma linha da saída; `deltas` liga os pedaços de texto da mensagem em curso.
pub fn eventos(linha: &str, deltas: bool) -> Vec<Value> {
    let o: Value = match serde_json::from_str(linha) {
        Ok(v) => v,
        Err(_) => {
            let t = linha.trim();
            return if t.is_empty() {
                Vec::new()
            } else {
                vec![json!({"t": "stderr", "text": cortar_txt(&ANSI.replace_all(t, ""), NOTE_CUT)})]
            };
        }
    };
    let Some(o) = o.as_object() else {
        return Vec::new();
    };
    let sub = verdade(o.get("parent_tool_use_id"));
    match o.get("type").and_then(Value::as_str) {
        Some("hds_user") => vec![json!({
            "t": "user", "text": o.get("text").cloned().unwrap_or(Value::String(String::new())),
            "remote": verdade(o.get("remote")), "ts": ou_nulo(o, "ts"),
        })],
        Some("hds_end") => {
            vec![json!({"t": "end", "rc": ou_nulo(o, "rc"), "stopped": verdade(o.get("stopped"))})]
        }
        Some("system") => {
            if o.get("subtype").and_then(Value::as_str) == Some("init") {
                return vec![
                    json!({"t": "init", "model": ou_nulo(o, "model"), "session": ou_nulo(o, "session_id")}),
                ];
            }
            let texto = ["message", "output", "stdout"]
                .iter()
                .find_map(|k| o.get(*k).filter(|v| verdade(Some(v))));
            let hook = py_str(o.get("subtype").unwrap_or(&Value::Null)).contains("hook");
            match texto.and_then(Value::as_str) {
                Some(t) if hook && !t.trim().is_empty() => {
                    vec![json!({"t": "warn", "text": cortar_txt(t.trim(), NOTE_CUT)})]
                }
                _ => Vec::new(),
            }
        }
        Some("stream_event") => {
            let ev = o.get("event");
            let delta = ev.and_then(|e| e.get("delta"));
            let ok = deltas
                && !sub
                && ev.and_then(|e| e.get("type")).and_then(Value::as_str)
                    == Some("content_block_delta")
                && delta.and_then(|d| d.get("type")).and_then(Value::as_str) == Some("text_delta")
                && verdade(delta.and_then(|d| d.get("text")));
            if ok {
                vec![json!({"t": "delta", "text": delta.and_then(|d| d.get("text")).cloned()})]
            } else {
                Vec::new()
            }
        }
        Some("assistant") => assistente(o, sub),
        Some("user") => resultados_ferramenta(o, sub),
        Some("result") => vec![resultado(o)],
        _ => Vec::new(),
    }
}
