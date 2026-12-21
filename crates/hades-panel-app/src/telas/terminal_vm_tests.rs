use std::num::NonZeroU16;

use super::*;

fn t(nome: &str) -> Tecla<'_> {
    Tecla {
        nome,
        ..Tecla::default()
    }
}

fn bytes(g: Option<Gesto>) -> Vec<u8> {
    match g {
        Some(Gesto::Bytes(b)) => b,
        outro => panic!("esperava bytes, veio {outro:?}"),
    }
}

#[test]
fn teclas_nomeadas_viram_sequencias_do_xterm() {
    assert_eq!(bytes(gesto(&t("enter"), false)), b"\r");
    assert_eq!(bytes(gesto(&t("backspace"), false)), b"\x7f");
    assert_eq!(bytes(gesto(&t("escape"), false)), b"\x1b");
    assert_eq!(bytes(gesto(&t("up"), false)), b"\x1b[A");
    assert_eq!(bytes(gesto(&t("up"), true)), b"\x1bOA");
    assert_eq!(bytes(gesto(&t("delete"), false)), b"\x1b[3~");
    assert_eq!(bytes(gesto(&t("f5"), false)), b"\x1b[15~");
    let shift_tab = Tecla {
        shift: true,
        ..t("tab")
    };
    assert_eq!(bytes(gesto(&shift_tab, false)), b"\x1b[Z");
    let ctrl_dir = Tecla {
        ctrl: true,
        ..t("right")
    };
    assert_eq!(bytes(gesto(&ctrl_dir, true)), b"\x1b[1;5C");
}

#[test]
fn ctrl_alt_e_texto() {
    let ctrl_c = Tecla {
        ctrl: true,
        ..t("c")
    };
    assert_eq!(bytes(gesto(&ctrl_c, false)), [3]);
    let alt_b = Tecla {
        alt: true,
        caractere: Some("b"),
        ..t("b")
    };
    assert_eq!(bytes(gesto(&alt_b, false)), b"\x1bb");
    let a = Tecla {
        caractere: Some("ã"),
        ..t("a")
    };
    assert_eq!(bytes(gesto(&a, false)), "ã".as_bytes());
    let espaco = Tecla {
        caractere: Some(" "),
        ..t("space")
    };
    assert_eq!(bytes(gesto(&espaco, false)), b" ");
    let sup = Tecla {
        super_: true,
        ..t("c")
    };
    assert_eq!(gesto(&sup, false), None);
    assert_eq!(gesto(&t("shift"), false), None);
}

#[test]
fn colar_e_copiar_com_ctrl_shift() {
    let v = Tecla {
        ctrl: true,
        shift: true,
        ..t("v")
    };
    assert_eq!(gesto(&v, false), Some(Gesto::Colar));
    let c = Tecla {
        ctrl: true,
        shift: true,
        ..t("c")
    };
    assert_eq!(gesto(&c, false), Some(Gesto::Copiar));
    assert_eq!(colagem("a\nb", false), b"a\rb");
    assert_eq!(colagem("x", true), b"\x1b[200~x\x1b[201~");
}

#[test]
fn bytes_viram_entrada_do_herdr() {
    let e = |b: &[u8]| entrada_herdr(b);
    assert_eq!(e(b"\r").unwrap().teclas, ["Enter"]);
    assert_eq!(e(b"\x1bOA").unwrap().teclas, ["Up"]);
    assert_eq!(e(&[3]).unwrap().teclas, ["Ctrl+C"]);
    assert_eq!(e("olá".as_bytes()).unwrap().texto, "olá");
    assert_eq!(e(b"\x1b[3~"), None);
    assert_eq!(e(b"\x1b[15~"), None);
    assert_eq!(e(b""), None);
}

#[test]
fn junta_textos_seguidos() {
    let tx = |s: &str| EntradaHerdr {
        texto: s.into(),
        teclas: vec![],
    };
    let k = |s: &str| EntradaHerdr {
        texto: String::new(),
        teclas: vec![s.into()],
    };
    let j = juntar(vec![tx("a"), tx("b"), k("Enter"), tx("c")]);
    assert_eq!(j, vec![tx("ab"), k("Enter"), tx("c")]);
}

#[test]
fn intervalo_recua_e_volta() {
    assert_eq!(proximo_intervalo(100, false), 200);
    assert_eq!(proximo_intervalo(800, false), 1000);
    assert_eq!(proximo_intervalo(1000, true), 100);
    assert_eq!(proximo_intervalo(15, false), 200);
}

#[test]
fn quadro_volta_a_coluna_zero_e_posiciona_o_cursor() {
    let b = quadro_em_bytes("ab\ncd", Some((1, 2, true)));
    let mut p = vt100::Parser::new(NonZeroU16::new(3).unwrap(), NonZeroU16::new(10).unwrap(), 0);
    p.process(&b);
    assert_eq!(p.screen().contents(), "ab\ncd");
    assert_eq!(p.screen().cursor_position(), (1, 2));
    assert!(!p.screen().hide_cursor());
    p.process(&quadro_em_bytes("x", None));
    assert_eq!(p.screen().contents(), "x");
    assert!(p.screen().hide_cursor());
}

#[test]
fn cores_do_xterm() {
    assert_eq!(cor(vt100::Color::Default), Cor::Padrao);
    assert_eq!(cor(vt100::Color::Idx(1)), Cor::Ansi(1));
    assert_eq!(cor(vt100::Color::Idx(16)), Cor::Rgb(0, 0, 0));
    assert_eq!(cor(vt100::Color::Idx(231)), Cor::Rgb(255, 255, 255));
    assert_eq!(cor(vt100::Color::Idx(232)), Cor::Rgb(8, 8, 8));
    assert_eq!(cor(vt100::Color::Rgb(1, 2, 3)), Cor::Rgb(1, 2, 3));
}

#[test]
fn linha_em_trechos_com_cursor() {
    let mut p = vt100::Parser::new(NonZeroU16::new(2).unwrap(), NonZeroU16::new(6).unwrap(), 0);
    p.process(b"\x1b[31mab\x1b[0mc");
    let l = linha(p.screen(), 0, Some((0, 2)));
    assert_eq!(l[0].0, "ab");
    assert_eq!(l[0].1.frente, Cor::Ansi(1));
    assert_eq!(l[1].0, "c");
    assert!(l[1].1.inverso);
    assert_eq!(l[2].0, "   ");
    let todo: String = l.iter().map(|(s, _)| s.as_str()).collect();
    assert_eq!(todo, "abc   ");
}

#[test]
fn grade_cabe_na_area() {
    assert_eq!(grade(800.0, 480.0, 8.0, 16.0), (100, 30));
    assert_eq!(grade(10.0, 10.0, 8.0, 16.0), (20, 5));
    assert_eq!(grade(800.0, 480.0, 0.0, 16.0), (80, 24));
}
