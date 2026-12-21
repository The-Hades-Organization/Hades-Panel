use serde_json::json;

use super::*;

fn branch() -> Branch {
    Branch::de(&json!({
        "baseName": "main", "base": "origin/main", "sha": "abcdef1234567",
        "develop": {"sha": "0123456789abcdef", "subject": "feat: x", "newCommits": 3, "fetchedAt": 100},
        "prsList": ["10", "@me", "12"],
        "prs": [{"number": "10", "title": "API", "base": "-"}, {"number": "11", "title": "Web", "base": "10"}],
        "developOnly": false, "conflicts": 2,
        "services": {"stale": true, "paths": ["apps"]}, "web": {"stale": false, "paths": []}
    }))
}

#[test]
fn branch_da_amostra() {
    let b = branch();
    assert_eq!(b.no_conjunto(), BTreeSet::from([10, 12]));
    assert_eq!(b.aplicadas(), BTreeSet::from([10, 11]));
    assert_eq!(b.fichas(), ["@me"]);
    assert_eq!(b.sha_curto().as_deref(), Some("0123456789"));
    assert_eq!(b.servicos, Some(true));
    assert_eq!(b.front, None);
    assert_eq!(
        linha_commit(&b),
        [
            ("serviços desatualizados".to_owned(), true),
            ("2 conflitos".to_owned(), true)
        ]
    );
    let d = Branch::de(&json!({}));
    assert_eq!(
        (d.nome_base.as_str(), d.base.as_str()),
        ("develop", "origin/develop")
    );
}

#[test]
fn tranca_e_estado() {
    let b = branch();
    let mut s = Selecao::de(&b);
    let t = tranca(&b, &s);
    let notas: Vec<(&str, &str)> = t.iter().map(|f| (f.rotulo.as_str(), f.nota)).collect();
    assert_eq!(
        notas,
        [
            ("main", "base"),
            ("#10", "na branch"),
            ("#11", "sai ao atualizar"),
            ("#12", "entra ao atualizar")
        ]
    );
    assert_eq!(t[2].titulo, "sobre #10 · Web");
    assert_eq!(t[3].estado, FioState::Fiando);
    assert_eq!(resumo_local(&b, &s), "salva, falta atualizar");
    s.alternar(13);
    s.vistos.insert(13, "Nova".into());
    let t = tranca(&b, &s);
    assert_eq!(
        (t[4].nota, t[4].titulo.as_str()),
        ("entra ao salvar e atualizar", "Nova")
    );
    assert_eq!(t[2].nota, "sai ao salvar e atualizar");
    let (p, r) = linha_de_estado(&b, &s);
    assert_eq!(p, "hades/local = main + 2 PRs");
    assert_eq!(
        r,
        [
            "3 commits na main que a hades/local não tem",
            "2 conflitos",
            "seleção alterada, falta salvar"
        ]
    );
    s.desfazer(&b);
    assert!(!s.alterada);
    assert_eq!(s.sel, BTreeSet::from([10, 12]));
}

#[test]
fn salvar_monta_o_select() {
    let b = branch();
    let mut s = Selecao::de(&b);
    let p = s.pedido(&b, true);
    let c = p.corpo();
    assert_eq!(c["mode"], json!("prs"));
    assert_eq!(c["prs"], json!([10, 12]));
    assert_eq!(c["apply"], json!(true));
    let d = p.confirmacao.unwrap().detalhe.unwrap();
    assert!(d.starts_with("Conjunto: main + #10 #12.\nSai do prs.list: @me"));
    assert!(d.contains("Depois roda o update.sh"));
    s.trocar_modo(Modo::SoBase);
    let d = s.pedido(&b, false).confirmacao.unwrap().detalhe.unwrap();
    assert_eq!(
        d,
        "Conjunto: só a main.\nPR empilhada traz a stack abaixo.\nO ambiente só muda ao Atualizar."
    );
    s.trocar_modo(Modo::ComPrs);
    s.sel.clear();
    assert_eq!(
        motivo_trava(false, &s, &b).as_deref(),
        Some("Marque uma PR ou escolha só a main.")
    );
    assert!(
        motivo_trava(true, &s, &b)
            .unwrap()
            .starts_with("Ciclo em curso")
    );
    assert!(pedido_fetch().confirmacao.is_some());
}
