//! O Argos no painel. Com a feature `argos`, a view dele entra embutida como as outras ferramentas (`embutidas`),
//! sobre o supervisor compartilhado (`argos serve`); a página fixa "Argos" do trilho leva às telas dele. Sem a
//! feature, a página diz como abrir o Argos: a janela própria (`argos-app` no `PATH`) ou o canvas no painel web.
//! Nos dois casos, "Abrir em janela própria" abre o `argos-app` como processo à parte.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const BINARIO: &str = "argos-app";

/// Id do Argos entre as ferramentas embutidas (`argos_app::embed::ID`).
pub const ID: &str = "argos";

/// Id do item da paleta que abre a janela própria.
pub const ITEM_JANELA: &str = "argos:janela";

/// Rota do canvas no painel web (`route` de `kit/panel/ui/app.tsx:712`, página `argos`).
pub const ROTA_WEB: &str = "#/argos";

/// O que a página sem o Argos embutido mostra, lido no executor de fundo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Estado {
    /// `argos-app` no `PATH`: dá para abrir a janela própria.
    Instalado,
    /// Sem `argos-app`; o link do canvas no painel web.
    NaoInstalado(String),
}

/// `argos-app` no `PATH`, como o shell o acharia.
pub fn achar(path: Option<&OsStr>) -> Option<PathBuf> {
    std::env::split_paths(path?)
        .map(|d| d.join(BINARIO))
        .find(|p| executavel(p))
}

fn executavel(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    p.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Procura o `argos-app` e, sem ele, a URL do painel web. Bloqueia: chame no executor de fundo.
pub fn consultar() -> Estado {
    match achar(std::env::var_os("PATH").as_deref()) {
        Some(_) => Estado::Instalado,
        None => Estado::NaoInstalado(link_canvas(url_painel().as_deref())),
    }
}

/// Abre a janela do Argos num processo à parte (ela fala com o mesmo supervisor).
pub fn abrir_janela() -> Result<(), String> {
    let bin = achar(std::env::var_os("PATH").as_deref())
        .ok_or_else(|| format!("{BINARIO} não está no PATH"))?;
    Command::new(bin)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
        .map_err(|e| e.to_string())
}

/// Link do canvas no painel web, a partir da URL do painel (`hades panel service url`).
pub fn link_canvas(url_painel: Option<&str>) -> String {
    match url_painel.map(str::trim).filter(|u| u.starts_with("http")) {
        Some(u) => format!("{}/{ROTA_WEB}", u.trim_end_matches('/')),
        None => "`hades panel service url`, página Argos".to_owned(),
    }
}

/// A URL do painel web. Bloqueia: chame no executor de fundo.
pub fn url_painel() -> Option<String> {
    let out = Command::new("hades")
        .args(["panel", "service", "url"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    (out.status.success() && !s.is_empty()).then_some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sem_binario_no_path_nao_acha() {
        assert_eq!(achar(None), None);
        let d = std::env::temp_dir().join("hades-panel-argos-vazio");
        std::fs::create_dir_all(&d).expect("pasta");
        assert_eq!(achar(Some(d.as_os_str())), None);
    }

    #[test]
    fn acha_o_executavel_no_path() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("hades-panel-argos-{}", std::process::id()));
        std::fs::create_dir_all(&d).expect("pasta");
        let bin = d.join(BINARIO);
        std::fs::write(&bin, "#!/bin/sh\n").expect("binário");
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).expect("modo");
        let path = std::env::join_paths([Path::new("/nao/existe"), d.as_path()]).expect("PATH");
        assert_eq!(achar(Some(&path)), Some(bin));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn link_do_canvas_web() {
        assert_eq!(
            link_canvas(Some("http://127.0.0.1:21220/\n")),
            "http://127.0.0.1:21220/#/argos"
        );
        assert!(link_canvas(None).contains("hades panel service url"));
        assert!(link_canvas(Some("erro")).contains("hades panel service url"));
    }

    #[cfg(feature = "argos")]
    #[test]
    fn id_bate_com_o_do_argos() {
        assert_eq!(ID, argos_app::embed::ID);
    }
}
