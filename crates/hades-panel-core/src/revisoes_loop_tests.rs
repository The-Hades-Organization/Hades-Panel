use serde_json::json;

use super::*;
use crate::teste_vivo::{Falso, panel, sandbox, write};

fn args(s: &str) -> Vec<String> {
    s.split_whitespace().map(str::to_owned).collect()
}

fn erro(s: &str) -> String {
    analisar(&args(s), 30).unwrap_err().to_string()
}

/// A tabela de `parseLoopArgs`: o que passa e o que o CLI recusa, com a mesma mensagem.
#[test]
fn analisar_espelha_parse_loop_args() {
    let o = analisar(&[], 30).unwrap();
    assert_eq!(o.every_ms, 30 * 60_000);
    assert!(o.post && !o.deep && !o.dry_run && o.author.is_none() && o.prs.is_empty());
    assert_eq!(analisar(&[], 45).unwrap().every_ms, 45 * 60_000);

    let o = analisar(
        &args("--loop --every 2h --author fulano-1 --max 3 --deep --until 18:30 --rounds 5 --drafts --skip-reviewed --terminals --no-post --note diario --wt /tmp/x --dry-run"),
        30,
    )
    .unwrap();
    assert_eq!(
        o,
        OpcoesLoop {
            every_ms: 2 * 3_600_000,
            author: Some("fulano-1".into()),
            prs: vec![],
            max: Some(3),
            deep: true,
            until: Some("18:30".into()),
            rounds: Some(5),
            post: false,
            dry_run: true,
            note: Some("diario".into()),
            wt: Some("/tmp/x".into()),
            drafts: true,
            skip_reviewed: true,
            terminals: true,
        }
    );
    // --pr repetível e sem repetição; a forma --flag=valor; o último valor vence
    let o = analisar(&args("--pr 12 --pr=7 --pr 12 --every 1d --every=1m"), 30).unwrap();
    assert_eq!(o.prs, [12, 7]);
    assert_eq!(o.every_ms, 60_000);
    assert_eq!(
        analisar(&args("--until 2026-11-04T18:00:00Z"), 30)
            .unwrap()
            .until
            .as_deref(),
        Some("2026-11-04T18:00:00Z")
    );
    assert!(analisar(&args("--until 2026-11-04T18:00:00-03:00"), 30).is_ok());
    assert!(analisar(&args("--every 24h --rounds 1440 --max 10000000"), 30).is_ok());

    let casos = [
        (
            "--author a --pr 1",
            "--author e --pr não se combinam: o escopo é um ou outro",
        ),
        ("--author -x", "--author: '-x' não é um login do GitHub"),
        ("--author a_b", "--author: 'a_b' não é um login do GitHub"),
        ("--every", "--every: faltou o valor"),
        ("--every --deep", "--every: faltou o valor"),
        ("--note=--x", "--note: faltou o valor"),
        (
            "--every 30s",
            "--every: '30s' não é uma duração (use 30m, 2h, 1d)",
        ),
        ("--every 0m", "--every: '0m' fora de 1m..24h"),
        ("--every 25h", "--every: '25h' fora de 1m..24h"),
        ("--every 2d", "--every: '2d' fora de 1m..24h"),
        ("--max 0", "--max: '0' fora de 1..10000000"),
        ("--max 10000001", "--max: '10000001' fora de 1..10000000"),
        ("--max -1", "--max: '-1' fora de 1..10000000"),
        ("--max 1.5", "--max: '1.5' fora de 1..10000000"),
        ("--rounds 1441", "--rounds: '1441' fora de 1..1440"),
        ("--pr abc", "--pr: 'abc' fora de 1..10000000"),
        (
            "--until 25:00",
            "--until: '25:00' precisa de HH:MM ou de um instante ISO com fuso (Z ou ±hh:mm)",
        ),
        (
            "--until 2026-11-04T18:00:00",
            "--until: '2026-11-04T18:00:00' precisa de HH:MM ou de um instante ISO com fuso (Z ou ±hh:mm)",
        ),
        (
            "--until 2026-13-04T18:00:00Z",
            "--until: '2026-13-04T18:00:00Z' não é uma data válida",
        ),
        ("--post", "argumento desconhecido: --post"),
        ("12", "argumento desconhecido: 12"),
    ];
    for (entrada, esperado) in casos {
        assert_eq!(erro(entrada), esperado, "{entrada}");
    }
    // a ordem do CLI: --pr inválida antes do conflito de escopo; escopo antes do --every
    assert_eq!(erro("--author a --pr x"), "--pr: 'x' fora de 1..10000000");
    assert_eq!(
        erro("--every 1s --author a --pr 1"),
        "--author e --pr não se combinam: o escopo é um ou outro"
    );
}

#[test]
fn args_do_processo_depois_do_loop() {
    let cmd = b"/usr/bin/bun\0/h/cli.ts\0review\0--loop\0--every\x0030m\0--wt\0/w\0";
    assert_eq!(
        args_do_processo(cmd),
        Some(vec![
            "--every".into(),
            "30m".into(),
            "--wt".into(),
            "/w".into()
        ])
    );
    assert_eq!(
        args_do_processo(b"bun\0cli.ts\0review\0--loop\0"),
        Some(vec![])
    );
    assert_eq!(args_do_processo(b"bun\0cli.ts\0review\0--pr\x001\0"), None);
    assert_eq!(args_do_processo(b"bash\0--loop\0"), None);
}

#[test]
fn titulo_do_job() {
    let o = analisar(&args("--author fulano --every 2h --no-post"), 30).unwrap();
    assert_eq!(
        titulo(&o),
        "Loop de revisão · PRs de fulano · a cada 2 h · sem publicar"
    );
    let o = analisar(&args("--pr 3 --pr 4"), 30).unwrap();
    assert_eq!(titulo(&o), "Loop de revisão · #3 #4 · a cada 30 min");
    let o = analisar(&[], 90).unwrap();
    assert_eq!(
        titulo(&o),
        "Loop de revisão · PRs pedidas a mim · a cada 90 min"
    );
}

#[test]
fn detalhes_com_o_job_mais_novo_do_loop() {
    let h = sandbox("rev-loop-det");
    let jobs = h.join("data/logs/panel-jobs");
    write(
        &jobs.join("20261101-100000-aaaa.json"),
        r#"{"id":"20261101-100000-aaaa","action":"review-loop","title":"t"}"#,
    );
    write(&jobs.join("20261101-100000-aaaa.rc"), "2");
    write(
        &jobs.join("20261102-100000-bbbb.json"),
        r#"{"id":"20261102-100000-bbbb","action":"review","title":"t"}"#,
    );
    let env = panel(&h);
    let v = detalhes(&env, &Falso::default());
    assert_eq!(v["job"], json!("20261101-100000-aaaa"));
    assert_eq!(v["jobState"], json!("falhou"));
    assert_eq!(v["args"], Value::Null);
    assert_eq!(v["everyDefault"], json!(30));
}

#[test]
fn iniciar_recusa_simulacao_argumento_invalido_e_segundo_loop() {
    let h = sandbox("rev-loop-ini");
    let env = panel(&h);
    let vivo = Falso {
        remote: Some("git@github.com:acme/demo.git".into()),
        ..Falso::default()
    };
    assert_eq!(
        iniciar(&env, &vivo, &args("--dry-run"))
            .unwrap_err()
            .message,
        "--dry-run roda em primeiro plano, não num job"
    );
    assert_eq!(
        iniciar(&env, &vivo, &args("--every 0m"))
            .unwrap_err()
            .message,
        "--every: '0m' fora de 1m..24h"
    );
    let dir = h.join("work/acme__demo/review-loop");
    std::fs::create_dir_all(&dir).unwrap();
    let _vivo_lock = hades_core::lock::try_lock(&dir.join("loop.flock"))
        .unwrap()
        .expect("lock livre");
    assert_eq!(
        iniciar(&env, &vivo, &[]).unwrap_err().message,
        "já existe um loop de revisão rodando neste repositório"
    );
    let ativo = crate::revisoes::reviews_loop(&env, &vivo);
    assert_eq!(ativo["active"], json!(true));
}

#[test]
fn args_do_status_so_lista_de_textos() {
    assert_eq!(
        args_do_status(Some(&json!(["--every", "1h"]))),
        Some(vec!["--every".to_owned(), "1h".to_owned()])
    );
    assert_eq!(args_do_status(Some(&json!(["--max", 3]))), None);
    assert_eq!(args_do_status(Some(&json!("--every 1h"))), None);
    assert_eq!(args_do_status(None), None);
}
