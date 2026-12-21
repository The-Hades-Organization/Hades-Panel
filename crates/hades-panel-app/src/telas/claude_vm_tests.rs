use serde_json::json;

use super::*;

#[test]
fn visao_da_lista() {
    let v = Visao::de(&json!({
        "enabled": true, "max": 3, "active": 1, "model": "claude-opus-5-5", "effort": "high", "clone": "repo",
        "sessions": [
            {"id": "aa", "title": "Oi", "updated": 10.0, "remote": false, "cost": 0.004, "running": true, "claudeSession": "s1"},
            {"id": "bb", "title": null, "updated": null, "cost": 0, "running": false, "claudeSession": null}
        ]
    }));
    assert!(v.ligado);
    assert_eq!(v.max, 3);
    assert_eq!(v.respondendo(), 1);
    assert_eq!(v.como(), "Opus 5.5 · esforço alto · auto mode");
    assert_eq!(v.sessao("bb").unwrap().titulo, "(sem título)");
    assert_eq!(v.sessao("aa").unwrap().sessao_claude.as_deref(), Some("s1"));
    assert_eq!(Visao::de(&json!({})).como(), "auto mode");
}

#[test]
fn formatos() {
    assert_eq!(rotulo_modelo("claude-sonnet-5-5"), "Sonnet 5.5");
    assert_eq!(rotulo_modelo("gpt"), "gpt");
    assert_eq!(usd4(Some(0.004)), "US$ 0,0040");
    assert_eq!(usd4(Some(1.5)), "US$ 1,50");
    assert_eq!(usd4(None), "—");
    assert_eq!(ntok(12_345.0), "12k");
    assert_eq!(ntok(1_234.0), "1,2k");
    assert_eq!(ntok(12.0), "12");
    let t = Tokens {
        entrada: 10.0,
        saida: 2.0,
        cache_leitura: 1000.0,
        cache_escrita: 0.0,
    };
    assert_eq!(linha_tokens(&t), "10 entrada · 2 saída · 1,0k cache");
    assert_eq!(ha(Some(100.0), 120.0), "agora");
    assert_eq!(ha(Some(0.0), 600.0), "há 10 min");
    assert_eq!(kb(10), "1 KB");
    assert_eq!(kb(2 * 1_048_576), "2,0 MB");
}

#[test]
fn redutor_do_turno_completo() {
    let mut c = Conversa::default();
    for e in [
        json!({"t": "user", "text": "oi", "remote": false}),
        json!({"t": "delta", "text": "Ol"}),
        json!({"t": "delta", "text": "á"}),
    ] {
        c.aplicar(&e);
    }
    assert!(c.rodando);
    assert_eq!(c.ao_vivo, "Olá");
    c.aplicar(&json!({"t": "text", "text": "Olá!", "sub": false}));
    c.aplicar(&json!({"t": "tool", "id": "t1", "name": "Bash", "input": "ls", "sub": false}));
    c.aplicar(&json!({"t": "tool_result", "id": "t1", "text": "x", "error": true, "denied": true}));
    c.aplicar(&json!({"t": "text", "text": "Pronto.", "sub": false}));
    c.aplicar(&json!({"t": "result", "ok": true, "cost": 0.5, "tokens": {"input": 1, "output": 2}, "ms": 2000, "denials": [{"tool": "Bash", "input": "rm"}]}));
    c.aplicar(&json!({"t": "end", "rc": 0, "stopped": false}));
    assert!(!c.rodando);
    assert_eq!(c.itens.len(), 5);
    let Item::Ferramenta { resultado, .. } = &c.itens[2] else {
        panic!("ferramenta");
    };
    assert_eq!(Item::estado_ferramenta(resultado.as_ref()), "recusada");
    let Item::Resultado(r) = &c.itens[4] else {
        panic!("resultado");
    };
    assert_eq!(r.linha(), "US$ 0,50 · 1 entrada · 2 saída · 2 s");
    assert_eq!(r.recusas, [("Bash".to_owned(), "rm".to_owned())]);
    assert_eq!(c.texto_do_turno(4), "Olá!\n\nPronto.");
    c.aplicar(&json!({"t": "reset"}));
    assert_eq!(c, Conversa::default());
}

#[test]
fn redutor_interrompido_guarda_o_texto() {
    let mut c = Conversa::default();
    c.aplicar(&json!({"t": "user", "text": "oi"}));
    c.aplicar(&json!({"t": "delta", "text": "meio"}));
    c.aplicar(&json!({"t": "end", "rc": null, "stopped": true}));
    assert_eq!(
        c.itens[1],
        Item::Assistente {
            texto: "meio".into(),
            sub: false
        }
    );
    assert_eq!(
        c.itens[2],
        Item::Fim {
            rc: None,
            parada: true
        }
    );
    assert_eq!(Item::texto_fim(None, true), "Resposta interrompida.");
    assert!(Item::texto_fim(Some(1), false).contains("saída 1"));
    let r = Resultado {
        ok: false,
        subtipo: Some("error_max_turns".into()),
        custo: None,
        tokens: None,
        ms: None,
        recusas: vec![],
        texto: None,
    };
    assert_eq!(r.erro(), "Erro na resposta (teto de turnos).");
}

#[test]
fn anexo_da_resposta() {
    let (a, id, rascunho) = Anexo::de(
        &json!({"id": "abcd0123", "draft": true, "file": "beef-a.md", "name": "a.md", "bytes": 3}),
    );
    assert_eq!(a.arquivo, "beef-a.md");
    assert_eq!(id, "abcd0123");
    assert!(rascunho);
}
