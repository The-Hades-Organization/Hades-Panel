use serde_json::json;

use super::*;

fn exemplo() -> Value {
    json!({
        "name": "projeto-x",
        "panel": {
            "pages": [
                {"id": "dados", "label": "Dados", "icon": "Database", "group": "ambiente", "after": "overview", "script": "dados.js", "desc": "Cargas"},
                {"id": "overview", "label": "Troca o núcleo", "script": "x.js"},
                {"id": "sem-grupo", "icon": "NaoExiste"},
                {"label": "sem id"}
            ],
            "scripts": ["dialogos.js", "dados.js", "../fora.js"],
            "commands": [
                {"label": "Recarregar dados", "group": "Projeto", "icon": "RefreshCw",
                 "action": {"action": "data", "op": "reload", "force": true, "n": 3, "targets": ["a"]},
                 "confirm": {"title": "Recarregar?", "description": "Apaga o cache.", "confirmLabel": "Recarregar", "danger": true}},
                {"label": "Site", "url": "https://exemplo.dev"},
                {"label": "Arquivo", "url": "file:///etc/passwd"},
                {"label": "Ir aos dados", "page": "dados"},
                {"label": "Carregar", "dialog": "data"},
                {"label": "Nada"},
                {"group": "sem rótulo", "page": "x"}
            ],
            "actions": ["data", "bad name", "seed"],
            "routes": [
                {"path": "dados", "fn": "dados"},
                {"path": "dados-hist", "fn": "hist", "method": "get"},
                {"path": "outra", "fn": "outra", "local": true},
                {"path": "gravar", "fn": "gravar", "method": "POST"},
                {"path": "Maiuscula", "fn": "x"},
                {"path": "delete", "fn": "x", "method": "DELETE"}
            ],
            "dialogs": [
                {"id": "data", "title": "Carregar dados", "action": "data", "label": "Carregar",
                 "fields": [
                    {"key": "fonte", "label": "Fonte", "type": "select", "options": ["prod", {"value": "hml", "label": "Homologação"}]},
                    {"key": "dias", "label": "Dias", "type": "number", "default": 7, "required": true},
                    {"key": "limpar", "label": "Limpar antes", "type": "bool", "default": true},
                    {"key": "nota", "type": "text"},
                    {"key": "ruim", "type": "cor"}
                 ]},
                {"id": "sem-acao"}
            ]
        }
    })
}

#[test]
fn le_paginas_comandos_acoes_e_rotas() {
    let m = Manifesto::de(&exemplo());
    assert_eq!(m.nome.as_deref(), Some("projeto-x"));
    assert_eq!(m.paginas.len(), 3);
    assert_eq!(m.paginas[0].icone, IconName::Database);
    assert_eq!(m.paginas[2].icone, IconName::Puzzle);
    assert_eq!(m.paginas[2].grupo, "Projeto");
    assert_eq!(m.paginas[2].rotulo, "sem-grupo");
    assert_eq!(m.acoes, ["data", "seed"]);
    let rotas: Vec<_> = m
        .rotas
        .iter()
        .map(|r| (r.metodo.as_str(), r.caminho.as_str()))
        .collect();
    assert_eq!(
        rotas,
        [
            ("GET", "dados"),
            ("GET", "dados-hist"),
            ("GET", "outra"),
            ("POST", "gravar")
        ]
    );
    assert!(m.rotas[2].local);
    assert_eq!(m.scripts, ["dados.js", "x.js", "dialogos.js"]);
    let destinos: Vec<_> = m.comandos.iter().map(|c| c.rotulo.as_str()).collect();
    assert_eq!(
        destinos,
        ["Recarregar dados", "Site", "Ir aos dados", "Carregar"]
    );
}

#[test]
fn comando_de_acao_vira_pedido_com_confirmacao() {
    let m = Manifesto::de(&exemplo());
    let Destino::Acao(p) = &m.comandos[0].destino else {
        panic!("não é ação");
    };
    assert_eq!(p.id, "data");
    assert_eq!(
        p.args(),
        ["op=reload", "force=true", "n=3", r#"targets=["a"]"#]
    );
    let c = p.confirmacao.as_ref().unwrap();
    assert_eq!(c.titulo, "Recarregar?");
    assert_eq!(c.rotulo, "Recarregar");
    assert!(c.perigo);
    assert_eq!(
        m.comandos[1].destino,
        Destino::Url("https://exemplo.dev".into())
    );
    assert_eq!(m.comandos[2].destino, Destino::Pagina("dados".into()));
    assert_eq!(m.comandos[3].destino, Destino::Dialogo("data".into()));
    assert_eq!(m.comandos[0].icone, IconName::RefreshCw);
}

#[test]
fn pagina_do_nucleo_nao_entra_e_rotas_por_pagina() {
    let m = Manifesto::de(&exemplo());
    let v: Vec<_> = m
        .paginas_validas(&["overview", "loop"])
        .iter()
        .map(|p| p.id.as_str())
        .collect();
    assert_eq!(v, ["dados", "sem-grupo"]);
    let r: Vec<_> = m
        .rotas_da_pagina("dados")
        .iter()
        .map(|r| r.caminho.as_str())
        .collect();
    assert_eq!(r, ["dados", "dados-hist"]);
    let r: Vec<_> = m
        .rotas_da_pagina("sem-grupo")
        .iter()
        .map(|r| r.caminho.as_str())
        .collect();
    assert_eq!(r, ["dados", "dados-hist", "outra"]);
}

#[test]
fn acha_dialogos_no_fonte_dos_scripts() {
    let fonte = r#"
        HadesPanel.registerDialog('data', DataDialog);
        window.HadesPanel.registerDialog( "seed" , Seed);
        registerDialog(`data`, De novo);
        registerDialog('run', X); registerDialog(nome, Y);
    "#;
    assert_eq!(dialogos_registrados(fonte), ["data", "seed"]);
    let m = Manifesto::de(&json!({})).com_fontes([fonte]);
    assert!(m.tem_dialogo("data"));
    assert!(!m.tem_dialogo("run"));
    assert!(m.dialogo("data").is_none());
}

#[test]
fn dialogo_declarado_monta_o_pedido() {
    let m = Manifesto::de(&exemplo());
    assert_eq!(m.dialogos.len(), 1, "diálogo sem ação fica de fora");
    let d = m.dialogo("data").unwrap();
    assert_eq!(d.campos.len(), 4, "tipo desconhecido fica de fora");
    assert_eq!(d.campos[0].padrao_texto(), "prod");
    assert_eq!(d.campos[1].padrao_texto(), "7");
    assert!(d.campos[2].padrao_bool());
    assert_eq!(d.campos[3].rotulo, "nota");
    let ok = pedido_do_dialogo(
        d,
        &[
            ValorCampo::Texto("hml".into()),
            ValorCampo::Texto("1,5".into()),
            ValorCampo::Bool(false),
            ValorCampo::Texto(" ".into()),
        ],
    )
    .unwrap();
    assert_eq!(ok.id, "data");
    assert_eq!(ok.args(), ["fonte=hml", "dias=1.5", "limpar=false"]);
    let falta = [
        ValorCampo::Texto("prod".into()),
        ValorCampo::Texto("".into()),
        ValorCampo::Bool(true),
        ValorCampo::Texto("".into()),
    ];
    assert_eq!(
        pedido_do_dialogo(d, &falta).unwrap_err(),
        "Dias: obrigatório"
    );
    let fora = [
        ValorCampo::Texto("dev".into()),
        ValorCampo::Texto("2".into()),
        ValorCampo::Bool(true),
        ValorCampo::Texto("".into()),
    ];
    assert!(
        pedido_do_dialogo(d, &fora)
            .unwrap_err()
            .contains("fora da lista")
    );
    let num = [
        ValorCampo::Texto("prod".into()),
        ValorCampo::Texto("dois".into()),
        ValorCampo::Bool(true),
        ValorCampo::Texto("".into()),
    ];
    assert_eq!(
        pedido_do_dialogo(d, &num).unwrap_err(),
        "Dias: número inválido"
    );
}

#[test]
fn lancador_generico_le_k_v() {
    let p = args_de_texto("seed", "env=hml limpar=true alvos=[\"a\",\"b\"]").unwrap();
    assert_eq!(p.args(), ["env=hml", "limpar=true", r#"alvos=["a","b"]"#]);
    assert_eq!(
        args_de_texto("seed", "").unwrap().args(),
        Vec::<String>::new()
    );
    assert!(
        args_de_texto("seed", "solto")
            .unwrap_err()
            .contains("solto")
    );
    assert!(args_de_texto("seed", "=v").is_err());
}

#[test]
fn encaixa_paginas_no_trilho() {
    let m = Manifesto::de(&exemplo());
    let g = |t: &str, a: &str, ids: &[&str]| GrupoTrilho {
        titulo: t.into(),
        apelidos: vec![a.into()],
        ids: ids.iter().map(|s| s.to_string()).collect(),
    };
    let nucleo = vec![
        g("Ambiente", "ambiente", &["overview", "code"]),
        g("Loop", "loop", &["loop"]),
        g("Sistema", "sistema", &["config"]),
    ];
    let pags = m.paginas_validas(&["overview", "code", "loop", "config"]);
    let r = encaixar(nucleo, &pags);
    let titulos: Vec<_> = r.iter().map(|g| g.titulo.as_str()).collect();
    assert_eq!(titulos, ["Ambiente", "Loop", "Projeto", "Sistema"]);
    assert_eq!(r[0].ids, ["overview", "dados", "code"]);
    assert_eq!(r[2].ids, ["sem-grupo"]);
    assert_eq!(r[2].apelidos, ["plugin-projeto"]);
}

#[test]
fn vista_dos_dados_da_rota() {
    assert_eq!(vista(&Value::Null), Vista::Vazio);
    assert_eq!(vista(&json!("# Oi")), Vista::Texto("# Oi".into()));
    assert_eq!(vista(&json!([1, "a"])), Vista::Texto("- 1\n- a".into()));
    let t = vista(&json!([{"a": 1, "b": true}, {"b": false, "c": {"x": 1}}]));
    assert_eq!(
        t,
        Vista::Tabela {
            colunas: vec!["a".into(), "b".into(), "c".into()],
            linhas: vec![
                vec!["1".into(), "sim".into(), "—".into()],
                vec!["—".into(), "não".into(), r#"{"x":1}"#.into()],
            ],
        }
    );
    let c = vista(&json!({"total": 3, "itens": [{"id": 1}], "fundo": {"x": {"y": 1}}}));
    let Vista::Campos { pares, blocos } = c else {
        panic!("não é campos");
    };
    assert_eq!(pares, [("total".to_string(), "3".to_string())]);
    assert_eq!(blocos.len(), 2);
    assert!(matches!(blocos[0].1, Vista::Tabela { .. }));
    let Vista::Campos { pares, .. } = &blocos[1].1 else {
        panic!("não é campos");
    };
    assert_eq!(pares[0].1, r#"{"y":1}"#);
}

#[test]
fn resposta_da_rota_pelo_codigo() {
    assert_eq!(resposta_rota("{\"a\":1}\n200").unwrap(), json!({"a": 1}));
    assert_eq!(resposta_rota("texto\n200").unwrap(), json!("texto"));
    assert_eq!(
        resposta_rota("{\"error\":\"rota do plugin desconhecida\"}\n404").unwrap_err(),
        "rota do plugin desconhecida (404)"
    );
    assert_eq!(
        resposta_rota("\n500").unwrap_err(),
        "o painel web respondeu 500"
    );
    assert_eq!(
        resposta_rota("\n000").unwrap_err(),
        "o painel web não respondeu"
    );
}

#[test]
fn validadores() {
    assert!(nome_valido("data"));
    assert!(!nome_valido("1data"));
    assert!(!nome_valido("a b"));
    assert!(rota_valida("dados-hist"));
    assert!(!rota_valida(""));
    assert!(script_valido("a-b_c.js"));
    assert!(!script_valido("../a.js"));
    assert!(!script_valido(".js"));
}
