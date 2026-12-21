//! View-model da tela Acesso remoto (`kit/panel/ui/pages/remote.tsx` e `widget-apk.tsx`), sem gpui: o túnel do
//! painel, a chave de acesso, o token e o túnel do widget e o APK, de `remoto::painel` e `remoto::apk_info`.

use serde_json::Value;

use super::orquestracao_vm::quando;
use crate::vm::Tom;

fn s(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_owned()
}

fn sim(v: &Value, k: &str) -> bool {
    v[k].as_bool().unwrap_or(false)
}

/// Os 19 primeiros de um ISO (`AAAA-MM-DDTHH:MM:SS`), para comparar instantes em UTC como texto.
fn instante(iso: &str) -> &str {
    iso.get(..19).unwrap_or(iso)
}

/// O túnel do painel (`Remote`).
#[derive(Clone, Debug, PartialEq)]
pub struct Tunel {
    pub ativo: bool,
    pub mexendo: bool,
    pub url: Option<String>,
    pub estado: (Tom, &'static str),
    /// O que fica abaixo da URL.
    pub dica: &'static str,
    /// O texto da confirmação de publicar.
    pub publicar: String,
    pub rotulo_publicar: &'static str,
}

/// O túnel anônimo do widget (`WidgetTunnel`).
#[derive(Clone, Debug, PartialEq)]
pub struct TunelWidget {
    pub estado: (Tom, &'static str),
    /// `<url>/api/widget`.
    pub url: Option<String>,
    pub nota: String,
}

/// O APK do widget (`WidgetApk`).
#[derive(Clone, Debug, PartialEq)]
pub struct Apk {
    pub estado: (Tom, &'static str),
    pub existe: bool,
    /// Rótulo e valor, na ordem do web.
    pub linhas: Vec<(&'static str, String)>,
    pub sha: Option<String>,
    pub certificado: Option<String>,
    pub desatualizado: Option<String>,
    pub caminho: String,
    pub botao: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Remoto {
    /// Painel aberto pelo túnel: tudo fica no painel local.
    pub remoto: bool,
    pub principal: &'static str,
    pub resto: Vec<&'static str>,
    pub tunel: Tunel,
    pub chave: Option<String>,
    pub token_ativo: bool,
    /// `Criado em …`.
    pub token_criado: Option<String>,
    pub widget: TunelWidget,
    pub gerando_apk: bool,
}

impl Remoto {
    /// `agora_iso`: o instante atual em UTC (`remoto::utc_iso`), para saber se o acesso do widget venceu.
    pub fn de(d: &Value, agora_iso: &str) -> Self {
        let r = &d["remote"];
        let w = &d["widget"];
        let ativo = sim(d, "panelTunnelActive");
        let mexendo = sim(d, "panelTunnelMoving");
        let url = Some(s(r, "url")).filter(|u| !u.is_empty());
        let estado = if mexendo {
            (Tom::Ocupado, "mexendo no túnel…")
        } else if ativo {
            (Tom::Ok, "no ar")
        } else if url.is_some() {
            (Tom::Parado, "parado")
        } else {
            (Tom::Parado, "nunca publicado")
        };
        let chave = Some(s(r, "key")).filter(|k| sim(r, "hasKey") && !k.is_empty());
        let token_ativo = sim(w, "configured");
        let t = &w["tunnel"];
        let wurl = Some(s(t, "url"))
            .filter(|u| !u.is_empty())
            .map(|u| format!("{}/api/widget", u.trim_end_matches('/')));
        let vence = Some(s(t, "expiresAt")).filter(|x| x.len() >= 16);
        let vencido = vence
            .as_deref()
            .is_some_and(|x| instante(x) < instante(agora_iso));
        let wativo = sim(d, "widgetTunnelActive");
        let porta = match &w["port"] {
            Value::Number(n) => n.to_string(),
            _ => "do widget".into(),
        };
        let validade = match &vence {
            Some(x) => format!(
                "{} {}; renove com tunnel.sh widget-renew-cmds.",
                if vencido {
                    "O acesso venceu em"
                } else {
                    "O acesso vence em"
                },
                quando(x)
            ),
            None => "Validade desconhecida; rode tunnel.sh widget-stamp.".into(),
        };
        Self {
            remoto: sim(r, "remote"),
            principal: if ativo {
                "O painel abre fora da máquina"
            } else if url.is_some() {
                "Túnel do painel parado"
            } else {
                "O painel só abre nesta máquina"
            },
            resto: vec![
                if chave.is_some() {
                    "chave de acesso criada"
                } else {
                    "sem chave de acesso"
                },
                if token_ativo {
                    "widget com token"
                } else {
                    "widget sem token"
                },
            ],
            tunel: Tunel {
                ativo,
                mexendo,
                dica: if ativo {
                    "Entre com sua conta do GitHub e cole a chave."
                } else {
                    "A URL volta ao publicar de novo."
                },
                publicar: format!(
                    "Cria (se faltar) o túnel {} na porta {}, como unit {}-panel-tunnel.\nAcesso: só a conta dona do devtunnel, e o painel ainda pede a chave.",
                    Some(s(d, "tunnelName"))
                        .filter(|x| !x.is_empty())
                        .unwrap_or_else(|| "hades-panel".into()),
                    Some(s(d, "panelPort"))
                        .filter(|x| !x.is_empty())
                        .unwrap_or_else(|| "21220".into()),
                    Some(s(d, "unitPrefix"))
                        .filter(|x| !x.is_empty())
                        .unwrap_or_else(|| "hds".into()),
                ),
                rotulo_publicar: if url.is_some() {
                    "Publicar de novo"
                } else {
                    "Publicar painel"
                },
                url,
                estado,
            },
            chave,
            token_ativo,
            token_criado: (token_ativo && !s(w, "createdAt").is_empty())
                .then(|| format!("Criado em {}.", quando(&s(w, "createdAt")))),
            widget: TunelWidget {
                estado: if wativo && !vencido {
                    (Tom::Ok, "no ar")
                } else if vencido {
                    (Tom::Aviso, "acesso vencido")
                } else {
                    (Tom::Parado, "fora do ar")
                },
                url: wurl,
                nota: format!(
                    "Anônimo, só na porta {porta}: o token é a única autenticação. {validade}"
                ),
            },
            gerando_apk: sim(d, "apkBuilding"),
        }
    }
}

/// `(size / 1048576).toFixed(1)` com vírgula.
fn megas(b: f64) -> String {
    format!("{:.1} MB", b / 1_048_576.0).replace('.', ",")
}

impl Apk {
    pub fn de(a: &Value, gerando: bool) -> Self {
        let existe = sim(a, "exists");
        let saida = sim(a, "outdated");
        let estado = if gerando {
            (Tom::Ocupado, "gerando…")
        } else if !existe {
            (Tom::Parado, "não gerado")
        } else if saida {
            (Tom::Aviso, "desatualizado")
        } else {
            (Tom::Ok, "atualizado")
        };
        let mut linhas = Vec::new();
        if existe {
            let nome = s(a, "versionName");
            linhas.push((
                "Versão",
                if nome.is_empty() {
                    "desconhecida".into()
                } else {
                    format!("{nome} (código {})", a["versionCode"])
                },
            ));
            let gerado = s(a, "builtAt");
            linhas.push((
                "Gerado em",
                if gerado.is_empty() {
                    "—".into()
                } else {
                    quando(&gerado)
                },
            ));
            linhas.push(("Tamanho", megas(a["size"].as_f64().unwrap_or(0.0))));
        }
        let kit = s(a, "kitVersion");
        Self {
            estado,
            existe,
            linhas,
            sha: Some(s(a, "sha256")).filter(|x| existe && !x.is_empty()),
            certificado: Some(s(a, "certSha256")).filter(|x| existe && !x.is_empty()),
            desatualizado: (existe && saida).then(|| {
                format!(
                    "Os fontes mudaram depois deste build{}: gere de novo antes de instalar.",
                    if kit.is_empty() {
                        String::new()
                    } else {
                        format!(" (kit {kit})")
                    }
                )
            }),
            caminho: s(a, "path"),
            botao: if gerando {
                "Gerando…"
            } else if existe {
                "Gerar de novo"
            } else {
                "Gerar APK"
            },
        }
    }
}

/// `sha.slice(0, 12)…`.
pub fn curto(sha: &str) -> String {
    format!("{}…", sha.chars().take(12).collect::<String>())
}

#[cfg(test)]
#[path = "remoto_vm_tests.rs"]
mod tests;
