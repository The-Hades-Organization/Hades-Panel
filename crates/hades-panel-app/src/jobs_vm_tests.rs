use std::collections::HashMap;

use serde_json::json;

use super::*;

fn job(id: &str, state: &str) -> JobVm {
    JobVm::de(&json!({
        "id": id, "title": format!("T {id}"), "cmd": "bash update.sh\nmais", "state": state,
        "started": 1000.0, "exclusive": true
    }))
}

#[test]
fn le_o_json_do_core() {
    let j = JobVm::de(&json!({
        "id": "j1", "title": "Atualizar", "cmd": "bash update.sh\nmais", "state": "falhou",
        "rc": 2, "started": 100.0, "ended": 160.0, "exclusive": false, "cwd": "/d"
    }));
    assert_eq!(j.comando, "bash update.sh");
    assert_eq!(j.rc.as_deref(), Some("2"));
    assert_eq!(j.cwd.as_deref(), Some("/d"));
    assert_eq!(j.selo(), "Falhou · saída 2");
    assert_eq!(j.tom(), Tom::Ruim);
    assert_eq!(j.meta(10_000.0), "Falhou · 1 min");
    assert_eq!(j.linha(10_000.0), "falhou · saída 2 · levou 1 min");
}

#[test]
fn rodando_mede_ate_agora_e_mostra_a_fase() {
    let mut j = job("j1", "rodando");
    j.fase = Some("fetch".into());
    assert_eq!(j.duracao(1030.0), "30 s");
    assert_eq!(
        j.linha(1030.0),
        "fase fetch · rodando há 30 s · exclusiva (bloqueia outras ações do ciclo)"
    );
    assert_eq!(intervalo(true), Duration::from_secs(1));
    assert_eq!(intervalo(false), Duration::from_secs(4));
    assert_eq!(estado("qualquer"), ("Interrompida", Tom::Parado));
}

#[test]
fn resumo_conta_rodando_e_falhas_da_ultima_hora() {
    let mut velho = job("a", "falhou");
    velho.fim = Some(0.0);
    let mut novo = job("b", "falhou");
    novo.fim = Some(4000.0);
    let jobs = vec![job("c", "rodando"), novo, velho];
    assert_eq!(
        resumo(&jobs, 5000.0, "hds-pjob"),
        "1 rodando · 1 falhou na última hora · 3 no histórico · units hds-pjob-* continuam se o painel reiniciar"
    );
    assert_eq!(
        resumo(&[], 0.0, "u"),
        "nada rodando · 0 no histórico · units u-* continuam se o painel reiniciar"
    );
}

#[test]
fn terminados_so_quem_rodava() {
    let mut antes = HashMap::new();
    assert!(terminados(&mut antes, &[job("a", "rodando"), job("b", "ok")]).is_empty());
    let mut f = job("a", "falhou");
    f.rc = Some("1".into());
    let t = terminados(&mut antes, &[f, job("b", "ok")]);
    assert_eq!(
        t,
        [Terminou {
            id: "a".into(),
            tom: Tom::Ruim,
            titulo: "Falhou (saída 1)".into(),
            detalhe: "T a".into()
        }]
    );
    assert!(terminados(&mut antes, &[job("a", "falhou")]).is_empty());
    antes.insert("c".into(), "rodando".into());
    let t = terminados(&mut antes, &[job("c", "interrompido")]);
    assert_eq!(
        (t[0].tom, t[0].titulo.as_str()),
        (Tom::Aviso, "Interrompida")
    );
}
