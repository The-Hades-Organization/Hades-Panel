use serde_json::json;

use super::*;

fn retrato_exemplo() -> Value {
    json!({
        "workspaces": [{"workspace_id": "w1", "label": "api"}, {"workspace_id": "w2"}],
        "tabs": [{"tab_id": "t1", "workspace_id": "w1", "label": "main"}],
        "panes": [
            {"pane_id": "1:p1", "tab_id": "t1", "agent": "claude"},
            {"pane_id": "1:p2", "tab_id": "t1"}
        ],
        "agents": [{"pane_id": "1:p1", "name": "rev", "agent_status": "working"}]
    })
}

#[test]
fn teclas_da_lista_fechada() {
    assert_eq!(tecla_herdr("Ctrl+C").as_deref(), Some("C-c"));
    assert_eq!(tecla_herdr("Ctrl+D").as_deref(), Some("ctrl+d"));
    assert_eq!(tecla_herdr("Shift+Tab").as_deref(), Some("shift+tab"));
    assert_eq!(tecla_herdr("Enter").as_deref(), Some("Enter"));
    assert_eq!(tecla_herdr("Home"), None);
    assert_eq!(tecla_herdr("Ctrl+1"), None);
    assert!(TECLAS_TELA.iter().all(|k| tecla_herdr(k).is_some()));
}

#[test]
fn argv_omite_a_sessao_default() {
    let a = vec!["api".to_owned(), "snapshot".to_owned()];
    assert_eq!(
        argv("herdr", Some("default"), &a),
        ["herdr", "api", "snapshot"]
    );
    assert_eq!(
        argv("herdr", Some("x"), &a),
        ["herdr", "--session", "x", "api", "snapshot"]
    );
    assert_eq!(argv("/b/herdr", None, &a)[0], "/b/herdr");
}

#[test]
fn erro_do_herdr_no_json() {
    assert_eq!(
        mensagem_de_erro(r#"{"error":{"message":"sem pane"}}"#).as_deref(),
        Some("sem pane")
    );
    assert_eq!(mensagem_de_erro("texto"), None);
}

#[test]
fn ids_validos() {
    assert!(pane_ok("1:p2"));
    assert!(!pane_ok("1:2"));
    assert!(!pane_ok("../x"));
    assert!(sessao_ok("default"));
    assert!(!sessao_ok("-x"));
}

#[test]
fn acoes_viram_argv() {
    assert_eq!(
        argv_acao(&Acao::Prompt("-oi".into()), "1:p1", true).unwrap(),
        ["agent", "prompt", "1:p1", " -oi"]
    );
    assert!(argv_acao(&Acao::Prompt("oi".into()), "1:p1", false).is_err());
    assert_eq!(
        argv_acao(&Acao::Texto("1".into()), "1:p1", false).unwrap(),
        ["pane", "send-text", "1:p1", "1"]
    );
    assert_eq!(
        argv_acao(&Acao::Texto("  ".into()), "1:p1", false).unwrap_err(),
        "texto vazio"
    );
    assert_eq!(
        argv_acao(
            &Acao::Teclas(vec!["Ctrl+C".into(), "y".into()]),
            "1:p1",
            false
        )
        .unwrap(),
        ["pane", "send-keys", "1:p1", "C-c", "y"]
    );
    assert!(argv_acao(&Acao::Teclas(vec!["Home".into()]), "1:p1", false).is_err());
    assert!(argv_acao(&Acao::Teclas(vec![]), "1:p1", false).is_err());
    assert_eq!(
        argv_acao(&Acao::Renomear(String::new()), "1:p1", true).unwrap(),
        ["agent", "rename", "1:p1", "--clear"]
    );
    assert_eq!(
        argv_acao(&Acao::Renomear(" revisor 2 ".into()), "1:p1", true).unwrap(),
        ["agent", "rename", "1:p1", "revisor 2"]
    );
    assert!(argv_acao(&Acao::Renomear("a\"b".into()), "1:p1", true).is_err());
    let grande = "x".repeat(MAX_TEXTO + 1);
    assert!(argv_acao(&Acao::Texto(grande), "1:p1", false).is_err());
}

#[test]
fn pane_validado_contra_o_retrato() {
    let s = retrato_exemplo();
    assert!(pane_em(Some(&s), "1:p1").is_ok());
    assert_eq!(
        pane_em(Some(&s), "1:p9").unwrap_err(),
        "painel inexistente: atualize a lista"
    );
    assert_eq!(pane_em(None, "1:p1").unwrap_err(), "painel inválido");
    assert_eq!(pane_em(Some(&s), "x").unwrap_err(), "painel inválido");
}

#[test]
fn rotulo_e_pasta_do_admin() {
    assert_eq!(
        rotulo_admin("  api ", true).unwrap().as_deref(),
        Some("api")
    );
    assert_eq!(rotulo_admin("", false).unwrap(), None);
    assert!(rotulo_admin("", true).is_err());
    assert!(rotulo_admin("-x", false).is_err());
    assert!(rotulo_admin("a\nb", false).is_err());
    let home = std::env::temp_dir().join(format!("herdr-home-{}", std::process::id()));
    std::fs::create_dir_all(home.join("proj")).unwrap();
    let dentro = home.join("proj").to_string_lossy().into_owned();
    assert_eq!(
        cwd_admin(&dentro, &home).unwrap().as_deref(),
        Some(dentro.as_str())
    );
    assert_eq!(
        cwd_admin(&format!("{dentro}/../../.."), &home).unwrap_err(),
        "pasta fora do home"
    );
    assert!(cwd_admin("rel/x", &home).is_err());
    assert_eq!(
        cwd_admin(&home.join("nada").to_string_lossy(), &home).unwrap_err(),
        "a pasta não existe"
    );
    assert_eq!(cwd_admin("", &home).unwrap(), None);
}

#[test]
fn plano_admin_monta_argv_e_confirmacao() {
    let s = retrato_exemplo();
    let home = Path::new("/home/x");
    let p = plano_admin(
        &Admin::WorkspaceCriar {
            rotulo: "novo".into(),
            cwd: String::new(),
        },
        &s,
        home,
    )
    .unwrap();
    assert_eq!(
        p.argv,
        ["workspace", "create", "--no-focus", "--label", "novo"]
    );
    assert_eq!(p.confirmar, None);
    let p = plano_admin(
        &Admin::WorkspaceFechar {
            workspace: "w1".into(),
        },
        &s,
        home,
    )
    .unwrap();
    assert_eq!(p.argv, ["workspace", "close", "w1"]);
    assert_eq!(p.confirmar.as_deref(), Some("api"));
    let p = plano_admin(
        &Admin::WorkspaceFechar {
            workspace: "w2".into(),
        },
        &s,
        home,
    )
    .unwrap();
    assert_eq!(p.confirmar.as_deref(), Some("w2"));
    assert!(
        plano_admin(
            &Admin::WorkspaceFechar {
                workspace: "w9".into()
            },
            &s,
            home
        )
        .is_err()
    );
    let p = plano_admin(
        &Admin::AbaCriar {
            workspace: "w1".into(),
            rotulo: String::new(),
        },
        &s,
        home,
    )
    .unwrap();
    assert_eq!(p.argv, ["tab", "create", "--workspace", "w1", "--no-focus"]);
    let p = plano_admin(&Admin::AbaFechar { aba: "t1".into() }, &s, home).unwrap();
    assert_eq!(p.confirmar.as_deref(), Some("main"));
    let p = plano_admin(
        &Admin::PaneDividir {
            pane: "1:p2".into(),
            direcao: "down".into(),
        },
        &s,
        home,
    )
    .unwrap();
    assert_eq!(
        p.argv,
        ["pane", "split", "1:p2", "--direction", "down", "--no-focus"]
    );
    assert!(
        plano_admin(
            &Admin::PaneDividir {
                pane: "1:p2".into(),
                direcao: "up".into()
            },
            &s,
            home
        )
        .is_err()
    );
    let p = plano_admin(
        &Admin::PaneFechar {
            pane: "1:p1".into(),
        },
        &s,
        home,
    )
    .unwrap();
    assert_eq!(p.confirmar.as_deref(), Some("rev"));
    let p = plano_admin(
        &Admin::PaneFechar {
            pane: "1:p2".into(),
        },
        &s,
        home,
    )
    .unwrap();
    assert_eq!(p.confirmar.as_deref(), Some("1:p2"));
    assert!(
        plano_admin(
            &Admin::PaneRenomear {
                pane: "1:p2".into(),
                rotulo: String::new()
            },
            &s,
            home
        )
        .is_err()
    );
}

#[test]
fn plano_do_agente_novo() {
    let s = retrato_exemplo();
    let home = Path::new("/home/x");
    let ag = |pane: &str, nome: &str, tipo: &str, args: &[&str]| Admin::AgenteIniciar {
        pane: pane.into(),
        nome: nome.into(),
        tipo: tipo.into(),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
    };
    let p = plano_admin(&ag("1:p2", "dev", "claude", &["--model", "opus"]), &s, home).unwrap();
    assert_eq!(
        p.argv,
        [
            "agent", "start", "dev", "--kind", "claude", "--pane", "1:p2", "--", "--model", "opus"
        ]
    );
    assert_eq!(p.tempo, Duration::from_secs(60));
    assert_eq!(
        plano_admin(&ag("1:p1", "dev", "claude", &[]), &s, home).unwrap_err(),
        "este painel já tem agente"
    );
    assert_eq!(
        plano_admin(&ag("1:p2", "rev", "claude", &[]), &s, home).unwrap_err(),
        "já existe um agente com esse nome"
    );
    assert!(plano_admin(&ag("1:p2", "Dev", "claude", &[]), &s, home).is_err());
    assert!(plano_admin(&ag("1:p2", "dev", "vim", &[]), &s, home).is_err());
    assert!(plano_admin(&ag("1:p2", "dev", "claude", &["a b"]), &s, home).is_err());
}

#[test]
fn id_criado_da_resposta() {
    assert_eq!(
        id_criado(r#"{"result":{"tab":{"tab_id":"t9"}}}"#).as_deref(),
        Some("t9")
    );
    assert_eq!(id_criado(r#"{"result":{}}"#), None);
    assert_eq!(id_criado("x"), None);
}

#[test]
fn params_da_entrada_direta() {
    assert_eq!(
        params_entrada("1:p1", "ls", &["Enter".into()]).unwrap(),
        json!({"pane_id": "1:p1", "text": "ls", "keys": ["Enter"]})
    );
    assert_eq!(
        params_entrada("1:p1", "", &[]).unwrap_err(),
        "nada a enviar: texto ou teclas"
    );
    assert!(params_entrada("1:p1", "", &["Home".into()]).is_err());
    assert_eq!(
        params_entrada("1:p1", "a", &[]).unwrap(),
        json!({"pane_id": "1:p1", "text": "a"})
    );
}

#[test]
fn params_do_tamanho() {
    assert_eq!(
        params_tamanho(
            "1:p1",
            Tamanho::Fixar {
                cols: 80,
                linhas: 24
            }
        )
        .unwrap(),
        json!({"pane_id": "1:p1", "cols": 80, "rows": 24})
    );
    assert_eq!(
        params_tamanho("1:p1", Tamanho::Liberar).unwrap(),
        json!({"pane_id": "1:p1", "release": true})
    );
    assert!(
        params_tamanho(
            "1:p1",
            Tamanho::Fixar {
                cols: 3,
                linhas: 24
            }
        )
        .is_err()
    );
    assert!(
        params_tamanho(
            "1:p1",
            Tamanho::Fixar {
                cols: 80,
                linhas: 501
            }
        )
        .is_err()
    );
    let e = ErroSocket {
        codigo: "invalid_request".into(),
        mensagem: "unknown variant `pane.set_size`, expected one of".into(),
    };
    assert!(sem_set_size(&e));
    assert!(!sem_set_size(&ErroSocket {
        codigo: "invalid_request".into(),
        mensagem: "outro".into()
    }));
}

#[test]
fn historico_tem_teto() {
    assert_eq!(linhas_historico(500), Ok(500));
    assert!(linhas_historico(0).is_err());
    assert!(linhas_historico(HISTORICO_MAX + 1).is_err());
}

#[test]
fn quadro_layout_cursor_e_processos() {
    let l =
        json!({"layout": {"panes": [{"pane_id": "1:p1", "rect": {"width": 120, "height": 40}}]}});
    assert_eq!(
        grade_do_layout(l.as_object().unwrap(), "1:p1"),
        Some((120, 40))
    );
    assert_eq!(grade_do_layout(l.as_object().unwrap(), "1:p2"), None);
    assert_eq!(
        cursor_de(Some(&json!({"row": 3, "col": 7, "visible": true}))),
        Some((3, 7, true))
    );
    assert_eq!(
        cursor_de(Some(&json!({"row": -1, "col": 7, "visible": true}))),
        None
    );
    let p = processos_de(
        r#"{"result":{"process_info":{"foreground_processes":[{"name":"vim","cmdline":"vim x","pid":9}]}}}"#,
    );
    assert_eq!(p[0]["cmd"], "vim x");
    assert_eq!(p[0]["pid"], 9);
}
