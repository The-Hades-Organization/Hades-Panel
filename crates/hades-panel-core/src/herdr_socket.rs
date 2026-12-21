//! A API de socket do herdr (`panel/herdr.ts:45-216`): JSON por linha, uma requisição por conexão. Usada pelo que a CLI
//! não cobre: `pane.send_input` (entrada direta), `pane.read` com cursor, `pane.layout` e `pane.set_size` do fork.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use serde_json::{Map, Value, json};

/// `CALL_TIMEOUT_MS` (`herdr.ts`).
pub const TEMPO_PADRAO: Duration = Duration::from_secs(8);
/// `SOCKET_LINE_MAX`: um quadro visível em ANSI cabe com folga; acima disso é erro, não truncamento.
pub const LINHA_MAX: usize = 4 * 1024 * 1024;
const ID_PEDIDO: &str = "hades-panel";

/// Falha numa chamada ao socket: `codigo` é o do herdr (`pane_not_found`, `invalid_key`…) ou um dos locais
/// (`timeout`, `closed`, `unreachable`, `too_large`, `bad_reply`), como `SOCKET_ERRORS`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ErroSocket {
    pub codigo: String,
    pub mensagem: String,
}

impl ErroSocket {
    fn novo(codigo: &str, mensagem: impl Into<String>) -> Self {
        Self {
            codigo: codigo.to_owned(),
            mensagem: mensagem.into(),
        }
    }
}

impl std::fmt::Display for ErroSocket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.mensagem)
    }
}

/// `replyOf`: o `result` da resposta, ou o `error` do herdr como `ErroSocket`.
pub fn resposta(linha: &str) -> Result<Map<String, Value>, ErroSocket> {
    let v: Value = serde_json::from_str(linha)
        .map_err(|_| ErroSocket::novo("bad_reply", "resposta do herdr ilegível"))?;
    if let Some(e) = v.get("error") {
        let codigo = e.get("code").and_then(Value::as_str).unwrap_or("bad_reply");
        let msg = e
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("o herdr recusou");
        return Err(ErroSocket::novo(codigo, msg));
    }
    v.get("result")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(|| ErroSocket::novo("bad_reply", "resposta do herdr sem result"))
}

/// A linha do pedido, como o painel web manda.
pub fn linha_pedido(metodo: &str, params: &Value) -> String {
    format!(
        "{}\n",
        json!({ "id": ID_PEDIDO, "method": metodo, "params": params })
    )
}

/// Uma requisição: conecta, manda a linha e lê a primeira linha de volta.
pub fn pedir(
    socket: &Path,
    metodo: &str,
    params: &Value,
    tempo: Duration,
) -> Result<Map<String, Value>, ErroSocket> {
    let inacessivel = |e: std::io::Error| ErroSocket::novo("unreachable", format!("{metodo}: {e}"));
    let mut s = UnixStream::connect(socket).map_err(inacessivel)?;
    s.set_read_timeout(Some(tempo)).map_err(inacessivel)?;
    s.set_write_timeout(Some(tempo)).map_err(inacessivel)?;
    s.write_all(linha_pedido(metodo, params).as_bytes())
        .map_err(inacessivel)?;
    let mut leitor = BufReader::new(s).take(LINHA_MAX as u64 + 1);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match leitor.read_until(b'\n', &mut buf) {
            Ok(0) => {
                return Err(ErroSocket::novo(
                    "closed",
                    format!("{metodo}: o herdr fechou a conexão"),
                ));
            }
            Ok(_) if buf.len() > LINHA_MAX => {
                return Err(ErroSocket::novo(
                    "too_large",
                    format!("{metodo}: resposta grande demais"),
                ));
            }
            Ok(_) if !buf.ends_with(b"\n") => {
                return Err(ErroSocket::novo(
                    "closed",
                    format!("{metodo}: o herdr fechou a conexão"),
                ));
            }
            Ok(_) => {
                let linha = String::from_utf8_lossy(&buf);
                if linha.trim().is_empty() {
                    continue;
                }
                return resposta(linha.trim_end());
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                return Err(ErroSocket::novo(
                    "timeout",
                    format!("{metodo}: tempo esgotado"),
                ));
            }
            Err(e) => return Err(inacessivel(e)),
        }
    }
}

#[cfg(test)]
#[path = "herdr_socket_tests.rs"]
mod tests;
