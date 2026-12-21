use serde_json::json;

use super::*;

#[test]
fn code_mostra_base_prs_conflitos_e_documentos() {
    let l = code(&json!({
        "baseName": "develop", "base": "origin/develop",
        "develop": {"sha": "abcdef1234", "subject": "feat: x", "newCommits": 2},
        "prs": [{"number": 7, "title": "Tela", "base": "develop", "sha": "1234567890"}],
        "conflicts": ["#8 a.ts"],
    }));
    assert_eq!(l.linha, "1 PR incluída · 1 conflito");
    let titulos: Vec<&str> = l.grupos.iter().map(|g| g.titulo.as_str()).collect();
    assert_eq!(
        titulos,
        ["Base", "PRs incluídas", "Conflitos", "Documentos"]
    );
    assert_eq!(l.grupos[0].linhas[0].titulo, "develop · abcdef12");
    assert_eq!(
        l.grupos[0].linhas[0].selo.as_ref().unwrap().0,
        "2 commits novos"
    );
    assert_eq!(l.grupos[1].linhas[0].titulo, "#7 Tela");
    assert_eq!(
        l.grupos[3].linhas[0].abre,
        Some(Abrir::Log("doc:rebuild.report".into()))
    );
}

#[test]
fn notify_marca_canal_que_falhou() {
    assert!(!falhou("enviado"));
    assert!(!falhou("Silêncio"));
    assert!(falhou("erro 500"));
    let l = notify(&json!({
        "enabled": true, "desktop": true, "ntfy": false,
        "sources": {"gate": {"err": "x"}},
        "history": [
            {"ts": "10:00", "event": "gate", "text": "falhou", "sev": "alta", "channels": {"desktop": "ok", "ntfy": "erro"}},
        ],
    }));
    assert_eq!(l.linha, "ligadas · 1 no histórico");
    let h = &l.grupos[2].linhas[0];
    assert_eq!(
        h.selo.as_ref().unwrap(),
        &("falhou: ntfy".into(), Tom::Ruim)
    );
    assert_eq!(l.grupos[1].linhas[0].selo.as_ref().unwrap().1, Tom::Ruim);
}

#[test]
fn onboard_agrupa_por_recurso_com_os_botoes_do_web() {
    let l = onboard(&json!({
        "features": [
            {"id": "tunel", "label": "Túnel", "choice": "selecionada", "steps": [
                {"id": "token", "name": "Token", "state": "pendente", "who": "dono", "note": "falta",
                 "detail": "Gere o token.", "command": "hades env tunnel", "interactive": true, "page": "remote"},
                {"id": "unit", "name": "Unit", "state": "pendente", "who": "hades", "runnable": true, "command": "bash x.sh"},
                {"id": "pwa", "name": "PWA", "state": "feito", "manual": true},
                {"id": "na", "name": "Outro", "state": "na"},
            ]},
            {"id": "notify", "label": "Avisos", "choice": "nova", "steps": [
                {"id": "pwa2", "name": "Celular", "state": "pendente", "manual": true},
            ]},
        ],
        "progress": {"pending": 2, "unchosen": ["notify"], "pendingFeatures": ["tunel"], "tourDone": false},
        "complete": false,
    }));
    assert_eq!(
        l.linha,
        "1 de 4 passos feitos · falta escolher o que preparar (notify) · 2 passos pendentes em tunel · fazer o tour do painel"
    );
    assert_eq!(l.grupos[0].titulo, "Túnel");
    assert_eq!(l.grupos[0].meta, "escolhida · 1 de 3 feitos");
    let rot = |b: &[Botao]| b.iter().map(|b| b.rotulo.clone()).collect::<Vec<_>>();
    assert_eq!(rot(&l.grupos[0].botoes), ["Pular"]);
    assert_eq!(rot(&l.grupos[1].botoes), ["Escolher", "Pular"]);
    let token = &l.grupos[0].linhas[0];
    assert_eq!(token.detalhe, "você faz · falta");
    assert_eq!(token.copiar.as_deref(), Some("! hades env tunnel"));
    assert_eq!(
        token.abre,
        Some(Abrir::Texto(
            "Gere o token.\n\n```\nhades env tunnel\n```".into()
        ))
    );
    assert_eq!(rot(&token.botoes), ["Abrir a página"]);
    assert_eq!(token.botoes[0].efeito, Efeito::Ir("remote".into()));
    let unit = &l.grupos[0].linhas[1];
    assert_eq!(rot(&unit.botoes), ["Executar pelo Hades"]);
    assert_eq!(
        unit.botoes[0].efeito,
        Efeito::Onboard(Onboard::Rodar("unit".into()))
    );
    assert!(unit.botoes[0].confirmacao.is_some());
    assert_eq!(unit.selo, Some(("pendente".into(), Tom::Aviso)));
    let pwa = &l.grupos[0].linhas[2];
    assert_eq!(rot(&pwa.botoes), ["Desmarcar"]);
    assert_eq!(pwa.copiar, None);
    let cel = &l.grupos[1].linhas[0];
    assert_eq!(rot(&cel.botoes), ["Marcar como feito"]);
    // pendente de recurso não escolhido fica quieto
    assert_eq!(cel.selo, Some(("pendente".into(), Tom::Parado)));
    assert_eq!(rot(&l.botoes), ["Fazer o tour", "Verificar de novo"]);
    assert_eq!(l.botoes[0].efeito, Efeito::Tour("onboard".into()));
    assert_eq!(
        onboard(&json!({"complete": true})).linha,
        "Onboarding completo · 0 passos feitos"
    );
}

#[test]
fn herdr_monta_sessoes_e_panes() {
    assert_eq!(
        herdr(&json!({"available": false, "reason": "herdr indisponível"})).unwrap_err(),
        "herdr indisponível"
    );
    let l = herdr(&json!({
        "available": true, "session": "default", "reason": null,
        "sessions": [{"name": "default", "running": true, "agents": 1, "working": 1, "blocked": 0}],
        "tree": [{"id": "w1", "label": "repo", "tabs": [{"label": "aba", "panes": [
            {"id": "p1", "name": "rs-1", "agent": "claude", "status": "working", "cwd": "/a"},
        ]}]}],
    }))
    .unwrap();
    assert_eq!(l.linha, "1 sessão · árvore de default");
    assert_eq!(l.grupos[1].titulo, "repo");
    let p = &l.grupos[1].linhas[0];
    assert_eq!(p.titulo, "rs-1");
    assert_eq!(p.detalhe, "aba · claude · /a");
    assert_eq!(
        p.abre,
        Some(Abrir::Pane {
            sessao: "default".into(),
            id: "p1".into()
        })
    );
}
