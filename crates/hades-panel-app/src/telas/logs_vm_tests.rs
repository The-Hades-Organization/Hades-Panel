use serde_json::json;

use super::*;

fn amostra() -> Value {
    json!({
        "unitPrefix": "hds_x",
        "services": [
            { "name": "web", "enabled": true, "state": "active", "ready": false, "logs": { "errors": 3 } },
            { "name": "api", "enabled": true, "state": "active", "ready": true, "logs": { "errors": 0 } },
            { "name": "old", "enabled": false, "state": "inactive", "logs": {} },
            { "name": "job", "enabled": true, "state": "failed", "logs": {} }
        ],
        "containers": [
            { "name": "hades-db-1", "service": "db", "state": "running" },
            { "name": "hades-mq-1", "service": "mq", "state": "exited" },
            { "name": "hades-x-1", "service": "x", "state": "ausente" }
        ],
        "plugin": { "logUnits": ["hds_x-panel", "app-worker"] }
    })
}

#[test]
fn categorias_da_amostra_e_dos_arquivos() {
    let l = Logs::de(&amostra(), &json!(["api.log", "build.log", "migrate.log"]));
    let rot = |v: &[Item]| v.iter().map(|i| i.rotulo.clone()).collect::<Vec<_>>();
    assert_eq!(rot(&l.svc), ["api", "job", "web", "old"]);
    assert_eq!(l.svc[0].ponto, Some((Tom::Ok, "ativo")));
    assert_eq!(l.svc[2].ponto, Some((Tom::Aviso, "subindo")));
    assert_eq!(l.svc[2].erros, 3);
    assert!(l.svc[3].desligado);
    assert_eq!(rot(&l.build), ["build.log", "migrate.log"]);
    assert_eq!(l.build[0].src, "file:build.log");
    assert_eq!(
        rot(&l.unit),
        ["hds_x-panel", "hds_x-devtunnel", "app-worker"]
    );
    assert_eq!(rot(&l.docker), ["db", "mq"]);
    assert_eq!(l.docker[0].src, "docker:hades-db-1");
    assert_eq!(l.docker[1].ponto, Some((Tom::Parado, "parado")));
    assert_eq!(l.doc.len(), 5);
    assert_eq!(l.containers.len(), 3);
}

#[test]
fn categoria_vazia_cai_na_primeira_com_itens() {
    let l = Logs::de(&json!({}), &json!([]));
    assert_eq!(l.categoria(Categoria::Svc), Categoria::Unit);
    assert_eq!(l.categoria(Categoria::Doc), Categoria::Doc);
}

#[test]
fn filtro_e_fonte_atual() {
    let l = Logs::de(&amostra(), &json!([]));
    let f = l.filtrados(Categoria::Svc, "W");
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].src, "svc:web");
    assert_eq!(
        atual(Some("svc:web"), Categoria::Svc, &l.svc).as_deref(),
        Some("svc:web")
    );
    // fonte de outra categoria: a primeira da lista
    assert_eq!(
        atual(Some("doc:STATUS.md"), Categoria::Svc, &l.svc).as_deref(),
        Some("svc:api")
    );
    assert_eq!(atual(None, Categoria::Build, &l.build), None);
    assert_eq!(Categoria::de_fonte("file:x.log"), Some(Categoria::Build));
    assert_eq!(Categoria::de_fonte("x"), None);
}

#[test]
fn servico_parado_pede_para_subir_so_se_ligado() {
    let a = amostra();
    assert_eq!(parado(&a, "svc:api"), None);
    assert_eq!(
        parado(&a, "svc:job"),
        Some(("job está parado.".into(), Some("job".into())))
    );
    assert_eq!(
        parado(&a, "svc:old"),
        Some(("old está parado e desligado.".into(), None))
    );
    assert_eq!(parado(&a, "file:x.log"), None);
}
