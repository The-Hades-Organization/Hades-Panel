use serde_json::json;

use super::*;

#[test]
fn lista_com_estado_avisos_e_grupos_do_ativo() {
    let x = json!({
        "version": "6.60.0", "repo": "org/app", "packsRoot": "/p", "packs": [
            { "name": "app", "state": "ativo", "mine": true, "git": true, "repo": "org/app", "url": "git@x:org/app",
              "branch": "main", "commit": "0123456789abcdef0123", "behind": 2, "dirty": true, "unpublished": 1,
              "core": { "state": "ok", "core": ">=6" },
              "adds": { "keys": [{ "group": "App" }, { "group": "App" }, { "group": "Banco" }], "steps": [], "checks": [],
                        "doctor": true, "pages": [{ "label": "Dados" }], "routes": [1], "actions": [] } },
            { "name": "outro", "state": "outro-projeto", "git": false, "core": { "state": "fora" }, "adds": {} },
            { "name": "quebrado", "error": "perfil ilegível" }
        ]
    });
    let l = Lista::de(&x);
    assert_eq!(l.principal, "app ativo nesta instalação");
    assert_eq!(
        l.resto,
        ["núcleo 6.60.0", "worktree de org/app", "1 com atualização"]
    );
    assert_eq!(l.resumo, "3 em /p");
    let a = &l.pacotes[0];
    assert_eq!(a.estado, Some(("ativo".into(), Tom::Ok)));
    assert!(a.meu && a.git && a.ativo);
    assert_eq!(a.fonte, "git@x:org/app · main @ 0123456789ab");
    assert_eq!(
        a.nucleo,
        ("compatível com este núcleo (>=6)".into(), Tom::Parado)
    );
    let avisos: Vec<_> = a.avisos.iter().map(|x| x.0.as_str()).collect();
    assert_eq!(
        avisos,
        [
            "mudança local",
            "1 commit não publicado",
            "2 commits a atualizar"
        ]
    );
    assert_eq!(a.grupos, ["App", "Banco"]);
    assert_eq!(
        a.acrescenta,
        "3 configurações · doctor · página: Dados · 1 rota"
    );
    let o = &l.pacotes[1];
    assert_eq!(o.fonte, "(sem remote) · não é um clone git");
    assert_eq!(o.nucleo.1, Tom::Ruim);
    assert_eq!(o.origem, "sem repositório de projeto declarado");
    assert!(o.grupos.is_empty());
    assert_eq!(
        o.acrescenta,
        "Não acrescenta configurações, passos nem páginas."
    );
    let q = &l.pacotes[2];
    assert_eq!(q.estado, None);
    assert_eq!(q.erro.as_deref(), Some("perfil ilegível"));
}

#[test]
fn previa_de_adicionar_ok_e_recusada() {
    let v = json!({
        "ok": true, "id": "0123456789abcdef", "name": "app", "commit": "abcdef0123456789abcdef0123456789abcdef01",
        "branch": "main", "subject": "feat: x", "repo": "org/app", "activates": true,
        "core": { "state": "sem-core" },
        "runs": [{ "path": "post-install.sh", "lines": 10, "sha256": "ffffffffffffffffff", "text": "echo" },
                 { "path": "panel/x.js", "lines": 9000, "sha256": "aaaaaaaaaaaaaaaa", "text": null }],
        "other": ["onboard.tsv"], "adds": {}
    });
    let p = PreviaAdicionar::de(&v);
    assert!(p.pode());
    assert_eq!(p.botao, "Instalar e ativar abcdef012345");
    assert_eq!(p.efeito.as_deref(), Some("ativa nesta instalação"));
    assert_eq!(p.nucleo.1, Tom::Aviso);
    assert_eq!(p.executa[0].meta, "10 linhas · sha256 ffffffffffff…");
    assert_eq!(p.executa[1].texto, None);
    assert_eq!(p.outros.as_deref(), Some("onboard.tsv"));
    let r = PreviaAdicionar::de(
        &json!({ "ok": false, "code": "invalid_url", "error": "URL fora do GitHub" }),
    );
    assert!(!r.pode());
    assert_eq!(
        r.recusa,
        Some(Recusa {
            codigo: "invalid_url".into(),
            erro: "URL fora do GitHub".into()
        })
    );
    assert_eq!(r.botao, "Instalar");
}

#[test]
fn previa_de_atualizar_em_dia_e_com_commits() {
    let em_dia = PreviaAtualizar::de(&json!({
        "ok": true, "upToDate": true, "upstream": "origin/main", "commit": "0123456789abcdef"
    }));
    assert!(!em_dia.pode());
    assert_eq!(
        em_dia.em_dia.as_deref(),
        Some("Já está no mais novo de origin/main (0123456789ab).")
    );
    let v = PreviaAtualizar::de(&json!({
        "ok": true, "commit": "0123456789abcdef", "target": "fedcba9876543210", "commits": ["a feat", "b fix"],
        "runsChanged": true, "stat": " x | 2 +-", "diff": "+echo", "cut": true
    }));
    assert!(v.pode());
    assert_eq!(
        v.resumo,
        Some((
            "0123456789ab → fedcba987654 · 2 commits · muda o que executa".into(),
            true
        ))
    );
    assert_eq!(v.commits, "a feat\nb fix");
    assert!(
        v.diff
            .unwrap()
            .ends_with("(cortado: confira o resto no repositório)")
    );
}
