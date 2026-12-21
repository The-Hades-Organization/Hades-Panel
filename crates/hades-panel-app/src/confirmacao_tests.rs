use std::collections::HashMap;

use super::*;

fn cfg(pares: &[(&str, &str)]) -> HashMap<String, String> {
    pares
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

#[test]
fn prefs_so_desligam_com_zero() {
    assert_eq!(Prefs::de(&cfg(&[])), Prefs::SEGURAS);
    assert_eq!(
        Prefs::de(&cfg(&[
            ("HADES_CONFIRM_HOLD", "0"),
            ("HADES_CONFIRM_TYPED", "1")
        ])),
        Prefs {
            segurar: false,
            digitar: true
        }
    );
    assert_eq!(
        Prefs::de(&cfg(&[
            ("HADES_CONFIRM_TYPED", "0"),
            ("HADES_CONFIRM_HOLD", "")
        ])),
        Prefs {
            segurar: true,
            digitar: false
        }
    );
    assert_eq!(Prefs::default(), Prefs::SEGURAS);
}

#[test]
fn segurar_so_em_perigo_com_a_trava() {
    let sem = Prefs {
        segurar: false,
        digitar: false,
    };
    let c = Confirmacao::new("Pausar?").rotulo("Pausar");
    assert!(!c.segura(Prefs::SEGURAS));
    assert_eq!(c.rotulo_botao(Prefs::SEGURAS), "Pausar");
    let c = c.perigo();
    assert!(c.segura(Prefs::SEGURAS));
    assert_eq!(c.rotulo_botao(Prefs::SEGURAS), "Segure 1,2 s: Pausar");
    assert!(!c.segura(sem));
    assert_eq!(c.rotulo_botao(sem), "Pausar");
}

#[test]
fn digitar_pede_o_nome_so_com_a_trava() {
    let sem = Prefs {
        segurar: true,
        digitar: false,
    };
    let c = Confirmacao::new("Apagar?")
        .detalhe("Some tudo.")
        .digitar("api");
    assert_eq!(c.nome_pedido(Prefs::SEGURAS), Some("api"));
    assert!(!c.liberada(Prefs::SEGURAS, "ap"));
    assert!(c.liberada(Prefs::SEGURAS, "api"));
    assert_eq!(
        c.detalhe_com(Prefs::SEGURAS).as_deref(),
        Some("Some tudo.\n\nDigite api para confirmar.")
    );
    assert_eq!(c.nome_pedido(sem), None);
    assert!(c.liberada(sem, ""));
    assert_eq!(c.detalhe_com(sem).as_deref(), Some("Some tudo."));
    let s = Confirmacao::new("x").digitar("y");
    assert_eq!(
        s.detalhe_com(Prefs::SEGURAS).as_deref(),
        Some("Digite y para confirmar.")
    );
    assert!(Confirmacao::new("x").liberada(Prefs::SEGURAS, ""));
}

#[test]
fn segurar_completa_em_1200_ms_e_solta_zera() {
    let mut s = Segurar::default();
    assert_eq!(s.progresso(5_000), 0.0);
    assert!(!s.completo(5_000));
    s.apertar(1_000);
    assert!((s.progresso(1_600) - 0.5).abs() < 1e-6);
    assert!(!s.completo(2_199));
    assert!(s.completo(2_200));
    assert_eq!(s.progresso(9_000), 1.0);
    s.soltar();
    assert_eq!(s.progresso(9_000), 0.0);
    assert!(!s.completo(9_000));
}
