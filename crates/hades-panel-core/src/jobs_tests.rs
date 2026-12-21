use serde_json::json;

use super::*;
use crate::teste_vivo::{Falso, panel, sandbox, write};

fn meta(id: &str, titulo: &str) -> String {
    format!(
        r#"{{"id":"{id}","action":"status","title":"{titulo}","cmd":"echo","exclusive":false,"started":1}}"#
    )
}

#[test]
fn lista_do_mais_novo_com_estado_pelo_rc_e_pela_unit() {
    let h = sandbox("jobs-lista");
    let dir = h.join("data/logs/panel-jobs");
    write(
        &dir.join("20261221-100000-aaaa.json"),
        &meta("20261221-100000-aaaa", "ok"),
    );
    write(&dir.join("20261221-100000-aaaa.rc"), "0\n");
    write(
        &dir.join("20261221-110000-bbbb.json"),
        &meta("20261221-110000-bbbb", "falhou"),
    );
    write(&dir.join("20261221-110000-bbbb.rc"), "127");
    write(
        &dir.join("20261221-120000-cccc.json"),
        &meta("20261221-120000-cccc", "rodando"),
    );
    write(&dir.join("20261221-120000-cccc.phase"), "fetch\n");
    write(
        &dir.join("20261221-130000-dddd.json"),
        &meta("20261221-130000-dddd", "parado"),
    );
    write(&dir.join("20261221-130000-dddd.phase"), "fetch");
    write(&dir.join("20261221-140000-eeee.json"), "{");
    let env = panel(&h);
    let vivo = Falso {
        ativas: vec![format!("{}-20261221-120000-cccc", unidade(&env))],
        ..Falso::default()
    };
    let l = listar(&env, &vivo, LISTA_PADRAO);
    let titulos: Vec<&str> = l.iter().map(|j| j["title"].as_str().unwrap()).collect();
    assert_eq!(titulos, ["parado", "rodando", "falhou", "ok"]);
    assert_eq!(l[0]["state"], json!("interrompido"));
    assert!(l[0].get("fase").is_none());
    assert_eq!(l[1]["state"], json!("rodando"));
    assert_eq!(l[1]["fase"], json!("fetch"));
    assert_eq!(l[2]["state"], json!("falhou"));
    assert_eq!(l[2]["rc"], json!(127));
    assert!(l[2]["ended"].as_f64().is_some());
    assert_eq!(l[3]["state"], json!("ok"));
    assert_eq!(l[3]["rc"], json!(0));
    assert_eq!(
        listar(&env, &vivo, 2).len(),
        1,
        "o ilegível conta no teto, como no TS"
    );
}

#[test]
fn rc_que_nao_e_numero_fica_texto() {
    let h = sandbox("jobs-rc-texto");
    let dir = h.join("data/logs/panel-jobs");
    write(&dir.join("j1.json"), &meta("j1", "x"));
    write(&dir.join("j1.rc"), "sinal");
    let env = panel(&h);
    let j = job(&env, &Falso::default(), "j1").expect("job");
    assert_eq!(
        (j["state"].clone(), j["rc"].clone()),
        (json!("falhou"), json!("sinal"))
    );
    assert_eq!(job(&env, &Falso::default(), "j2"), None);
    assert_eq!(job(&env, &Falso::default(), "../j1"), None);
}

#[test]
fn parar_valida_o_id_e_para_a_unit_do_job() {
    let h = sandbox("jobs-parar");
    let env = PanelEnv::from_env(
        hades_core::Env::empty()
            .with("HOME", h.to_string_lossy())
            .with("HADES_DATA", h.join("data").to_string_lossy())
            .with("HADES_JOB_UNIT", "hds-x-pjob"),
    )
    .unwrap();
    let vivo = Falso::default();
    parar(&env, &vivo, "20261221-120000-cccc").expect("para");
    assert_eq!(
        vivo.paradas.borrow().as_slice(),
        ["hds-x-pjob-20261221-120000-cccc"]
    );
    let e = parar(&env, &vivo, "a;b").expect_err("id inválido");
    assert_eq!(e.message, "job inválido");
    assert!(parar(&env, &vivo, "").is_err());
    assert_eq!(vivo.paradas.borrow().len(), 1);
}
