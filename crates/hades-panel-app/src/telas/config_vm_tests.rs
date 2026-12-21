use hades_panel_core::config::{Change, ImportPlan};
use serde_json::json;

use super::*;

fn estado() -> Value {
    json!({
        "path": "/d/config.env",
        "items": [
            {"key": "A_BOOL", "type": "bool", "group": "Painel", "label": "Liga", "default": "0", "value": "1", "changed": true},
            {"key": "A_ENUM", "type": "enum:x,y", "group": "Painel", "label": "Modo", "default": "x", "value": "x", "changed": false},
            {"key": "B_INT", "type": "int:1:8", "group": "Builds", "label": "Jobs", "default": "2", "value": "2", "changed": false},
            {"key": "B_TOKEN", "type": "secret", "group": "Builds", "label": "", "default": "", "value": "", "changed": false},
        ],
    })
}

fn sem_env(_: &str) -> Option<String> {
    None
}

#[test]
fn controle_pelo_tipo() {
    assert_eq!(Controle::de("bool"), Controle::Switch);
    assert_eq!(
        Controle::de("enum:a,b"),
        Controle::Select(vec!["a".into(), "b".into()])
    );
    assert_eq!(Controle::de("int:1:64"), Controle::Numero(1, 64));
    assert_eq!(Controle::de("int:x"), Controle::Texto);
    assert_eq!(Controle::de("secret"), Controle::Segredo);
    assert_eq!(Controle::de("size"), Controle::Texto);
    assert!(ligado("1") && !ligado("0"));
}

#[test]
fn agrupa_na_ordem_e_diz_a_origem() {
    let env = |k: &str| (k == "B_INT").then(|| "4".to_owned());
    let c = Config::de(&estado(), &env);
    assert_eq!(c.caminho, "/d/config.env");
    let nomes: Vec<&str> = c.grupos.iter().map(|g| g.nome.as_str()).collect();
    assert_eq!(nomes, ["Painel", "Builds"]);
    let i: Vec<&Item> = c.itens().collect();
    assert_eq!(i[0].origem, SettingOrigin::File);
    assert_eq!(i[1].origem, SettingOrigin::Default);
    assert_eq!(
        (i[2].origem, i[2].valor.as_str()),
        (SettingOrigin::Env, "4")
    );
    assert!(!i[2].editavel());
    assert_eq!(i[3].rotulo, "B_TOKEN");
    assert!(!i[3].editavel());
}

#[test]
fn pendentes_so_do_que_mudou_e_e_editavel() {
    let c = Config::de(&estado(), &sem_env);
    let editado = |i: &Item| match i.chave.as_str() {
        "A_BOOL" => Some("1".to_owned()),
        "A_ENUM" => Some("y".to_owned()),
        "B_TOKEN" => Some("segredo".to_owned()),
        _ => None,
    };
    let p = c.pendentes(&editado);
    assert_eq!(p, [("A_ENUM".to_owned(), "y".to_owned())]);
    assert_eq!(texto_plano(&p), "A_ENUM=y\n");
}

#[test]
fn previa_do_plano() {
    let plano = ImportPlan {
        changes: vec![Change {
            key: "A_ENUM".into(),
            label: "Modo".into(),
            group: "Painel".into(),
            apply: "agora".into(),
            old: "x".into(),
            new: "y".into(),
        }],
        apply: vec!["agora".into()],
        ..ImportPlan::default()
    };
    let p = Previa::de(&plano);
    assert_eq!(p.mudancas, ["Modo (A_ENUM): x → y"]);
    assert!(p.pode_gravar());
    let ruim = Previa::de(&ImportPlan {
        invalid: vec![("B_INT".into(), "fora da faixa".into())],
        ..plano
    });
    assert_eq!(ruim.recusas, ["B_INT: fora da faixa"]);
    assert!(!ruim.pode_gravar());
}

#[test]
fn busca_e_filtros_por_grupo() {
    let mut c = Config::de(&estado(), &sem_env);
    let valor = |i: &Item| i.valor.clone();
    let nunca = |_: &Item| false;
    let todos = c.filtrar("", false, &nunca, false, &valor);
    assert_eq!(todos.len(), 2);
    let busca = c.filtrar("painel mod", false, &nunca, false, &valor);
    assert_eq!(busca.len(), 1);
    assert_eq!(busca[0].itens[0].chave, "A_ENUM");
    let alt = c.filtrar("", true, &nunca, false, &valor);
    assert_eq!(alt.len(), 1);
    assert_eq!(alt[0].itens[0].chave, "A_BOOL");
    // o valor editado conta para o "fora do padrão"
    let editado = |i: &Item| {
        if i.chave == "B_INT" {
            "6".into()
        } else {
            i.valor.clone()
        }
    };
    assert_eq!(c.filtrar("", true, &nunca, false, &editado).len(), 2);
    let falta = |i: &Item| i.chave == "B_INT";
    let f = c.filtrar("", false, &falta, true, &valor);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].nome, "Builds");
    assert_eq!(c.alterados(), 1);
    c.fixar(&["A_ENUM".to_owned()]);
    let i = c.itens().find(|i| i.chave == "A_ENUM").unwrap();
    assert!(i.fixada && !i.editavel());
}

#[test]
fn pendentes_de_aplicar_e_nota() {
    let mut e = estado();
    e["items"][2]["apply"] = json!("slice");
    let c = Config::de(&e, &sem_env);
    let p = Pendente::de("slice", &c, &["B_INT".to_owned()]);
    assert_eq!(p.passo, Passo::ConfigApply("slice"));
    assert_eq!(p.botao, Some("Aplicar o teto no slice"));
    assert_eq!(p.itens, "Jobs");
    assert_eq!(Pendente::de("services", &c, &[]).passo, Passo::Servicos);
    assert_eq!(Pendente::de("watch", &c, &[]).botao, Some("Já reiniciei"));
    let o = Pendente::de("plugin-x", &c, &[]);
    assert_eq!(
        (o.passo, o.texto.as_str()),
        (Passo::Outro, "Falta aplicar: plugin-x")
    );
    assert_eq!(nota_aplicar(&[]), "Nenhum valor mudou.");
    assert_eq!(
        nota_aplicar(&["next".into(), "hooks".into()]),
        "Nada a aplicar: já vale ou vale na próxima execução."
    );
    assert_eq!(
        nota_aplicar(&["panel".into()]),
        "Falta aplicar: veja o cartão no topo."
    );
}

#[test]
fn herdado_assinatura_e_export() {
    assert_eq!(
        herdado(
            &json!({ "ok": true, "model": "opus", "effort": "high", "heirs": ["subagentes", "chat"] })
        ),
        "Padrão herdado do settings.json: opus · esforço high — herdam: subagentes, chat. A Hades só mostra; quem muda é você."
    );
    assert!(
        herdado(&json!({ "ok": false, "reason": "JSON inválido" }))
            .contains("não consegui ler o settings.json (JSON inválido)")
    );
    assert_eq!(
        assinatura(&json!({ "subscribe": "https://ntfy.sh/x" })),
        Ok("https://ntfy.sh/x".into())
    );
    assert_eq!(
        assinatura(&json!({ "topic": null, "hasTopic": true })),
        Err("O tópico só aparece no painel local.")
    );
    assert_eq!(
        assinatura(&json!({})),
        Err("O tópico nasce ao ligar o canal do celular e salvar.")
    );
    assert_eq!(
        nome_export("2026-12-21T10:00:00Z"),
        "hades-config-2026-12-21.env"
    );
}

#[test]
fn previa_de_importar_com_iguais_e_pares() {
    let p = ImportPlan {
        changes: vec![Change {
            key: "B_INT".into(),
            label: "Jobs".into(),
            group: "Builds".into(),
            apply: "slice".into(),
            old: "2".into(),
            new: "4".into(),
        }],
        same: vec!["A_BOOL".into()],
        unknown: vec!["X".into()],
        ..Default::default()
    };
    let v = Previa::de(&p);
    assert_eq!(v.pares, [("B_INT".to_owned(), "4".to_owned())]);
    assert_eq!(
        v.resumo_importar(),
        "1 mudança, 1 já com o mesmo valor. Nada gravado ainda."
    );
    assert!(!v.pode_gravar());
}
