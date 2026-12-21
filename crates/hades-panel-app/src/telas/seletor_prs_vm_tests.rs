use serde_json::json;

use super::*;

fn agora() -> f64 {
    hades_core::journal::parse_iso("2026-12-21T12:00:00Z").unwrap() as f64 / 1000.0
}

#[test]
fn pagina_de_prs() {
    let v = json!({
        "items": [{"number": 12, "title": "feat: x", "author": "ana", "draft": true, "updatedAt": "2026-12-21T11:50:00Z",
                   "comments": 1, "url": "u", "labels": [{"name": "a"}, {"name": "b"}, {"name": "c"}, {"name": "d"}]},
                  {"title": "sem número"}],
        "total": 31, "cachedAt": agora() - 120.0, "fromCache": true, "stale": true, "error": "HTTP 403"
    });
    let p = PaginaPrs::de(&v, agora());
    assert_eq!(p.itens.len(), 1);
    assert_eq!(p.paginas(), 3);
    assert_eq!(p.numeros(), vec![12]);
    assert_eq!(
        p.itens[0].meta(),
        "rascunho · ana · atualizada há 10 min · 1 comentário · a · b · c"
    );
    assert_eq!(
        p.resumo("@me", Some("ana")),
        "31 PRs abertas de ana · do cache, há 2 min · cache vencido: o GitHub não respondeu"
    );
    assert!(
        p.resumo("", None)
            .starts_with("31 PRs abertas no repositório")
    );
    assert_eq!(PaginaPrs::de(&json!({}), 0.0).paginas(), 1);
}

#[test]
fn ago_como_o_web() {
    assert_eq!(ago(Some(10.0)), "agora");
    assert_eq!(ago(Some(3600.0)), "há 1 h");
    assert_eq!(ago(None), "—");
}

#[test]
fn erro_do_gh_em_frase() {
    assert!(erro_gh("gh: HTTP 401 Bad credentials").contains("gh auth login"));
    assert!(erro_gh("API rate limit exceeded").contains("limitou"));
    assert!(erro_gh("HTTP 422").contains("recusou"));
    assert_eq!(erro_gh("x"), "O GitHub não devolveu a lista de PRs.");
}

#[test]
fn opcoes_e_autor_digitado() {
    let a = Autores::de(&json!({"me": "ana", "recent": ["ana", "bia", "caio"]}));
    let o = opcoes_autor("@me", &a);
    let rot: Vec<&str> = o.iter().map(|(_, l)| l.as_str()).collect();
    assert_eq!(rot, ["Minhas", "Todas", "bia", "caio"]);
    assert_eq!(opcoes_autor("dani", &a).last().unwrap().0, "dani");
    assert_eq!(autor_digitado(" @bia ").as_deref(), Some("bia"));
    assert_eq!(autor_digitado("@me").as_deref(), Some("@me"));
    assert_eq!(autor_digitado("  "), None);
}

#[test]
fn marcas_e_vazio() {
    let aplicadas: BTreeSet<u64> = [1].into();
    let conjunto: BTreeSet<u64> = [1, 2].into();
    assert_eq!(marca(1, &aplicadas, &conjunto), Some("na branch"));
    assert_eq!(
        marca(2, &aplicadas, &conjunto),
        Some("no conjunto, fora da branch (prs.list)")
    );
    assert_eq!(marca(3, &aplicadas, &conjunto), None);
    assert_eq!(vazio("x", true).0, "Nenhuma PR aberta com \"x\".");
    assert!(vazio("", false).1.is_some());
}
