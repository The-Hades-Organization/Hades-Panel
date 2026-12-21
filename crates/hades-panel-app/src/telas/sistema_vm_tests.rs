use serde_json::json;

use super::*;

#[test]
fn qualidade_pacotes_conflitos_e_grupos_com_os_botoes() {
    let v = json!({
        "rules": [
            { "id": "t1", "group": "testes", "state": "on", "effSeverity": "bloqueante", "text": "Teste por atômica", "chosen": true },
            { "id": "l1", "group": "linguagem", "state": "off", "effSeverity": "alta", "tags": ["ts"] },
            { "id": "x1", "group": "extra", "state": "on", "effSeverity": "" }
        ],
        "packs": [{ "id": "rust", "title": "Rust", "state": "partial", "on": 1, "total": 2, "missing": ["z"], "rules": ["t1"] }],
        "conflicts": [{ "id": "t1", "kind": "pede menos", "detail": "o projeto desliga" }],
        "project": "attlas",
        "groups": ["linguagem", "framework", "testes"]
    });
    let l = qualidade(&v);
    assert_eq!(
        l.linha,
        "2 de 3 regras ligadas · 1 bloqueante · 1 mudada por você · projeto attlas · 1 conflito"
    );
    let titulos: Vec<_> = l.grupos.iter().map(|g| g.titulo.as_str()).collect();
    assert_eq!(
        titulos,
        [
            "Pacotes",
            "Conflitos com o projeto",
            "Linguagem",
            "Testes",
            "extra"
        ]
    );
    let pk = &l.grupos[0].linhas[0];
    assert_eq!(pk.detalhe, "1 de 2 ligadas · 1 fora do catálogo");
    assert_eq!(pk.selo, Some(("parcial".into(), Tom::Aviso)));
    let i = pk.interruptor.as_ref().unwrap();
    assert!(!i.ligado);
    assert_eq!(
        i.para(true).efeito,
        Efeito::Qualidade(Qualidade::Pacote(true, "rust".into()))
    );
    assert_eq!(l.grupos[1].linhas[0].detalhe, "o projeto desliga.");
    let ling = &l.grupos[2];
    assert_eq!(ling.meta, "0 de 1 ligadas");
    assert_eq!(
        ling.botoes[1].efeito,
        Efeito::Qualidade(Qualidade::Grupo(false, "linguagem".into()))
    );
    assert_eq!(ling.linhas[0].titulo, "l1");
    assert_eq!(ling.linhas[0].detalhe, "ts");
    assert_eq!(ling.linhas[0].selo, Some(("alta".into(), Tom::Aviso)));
    assert_eq!(
        ling.linhas[0]
            .interruptor
            .as_ref()
            .unwrap()
            .para(true)
            .efeito,
        Efeito::Qualidade(Qualidade::Regras(true, vec!["l1".into()]))
    );
    assert_eq!(l.grupos[3].linhas[0].titulo, "t1 — Teste por atômica");
    assert_eq!(
        l.grupos[3].linhas[0].selo,
        Some(("bloqueante".into(), Tom::Ruim))
    );
    assert_eq!(
        l.grupos[4].linhas[0].selo,
        Some(("média".into(), Tom::Parado))
    );
    let efeitos: Vec<_> = l.botoes.iter().map(|b| b.efeito.clone()).collect();
    assert_eq!(
        efeitos,
        [
            Efeito::Qualidade(Qualidade::Todas(true)),
            Efeito::Qualidade(Qualidade::Todas(false)),
            Efeito::Qualidade(Qualidade::Padrao(vec![])),
        ]
    );
    assert!(l.botoes[1].confirmacao.as_ref().unwrap().perigo);
}

#[test]
fn busca_filtra_linhas_sem_acento_e_tira_grupo_vazio() {
    let v = json!({
        "rules": [
            { "id": "t1", "group": "testes", "state": "on", "text": "Teste por atômica" },
            { "id": "l1", "group": "linguagem", "state": "off", "text": "Sem any" }
        ],
        "groups": ["linguagem", "testes"]
    });
    let l = qualidade(&v);
    let f = l.filtrada("ATOMICA");
    assert_eq!(f.total(), 1);
    assert_eq!(f.grupos[0].titulo, "Testes");
    assert_eq!(l.filtrada("  ").total(), 2);
    assert_eq!(l.filtrada("linguagem").total(), 1);
    assert_eq!(l.filtrada("nada aqui").total(), 0);
}

#[test]
fn extensoes_resume_e_monta_o_detalhe() {
    let v = json!({ "version": 1, "extensions": [
        { "name": "herdr", "description": "Multiplexador", "capabilities": ["canvas.terminal"], "enabled": true,
          "installed": true, "path": "/bin/herdr", "version": "0.9.5", "minVersion": "0.9.0", "problems": [],
          "install": "Instale o herdr.", "configKeys": ["HADES_HERDR_BIN"], "enableKey": "HADES_EXT_HERDR" },
        { "name": "mark", "description": "Voz", "capabilities": ["voice", "outra"], "enabled": true,
          "installed": true, "path": "/bin/mark", "version": "0.1.0", "minVersion": "0.2.0",
          "problems": [{ "code": "ext.version-below-min", "field": "version.min", "message": "versão 0.1.0 abaixo da mínima 0.2.0" }],
          "install": "Instale o Mark.", "configKeys": [], "enableKey": "HADES_EXT_MARK" },
        { "name": "cardinal", "description": "Diagramas", "capabilities": [], "enabled": false,
          "installed": false, "path": null, "version": null, "minVersion": null, "problems": [],
          "install": "Compile.", "configKeys": ["HADES_CARDINAL_BIN", "HADES_CARDINAL_WEB"], "enableKey": "HADES_EXT_CARDINAL" }
    ]});
    let valores = valores_config(&json!({ "items": [
        { "key": "HADES_HERDR_BIN", "value": "herdr" },
        { "key": "HADES_CARDINAL_WEB", "value": "" }
    ]}));
    let l = extensoes(&v, &valores);
    assert_eq!(
        l.linha,
        "2 de 3 ligadas · 1 com problema · ferramentas externas, não plugins"
    );
    let h = &l.grupos[0].linhas;
    assert_eq!(h[0].titulo, "herdr — Multiplexador");
    assert_eq!(h[0].detalhe, "versão 0.9.5 (mínima 0.9.0) · /bin/herdr");
    assert_eq!(h[0].selo, Some(("Ligada · instalada".into(), Tom::Ok)));
    assert_eq!(
        h[1].selo,
        Some(("Ligada · com problema".into(), Tom::Aviso))
    );
    assert_eq!(
        h[2].selo,
        Some(("Desligada · não instalada".into(), Tom::Parado))
    );
    assert_eq!(h[2].detalhe, "versão desconhecida (sem versão mínima)");
    let i = h[2].interruptor.as_ref().unwrap();
    assert!(!i.ligado);
    assert_eq!(
        i.para(true).efeito,
        Efeito::Extensao {
            ligar: true,
            nome: "cardinal".into()
        }
    );
    assert!(
        h[0].interruptor
            .as_ref()
            .unwrap()
            .desligar
            .confirmacao
            .is_some()
    );
    assert_eq!(h[0].copiar.as_deref(), Some("Instale o herdr."));
    let Some(Abrir::Texto(t)) = &h[0].abre else {
        panic!("herdr abre o detalhe")
    };
    assert!(t.contains("**Capacidades:** terminal no canvas"));
    assert!(t.contains("- `HADES_HERDR_BIN` = `herdr`"));
    let Some(Abrir::Texto(t)) = &h[1].abre else {
        panic!("mark abre o detalhe")
    };
    assert!(t.contains("voz · outra"));
    assert!(t.contains("- versão 0.1.0 abaixo da mínima 0.2.0 `ext.version-below-min`"));
    assert!(t.contains("Sem chaves próprias."));
    let Some(Abrir::Texto(t)) = &h[2].abre else {
        panic!("cardinal abre o detalhe")
    };
    assert!(t.contains("**Capacidades:** nenhuma"));
    assert!(t.contains("- `HADES_CARDINAL_BIN` = (sem valor)"));
    assert!(t.contains("- `HADES_CARDINAL_WEB` = (vazio)"));
}

#[test]
fn extensoes_vazia_sem_grupo() {
    let l = extensoes(&json!({ "version": 1, "extensions": [] }), &json!(null));
    assert_eq!(
        l.linha,
        "0 de 0 ligadas · ferramentas externas, não plugins"
    );
    assert!(l.grupos.is_empty());
}
