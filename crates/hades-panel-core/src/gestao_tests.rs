use super::*;

fn v(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn args_do_hades_quality() {
    assert_eq!(
        args_qualidade(&Qualidade::Regras(true, v(&["ts.any"]))),
        v(&["on", "ts.any"])
    );
    assert_eq!(
        args_qualidade(&Qualidade::Grupo(false, "testes".into())),
        v(&["off", "--group", "testes"])
    );
    assert_eq!(
        args_qualidade(&Qualidade::Pacote(true, "rust".into())),
        v(&["on", "--pack", "rust"])
    );
    assert_eq!(
        args_qualidade(&Qualidade::Todas(false)),
        v(&["off", "--all"])
    );
    assert_eq!(args_qualidade(&Qualidade::Padrao(vec![])), v(&["reset"]));
}

#[test]
fn nomes_validos() {
    assert!(nome_extensao_valido("cardinal"));
    assert!(!nome_extensao_valido("../x"));
    assert!(!nome_extensao_valido(""));
    assert!(nome_pacote_valido("meu.plugin-1"));
    assert!(!nome_pacote_valido("Maiusculo"));
    assert!(!nome_pacote_valido(&"a".repeat(65)));
}

const TSV: &str = "# cabeçalho\n@painel\tPainel\n@notify\tNotificações\npainel\tpwa\tInstalar o PWA\tdono\tmanual\tx\npainel\tdeps\tInstalar deps\thades\tauto\tbash deps.sh\nruim\tcurto\n";

#[test]
fn catalogo_do_onboard() {
    let c = Catalogo::de(TSV);
    assert_eq!(c.features, v(&["painel", "notify"]));
    assert_eq!(c.passos.len(), 2);
    assert_eq!(c.passo("deps").unwrap()[3], "hades");
    assert!(c.passo("curto").is_none());
}

#[test]
fn plano_do_onboard_valida_contra_o_catalogo() {
    let c = Catalogo::de(TSV);
    assert_eq!(
        plano_onboard(&c, &Onboard::Escolher(v(&["painel"]))).unwrap(),
        PlanoOnboard::Script(v(&["select", "painel"]))
    );
    assert_eq!(
        plano_onboard(&c, &Onboard::Pular(v(&["notify"]))).unwrap(),
        PlanoOnboard::Script(v(&["skip", "notify"]))
    );
    assert!(plano_onboard(&c, &Onboard::Escolher(v(&["outro"]))).is_err());
    assert!(plano_onboard(&c, &Onboard::Escolher(vec![])).is_err());
    assert_eq!(
        plano_onboard(&c, &Onboard::Feito("pwa".into())).unwrap(),
        PlanoOnboard::Script(v(&["done", "pwa"]))
    );
    assert_eq!(
        plano_onboard(&c, &Onboard::Desfeito("pwa".into())).unwrap(),
        PlanoOnboard::Script(v(&["undone", "pwa"]))
    );
    assert!(plano_onboard(&c, &Onboard::Feito("deps".into())).is_err());
    assert_eq!(
        plano_onboard(&c, &Onboard::Rodar("deps".into())).unwrap(),
        PlanoOnboard::Job {
            titulo: "Onboarding: Instalar deps".into(),
            passo: "deps".into()
        }
    );
    assert!(plano_onboard(&c, &Onboard::Rodar("pwa".into())).is_err());
    assert!(plano_onboard(&c, &Onboard::Rodar("nada".into())).is_err());
    assert!(plano_onboard(&c, &Onboard::Tour("x".into())).is_err());
    assert_eq!(
        plano_onboard(&c, &Onboard::Tour("seen".into())).unwrap(),
        PlanoOnboard::Script(v(&["tour", "seen"]))
    );
}

#[test]
fn plano_dos_plugins() {
    let sha = "0123456789abcdef0123456789abcdef01234567";
    assert_eq!(
        plano_plugin(&Plugin::PreviaAdicionar("https://x".into())).unwrap(),
        None
    );
    assert_eq!(
        plano_plugin(&Plugin::PreviaAdicionar(String::new()))
            .unwrap_err()
            .code,
        Some("invalid_url")
    );
    assert!(plano_plugin(&Plugin::PreviaAdicionar("x".repeat(301))).is_err());
    assert_eq!(
        plano_plugin(&Plugin::Adicionar {
            id: "0123456789abcdef".into(),
            commit: sha.into()
        })
        .unwrap(),
        Some((
            "Plugins: adicionar 0123456789ab".into(),
            v(&["add", "--apply", "0123456789abcdef", "--commit", sha])
        ))
    );
    assert!(
        plano_plugin(&Plugin::Adicionar {
            id: "curto".into(),
            commit: sha.into()
        })
        .is_err()
    );
    assert_eq!(
        plano_plugin(&Plugin::Atualizar {
            nome: "meu".into(),
            commit: sha.into()
        })
        .unwrap()
        .unwrap()
        .1,
        v(&["update", "meu", "--apply", "--commit", sha])
    );
    assert_eq!(
        plano_plugin(&Plugin::Desligar("meu".into())).unwrap(),
        Some(("Plugins: desligar meu".into(), v(&["disable", "meu"])))
    );
    assert_eq!(
        plano_plugin(&Plugin::Remover {
            nome: "meu".into(),
            confirma: "meu".into()
        })
        .unwrap()
        .unwrap()
        .1,
        v(&["remove", "meu", "--confirm", "meu"])
    );
    assert!(
        plano_plugin(&Plugin::Remover {
            nome: "meu".into(),
            confirma: "x".repeat(65)
        })
        .is_err()
    );
}

#[test]
fn teto_da_previa() {
    assert_eq!(teto_previa(None), 150);
    assert_eq!(teto_previa(Some("60")), 90);
    assert_eq!(teto_previa(Some("abc")), 150);
}

#[test]
fn script_do_job_de_plugin() {
    let amb = |k: &str| (k == "SKIP_SYSTEMD").then(|| "1".to_owned());
    assert_eq!(
        script_plugin("/d/plugins.sh", &v(&["enable", "meu"]), &amb),
        "env SKIP_SYSTEMD=1 bash /d/plugins.sh enable meu"
    );
}

#[test]
fn eventos_fixados_pelo_ambiente() {
    let n = json!({ "events": [
        { "event": "gate", "pinnedByEnv": true },
        { "event": "pr", "pinnedByEnv": false },
    ]});
    assert_eq!(eventos_fixados(&n), v(&["HADES_NOTIFY_EV_GATE"]));
    assert!(eventos_fixados(&json!({})).is_empty());
}

#[test]
fn qr_quadrado_com_os_padroes_de_canto() {
    let m = qr("https://ntfy.sh/topico-secreto").unwrap();
    let n = m.len();
    assert!(n >= 21);
    assert!(m.iter().all(|l| l.len() == n));
    // o padrão de localização do canto: borda escura de 7 módulos
    assert!((0..7).all(|i| m[0][i] && m[i][0] && m[6][i]));
    assert!(!m[1][1]);
}
