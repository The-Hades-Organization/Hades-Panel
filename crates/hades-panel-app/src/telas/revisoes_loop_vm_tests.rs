use hades_panel_core::revisoes_loop::analisar;

use super::*;

const WT: &str = "/home/eu/proj";

#[test]
fn padrao_e_so_o_clone() {
    let f = FormLoop::default();
    assert!(f.publicar);
    assert_eq!(f.args(WT), ["--wt", WT]);
    assert_eq!(
        f.comando(WT, false),
        "hades review --loop --wt /home/eu/proj"
    );
    assert_eq!(
        f.comando("/a b", true),
        "hades review --loop --wt '/a b' --dry-run"
    );
    assert!(f.valido());
    assert_eq!(f.conferir(WT, 30), Ok(()));
}

#[test]
fn todas_as_opcoes_viram_argumentos_que_o_cli_aceita() {
    let f = FormLoop {
        escopo: Escopo::Autor,
        autor: "@fulano".into(),
        prs: "1 2".into(),
        intervalo: "2h".into(),
        maximo: "3".into(),
        ate: "18:30".into(),
        rodadas: "5".into(),
        nota: "diário do loop".into(),
        clone: "/outro".into(),
        publicar: false,
        profunda: true,
        rascunhos: true,
        pular_revisadas: true,
        terminais: true,
    };
    let a = f.args(WT);
    assert_eq!(
        a.join(" "),
        "--every 2h --author fulano --max 3 --until 18:30 --rounds 5 --deep --drafts --skip-reviewed --terminals --no-post --note diário do loop --wt /outro"
    );
    let o = analisar(&a, 30).expect("o CLI aceita");
    assert_eq!(o.author.as_deref(), Some("fulano"));
    assert!(
        o.prs.is_empty(),
        "o escopo é um só: as PRs digitadas não vão"
    );
    assert!(o.deep && o.drafts && o.skip_reviewed && o.terminals && !o.post);
    assert_eq!(o.note.as_deref(), Some("diário do loop"));
    assert_eq!(o.wt.as_deref(), Some("/outro"));
    assert!(f.comando(WT, false).contains("--note 'diário do loop'"));
    assert_eq!(f.confirmacao(30), None, "sem publicar não confirma");

    let prs = FormLoop {
        escopo: Escopo::Prs,
        autor: "ignorado".into(),
        prs: "#12, 7 12".into(),
        ..FormLoop::default()
    };
    assert_eq!(prs.args(WT).join(" "), "--pr 12 --pr 7 --wt /home/eu/proj");
    assert_eq!(analisar(&prs.args(WT), 30).unwrap().prs, [12, 7]);
    let prs = FormLoop {
        rascunhos: true,
        ..prs
    };
    assert!(
        !prs.args(WT).contains(&"--drafts".to_owned()),
        "com PRs escolhidas o rascunho já entra"
    );
}

#[test]
fn erros_por_campo_com_a_regra_do_cli() {
    let mut f = FormLoop {
        escopo: Escopo::Autor,
        ..FormLoop::default()
    };
    assert_eq!(f.erros(), [(Campo::Autor, "informe o login".to_owned())]);
    assert_eq!(
        f.erro_visivel(Campo::Autor),
        None,
        "vazio não fica vermelho"
    );
    assert_eq!(bloqueio(&f, false).as_deref(), Some("Informe o login"));
    f.autor = "a_b".into();
    assert_eq!(
        f.erro(Campo::Autor).as_deref(),
        Some("não é um login do GitHub")
    );
    f.escopo = Escopo::Prs;
    assert_eq!(f.erro(Campo::Autor), None, "fora do escopo não valida");
    assert_eq!(
        f.erro(Campo::Prs).as_deref(),
        Some("informe ao menos uma PR")
    );
    f.prs = "12 x".into();
    assert_eq!(
        f.erro(Campo::Prs).as_deref(),
        Some("'x' fora de 1..10000000")
    );
    let casos = [
        (
            Campo::Intervalo,
            "30s",
            "não é uma duração (use 30m, 2h, 1d)",
        ),
        (Campo::Intervalo, "25h", "fora de 1m..24h"),
        (Campo::Maximo, "0", "fora de 1..10000000"),
        (Campo::Rodadas, "1441", "fora de 1..1440"),
        (
            Campo::Ate,
            "amanhã",
            "precisa de HH:MM ou de um instante ISO com fuso (Z ou ±hh:mm)",
        ),
        (Campo::Ate, "2026-02-30T10:00:00Z", "não é uma data válida"),
        (Campo::Nota, "--x", "não pode começar com --"),
        (Campo::Clone, "--wt", "não pode começar com --"),
    ];
    for (campo, valor, esperado) in casos {
        let mut f = FormLoop::default();
        f.definir(campo, &format!("  {valor} "));
        assert_eq!(f.erro(campo).as_deref(), Some(esperado), "{campo:?}");
        assert!(!f.valido());
        assert_eq!(
            bloqueio(&f, false).as_deref(),
            Some("Corrija os campos marcados")
        );
    }
    let ok = FormLoop {
        intervalo: "1d".into(),
        ate: "2026-12-22T18:00:00-03:00".into(),
        ..FormLoop::default()
    };
    assert!(ok.valido());
    assert_eq!(bloqueio(&ok, false), None);
    assert_eq!(
        bloqueio(&ok, true).as_deref(),
        Some("Já há um loop rodando: pare-o antes")
    );
}

#[test]
fn confirmacao_diz_o_escopo_e_quando_para() {
    let f = FormLoop {
        escopo: Escopo::Prs,
        prs: "4".into(),
        rodadas: "3".into(),
        ..FormLoop::default()
    };
    let (t, d) = f.confirmacao(45).expect("publica");
    assert_eq!(t, "Iniciar o loop e publicar nas PRs?");
    assert!(d.starts_with("Revisa a PR #4 a cada 45 min,"), "{d}");
    assert!(d.ends_with("por 3 rodada(s), ou até você parar o loop."));
    let f = FormLoop {
        intervalo: "2h".into(),
        ..FormLoop::default()
    };
    let (_, d) = f.confirmacao(30).unwrap();
    assert!(d.starts_with("Revisa as PRs com revisão pedida a você a cada 2 h,"));
    assert!(d.ends_with("até você parar o loop."));
    assert_eq!(rotulo_iniciar(&f), "Iniciar e publicar");
}

#[test]
fn intervalo_e_escopos() {
    assert_eq!(intervalo(30), "30m");
    assert_eq!(intervalo(120), "2h");
    assert_eq!(intervalo(1440), "1d");
    assert_eq!(Escopo::de_indice(Escopo::Prs.indice()), Escopo::Prs);
    assert_eq!(Escopo::de_indice(9), Escopo::Pedidas);
    assert_eq!(Campo::Intervalo.dica(90), "90m");
    assert_eq!(Campo::Ate.dica(30), "18:00");
    assert_eq!(numeros_prs(" 3,4 #3 "), Ok(vec![3, 4]));
}

#[test]
fn simulacao_marca_os_avisos() {
    let s = Simulacao::de(
        "hades review --loop --dry-run".into(),
        0,
        "rodada 1: #3 revisar (nunca revisada 0123abcd)\n",
        "aviso\n",
    );
    assert!(s.ok);
    assert_eq!(
        s.linhas,
        [
            (
                "rodada 1: #3 revisar (nunca revisada 0123abcd)".to_owned(),
                false
            ),
            ("aviso".to_owned(), true)
        ]
    );
    let s = Simulacao::de(String::new(), 2, "", "");
    assert!(!s.ok);
    assert_eq!(
        s.linhas,
        [("O CLI saiu com 2 sem dizer o motivo.".to_owned(), true)]
    );
}
