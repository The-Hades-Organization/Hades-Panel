use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;

use serde_json::json;

use super::*;

fn servidor(nome: &str, resposta: &'static str) -> (PathBuf, std::thread::JoinHandle<String>) {
    let dir = std::env::temp_dir().join(format!("herdr-sock-{nome}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let caminho = dir.join("api.sock");
    let l = UnixListener::bind(&caminho).unwrap();
    let h = std::thread::spawn(move || {
        let (s, _) = l.accept().unwrap();
        let mut r = BufReader::new(s.try_clone().unwrap());
        let mut linha = String::new();
        r.read_line(&mut linha).unwrap();
        let mut w = s;
        w.write_all(resposta.as_bytes()).unwrap();
        linha
    });
    (caminho, h)
}

#[test]
fn le_result_e_manda_o_pedido_em_uma_linha() {
    let (p, h) = servidor(
        "ok",
        "{\"id\":\"x\",\"result\":{\"read\":{\"text\":\"oi\"}}}\n",
    );
    let r = pedir(&p, "pane.read", &json!({"pane_id": "1:p1"}), TEMPO_PADRAO).unwrap();
    assert_eq!(r["read"]["text"], "oi");
    let pedido: Value = serde_json::from_str(h.join().unwrap().trim()).unwrap();
    assert_eq!(
        pedido,
        json!({"id": "hades-panel", "method": "pane.read", "params": {"pane_id": "1:p1"}})
    );
}

#[test]
fn erro_do_herdr_vira_codigo() {
    let (p, _h) = servidor(
        "erro",
        "{\"error\":{\"code\":\"invalid_key\",\"message\":\"tecla ruim\"}}\n",
    );
    let e = pedir(&p, "pane.send_input", &json!({}), TEMPO_PADRAO).unwrap_err();
    assert_eq!(e.codigo, "invalid_key");
    assert_eq!(e.mensagem, "tecla ruim");
}

#[test]
fn conexao_fechada_e_socket_ausente() {
    let (p, _h) = servidor("fechado", "");
    assert_eq!(
        pedir(&p, "pane.read", &json!({}), TEMPO_PADRAO)
            .unwrap_err()
            .codigo,
        "closed"
    );
    let e = pedir(
        Path::new("/nao/existe.sock"),
        "pane.read",
        &json!({}),
        TEMPO_PADRAO,
    )
    .unwrap_err();
    assert_eq!(e.codigo, "unreachable");
}

#[test]
fn resposta_sem_result_ou_ilegivel() {
    assert_eq!(resposta("lixo").unwrap_err().codigo, "bad_reply");
    assert_eq!(resposta("{\"id\":1}").unwrap_err().codigo, "bad_reply");
    assert!(resposta("{\"result\":{}}").unwrap().is_empty());
}
