use serde_json::json;

use super::*;

#[test]
fn numeros_no_formato_do_web() {
    assert_eq!(usd(1.5), "US$ 1,50");
    assert_eq!(tok(950.0), "950");
    assert_eq!(tok(12_400.0), "12k");
    assert_eq!(tok(1_250_000.0), "1,2M");
    assert_eq!(tok(15_000_000.0), "15M");
    assert_eq!(dur(5.0), "5 s");
    assert_eq!(dur(125.0), "2 min 5 s");
    assert_eq!(dur(3720.0), "1 h 2 min");
}

#[test]
fn resultado_por_estado_e_veredito() {
    assert_eq!(
        Resultado::de(&json!({"state": "falhou", "error": "sem token"})),
        Resultado::Falhou(Some("sem token".into()))
    );
    assert_eq!(
        Resultado::de(&json!({"state": "interrompido"})),
        Resultado::Interrompida
    );
    assert_eq!(
        Resultado::de(
            &json!({"state": "ok", "verdict": "red", "blocking": 2, "important": 1, "inline": 3})
        ),
        Resultado::Veredito {
            rotulo: "Bloqueia",
            tom: Tom::Ruim,
            contagens: Some("2 bloqueantes · 1 importante · 3 in-line".into()),
        }
    );
    assert_eq!(
        Resultado::de(&json!({"state": "ok"})),
        Resultado::Veredito {
            rotulo: "Concluída, sem veredito",
            tom: Tom::Parado,
            contagens: None
        }
    );
}

#[test]
fn publicacao_confirmada_pedida_ou_local() {
    assert_eq!(
        publicacao(&json!({"posted": true, "post": true})).0,
        "comentada no GitHub"
    );
    assert_eq!(
        publicacao(&json!({"post": true, "state": "ok"})),
        ("publicação não confirmada", Some(Tom::Aviso))
    );
    assert_eq!(
        publicacao(&json!({"post": true, "state": "rodando"})).0,
        "publicação pedida"
    );
    assert_eq!(publicacao(&json!({})).0, "só local");
}

#[test]
fn separa_em_curso_do_historico() {
    let reviews = json!({
        "maxParallel": 3,
        "items": [
            {"id": "a", "pr": 10, "state": "rodando", "fase": "fila", "cmd": "review-pr", "model": "opus", "effort": "medium",
             "started": "2026-11-23T10:05:00Z"},
            {"id": "b", "pr": 11, "state": "ok", "verdict": "green", "costUsd": 0.42, "durationMs": 61000,
             "tokens": {"input": 1000, "output": 500}, "report": true, "cmd": "review-agents", "model": "sonnet", "effort": "high"},
        ],
    });
    let r = Revisoes::de(
        &reviews,
        &json!({"active": false, "status": null, "rounds": []}),
    );
    assert_eq!(r.linha, "1 em curso de até 3 em paralelo");
    assert_eq!(r.em_curso[0].fase, "na fila");
    assert_eq!(r.em_curso[0].fio, FioState::Parado);
    assert_eq!(r.em_curso[0].comecou, "23/11 10:05Z");
    assert_eq!(r.em_curso[0].como, "/review-pr · Opus · esforço médio");
    let h = &r.historico[0];
    assert_eq!(h.pr, "#11");
    assert_eq!(h.meta, ["US$ 0,42", "1 min 1 s", "2k tokens"]);
    assert!(h.relatorio);
    assert!(r.loop_.is_none());
}

#[test]
fn loop_ativo_com_rodadas() {
    let l = Loop::de(&json!({
        "active": true,
        "status": {"state": "rodando", "round": 4, "nextAt": "2026-11-23T11:00:00Z", "reason": null},
        "rounds": [{"round": 3, "startedAt": "2026-11-23T10:00:00Z", "outcome": "ok", "reviewed": 2, "skipped": 1, "costUsd": 1.2}],
    }))
    .expect("loop");
    assert_eq!(l.estado, "dormindo");
    assert_eq!(l.tom, Tom::Ok);
    assert_eq!(l.detalhe, "4 rodadas feitas · próxima 23/11 11:00Z");
    assert_eq!(l.rodadas[0].titulo, "Rodada 3 · 23/11 10:00Z");
    assert_eq!(
        l.rodadas[0].resumo,
        "ok · 2 revisadas · 1 pulada · US$ 1,20"
    );
}

#[test]
fn formulario_com_padroes_e_pedido_por_pr() {
    let f = Formulario::de_padroes(&json!({"model": "sonnet", "effort": "high"}));
    assert_eq!(f.cmd, "review-pr");
    assert_eq!(f.como(), "/review-pr · Sonnet · esforço alto");
    assert_eq!(Formulario::de_padroes(&json!(null)).modelo, "opus");
    let mut f = f;
    f.publicar = true;
    assert_eq!(
        f.pedido(42).corpo(),
        json!({"action": "review", "cmd": "review-pr", "model": "sonnet", "effort": "high", "post": true, "pr": "42"})
    );
    assert_eq!(f.rotulo(2), "Revisar 2 PRs e publicar");
    assert_eq!(f.rotulo(0), "Revisar e publicar");
    let (t, d) = f.confirmacao(&[1, 2], Some("1 entram já, 1 fica na fila"));
    assert_eq!(t, "Revisar #1 #2?");
    assert!(d.contains("Agora: 1 entram já, 1 fica na fila."));
    assert!(d.ends_with("in-line e com resumo."));
    assert!(f.dica_cmd().starts_with("Uma sessão"));
}

#[test]
fn lote_dividido_pelo_teto() {
    assert_eq!(dividir_lote(5, 0, 0), None);
    assert_eq!(dividir_lote(5, 3, 1), Some((2, 3)));
    assert_eq!(dividir_lote(1, 3, 5), Some((0, 1)));
    assert_eq!(
        resumo_lote(5, 3, 1).as_deref(),
        Some("2 entram já, 3 ficam na fila")
    );
    assert_eq!(resumo_lote(2, 3, 0), None);
    assert_eq!(
        linha_selecao(&[], 3),
        "Marque as PRs na lista · até 3 em paralelo."
    );
    assert_eq!(linha_selecao(&[7, 9], 0), "#7 #9 · 2 selecionadas");
    assert_eq!(aviso_lote(1, None).0, "1 revisão iniciada");
    assert_eq!(aviso_lote(3, Some("x")).1, "x. Acompanhe em Em curso.");
}

#[test]
fn padrao_e_teto_vem_da_rota() {
    let r = Revisoes::de(
        &json!({"items": [{"id": "a", "pr": 3, "state": "rodando", "job": "j1"}], "maxParallel": 4, "defaults": {"model": "opus", "effort": "low"}}),
        &json!(null),
    );
    assert_eq!(r.max_paralelo, 4);
    assert_eq!(r.padrao.esforco, "low");
    assert_eq!(r.em_curso[0].job.as_deref(), Some("j1"));
}

#[test]
fn estados_do_loop_com_motivo() {
    let l = |active: bool, status: serde_json::Value| {
        Loop::de(&json!({"active": active, "status": status, "rounds": []})).expect("loop")
    };
    let r = l(
        true,
        json!({"state": "rodando", "round": 2, "nextAt": null, "since": "2026-11-23T09:00:00Z", "pid": 41}),
    );
    assert_eq!(
        (r.estado.as_str(), r.detalhe.as_str()),
        ("rodando", "rodada 2 em curso · desde 23/11 09:00Z · pid 41")
    );
    let r = l(
        true,
        json!({"state": "rodando", "round": 1, "nextAt": "2026-11-23T11:00:00Z", "reason": "revisada"}),
    );
    assert_eq!(
        r.detalhe,
        "1 rodada feita · próxima 23/11 11:00Z · última: revisou"
    );
    let r = l(
        true,
        json!({"state": "pausada", "round": 1, "nextAt": "2026-11-23T11:00:00Z", "reason": "pausada"}),
    );
    assert_eq!((r.estado.as_str(), r.tom), ("pausado", Tom::Aviso));
    assert_eq!(
        r.detalhe,
        "pausado pelo limite de uso · tenta de novo 23/11 11:00Z"
    );
    let r = l(
        false,
        json!({"state": "parada", "round": 3, "reason": "ate"}),
    );
    assert_eq!((r.estado.as_str(), r.tom), ("parado", Tom::Parado));
    assert_eq!(r.detalhe, "3 rodadas · passou do horário final");
    let r = l(false, json!({"state": "rodando", "round": 3}));
    assert_eq!(r.detalhe, "interrompido: o processo saiu sem encerrar");
    assert!(!r.ativo);
    assert_eq!(desfecho("sem-mudanca"), "sem mudança");
    assert_eq!(motivo_parada("comando"), Some("parado a pedido"));
}

#[test]
fn detalhes_do_loop_na_pagina() {
    let ativo = json!({"active": true, "status": {"state": "rodando", "round": 1}, "rounds": []});
    let r = Revisoes::de(&json!({}), &ativo).com_detalhes(&json!({
        "args": ["--every", "30m", "--note", "a b"],
        "job": "j1",
        "jobState": "rodando",
        "everyDefault": 45,
    }));
    assert!(r.loop_ativo());
    assert_eq!(
        r.loop_.as_ref().unwrap().iniciado_com.as_deref(),
        Some("hades review --loop --every 30m --note 'a b'")
    );
    assert_eq!(
        r.job_loop,
        Some(JobLoop {
            id: "j1".into(),
            rodando: true,
            falhou: false
        })
    );
    assert_eq!(r.intervalo_padrao, 45);
    let r = Revisoes::de(&json!({}), &json!(null))
        .com_detalhes(&json!({"job": null, "everyDefault": 30}));
    assert!(!r.loop_ativo());
    assert_eq!(r.job_loop, None);
}
