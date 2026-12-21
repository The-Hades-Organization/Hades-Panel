use super::*;
use crate::teste_vivo::{Falso, panel, sandbox, write};

#[test]
fn estado_sem_tunel_nem_chave() {
    let h = sandbox("remoto-vazio");
    let v = estado(&panel(&h));
    assert_eq!(
        v,
        json!({ "url": null, "remote": false, "hasKey": false, "key": null })
    );
}

#[test]
fn estado_com_url_e_chave_aparadas() {
    let h = sandbox("remoto-cheio");
    write(
        &h.join("data/panel-tunnel.url"),
        "https://x.devtunnels.ms\n",
    );
    write(&h.join("data/panel/remote.key"), "  abc123 \n");
    let v = estado(&panel(&h));
    assert_eq!(v["url"], "https://x.devtunnels.ms");
    assert_eq!(v["hasKey"], true);
    assert_eq!(v["key"], "abc123");
}

#[test]
fn base64url_como_o_node() {
    assert_eq!(base64url(b""), "");
    assert_eq!(base64url(b"f"), "Zg");
    assert_eq!(base64url(b"fo"), "Zm8");
    assert_eq!(base64url(b"foo"), "Zm9v");
    assert_eq!(base64url(&[0xfb, 0xff, 0xbf]), "-_-_");
    assert_eq!(token_de(&[0u8; 32]).len(), 4 + 43);
}

#[test]
fn utc_iso_sem_fracao() {
    assert_eq!(utc_iso(0.0), "1970-01-01T00:00:00Z");
    assert_eq!(utc_iso(1_766_311_200.9), "2025-12-21T10:00:00Z");
}

#[test]
fn porta_do_widget_na_faixa() {
    assert_eq!(porta_widget(None), 0);
    assert_eq!(porta_widget(Some("80")), 0);
    assert_eq!(porta_widget(Some("21221")), 21221);
    assert_eq!(porta_widget(Some("x")), 0);
}

#[test]
fn token_criado_grava_o_hash_e_revogado_apaga() {
    let h = sandbox("remoto-token");
    let env = panel(&h);
    assert_eq!(widget_estado(&env)["configured"], false);
    let r = widget_token(&env, "create", 1_766_311_200.0).unwrap();
    let token = r["token"].as_str().unwrap().to_owned();
    assert!(token.starts_with("hdw_"));
    assert_eq!(r["createdAt"], "2025-12-21T10:00:00Z");
    let gravado = std::fs::read_to_string(h.join("data/panel/widget-token.json")).unwrap();
    assert_eq!(
        gravado,
        format!(
            "{{\"hash\": \"{}\", \"createdAt\": \"2025-12-21T10:00:00Z\"}}",
            sha256_hex(token.as_bytes())
        )
    );
    use std::os::unix::fs::PermissionsExt;
    let modo = std::fs::metadata(h.join("data/panel/widget-token.json"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(modo & 0o777, 0o600);
    let st = widget_estado(&env);
    assert_eq!(st["configured"], true);
    assert_eq!(st["createdAt"], "2025-12-21T10:00:00Z");
    let log = std::fs::read_to_string(h.join("data/logs/panel-widget.log")).unwrap();
    assert!(log.contains("acao=token-criado origem=local"));
    assert_eq!(
        widget_token(&env, "revoke", 1.0).unwrap(),
        json!({ "configured": false })
    );
    assert_eq!(widget_estado(&env)["configured"], false);
    assert_eq!(
        widget_token(&env, "revoke", 1.0).unwrap(),
        json!({ "configured": false })
    );
    assert!(widget_token(&env, "x", 1.0).is_err());
}

#[test]
fn token_sem_hash_nao_conta() {
    let h = sandbox("remoto-token-ruim");
    write(&h.join("data/panel/widget-token.json"), "{\"hash\": \"\"}");
    assert_eq!(widget_estado(&panel(&h))["configured"], false);
}

#[test]
fn tunel_do_widget_pelos_arquivos() {
    let h = sandbox("remoto-widget-tunel");
    write(&h.join("data/widget-tunnel.url"), "https://w.ms/\n");
    write(
        &h.join("data/widget-tunnel.expires"),
        "2026-01-20T00:00:00Z",
    );
    let st = widget_estado(&panel(&h));
    assert_eq!(st["tunnel"]["url"], "https://w.ms/");
    assert_eq!(st["tunnel"]["expiresAt"], "2026-01-20T00:00:00Z");
}

#[test]
fn apk_ausente_e_presente_com_sidecar() {
    let h = sandbox("remoto-apk");
    let env = panel(&h);
    assert_eq!(apk_info(&env), json!({ "exists": false }));
    write(&h.join("data/android/hades-widget.apk"), "APK");
    let sha = sha256_hex(b"APK");
    write(&h.join("data/android/widget/a.kt"), "a");
    write(&h.join("data/android/widget/build/x"), "ignorado");
    let fontes = fontes_sha(&h.join("data/android/widget")).unwrap();
    assert_eq!(
        fontes,
        sha256_hex(format!("{}  ./a.kt\n", sha256_hex(b"a")).as_bytes())
    );
    write(
        &h.join("data/android/hades-widget.apk.json"),
        &format!(
            r#"{{"sha256":"{sha}","versionName":"1.2.0","versionCode":12,"builtAt":"2026-01-01T00:00:00Z","sourcesSha256":"{fontes}"}}"#
        ),
    );
    let i = apk_info(&env);
    assert_eq!(i["exists"], true);
    assert_eq!(i["size"], 3);
    assert_eq!(i["sha256"], sha);
    assert_eq!(i["versionName"], "1.2.0");
    assert_eq!(i["versionCode"], 12);
    assert_eq!(i["outdated"], false);
    assert_eq!(nome_download(&i), "hades-widget-1.2.0.apk");
    write(&h.join("data/android/widget/b.kt"), "b");
    assert_eq!(apk_info(&env)["outdated"], true);
}

#[test]
fn sidecar_de_outro_apk_nao_vale() {
    let h = sandbox("remoto-apk-trocado");
    write(&h.join("data/android/hades-widget.apk"), "APK");
    write(
        &h.join("data/android/hades-widget.apk.json"),
        r#"{"sha256":"outro","versionName":"1.2.0"}"#,
    );
    let i = apk_info(&panel(&h));
    assert_eq!(i["versionName"], Value::Null);
    assert_eq!(nome_download(&i), "hades-widget.apk");
}

#[test]
fn painel_junta_units_e_jobs() {
    let h = sandbox("remoto-painel");
    let env = panel(&h);
    let vivo = Falso {
        ativas: vec!["hds-panel-tunnel".into()],
        ..Falso::default()
    };
    let v = painel(&env, &vivo);
    assert_eq!(v["panelTunnelActive"], true);
    assert_eq!(v["widgetTunnelActive"], false);
    assert_eq!(v["panelTunnelMoving"], false);
    assert_eq!(v["panelPort"], "21220");
    assert_eq!(v["tunnelName"], "hades-panel");
}
