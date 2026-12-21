//! View-model da tela Plugins (`kit/panel/ui/pages/plugins.tsx`), sem gpui: a lista do `plugins.sh list --json` e as
//! prévias de adicionar e atualizar (`POST /api/plugins` com `preview-add` e `preview-update`).

use serde_json::Value;

use crate::vm::{Tom, plural};

fn s(v: &Value, k: &str) -> String {
    match &v[k] {
        Value::String(x) => x.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn arr(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn n(v: &Value) -> u64 {
    match v {
        Value::Number(x) => x.as_u64().unwrap_or(0),
        Value::Bool(true) => 1,
        _ => 0,
    }
}

/// `pkShort`: os 12 primeiros do sha.
pub fn curto(sha: &str) -> String {
    sha.chars().take(12).collect()
}

/// `PK_CORE` e `coreText`: a versão do núcleo que o pacote pede, com o tom quando há algo a resolver.
pub fn nucleo(c: &Value) -> (String, Tom) {
    let (tom, palavra) = match c["state"].as_str() {
        Some("ok") => (Tom::Parado, "compatível com este núcleo"),
        Some("sem-core") => (Tom::Aviso, "não declara a versão do núcleo"),
        Some("fora") => (Tom::Ruim, "pede outra versão do núcleo"),
        _ => (Tom::Ruim, "versão do núcleo pedida é inválida"),
    };
    let versao = s(c, "core");
    let texto = if versao.is_empty() {
        palavra.to_owned()
    } else {
        format!("{palavra} ({versao})")
    };
    (texto, tom)
}

fn varios(n: usize, um: &str, muitos: &str) -> String {
    format!("{n} {}", if n == 1 { um } else { muitos })
}

/// `PkAdds`: o que o plugin acrescenta, numa linha.
pub fn acrescenta(adds: &Value) -> String {
    if !adds.is_object() {
        return String::new();
    }
    let mut chips = Vec::new();
    let k = arr(&adds["keys"]).len();
    if k > 0 {
        chips.push(varios(k, "configuração", "configurações"));
    }
    let p = arr(&adds["steps"]).len();
    if p > 0 {
        chips.push(varios(p, "passo", "passos"));
    }
    let c = arr(&adds["checks"]).len();
    if c > 0 {
        chips.push(varios(c, "checagem", "checagens"));
    }
    if adds["doctor"].as_bool().unwrap_or(false) {
        chips.push("doctor".into());
    }
    let paginas: Vec<String> = arr(&adds["pages"]).iter().map(|x| s(x, "label")).collect();
    if !paginas.is_empty() {
        let rot = if paginas.len() > 1 {
            "páginas"
        } else {
            "página"
        };
        chips.push(format!("{rot}: {}", paginas.join(", ")));
    }
    let r = arr(&adds["routes"]).len();
    if r > 0 {
        chips.push(varios(r, "rota", "rotas"));
    }
    let a = arr(&adds["actions"]).len();
    if a > 0 {
        chips.push(varios(a, "ação", "ações"));
    }
    if chips.is_empty() {
        "Não acrescenta configurações, passos nem páginas.".into()
    } else {
        chips.join(" · ")
    }
}

/// Um pacote da lista (`PkRow`).
#[derive(Clone, Debug, PartialEq)]
pub struct Pacote {
    pub nome: String,
    /// `de <repo>` ou o aviso de sem repositório.
    pub origem: String,
    /// `None`: pacote ilegível, com o erro em `erro`.
    pub estado: Option<(String, Tom)>,
    pub erro: Option<String>,
    pub ativo: bool,
    /// Pacote desta instalação: ganha o interruptor.
    pub meu: bool,
    pub git: bool,
    pub atras: u64,
    /// `url · branch @ commit`.
    pub fonte: String,
    pub nucleo: (String, Tom),
    /// Mudança local, não publicado, a atualizar.
    pub avisos: Vec<(String, Tom)>,
    pub perfil_invalido: Option<String>,
    pub acrescenta: String,
    /// Grupos das Configurações que o plugin ativo acrescenta (`Configurar:`).
    pub grupos: Vec<String>,
}

impl Pacote {
    pub fn de(p: &Value) -> Self {
        let nome = s(p, "name");
        let erro = Some(s(p, "error")).filter(|e| !e.is_empty());
        let estado = s(p, "state");
        let (palavra, tom) = match estado.as_str() {
            "ativo" => ("ativo", Tom::Ok),
            "desligado" => ("desligado", Tom::Parado),
            _ => ("de outro projeto", Tom::Parado),
        };
        let ativo = estado == "ativo";
        let git = p["git"].as_bool().unwrap_or(false);
        let mut avisos = Vec::new();
        if p["dirty"].as_bool().unwrap_or(false) {
            avisos.push(("mudança local".to_owned(), Tom::Aviso));
        }
        let np = n(&p["unpublished"]) as usize;
        if np > 0 {
            avisos.push((
                format!(
                    "{np} commit{} não publicado{}",
                    if np > 1 { "s" } else { "" },
                    if np > 1 { "s" } else { "" }
                ),
                Tom::Aviso,
            ));
        }
        let atras = n(&p["behind"]);
        if atras > 0 {
            avisos.push((
                format!(
                    "{atras} commit{} a atualizar",
                    if atras > 1 { "s" } else { "" }
                ),
                Tom::Ocupado,
            ));
        }
        let erros: Vec<String> = arr(&p["errors"])
            .iter()
            .take(3)
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        let mut grupos: Vec<String> = Vec::new();
        if ativo {
            for k in arr(&p["adds"]["keys"]) {
                let g = s(k, "group");
                if !g.is_empty() && !grupos.contains(&g) {
                    grupos.push(g);
                }
            }
        }
        let url = s(p, "url");
        let repo = s(p, "repo");
        Self {
            origem: if repo.is_empty() {
                "sem repositório de projeto declarado".into()
            } else {
                format!("de {repo}")
            },
            estado: erro.is_none().then(|| (palavra.to_owned(), tom)),
            erro,
            ativo,
            meu: p["mine"].as_bool().unwrap_or(false),
            git,
            atras,
            fonte: format!(
                "{} · {}",
                if url.is_empty() {
                    "(sem remote)".into()
                } else {
                    url
                },
                if git {
                    format!("{} @ {}", s(p, "branch"), curto(&s(p, "commit")))
                } else {
                    "não é um clone git".into()
                }
            ),
            nucleo: nucleo(&p["core"]),
            avisos,
            perfil_invalido: (!erros.is_empty()).then(|| erros.join(" · ")),
            acrescenta: acrescenta(&p["adds"]),
            grupos,
            nome,
        }
    }
}

/// A lista (`Plugins`).
#[derive(Clone, Debug, PartialEq)]
pub struct Lista {
    pub principal: String,
    pub resto: Vec<String>,
    pub resumo: String,
    pub pacotes: Vec<Pacote>,
}

impl Lista {
    pub fn de(x: &Value) -> Self {
        let pacotes: Vec<Pacote> = arr(&x["packs"]).iter().map(Pacote::de).collect();
        let ativo = pacotes.iter().find(|p| p.ativo);
        let atras = pacotes.iter().filter(|p| p.atras > 0).count();
        let mut resto = vec![format!("núcleo {}", s(x, "version"))];
        let repo = s(x, "repo");
        if !repo.is_empty() {
            resto.push(format!("worktree de {repo}"));
        }
        if atras > 0 {
            resto.push(format!("{atras} com atualização"));
        }
        Self {
            principal: match ativo {
                Some(p) => format!("{} ativo nesta instalação", p.nome),
                None => "nenhum plugin ativo nesta instalação".into(),
            },
            resto,
            resumo: format!("{} em {}", pacotes.len(), s(x, "packsRoot")),
            pacotes,
        }
    }
}

/// Um arquivo que vai executar (`PkCode`): caminho, meta e o texto (`None`: grande demais para a prévia).
#[derive(Clone, Debug, PartialEq)]
pub struct Codigo {
    pub caminho: String,
    pub meta: String,
    pub texto: Option<String>,
}

/// A recusa do `plugins.sh` (`PkRefusal`).
#[derive(Clone, Debug, PartialEq)]
pub struct Recusa {
    pub codigo: String,
    pub erro: String,
}

fn recusa(v: &Value) -> Option<Recusa> {
    (v["ok"] != true).then(|| Recusa {
        codigo: Some(s(v, "code"))
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| "plugins_error".into()),
        erro: s(v, "error"),
    })
}

/// A prévia de adicionar (`PkAddDialog`).
#[derive(Clone, Debug, PartialEq)]
pub struct PreviaAdicionar {
    pub recusa: Option<Recusa>,
    pub nome: String,
    pub id: String,
    pub commit: String,
    /// `Commit fixado <sha> (<branch>)`, assunto, repo do projeto.
    pub linhas: Vec<String>,
    pub nucleo: (String, Tom),
    /// `ativa nesta instalação`, `fica desligado` ou `só guarda o pacote`.
    pub efeito: Option<String>,
    pub executa: Vec<Codigo>,
    pub outros: Option<String>,
    pub acrescenta: String,
    /// Rótulo do botão de instalar.
    pub botao: String,
}

impl PreviaAdicionar {
    pub fn de(v: &Value) -> Self {
        let ok = v["ok"] == true;
        let ativa = v["activates"].as_bool().unwrap_or(false);
        let meu = v["mine"].as_bool().unwrap_or(false);
        let commit = s(v, "commit");
        let repo = s(v, "repo");
        let base = if ativa {
            "Instalar e ativar"
        } else if meu {
            "Instalar desligado"
        } else if ok {
            "Guardar o pacote"
        } else {
            "Instalar"
        };
        let outros: Vec<String> = arr(&v["other"])
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        Self {
            recusa: recusa(v),
            nome: s(v, "name"),
            id: s(v, "id"),
            linhas: vec![
                format!("Commit fixado {commit} ({})", s(v, "branch")),
                s(v, "subject"),
                format!(
                    "Repo do projeto: {}",
                    if repo.is_empty() { "—".into() } else { repo }
                ),
            ],
            nucleo: nucleo(&v["core"]),
            efeito: ok.then(|| {
                if ativa {
                    "ativa nesta instalação"
                } else if meu {
                    "fica desligado"
                } else {
                    "só guarda o pacote"
                }
                .to_owned()
            }),
            executa: arr(&v["runs"])
                .iter()
                .map(|f| Codigo {
                    caminho: s(f, "path"),
                    meta: format!(
                        "{} linhas · sha256 {}…",
                        n(&f["lines"]),
                        curto(&s(f, "sha256"))
                    ),
                    texto: f["text"].as_str().map(str::to_owned),
                })
                .collect(),
            outros: (!outros.is_empty()).then(|| outros.join(", ")),
            acrescenta: acrescenta(&v["adds"]),
            botao: if ok {
                format!("{base} {}", curto(&commit))
            } else {
                base.into()
            },
            commit,
        }
    }

    pub fn pode(&self) -> bool {
        self.recusa.is_none() && !self.id.is_empty() && !self.commit.is_empty()
    }
}

/// A prévia de atualizar (`PkUpdateDialog`).
#[derive(Clone, Debug, PartialEq)]
pub struct PreviaAtualizar {
    pub recusa: Option<Recusa>,
    /// `Já está no mais novo de <upstream> (<sha>).`
    pub em_dia: Option<String>,
    pub alvo: String,
    /// `<de> → <para> · N commits · muda o que executa`.
    pub resumo: Option<(String, bool)>,
    pub commits: String,
    pub stat: String,
    pub diff: Option<String>,
}

impl PreviaAtualizar {
    pub fn de(v: &Value) -> Self {
        let commits: Vec<String> = arr(&v["commits"])
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        let muda = v["runsChanged"].as_bool().unwrap_or(false);
        let em_dia = v["upToDate"].as_bool().unwrap_or(false);
        let diff = Some(s(v, "diff")).filter(|d| !d.is_empty()).map(|d| {
            if v["cut"].as_bool().unwrap_or(false) {
                format!("{d}\n… (cortado: confira o resto no repositório)")
            } else {
                d
            }
        });
        Self {
            recusa: recusa(v),
            em_dia: em_dia.then(|| {
                format!(
                    "Já está no mais novo de {} ({}).",
                    s(v, "upstream"),
                    curto(&s(v, "commit"))
                )
            }),
            alvo: s(v, "target"),
            resumo: v["commits"].is_array().then(|| {
                (
                    format!(
                        "{} → {} · {} · {}",
                        curto(&s(v, "commit")),
                        curto(&s(v, "target")),
                        plural(commits.len(), "commit", "commits"),
                        if muda {
                            "muda o que executa"
                        } else {
                            "não muda o que executa"
                        }
                    ),
                    muda,
                )
            }),
            commits: commits.join("\n"),
            stat: s(v, "stat"),
            diff,
        }
    }

    pub fn pode(&self) -> bool {
        self.recusa.is_none() && self.em_dia.is_none() && !self.alvo.is_empty()
    }
}

#[cfg(test)]
#[path = "plugins_vm_tests.rs"]
mod tests;
