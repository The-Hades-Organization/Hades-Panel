use serde_json::json;

use super::*;

#[test]
fn indice_com_origem_e_grupo_de_reserva() {
    let v = json!({
        "groups": [
            { "title": "Visão geral", "items": [{ "id": "SKILL.md", "title": "`Hades`" }] },
            { "title": "Outros", "items": [{ "id": "reference/a.md", "title": "A" }, { "id": "reference/b.md", "title": "B" }] }
        ],
        "version": "6.56.0",
        "path": "/home/eu/.claude/skills/hades"
    });
    let i = Indice::de(&v, "/home/eu");
    assert_eq!(i.origem, "versão 6.56.0 · ~/.claude/skills/hades");
    assert_eq!(i.grupos[0].itens[0].titulo, "Hades");
    assert_eq!(i.grupo("Outros").unwrap().itens.len(), 2);
    assert_eq!(i.grupo("Sumiu").unwrap().titulo, "Visão geral");
    let g = i.grupo("Outros").unwrap();
    assert_eq!(
        documento(g, Some("reference/b.md")).as_deref(),
        Some("reference/b.md")
    );
    assert_eq!(
        documento(g, Some("SKILL.md")).as_deref(),
        Some("reference/a.md")
    );
    assert_eq!(Indice::de(&json!({}), "").origem, "~/.claude/skills/hades");
}

#[test]
fn slug_como_o_painel() {
    assert_eq!(slug("Visão Geral: o `loop`"), "visao-geral-o-loop");
    assert_eq!(slug("  A  B  "), "a-b");
}

#[test]
fn secoes_e_topicos_fora_de_codigo() {
    let t = "# Título\nabertura\n## Um\ntexto\n```\n## não é tópico\n```\n### Dois `x`\nmais\n#### quatro\n## Três";
    let (s, tp) = secoes(t);
    assert_eq!(s.len(), 4);
    assert_eq!(s[0], "# Título\nabertura");
    assert!(s[1].starts_with("## Um"));
    assert!(s[1].contains("## não é tópico"));
    assert!(s[2].starts_with("### Dois"));
    assert!(s[2].contains("#### quatro"));
    assert_eq!(s[3], "## Três");
    let r: Vec<_> = tp
        .iter()
        .map(|x| (x.nivel, x.titulo.as_str(), x.secao))
        .collect();
    assert_eq!(r, [(2, "Um", 1), (3, "Dois x", 2), (2, "Três", 3)]);
    assert_eq!(tp[1].id, "dois-x");
    assert_eq!(filtrar(&tp, "TR").len(), 1);
    assert_eq!(filtrar(&tp, "").len(), 3);
}

#[test]
fn documento_que_abre_num_topico() {
    let (s, tp) = secoes("## Começo\na");
    assert_eq!(s.len(), 1);
    assert_eq!(tp[0].secao, 0);
}
