use serde_json::json;

use super::*;

#[test]
fn ciclo_primario_conforme_o_estado() {
    let (ordem, p) = botoes_ciclo(&json!({"overall": "stopped", "paused": false}));
    assert_eq!(p, Some(Ciclo::Subir));
    assert_eq!(ordem, [Ciclo::Subir, Ciclo::Atualizar, Ciclo::Pausa(false)]);
    let (ordem, p) = botoes_ciclo(&json!({"overall": "stopped", "paused": true}));
    assert_eq!(p, Some(Ciclo::Pausa(true)));
    assert_eq!(ordem[0].rotulo(), "Retomar");
    assert_eq!(botoes_ciclo(&json!({"overall": "running"})).1, None);
    assert_eq!(pedido_pausa(true).op_atual(), Some("resume"));
    assert!(pedido_pausa(false).confirmacao.as_ref().unwrap().perigo);
}

#[test]
fn ocupado_por_job_exclusivo_ou_processo() {
    let j = [json!({"state": "rodando", "exclusive": true})];
    assert!(ocupado(&json!({}), &j));
    assert!(!ocupado(&json!({}), &[json!({"state": "rodando"})]));
    assert!(ocupado(&json!({"skillProcs": [{"pid": 1}]}), &[]));
}

#[test]
fn agora_vivos_gates_herdr_e_feitos() {
    let snap = json!({
        "gates": [{"label": "api", "state": "running", "runningFor": 120}, {"label": "web", "state": "queued", "age": 30}],
        "herdr": {"working": 2}
    });
    let jobs = [
        json!({"id": "a", "action": "update", "title": "Atualizar", "state": "rodando", "started": 900}),
        json!({"id": "b", "action": "doctor", "title": "Diagnóstico", "state": "falhou", "rc": 2, "started": 100, "ended": 200}),
        json!({"id": "c", "action": "clean", "title": "Limpar", "state": "ok", "started": 100, "ended": 990}),
    ];
    let (resumo, l) = agora(&snap, &jobs, 1000.0);
    assert_eq!(resumo, "3 rodando · 1 falhou · 1 na fila");
    assert_eq!(l.len(), 6);
    assert_eq!(l[0].tipo, "Atualização");
    assert_eq!(l[0].quando, "2 min");
    assert_eq!(l[1].pagina, Some("queue"));
    assert_eq!(l[3].pagina, Some("herdr"));
    assert_eq!(l[4].quem, "falhou · saída 2");
    assert_eq!(l[4].job.as_deref(), Some("b"));
    assert_eq!(l[5].quando, "agora");
    assert_eq!(agora(&json!({}), &[], 0.0).0, "nada rodando");
}

#[test]
fn enderecos_e_atencao() {
    let snap = json!({
        "overall": "running",
        "plugin": {"endpoints": [
            {"name": "front", "label": "Front", "url": "http://localhost:3000"},
            {"name": "api", "url": "http://localhost:8080"},
            {"name": "docs", "url": "http://localhost:9000"}
        ]},
        "endpoints": {"front": 200, "api": 502},
        "extras": {"tunnel": {"state": "inactive"}},
        "services": [
            {"name": "ms-auth", "enabled": true, "state": "failed", "logs": {"errors": 3}},
            {"name": "ms-x", "enabled": true, "state": "active", "logs": {"errors": 1}}
        ],
        "slice": {"used": 9.0e9, "max": 1.0e10},
        "versionCheck": {"update": true, "remote": "1.2", "local": "1.1", "command": "hades update"}
    });
    let e = enderecos(&snap);
    assert_eq!(e.len(), 4);
    assert_eq!((e[0].nome.as_str(), e[0].tom), ("Front", Tom::Ok));
    assert_eq!(e[1].tom, Tom::Ruim);
    assert!(e[2].fora);
    assert_eq!(e[3].nome, "Túnel público");
    assert_eq!(resumo_enderecos(&snap, &e), "1 de 2 respondendo");
    let a = atencao(&snap, &e);
    let textos: Vec<&str> = a.iter().map(|i| i.texto.as_str()).collect();
    assert_eq!(
        textos,
        [
            "ms-auth caiu",
            "Memória em 90% do teto de 9,3 GB",
            "4 erros nos logs em 15 min",
            "api não responde",
            "Versão 1.2 disponível; você está na 1.1"
        ]
    );
    assert_eq!(a[1].tom, Tom::Ruim);
    assert_eq!(a[2].quando.as_deref(), Some("auth, x"));
    assert_eq!(a[4].copiar.as_deref(), Some("hades update"));
    let parado = json!({"overall": "stopped", "extras": {}});
    assert_eq!(
        resumo_enderecos(&parado, &enderecos(&parado)),
        "Hades parado"
    );
}

#[test]
fn diagnostico_ordena_ruins_primeiro() {
    assert_eq!(diagnostico(&json!({}), 0.0).resumo, "ainda não rodou");
    let d = diagnostico(
        &json!({"time": 900, "quick": true, "summary": {"ok": 1, "warn": 1, "error": 0}, "items": [
            {"level": "ok", "group": "infra", "msg": "docker"},
            {"level": "warn", "group": "repo", "msg": "sujo", "fix": "git stash"}
        ]}),
        1000.0,
    );
    assert_eq!(
        d.resumo,
        "1 ok · 1 aviso · há 2 min · rápido (sem checagens lentas)"
    );
    assert_eq!(d.tom, Tom::Aviso);
    assert_eq!(d.itens[0].fix.as_deref(), Some("git stash"));
}

#[test]
fn disco_e_previa() {
    let d = disco(&json!({"cats": [
        {"id": "logs", "label": "Logs", "bytes": 2.0e9, "reclaim": 1048576.0, "mode": "seguro"},
        {"id": "images", "label": "Imagens", "bytes": 4.0e9, "reclaim": 1.0e9, "mode": "confirma"},
        {"id": "wt", "label": "Worktrees", "bytes": 1024.0, "reclaim": 0, "mode": "info"}
    ], "timer": {"state": "ativo", "last": "ontem"}}));
    assert_eq!(d.resumo, "1 MB a liberar");
    assert_eq!(d.categorias[0].fracao, 0.5);
    assert!(d.categorias[1].apagar);
    assert_eq!(d.categorias[1].libera.1, Tom::Aviso);
    assert_eq!(d.categorias[2].libera.0, "só informa");
    assert!(
        d.rodape
            .ends_with("Limpeza automática: ligada · última ontem")
    );
    // sem categoria a soma é -0.0: o rodapé não mostra "-0 B"
    assert!(
        disco(&json!({"cats": []}))
            .rodape
            .starts_with("0 B no total")
    );
    assert_eq!(previa(""), "(nada a tirar)");
    assert_eq!(previa("a\t\tb\n"), "a  b");
    let muitas = (0..20)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(previa(&muitas).ends_with("… e mais 6 linha(s)"));
    assert!(confirmacao_limpeza("yes", &d.categorias[1], 0.0).perigo);
}

#[test]
fn tunel_e_espera() {
    let t = tunel(
        &json!({"config": {"HADES_TUNNEL_PORT": "3000"}, "unitPrefix": "hx", "extras": {"tunnel": {"state": "active"}}, "tunnelUrl": "https://x.dev"}),
    );
    assert!(t.ativo);
    assert_eq!(t.unidade, "hx-devtunnel");
    assert_eq!(t.descricao, "Expõe só o front (:3000) pelo devtunnel.");
    assert!(
        pedido_tunel("start", Some("3000"))
            .confirmacao
            .unwrap()
            .detalhe
            .unwrap()
            .contains(":3000")
    );
    assert!(pedido_tunel("url", None).confirmacao.is_none());
    assert_eq!(
        espera(&json!({"herdr": {"blocked": 2}})).unwrap().1,
        "2 agentes pedem resposta."
    );
    assert_eq!(espera(&json!({})), None);
    assert_eq!(sem_esquema("https://a.b/c"), "a.b/c");
}

#[test]
fn subir_so_muda_o_que_o_dono_mudou() {
    let mut s = Subir::de(
        &json!({"config": {"HADES_RUN_TUNNEL": "1", "HADES_TUNNEL_PORT": "3000"}}),
        &[],
    );
    assert!(s.tunel);
    assert!(
        s.dica_tunel
            .ends_with("em :3000. Padrão nas Configurações: ligado")
    );
    assert!(s.flags().is_empty());
    assert_eq!(s.linha(), "$ run-hades");
    s.tunel = false;
    s.recompilar = true;
    s.prs = anexar_prs("4937 @me", &[4937, 5000]);
    assert_eq!(s.linha(), "$ run-hades 4937 @me 5000 --no-tunnel --rebuild");
    let c = s.pedido().corpo();
    assert_eq!(c["prs"], json!("4937 @me 5000"));
    assert_eq!(c["flags"], json!(["--no-tunnel", "--rebuild"]));
    assert_eq!(pedido_atualizar(true).corpo()["all"], json!(true));
}

#[test]
fn subir_com_os_passos_do_plugin() {
    let m = crate::plugin_vm::Manifesto::de(&json!({"panel": {"runFlags": [
        {"key": "seed", "label": "Popular dados", "hint": "Roda o seed", "config": "HADES_RUN_SEED"},
        {"key": "mocks"},
        {"key": "tunnel", "label": "repetido do núcleo"},
        {"key": "Inválida"},
    ]}}));
    assert_eq!(
        m.run_flags
            .iter()
            .map(|f| f.chave.as_str())
            .collect::<Vec<_>>(),
        ["seed", "mocks"]
    );
    let mut s = Subir::de(&json!({"config": {"HADES_RUN_SEED": "0"}}), &m.run_flags);
    assert!(!s.passos[0].ligado);
    assert_eq!(
        s.passos[0].dica,
        "Roda o seed. Padrão nas Configurações: desligado"
    );
    assert!(s.passos[1].ligado);
    assert_eq!(s.passos[1].rotulo, "mocks");
    assert!(s.flags().is_empty());
    s.passos[0].ligado = true;
    s.passos[1].ligado = false;
    s.recompilar = true;
    assert_eq!(s.flags(), ["--seed", "--no-mocks", "--rebuild"]);
}
