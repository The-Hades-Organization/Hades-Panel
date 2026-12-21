use serde_json::json;

use super::*;

#[test]
fn aviso_de_cada_resultado() {
    let a = aviso_lancamento(
        &Resultado::Lancada {
            job: "j1".into(),
            titulo: "Atualizar".into(),
            exclusiva: false,
        },
        "Atualizar",
    );
    assert_eq!(
        a,
        Aviso {
            tom: Tom::Ocupado,
            titulo: "Ação iniciada".into(),
            detalhe: Some("Atualizar".into()),
            job: Some("j1".into())
        }
    );
    let a = aviso_lancamento(
        &Resultado::Recusada {
            erro: "ambiente ocupado".into(),
            codigo: "busy".into(),
        },
        "x",
    );
    assert_eq!(
        (a.tom, a.detalhe.as_deref()),
        (Tom::Ruim, Some("ambiente ocupado (busy)"))
    );
    assert_eq!(a.dura_ms(), 9000);
    let a = aviso_lancamento(&Resultado::Indisponivel, "x");
    assert_eq!((a.tom, a.titulo.as_str()), (Tom::Aviso, INDISPONIVEL));
    assert_eq!(a.dura_ms(), 6000);
    assert_eq!(sem_interrogacao("Pausar o Hades?"), "Pausar o Hades");
    assert_eq!(Aviso::new(Tom::Ok, "x").detalhe("").detalhe, None);
}

#[test]
fn pilha_guarda_os_quatro_mais_novos() {
    let mut p = Avisos::default();
    let ids: Vec<u64> = (0..5)
        .map(|i| p.push(Aviso::new(Tom::Ok, format!("a{i}"))))
        .collect();
    assert_eq!(
        p.itens.iter().map(|(i, _)| *i).collect::<Vec<_>>(),
        &ids[1..]
    );
    p.fechar(ids[2]);
    assert_eq!(p.itens.len(), 3);
    p.fechar(999);
    assert_eq!(p.itens.len(), 3);
}

#[test]
fn paleta_da_casca_por_servico_e_volta_ao_comando() {
    let snap = json!({ "services": [{ "name": "api" }, { "name": "" }, { "x": 1 }] });
    let itens = itens_casca(Some(&snap), false, false);
    let rotulos: Vec<&str> = itens.iter().map(|i| i.label.as_ref()).collect();
    assert_eq!(
        rotulos,
        [
            "Ver STATUS.md",
            "Reiniciar api",
            "Log de api",
            "Congelar a tela",
            "Alternar tema",
            "Recolher o trilho"
        ]
    );
    let cmds: Vec<_> = itens.iter().filter_map(|i| comando_casca(&i.id)).collect();
    assert_eq!(
        cmds,
        [
            ComandoCasca::VerStatus,
            ComandoCasca::Reiniciar("api".into()),
            ComandoCasca::Log("api".into()),
            ComandoCasca::Congelar,
            ComandoCasca::Tema,
            ComandoCasca::Trilho
        ]
    );
    let sem = itens_casca(None, true, true);
    let rotulos: Vec<&str> = sem.iter().map(|i| i.label.as_ref()).collect();
    assert_eq!(
        rotulos,
        ["Voltar a atualizar", "Alternar tema", "Expandir o trilho"]
    );
    assert_eq!(comando_casca("casca:outro"), None);
    assert_eq!(comando_casca("casca:x?y"), None);
    assert_eq!(comando_casca("ir:loop"), None);
}

#[test]
fn comandos_de_pagina_levam_o_dono() {
    let id = id_comando("reviews", "lancar:abc");
    assert_eq!(id, "pagina:reviews:lancar:abc");
    assert_eq!(comando_pagina(&id), Some(("reviews", "lancar:abc")));
    assert_eq!(comando_pagina("acao:x"), None);
}

#[test]
fn ctrl_b_recolhe_sem_shift_nem_alt() {
    assert!(recolhe_trilho("b", true, false, false, false));
    assert!(recolhe_trilho("B", false, true, false, false));
    assert!(!recolhe_trilho("b", true, false, true, false));
    assert!(!recolhe_trilho("b", true, false, false, true));
    assert!(!recolhe_trilho("b", false, false, false, false));
    assert!(!recolhe_trilho("k", true, false, false, false));
}
