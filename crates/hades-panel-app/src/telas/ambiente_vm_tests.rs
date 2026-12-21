use serde_json::json;

use super::*;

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
