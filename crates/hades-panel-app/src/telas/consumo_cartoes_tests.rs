use moirai_core::consumo::{
    BaldeDeSessoes, DiaFixo, Espalhamento, GrupoDeTurnos, GrupoFixo, Partes, PisoFixo,
};
use serde_json::json;

use super::*;

#[test]
fn estimado_com_faixa_e_selo() {
    let e = EstimadoReal::from_value(&json!({
        "warnPct": 120, "askPct": 150,
        "plans": [
            {"registry": "acme", "path": "/x/plano.md", "approved": false, "units": [
                {"unit": "api", "estimate": {"unit": "api", "costP25": 1.0, "costMedian": 2.0, "costP75": 4.0, "confidence": "baixa", "basis": "", "sample": 3},
                 "real": {"costUsd": 5.5, "state": "working", "phase": "impl"}, "pct": 137.5, "level": "warn"},
                {"unit": "web"}
            ]},
            {"registry": "_skill", "path": "/y.md", "approved": true, "units": []}
        ]
    }));
    let (desc, planos) = estimado(&e).unwrap();
    assert!(desc.contains("Avisa acima de 120% do p75"));
    assert_eq!(planos.len(), 1);
    let p = &planos[0];
    assert_eq!(p.arquivo, "plano.md");
    assert!(p.alterado);
    let api = &p.linhas[0];
    assert_eq!(api.estimado, "US$ 1,00 – US$ 4,00");
    assert_eq!(api.real, "US$ 5,50");
    assert_eq!(api.pct, "137%");
    assert_eq!(api.selo, Some(("passou do p75", Tom::Aviso)));
    assert!(api.trabalhando);
    assert_eq!(
        api.detalhe.as_deref(),
        Some("trabalhando · impl · confiança baixa")
    );
    assert!(api.faixa.is_some());
    let web = &p.linhas[1];
    assert_eq!(
        (web.estimado.as_str(), web.real.as_str(), web.pct.as_str()),
        ("—", "—", "—")
    );
    assert_eq!(web.selo, None);
    assert!(estimado(&EstimadoReal::from_value(&json!({"plans": []}))).is_none());
}

#[test]
fn acompanhamento_e_reaproveitamento() {
    let a = Acompanhamento {
        follow: GrupoDeTurnos {
            turns: 3000,
            ctx_avg: 80_000,
            cost: 12.4,
        },
        decision: GrupoDeTurnos {
            turns: 1000,
            ctx_avg: 90_000,
            cost: 30.0,
        },
    };
    let (resumo, linhas) = acompanhamento(&a, 7);
    assert_eq!(resumo, "4.000 turnos em 7 dias");
    assert_eq!(
        linhas[0],
        ["Acompanhamento", "3.000", "75%", "80k", "US$ 12"]
    );
    let r = Reaproveitamento {
        reused: BaldeDeSessoes {
            units: 2,
            sessions: 3,
            turns: 40,
            cost: 5.0,
        },
        fresh: BaldeDeSessoes {
            units: 1,
            sessions: 1,
            turns: 1200,
            cost: 1500.0,
        },
    };
    let l = reaproveitamento(&r);
    assert_eq!(l[1], ["Novas", "1", "1", "1.200", "US$ 1.500"]);
}

#[test]
fn contexto_fixo_em_numeros_dias_e_grupos() {
    let e = |s, m, p| Espalhamento {
        sessions: s,
        median: m,
        p90: p,
    };
    let f = ContextoFixo {
        spread: e(12, 40_000.0, 60_000.0),
        by_day: vec![
            DiaFixo {
                day: "2026-12-20".into(),
                spread: e(5, 20_000.0, 30_000.0),
            },
            DiaFixo {
                day: "2026-12-21".into(),
                spread: e(7, 40_000.0, 50_000.0),
            },
        ],
        groups: vec![GrupoFixo {
            repo: "acme/api".into(),
            role: "impl".into(),
            model: "opus".into(),
            spread: e(4, 30_000.0, 45_000.0),
            parts: Some(Partes {
                claude_md: Some(2048),
                ..Partes::default()
            }),
        }],
        floor: PisoFixo {
            sessions: 12,
            turns: 900,
            floor_cost: 10.0,
            cost: 40.0,
            share: Some(25.0),
        },
    };
    let v = fixo(&f, 7);
    assert_eq!(v.resumo, "12 sessões em 7 dias");
    assert_eq!(v.numeros[2].1, "25,0%");
    assert_eq!(v.numeros[2].2.as_deref(), Some("US$ 10 de US$ 40"));
    assert_eq!(v.dias[0], ("20/12".into(), "20k".into(), 0.5));
    assert_eq!(v.grupos[0].meta, "Implementação · opus · 4 sessões");
    assert_eq!(
        v.grupos[0].partes.as_deref(),
        Some("CLAUDE.md (cadeia) 2,0 KB (estimativa por tamanho)")
    );
    assert!(v.metodo.starts_with("Contexto fixo × custo: "));
}

#[test]
fn rtk_disponivel_ou_some() {
    assert_eq!(rtk(&json!({"available": false})), None);
    let v = rtk(&json!({"available": true, "count": 2, "more": 1, "shown": [
        {"dir": "/a", "state": "alterado", "command": "cd /a && rtk trust"},
        {"dir": "/b", "state": "nao-confiado", "command": "cd /b && rtk trust"}
    ]}))
    .unwrap();
    assert_eq!(v.resumo, "2 worktrees sem confiança");
    assert_eq!(v.linhas[0].1, "filtro mudou depois de confiado");
    assert!(v.mais.unwrap().starts_with("+1 outras"));
    assert_eq!(
        rtk(&json!({"available": true, "count": 0})).unwrap().resumo,
        "todas as worktrees confiadas"
    );
}
