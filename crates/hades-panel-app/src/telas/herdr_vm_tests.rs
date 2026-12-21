use serde_json::json;

use super::*;
use hades_panel_core::herdr_acoes::Admin;

fn exemplo() -> HerdrVm {
    de(&json!({
        "available": true,
        "session": "default",
        "sessions": [{"name": "default", "running": true, "default": true, "agents": 2, "working": 1, "blocked": 1}],
        "tree": [{
            "id": "w1", "label": "api", "worktree": {"path": "/r/api"},
            "tabs": [{"id": "t1", "label": null, "number": 1, "panes": [
                {"id": "1:p1", "name": "rev", "agent": "claude", "status": "working", "cwd": "/r/api"},
                {"id": "1:p2", "name": null, "agent": null, "status": "unknown", "cwd": "/tmp", "title": "vim"},
                {"id": "1:p3", "name": "dev", "agent": "codex", "status": "blocked", "cwd": "/r/api"}
            ]}]
        }, {"id": "w2", "label": null, "number": 2, "tabs": []}],
        "reason": null
    }))
    .unwrap()
}

#[test]
fn le_sessoes_e_arvore() {
    let vm = exemplo();
    assert_eq!(vm.sessoes[0].bloqueados, 1);
    assert_eq!(vm.arvore[0].abas[0].rotulo, "aba 1");
    assert_eq!(vm.arvore[0].abas[0].confirmar, "t1");
    assert_eq!(vm.arvore[1].rotulo, "workspace 2");
    assert_eq!(vm.arvore[1].confirmar, "w2");
    assert_eq!(vm.pane("1:p2").unwrap().rotulo(), "terminal");
    assert_eq!(vm.pane("1:p1").unwrap().rotulo(), "rev");
    assert_eq!(vm.contagem(), (1, 1));
    assert_eq!(
        de(&json!({"available": false, "reason": "binário herdr ausente"})).unwrap_err(),
        "binário herdr ausente"
    );
}

#[test]
fn filtra_por_estado_e_busca() {
    let vm = exemplo();
    let f = vm.filtrada(Filtro::Esperando, "");
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].abas[0].panes.len(), 1);
    assert_eq!(f[0].abas[0].panes[0].id, "1:p3");
    let b = vm.filtrada(Filtro::Todos, "VIM");
    assert_eq!(b[0].abas[0].panes[0].id, "1:p2");
    assert_eq!(b.len(), 1);
    // sem filtro, o workspace vazio continua (dá para criar aba nele)
    assert_eq!(vm.filtrada(Filtro::Todos, "").len(), 2);
    assert!(vm.filtrada(Filtro::Trabalhando, "nada").is_empty());
}

#[test]
fn primeiro_e_quem_espera_voce() {
    let vm = exemplo();
    assert_eq!(vm.primeiro(Filtro::Todos).as_deref(), Some("1:p3"));
    assert_eq!(vm.primeiro(Filtro::Trabalhando).as_deref(), Some("1:p1"));
    assert_eq!(Filtro::de_link("blocked"), Filtro::Esperando);
    assert_eq!(Filtro::de_link("x"), Filtro::Todos);
    assert_eq!(
        Filtro::de_indice(Filtro::Trabalhando.indice()),
        Filtro::Trabalhando
    );
}

#[test]
fn estados_em_palavras() {
    assert_eq!(estado("blocked"), ("espera por você", Tom::Aviso));
    assert_eq!(estado("working").1, Tom::Ocupado);
    assert_eq!(estado("").0, "sem agente");
}

#[test]
fn gerencia_monta_o_pedido() {
    let f = Formulario {
        nome: " dev ".into(),
        args: "--model  opus".into(),
        ..Formulario::default()
    };
    assert_eq!(
        admin(Gerencia::AgenteIniciar, "1:p2", &f),
        Admin::AgenteIniciar {
            pane: "1:p2".into(),
            nome: "dev".into(),
            tipo: "claude".into(),
            args: vec!["--model".into(), "opus".into()],
        }
    );
    assert_eq!(
        admin(Gerencia::PaneDividir, "1:p2", &Formulario::default()),
        Admin::PaneDividir {
            pane: "1:p2".into(),
            direcao: "right".into()
        }
    );
    assert!(Gerencia::PaneFechar.destrutiva());
    assert!(Gerencia::AbaRenomear.rotulo_obrigatorio());
    assert_eq!(
        Gerencia::WorkspaceCriar.campos(),
        &[Campo::Rotulo, Campo::Pasta]
    );
}

#[test]
fn nome_da_confirmacao() {
    let vm = exemplo();
    assert_eq!(
        nome_para_confirmar(&vm, Gerencia::WorkspaceFechar, "w1").as_deref(),
        Some("api")
    );
    assert_eq!(
        nome_para_confirmar(&vm, Gerencia::PaneFechar, "1:p2").as_deref(),
        Some("1:p2")
    );
    assert_eq!(
        nome_para_confirmar(&vm, Gerencia::PaneFechar, "1:p3").as_deref(),
        Some("dev")
    );
    assert_eq!(nome_para_confirmar(&vm, Gerencia::AbaCriar, "w1"), None);
    assert!(tecla_perigosa("Ctrl+C"));
    assert_eq!(rotulo_tecla("Up"), "↑");
}
