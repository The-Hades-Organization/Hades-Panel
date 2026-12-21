//! Acesso remoto (`kit/panel/ui/pages/remote.tsx` e `widget-apk.tsx`): a rota `GET /api/remote` (`server.ts:480-484`),
//! o token do widget (`GET`/`POST /api/widget/token`, `widget.ts:282-318`) e o estado do APK do widget
//! (`GET /api/widget/apk`, `widget.ts:342-365`). Publicar, parar e girar a chave do túnel do painel e gerar o APK são
//! ações do painel (`panel-tunnel`, `widget-apk`), lançadas pelo app; aqui só o que o servidor lia e gravava.

use std::io::Write;
use std::path::{Path, PathBuf};

use hades_core::fsx::read_text;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::PanelEnv;
use crate::leitura::{PanelError, config_values};
use crate::vivo::Vivo;

/// `TOKEN_BYTES` (`widget.ts:30`).
const TOKEN_BYTES: usize = 32;
/// `WIDGET_PORT_MIN`/`MAX` (`widget.ts:28-29`).
const PORTA_MIN: u32 = 1024;
const PORTA_MAX: u32 = 65535;
/// `HADES_PANEL_PORT` padrão (`remote.tsx:210`).
pub const PORTA_PAINEL: &str = "21220";

/// `env.panelDir`: `$D/panel`.
pub fn pasta_painel(env: &PanelEnv) -> PathBuf {
    env.data().join("panel")
}

fn linha(path: &Path) -> Option<String> {
    read_text(path)
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty())
}

/// `auth.publicUrl()`: a URL do túnel do painel (`$D/panel-tunnel.url`).
pub fn url_publica(env: &PanelEnv) -> Option<String> {
    linha(&env.data().join("panel-tunnel.url"))
}

/// `auth.remoteKey()`: a chave de acesso remoto (`$D/panel/remote.key`).
pub fn chave(env: &PanelEnv) -> Option<String> {
    linha(&pasta_painel(env).join("remote.key"))
}

/// `GET /api/remote` no painel local: a chave é revelada.
pub fn estado(env: &PanelEnv) -> Value {
    let key = chave(env);
    json!({ "url": url_publica(env), "remote": false, "hasKey": key.is_some(), "key": key })
}

fn arquivo_token(env: &PanelEnv) -> PathBuf {
    pasta_painel(env).join("widget-token.json")
}

/// `auth.widgetInfo()`: o `widget-token.json` com `hash` texto não vazio.
pub fn widget_info(env: &PanelEnv) -> Option<Value> {
    let v: Value = serde_json::from_str(&read_text(&arquivo_token(env))?).ok()?;
    v["hash"]
        .as_str()
        .is_some_and(|h| !h.is_empty())
        .then_some(v)
}

/// `listenerPort` (`widget.ts:305-308`): `HADES_WIDGET_PORT` dentro da faixa, senão 0.
pub fn porta_widget(valor: Option<&str>) -> u32 {
    valor
        .and_then(|v| v.trim().parse::<u32>().ok())
        .filter(|p| (PORTA_MIN..=PORTA_MAX).contains(p))
        .unwrap_or(0)
}

/// `widget.status()` (`widget.ts:310-318`).
pub fn widget_estado(env: &PanelEnv) -> Value {
    let info = widget_info(env);
    let cfg = config_values(env);
    json!({
        "configured": info.is_some(),
        "createdAt": info.as_ref().map_or(Value::Null, |i| i.get("createdAt").cloned().unwrap_or(Value::Null)),
        "port": porta_widget(cfg.get("HADES_WIDGET_PORT").map(String::as_str)),
        "tunnel": {
            "url": linha(&env.data().join("widget-tunnel.url")),
            "expiresAt": linha(&env.data().join("widget-tunnel.expires")),
        },
    })
}

/// `utcIso` (`widget.ts:46`): `YYYY-MM-DDTHH:MM:SSZ`.
pub fn utc_iso(epoch_s: f64) -> String {
    jiff::Timestamp::from_second(epoch_s.floor() as i64)
        .map(|t| t.strftime("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_default()
}

/// `base64url` sem preenchimento (o `toString("base64url")` do Node).
pub fn base64url(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        let quantos = c.len() + 1;
        for i in 0..quantos {
            out.push(A[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let d = Sha256::digest(bytes);
    d.iter().map(|b| format!("{b:02x}")).collect()
}

/// O token novo de `bytes` aleatórios: `hdw_<base64url>`.
pub fn token_de(bytes: &[u8]) -> String {
    format!("hdw_{}", base64url(bytes))
}

/// O `widget-token.json` como o `pyJsonDumps` grava.
pub fn json_token(token: &str, criado: &str) -> String {
    format!(
        "{{\"hash\": {}, \"createdAt\": {}}}",
        Value::from(sha256_hex(token.as_bytes())),
        Value::from(criado)
    )
}

fn auditar(env: &PanelEnv, agora_s: f64, oque: &str) {
    let log = env.data().join("logs").join("panel-widget.log");
    let _ = std::fs::create_dir_all(env.data().join("logs"));
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)
    {
        let _ = writeln!(f, "{} acao={oque} origem=local", utc_iso(agora_s));
    }
}

fn erro_io(p: &Path, e: std::io::Error) -> PanelError {
    PanelError::plain(format!("{}: {e}", p.display()))
}

/// `POST /api/widget/token` (`widget.ts:282-303`): `create` grava o hash de um token novo (modo 0600, troca atômica) e
/// devolve o token, que só aparece aqui; `revoke` apaga o arquivo. Bloqueia: chame fora da interface.
pub fn widget_token(env: &PanelEnv, op: &str, agora_s: f64) -> Result<Value, PanelError> {
    let arquivo = arquivo_token(env);
    match op {
        "create" => {
            let mut bytes = [0u8; TOKEN_BYTES];
            getrandom::fill(&mut bytes).map_err(|e| PanelError::plain(e.to_string()))?;
            let token = token_de(&bytes);
            let criado = utc_iso(agora_s);
            let dir = pasta_painel(env);
            std::fs::create_dir_all(&dir).map_err(|e| erro_io(&dir, e))?;
            let tmp = dir.join("widget-token.tmp");
            {
                use std::os::unix::fs::OpenOptionsExt;
                let mut f = std::fs::OpenOptions::new()
                    .create(true)
                    .write(true)
                    .truncate(true)
                    .mode(0o600)
                    .open(&tmp)
                    .map_err(|e| erro_io(&tmp, e))?;
                f.write_all(json_token(&token, &criado).as_bytes())
                    .map_err(|e| erro_io(&tmp, e))?;
            }
            std::fs::rename(&tmp, &arquivo).map_err(|e| erro_io(&arquivo, e))?;
            auditar(env, agora_s, "token-criado");
            Ok(json!({ "token": token, "createdAt": criado }))
        }
        "revoke" => {
            match std::fs::remove_file(&arquivo) {
                Ok(()) => auditar(env, agora_s, "token-revogado"),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(erro_io(&arquivo, e)),
            }
            Ok(json!({ "configured": false }))
        }
        _ => Err(PanelError::bad("operação inválida")),
    }
}

/// `$D/android/hades-widget.apk`.
pub fn apk_caminho(env: &PanelEnv) -> PathBuf {
    env.data().join("android").join("hades-widget.apk")
}

/// `IGNORED_SOURCE_NAMES` (`widget-sources.ts:10`).
const IGNORADAS: [&str; 2] = ["build", ".gradle"];

/// `listSourceFiles` (`widget-sources.ts:13-25`): arquivos regulares, sem `build/` e `.gradle`.
fn arquivos_fonte(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let nome = e.file_name();
        if IGNORADAS.iter().any(|i| nome == *i) {
            continue;
        }
        let t = e.file_type()?;
        if t.is_dir() {
            arquivos_fonte(&e.path(), out)?;
        } else if t.is_file() {
            out.push(e.path());
        }
    }
    Ok(())
}

/// `sourcesSha` (`widget-sources.ts:28-33`): sha256 da saída do `sha256sum` sobre `./<relativo>` em ordem de bytes.
/// `None` sem a pasta ou sem arquivo.
pub fn fontes_sha(dir: &Path) -> Option<String> {
    let mut arquivos = Vec::new();
    arquivos_fonte(dir, &mut arquivos).ok()?;
    if arquivos.is_empty() {
        return None;
    }
    let mut linhas: Vec<(Vec<u8>, String)> = arquivos
        .iter()
        .map(|f| {
            let rel = f.strip_prefix(dir).unwrap_or(f).to_string_lossy();
            let hash = sha256_hex(&std::fs::read(f).unwrap_or_default());
            (format!("./{rel}").into_bytes(), hash)
        })
        .collect();
    linhas.sort();
    let texto: String = linhas
        .iter()
        .map(|(rel, h)| format!("{h}  {}\n", String::from_utf8_lossy(rel)))
        .collect();
    Some(sha256_hex(texto.as_bytes()))
}

/// `APK_NAME` (`widget.ts:33`).
fn nome_apk_valido(n: &str) -> bool {
    (1..=40).contains(&n.len())
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || ".+-".contains(c))
}

/// `apkInfo` (`widget.ts:342-365`): o APK, o sidecar quando o sha confere e se as fontes mudaram depois do build.
/// Lê o APK inteiro para o sha: chame fora da interface.
pub fn apk_info(env: &PanelEnv) -> Value {
    let arquivo = apk_caminho(env);
    let Ok(bytes) = std::fs::read(&arquivo) else {
        return json!({ "exists": false });
    };
    let sha = sha256_hex(&bytes);
    let meta: Value = read_text(&arquivo.with_extension("apk.json"))
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .filter(|m| m["sha256"].as_str() == Some(sha.as_str()))
        .unwrap_or_else(|| json!({}));
    let nome = meta["versionName"]
        .as_str()
        .filter(|n| nome_apk_valido(n))
        .map(str::to_owned);
    let fontes = fontes_sha(&env.data().join("android").join("widget"));
    let desatualizado = fontes
        .as_deref()
        .is_some_and(|f| meta["sourcesSha256"].as_str() != Some(f));
    let kit = linha(&env.data().join("kit.version"));
    json!({
        "exists": true,
        "size": bytes.len(),
        "sha256": sha,
        "versionName": nome,
        "versionCode": meta["versionCode"].as_i64(),
        "builtAt": meta.get("builtAt").cloned().unwrap_or(Value::Null),
        "certSha256": meta.get("certSha256").cloned().unwrap_or(Value::Null),
        "kitVersion": kit,
        "outdated": desatualizado,
        "path": arquivo.to_string_lossy(),
    })
}

/// O nome do download (`Content-Disposition` de `apkDownload`, `widget.ts:376-380`).
pub fn nome_download(info: &Value) -> String {
    match info["versionName"].as_str() {
        Some(n) => format!("hades-widget-{n}.apk"),
        None => "hades-widget.apk".into(),
    }
}

/// Tudo o que a página Acesso remoto lê de uma vez: a rota `remote`, o token do widget, as units dos dois túneis, o que
/// está rodando (`panel-tunnel`, `widget-apk`), a porta e os nomes da instância (`d.instance`, `d.config` do web).
pub fn painel(env: &PanelEnv, vivo: &dyn Vivo) -> Value {
    let inst = crate::amostra::Instancia::de(env);
    let cfg = config_values(env);
    let jobs = crate::jobs::listar(env, vivo, crate::jobs::LISTA_PADRAO);
    let rodando = |acao: &str| {
        jobs.iter()
            .any(|j| j["action"] == acao && j["state"] == "rodando")
    };
    json!({
        "remote": estado(env),
        "widget": widget_estado(env),
        "panelTunnelActive": vivo.unit_ativa(&format!("{}-panel-tunnel", inst.hu)),
        "widgetTunnelActive": vivo.unit_ativa(&format!("{}-widget-tunnel", inst.hu)),
        "panelTunnelMoving": rodando("panel-tunnel"),
        "apkBuilding": rodando("widget-apk"),
        "panelPort": cfg.get("HADES_PANEL_PORT").cloned().unwrap_or_else(|| PORTA_PAINEL.into()),
        "tunnelName": format!("hades-panel{}", inst.tunnel_id),
        "unitPrefix": inst.hu,
    })
}

#[cfg(test)]
#[path = "remoto_tests.rs"]
mod tests;
