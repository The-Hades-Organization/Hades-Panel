use std::sync::{Arc, Mutex as M};

use hades_core::Env;
use serde_json::json;

use super::anexos::{Anexos, id_valido, limite_bytes, nome_seguro, tipo_anexo};
use super::eventos::{cortar, entrada_ferramenta, eventos, py_dumps_utf8};
use super::*;

fn sandbox(nome: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("hades-panel-chat-{nome}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn panel(d: &Path) -> PanelEnv {
    PanelEnv::from_env(
        Env::empty()
            .with("HADES_DATA", d.to_string_lossy())
            .with("HOME", d.to_string_lossy())
            .with("HADES_ID", "x1"),
    )
    .unwrap()
}

/// Serviços falsos: units vivas fixas, argv lançados guardados, clone e binário apontados para a sandbox.
#[derive(Clone, Default)]
struct Falso {
    vivas: Arc<M<Vec<String>>>,
    lancados: Arc<M<Vec<Vec<String>>>>,
    parados: Arc<M<Vec<String>>>,
    clone: Option<PathBuf>,
    bin: Option<PathBuf>,
    rc: i32,
}

impl Servicos for Falso {
    fn ativos(&self, prefixo: &str) -> Result<Vec<String>, String> {
        Ok(self
            .vivas
            .lock()
            .unwrap()
            .iter()
            .map(|id| format!("{prefixo}{id}"))
            .collect())
    }
    fn rodar(&self, argv: &[String]) -> Result<(i32, String), String> {
        self.lancados.lock().unwrap().push(argv.to_vec());
        Ok((self.rc, "erro falso".into()))
    }
    fn parar(&self, unit: &str) {
        self.parados.lock().unwrap().push(unit.to_owned());
    }
    fn clone_principal(&self, _: &Path) -> Option<PathBuf> {
        self.clone.clone()
    }
    fn which(&self, _: &str) -> Option<PathBuf> {
        self.bin.clone()
    }
}

fn cfg(pares: &[(&str, &str)]) -> HashMap<String, String> {
    pares
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

fn bin_falso(d: &Path) -> PathBuf {
    fs::create_dir_all(d.join("bin")).unwrap();
    let b = d.join("bin/claude");
    fs::write(&b, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&b, fs::Permissions::from_mode(0o755)).unwrap();
    b
}

#[test]
fn py_json_dumps_como_o_python() {
    let v = json!({"a": "ção\u{7f}", "b": [1, 2.5, null, true], "c": {"d": "x\"y\n"}, "e": "😀"});
    assert_eq!(
        py_json_dumps(&v),
        r#"{"a": "\u00e7\u00e3o\u007f", "b": [1, 2.5, null, true], "c": {"d": "x\"y\n"}, "e": "\ud83d\ude00"}"#
    );
    assert_eq!(py_dumps_utf8(&json!({"a": ["ç", 1]})), r#"{"a": ["ç", 1]}"#);
}

#[test]
fn shlex_titulo_e_argv() {
    assert_eq!(shlex_quote("/tmp/a.jsonl"), "/tmp/a.jsonl");
    assert_eq!(shlex_quote("a b'c"), "'a b'\"'\"'c'");
    assert_eq!(shlex_quote(""), "''");
    assert_eq!(titulo_de("  oi\n  mundo "), "oi mundo");
    let longo = "x".repeat(70);
    assert_eq!(titulo_de(&longo).chars().count(), 60);
    assert!(titulo_de(&longo).ends_with('…'));
    assert_eq!(
        argv_claude("claude", "opus", "high", Some("abc")),
        [
            "claude",
            "-p",
            "--output-format",
            "stream-json",
            "--verbose",
            "--include-partial-messages",
            "--permission-mode",
            "auto",
            "--model",
            "claude-opus-5-5",
            "--effort",
            "high",
            "--resume",
            "abc"
        ]
    );
    assert_eq!(
        argv_interativo("/b/claude", None),
        ["/b/claude", "--permission-mode", "auto"]
    );
    let l = argv_lancamento(
        "hds-chat-abcd0123",
        Path::new("/repo"),
        Path::new("/d/a.in"),
        Path::new("/d/a.jsonl"),
        &[("HOME".into(), "/h".into())],
        &["claude".into(), "-p".into()],
    );
    assert_eq!(
        &l[..5],
        [
            "systemd-run",
            "--user",
            "--quiet",
            "--collect",
            "--unit=hds-chat-abcd0123"
        ]
    );
    assert!(l.contains(&"StandardInput=file:/d/a.in".to_owned()));
    assert!(l.contains(&"HOME=/h".to_owned()));
    let i = l.iter().position(|a| a == "-c").unwrap();
    assert_eq!(
        l[i + 1],
        r#""$@"; rc=$?; printf '{"type":"hds_end","rc":%s}\n' "$rc" >> /d/a.jsonl; exit $rc"#
    );
    assert_eq!(&l[i + 2..], ["hds-chat", "claude", "-p"]);
}

#[test]
fn units_e_clone() {
    let s = "hds-chat-aa.service loaded active running x\nlixo\nhds-chat-bb.scope a b\n";
    assert_eq!(units_listadas(s), ["hds-chat-aa"]);
    assert_eq!(
        clone_de_porcelain("worktree /r/main\nHEAD x\n\nworktree /r/wt\n"),
        Some(PathBuf::from("/r/main"))
    );
}

#[test]
fn eventos_do_stream() {
    assert_eq!(
        eventos(
            r#"{"type":"hds_user","text":"oi","remote":false,"ts":1.5}"#,
            false
        ),
        [json!({"t": "user", "text": "oi", "remote": false, "ts": 1.5})]
    );
    assert_eq!(
        eventos(r#"{"type":"hds_end","rc":null,"stopped":true}"#, false),
        [json!({"t": "end", "rc": null, "stopped": true})]
    );
    assert_eq!(
        eventos(
            r#"{"type":"system","subtype":"init","model":"m","session_id":"s"}"#,
            false
        )[0]["t"],
        "init"
    );
    assert_eq!(
        eventos(
            r#"{"type":"system","subtype":"hook_response","output":" aviso "}"#,
            false
        ),
        [json!({"t": "warn", "text": "aviso"})]
    );
    let delta = r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"ab"}}}"#;
    assert!(eventos(delta, false).is_empty());
    assert_eq!(eventos(delta, true), [json!({"t": "delta", "text": "ab"})]);
    let a = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"olá"},{"type":"tool_use","id":"t1","name":"Grep","input":{"pattern":"x","path":"/src"}}]}}"#;
    let ev = eventos(a, false);
    assert_eq!(ev[0], json!({"t": "text", "text": "olá", "sub": false}));
    assert_eq!(ev[1]["input"], "x · /src");
    let u = r#"{"type":"user","parent_tool_use_id":"p","message":{"content":[{"type":"tool_result","tool_use_id":"t1","is_error":true,"content":[{"type":"text","text":"\u001b[31mpermission denied"}]}]}}"#;
    let ev = eventos(u, false);
    assert_eq!(ev[0]["text"], "permission denied");
    assert_eq!(ev[0]["denied"], true);
    assert_eq!(ev[0]["sub"], true);
    let r = r#"{"type":"result","is_error":false,"subtype":"success","total_cost_usd":0.01,"duration_ms":900,"num_turns":2,"usage":{"input_tokens":3,"output_tokens":4},"permission_denials":[{"tool_name":"Bash","tool_input":{"command":"rm -rf"}}]}"#;
    let ev = &eventos(r, false)[0];
    assert_eq!(ev["ok"], true);
    assert_eq!(
        ev["tokens"],
        json!({"input": 3, "output": 4, "cacheRead": 0, "cacheWrite": 0})
    );
    assert_eq!(ev["denials"], json!([{"tool": "Bash", "input": "rm -rf"}]));
    assert_eq!(ev["text"], Value::Null);
    assert_eq!(
        eventos("  quebrou\r ", false),
        [json!({"t": "stderr", "text": "quebrou"})]
    );
    assert!(eventos("[]", false).is_empty());
}

#[test]
fn corta_e_resume_entrada() {
    assert_eq!(cortar(&json!("abcdef"), 3), "abc… (+3 caracteres)");
    assert_eq!(entrada_ferramenta(&json!({"command": "ls"})), "ls");
    assert_eq!(entrada_ferramenta(&json!({"z": 1})), r#"{"z": 1}"#);
    assert_eq!(entrada_ferramenta(&json!([])), "");
}

#[test]
fn anexos_nome_tipo_e_limite() {
    assert_eq!(
        nome_seguro("../a/b/Relatório final.md"),
        ("Relato_rio_final.md".into(), "md".into())
    );
    assert_eq!(nome_seguro("..."), ("arquivo".into(), String::new()));
    assert_eq!(nome_seguro("a..b.PNG").1, "png");
    assert_eq!(tipo_anexo("png", b"\x89PNG...."), Ok("imagem"));
    assert!(tipo_anexo("png", b"nada").is_err());
    assert_eq!(tipo_anexo("md", b"# oi"), Ok("texto"));
    assert!(tipo_anexo("md", b"a\0b").is_err());
    assert!(tipo_anexo("exe", b"MZ").is_err());
    assert_eq!(limite_bytes(None), 5 * 1024 * 1024);
    assert_eq!(limite_bytes(Some("2")), 2 * 1024 * 1024);
    assert_eq!(limite_bytes(Some("0")), 5 * 1024 * 1024);
    assert!(id_valido("abcd0123"));
    assert!(!id_valido("ABCD0123"));
}

#[test]
fn anexos_guarda_e_resolve() {
    let d = sandbox("anexos");
    let ax = Anexos::new(&d);
    let src = d.join("nota.txt");
    fs::write(&src, "olá").unwrap();
    let g = ax.guardar("abcd0123", &src, 1024, "beef").unwrap();
    assert_eq!(g.arquivo, "beef-nota.txt");
    assert_eq!(g.tipo, "texto");
    assert!(ax.existe("abcd0123"));
    assert_eq!(
        ax.resolver("abcd0123", std::slice::from_ref(&g.arquivo))
            .unwrap()
            .len(),
        1
    );
    assert!(ax.resolver("abcd0123", &["../x".into()]).is_err());
    assert_eq!(
        ax.guardar("abcd0123", &src, 1, "beef").unwrap_err().codigo,
        "attach_too_large"
    );
    ax.remover("abcd0123");
    assert!(!ax.existe("abcd0123"));
}

#[test]
fn envia_reconcilia_le_e_apaga() {
    let d = sandbox("envio");
    let e = panel(&d);
    let falso = Falso {
        clone: Some(d.clone()),
        bin: Some(bin_falso(&d)),
        ..Falso::default()
    };
    let desligado = Chat::com(&e, Box::new(falso.clone()), cfg(&[]));
    assert_eq!(
        desligado
            .enviar(None, "oi", None, &[])
            .unwrap_err()
            .mensagem,
        DESLIGADO
    );
    let c = Chat::com(
        &e,
        Box::new(falso.clone()),
        cfg(&[("HADES_CHAT", "1"), ("HADES_MODEL_CHAT", "sonnet")]),
    );
    assert_eq!(
        c.enviar(None, "  ", None, &[]).unwrap_err().mensagem,
        "mensagem vazia"
    );
    let sid = c.enviar(None, "Olá, Claude", None, &[]).unwrap();
    assert!(id_valido(&sid));
    let lancado = falso.lancados.lock().unwrap()[0].clone();
    assert_eq!(lancado[4], format!("--unit=hds_x1-chat-{sid}"));
    assert!(lancado.contains(&"claude-sonnet-5-5".to_owned()));
    assert!(lancado.contains(&"HADES_ID=x1".to_owned()));
    let reg = fs::read_to_string(d.join("claude/sessions.json")).unwrap();
    assert!(reg.starts_with(&format!(
        "{{\"{sid}\": {{\"id\": \"{sid}\", \"title\": \"Ol\\u00e1, Claude\""
    )));
    assert_eq!(
        fs::read_to_string(d.join(format!("claude/{sid}.in"))).unwrap(),
        "Olá, Claude"
    );

    // o claude responde: init, texto e resultado; o wrapper grava o fim
    let out = d.join(format!("claude/{sid}.jsonl"));
    let mut f = fs::OpenOptions::new().append(true).open(&out).unwrap();
    let sess = "0123abcd-0123-0123-0123-0123456789ab";
    writeln!(
        f,
        r#"{{"type":"system","subtype":"init","model":"claude-sonnet-5-5","session_id":"{sess}"}}"#
    )
    .unwrap();
    writeln!(f, r#"{{"type":"stream_event","event":{{"type":"content_block_delta","delta":{{"type":"text_delta","text":"O"}}}}}}"#).unwrap();
    writeln!(
        f,
        r#"{{"type":"assistant","message":{{"content":[{{"type":"text","text":"Oi!"}}]}}}}"#
    )
    .unwrap();
    writeln!(f, r#"{{"type":"result","is_error":false,"total_cost_usd":0.25,"usage":{{"input_tokens":10,"output_tokens":2}}}}"#).unwrap();
    writeln!(f, r#"{{"type":"hds_end","rc":0}}"#).unwrap();
    drop(f);

    let ov = c.overview();
    assert_eq!(ov["enabled"], true);
    assert_eq!(ov["max"], 2);
    let s = &ov["sessions"][0];
    assert_eq!(s["claudeSession"], sess);
    assert_eq!(s["cost"], 0.25);
    assert_eq!(s["turns"], 1);
    assert_eq!(s["tokens"]["input"], 10);
    assert_eq!(s["running"], false);

    // o fluxo: sem unit viva lê tudo e acaba; deltas só a partir do último hds_user
    assert_eq!(c.abrir(&sid), Some(None));
    let p = c.passo(&sid, 0, None);
    assert!(!p.fim);
    let ultimo = c.passo(&sid, p.offset, None);
    assert!(ultimo.fim && ultimo.eventos.is_empty());
    assert_eq!(ultimo.offset, p.offset);
    let tipos: Vec<_> = p
        .eventos
        .iter()
        .map(|(_, e)| e["t"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(tipos, ["user", "init", "text", "result", "end"]);
    assert_eq!(p.offset, fs::metadata(&out).unwrap().len());
    let (evs, _) = c.ler_eventos(&sid, 0, Some(0));
    assert!(evs.iter().any(|(_, e)| e["t"] == "delta"));
    assert_eq!(c.ultimo_usuario(&sid), Some(0));

    // segunda mensagem retoma a sessão do Claude Code
    c.enviar(Some(&sid), "de novo", None, &[]).unwrap();
    let l2 = falso.lancados.lock().unwrap()[1].clone();
    assert!(l2.windows(2).any(|w| w == ["--resume", sess]));

    // unit viva: ocupado; parar fecha o turno que ficou aberto
    falso.vivas.lock().unwrap().push(sid.clone());
    let erro = c.enviar(Some(&sid), "mais", None, &[]).unwrap_err();
    assert!(erro.ocupado);
    assert!(c.apagar(&sid).unwrap_err().ocupado);
    falso.vivas.lock().unwrap().clear();
    c.parar(&sid).unwrap();
    assert_eq!(
        falso.parados.lock().unwrap()[0],
        format!("hds_x1-chat-{sid}")
    );
    let fim = fs::read_to_string(&out).unwrap();
    assert!(
        fim.trim_end()
            .ends_with(r#"{"type":"hds_end","rc":null,"stopped":true}"#)
    );

    c.apagar(&sid).unwrap();
    assert!(!out.exists());
    assert!(c.carregar().is_empty());
    assert_eq!(c.abrir(&sid), None);
}

#[test]
fn rascunho_com_anexo_vira_conversa() {
    let d = sandbox("rascunho");
    let e = panel(&d);
    let falso = Falso {
        clone: Some(d.clone()),
        bin: Some(bin_falso(&d)),
        ..Falso::default()
    };
    let c = Chat::com(&e, Box::new(falso.clone()), cfg(&[("HADES_CHAT", "1")]));
    let src = d.join("log.txt");
    fs::write(&src, "linha").unwrap();
    let a = c.anexar(None, &src).unwrap();
    assert_eq!(a["draft"], true);
    let rascunho = a["id"].as_str().unwrap().to_owned();
    let arquivo = a["file"].as_str().unwrap().to_owned();
    let sid = c.enviar(None, "veja", Some(&rascunho), &[arquivo]).unwrap();
    assert_eq!(sid, rascunho);
    let entrada = fs::read_to_string(d.join(format!("claude/{sid}.in"))).unwrap();
    assert!(entrada.starts_with("veja\n\nArquivos anexados (leia pelo caminho):\n- /"));
    assert_eq!(
        c.enviar(None, "outra", Some(&rascunho), &[])
            .unwrap_err()
            .mensagem,
        "rascunho já virou conversa"
    );
    assert_eq!(
        c.anexar(Some("ffffffff"), &src).unwrap_err().codigo,
        "attach_unknown_session"
    );
}

#[test]
fn lancamento_que_falha_desfaz_a_conversa_nova() {
    let d = sandbox("falha");
    let e = panel(&d);
    let falso = Falso {
        clone: Some(d.clone()),
        bin: Some(bin_falso(&d)),
        rc: 1,
        ..Falso::default()
    };
    let c = Chat::com(&e, Box::new(falso), cfg(&[("HADES_CHAT", "1")]));
    let erro = c.enviar(None, "oi", None, &[]).unwrap_err();
    assert_eq!(erro.mensagem, "systemd-run falhou: erro falso");
    assert!(c.carregar().is_empty());
}

#[test]
fn terminal_retoma_no_clone() {
    let d = sandbox("terminal");
    let e = panel(&d);
    let b = bin_falso(&d);
    let falso = Falso {
        clone: Some(d.clone()),
        bin: Some(b.clone()),
        ..Falso::default()
    };
    let c = Chat::com(&e, Box::new(falso), cfg(&[]));
    let (argv, pasta) = c.terminal(Some("abc-1")).unwrap();
    assert_eq!(argv.last().unwrap(), "abc-1");
    assert_eq!(pasta, d);
    assert_eq!(c.terminal(Some("a b")).unwrap().0.len(), 3);
}
