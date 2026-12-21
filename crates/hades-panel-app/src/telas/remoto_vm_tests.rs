use serde_json::json;

use super::*;

const AGORA: &str = "2026-12-21T12:00:00Z";

#[test]
fn nunca_publicado_sem_chave_nem_token() {
    let r = Remoto::de(
        &json!({ "remote": { "hasKey": false, "remote": false }, "widget": { "configured": false } }),
        AGORA,
    );
    assert!(!r.remoto);
    assert_eq!(r.principal, "O painel só abre nesta máquina");
    assert_eq!(r.resto, ["sem chave de acesso", "widget sem token"]);
    assert_eq!(r.tunel.estado, (Tom::Parado, "nunca publicado"));
    assert_eq!(r.tunel.rotulo_publicar, "Publicar painel");
    assert!(
        r.tunel
            .publicar
            .contains("túnel hades-panel na porta 21220, como unit hds-panel-tunnel")
    );
    assert_eq!(r.chave, None);
    assert_eq!(r.widget.estado, (Tom::Parado, "fora do ar"));
    assert_eq!(r.widget.url, None);
    assert!(r.widget.nota.contains("porta do widget"));
    assert!(
        r.widget
            .nota
            .ends_with("Validade desconhecida; rode tunnel.sh widget-stamp.")
    );
}

#[test]
fn no_ar_com_chave_token_e_widget_vencido() {
    let d = json!({
        "remote": { "url": "https://x.devtunnels.ms", "hasKey": true, "key": "abc", "remote": false },
        "widget": { "configured": true, "createdAt": "2026-12-01T09:30:00Z", "port": 21230,
                    "tunnel": { "url": "https://w.devtunnels.ms/", "expiresAt": "2026-12-20T00:00:00.000Z" } },
        "panelTunnelActive": true, "widgetTunnelActive": true, "panelTunnelMoving": false,
        "tunnelName": "hades-panel-2", "panelPort": "21300", "unitPrefix": "hds_2"
    });
    let r = Remoto::de(&d, AGORA);
    assert_eq!(r.principal, "O painel abre fora da máquina");
    assert_eq!(r.tunel.estado, (Tom::Ok, "no ar"));
    assert_eq!(r.tunel.rotulo_publicar, "Publicar de novo");
    assert!(
        r.tunel
            .publicar
            .contains("túnel hades-panel-2 na porta 21300, como unit hds_2-panel-tunnel")
    );
    assert_eq!(r.chave.as_deref(), Some("abc"));
    assert_eq!(r.token_criado.as_deref(), Some("Criado em 01/12 09:30Z."));
    assert_eq!(
        r.widget.url.as_deref(),
        Some("https://w.devtunnels.ms/api/widget")
    );
    assert_eq!(r.widget.estado, (Tom::Aviso, "acesso vencido"));
    assert!(r.widget.nota.contains("porta 21230"));
    assert!(r.widget.nota.contains("O acesso venceu em 20/12 00:00Z"));
    let mexendo = Remoto::de(&json!({ "panelTunnelMoving": true }), AGORA);
    assert_eq!(mexendo.tunel.estado, (Tom::Ocupado, "mexendo no túnel…"));
}

#[test]
fn apk_gerado_desatualizado_e_ausente() {
    let a = Apk::de(
        &json!({ "exists": true, "outdated": true, "size": 3_250_000, "sha256": "f".repeat(64), "certSha256": "",
                 "versionName": "1.2.0", "versionCode": 12, "builtAt": "2026-12-20T15:00:00Z",
                 "kitVersion": "6.60.0", "path": "/d/android/hades-widget.apk" }),
        false,
    );
    assert_eq!(a.estado, (Tom::Aviso, "desatualizado"));
    assert_eq!(
        a.linhas,
        [
            ("Versão", "1.2.0 (código 12)".to_owned()),
            ("Gerado em", "20/12 15:00Z".to_owned()),
            ("Tamanho", "3,1 MB".to_owned())
        ]
    );
    assert_eq!(a.certificado, None);
    assert!(a.desatualizado.unwrap().contains("(kit 6.60.0)"));
    assert_eq!(a.botao, "Gerar de novo");
    let n = Apk::de(&json!({ "exists": false }), true);
    assert_eq!(n.estado, (Tom::Ocupado, "gerando…"));
    assert!(n.linhas.is_empty() && n.sha.is_none());
    assert_eq!(n.botao, "Gerando…");
    assert_eq!(curto("0123456789abcdef"), "0123456789ab…");
}
