//! View-model da página Branch e PRs (`kit/panel/ui/pages/code.tsx`), sem gpui: a base e o fetch, o modo (só a base
//! × base + PRs), a trança (a base e cada PR como fio: na branch, entra, sai), salvar e salvar e atualizar (ação
//! `select`) e os avisos do `branch` da amostra.

use std::collections::{BTreeMap, BTreeSet};

use hades_ui::components::FioState;
use serde_json::Value;

use super::{arr, num, sim, texto};
use crate::acoes::{Pedido, Valor};
use crate::confirmacao::Confirmacao;

/// O que Atualizar faz de fato (`REFAZ`, `code.tsx:47`).
pub const REFAZ: &str = "Refaz a hades/local do zero (git reset --hard na base): commits e alterações feitos direto nela se perdem; as resoluções de conflito voltam pelo rerere.";

fn plural(n: u64, um: &str, varios: &str) -> String {
    format!(
        "{} {}",
        super::milhar(n as i64),
        if n == 1 { um } else { varios }
    )
}

/// Uma PR aplicada na hades/local (`branch.prs`).
#[derive(Clone, Debug, PartialEq)]
pub struct PrAplicada {
    pub numero: u64,
    pub titulo: String,
    pub base: String,
}

/// O `branch` da amostra.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Branch {
    pub nome_base: String,
    pub base: String,
    pub base_sha: Option<String>,
    pub base_data: Option<String>,
    pub base_assunto: String,
    pub buscado_em: Option<f64>,
    /// Commits na base que a hades/local não tem; `None` sem leitura.
    pub novos: Option<u64>,
    pub cabecas_mudaram: bool,
    pub prs_list: Vec<String>,
    pub prs: Vec<PrAplicada>,
    pub so_base: bool,
    pub sha: String,
    pub conflitos: u64,
    pub servicos: Option<bool>,
    pub front: Option<bool>,
}

/// `stale` quando o plugin diz o que pede rebuild (`paths` não vazio, ou sem `paths`).
fn desatualizado(v: &Value) -> Option<bool> {
    let tem = v["paths"].as_array().is_none_or(|p| !p.is_empty());
    tem.then(|| sim(&v["stale"]))
}

impl Branch {
    pub fn de(b: &Value) -> Self {
        let d = &b["develop"];
        let opt = |v: &Value| Some(texto(v)).filter(|s| !s.is_empty());
        Self {
            nome_base: opt(&b["baseName"]).unwrap_or_else(|| "develop".into()),
            base: opt(&b["base"]).unwrap_or_else(|| "origin/develop".into()),
            base_sha: opt(&d["sha"]),
            base_data: opt(&d["date"]),
            base_assunto: texto(&d["subject"]),
            buscado_em: num(&d["fetchedAt"]),
            novos: num(&d["newCommits"]).map(|n| n as u64),
            cabecas_mudaram: sim(&b["headsChanged"]),
            prs_list: arr(&b["prsList"]).iter().map(texto).collect(),
            prs: arr(&b["prs"])
                .iter()
                .filter_map(|p| {
                    Some(PrAplicada {
                        numero: num(&p["number"])? as u64,
                        titulo: texto(&p["title"]),
                        base: texto(&p["base"]),
                    })
                })
                .collect(),
            so_base: sim(&b["developOnly"]),
            sha: texto(&b["sha"]),
            conflitos: num(&b["conflicts"]).unwrap_or(0.0) as u64,
            servicos: desatualizado(&b["services"]),
            front: desatualizado(&b["web"]),
        }
    }

    /// As PRs numéricas do `prs.list` (o conjunto salvo).
    pub fn no_conjunto(&self) -> BTreeSet<u64> {
        self.prs_list
            .iter()
            .filter_map(|x| x.parse().ok())
            .collect()
    }

    /// As PRs na branch agora.
    pub fn aplicadas(&self) -> BTreeSet<u64> {
        self.prs.iter().map(|p| p.numero).collect()
    }

    /// O que não é número no `prs.list` (`@me`, `author:x`), que salvar troca por lista fixa.
    pub fn fichas(&self) -> Vec<String> {
        self.prs_list
            .iter()
            .filter(|x| x.parse::<u64>().is_err() && *x != "-0")
            .cloned()
            .collect()
    }

    pub fn sha_curto(&self) -> Option<String> {
        self.base_sha.as_ref().map(|s| s.chars().take(10).collect())
    }
}

/// O modo do cartão "O que entra na branch".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modo {
    SoBase,
    ComPrs,
}

impl Modo {
    pub fn arg(self) -> &'static str {
        match self {
            Self::SoBase => "develop",
            Self::ComPrs => "prs",
        }
    }
}

/// A seleção em edição: o modo, as PRs marcadas e se o dono mexeu (`dirty`).
#[derive(Clone, Debug, PartialEq)]
pub struct Selecao {
    pub modo: Modo,
    pub sel: BTreeSet<u64>,
    pub alterada: bool,
    /// Títulos vistos no seletor, para a trança.
    pub vistos: BTreeMap<u64, String>,
}

impl Selecao {
    pub fn de(b: &Branch) -> Self {
        Self {
            modo: if b.so_base {
                Modo::SoBase
            } else {
                Modo::ComPrs
            },
            sel: b.no_conjunto(),
            alterada: false,
            vistos: BTreeMap::new(),
        }
    }

    /// Sem mexer, acompanha o que a amostra diz (o `useEffect` de `code.tsx:116`).
    pub fn acompanhar(&mut self, b: &Branch) {
        if !self.alterada {
            self.modo = if b.so_base {
                Modo::SoBase
            } else {
                Modo::ComPrs
            };
            self.sel = b.no_conjunto();
        }
    }

    pub fn alternar(&mut self, n: u64) {
        self.alterada = true;
        if !self.sel.remove(&n) {
            self.sel.insert(n);
        }
    }

    pub fn trocar_modo(&mut self, m: Modo) {
        self.modo = m;
        self.alterada = true;
    }

    pub fn desfazer(&mut self, b: &Branch) {
        self.alterada = false;
        self.acompanhar(b);
    }

    /// Modo PRs sem nenhuma marcada: salvar fica travado.
    pub fn travada(&self) -> bool {
        self.modo == Modo::ComPrs && self.sel.is_empty()
    }

    /// O pedido `select` com a confirmação do web.
    pub fn pedido(&self, b: &Branch, aplicar: bool) -> Pedido {
        let fichas = b.fichas();
        let o_que = match self.modo {
            Modo::SoBase => format!("só a {}", b.nome_base),
            Modo::ComPrs => format!(
                "{} + {}",
                b.nome_base,
                self.sel
                    .iter()
                    .map(|n| format!("#{n}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            ),
        };
        let mut detalhe = format!("Conjunto: {o_que}.");
        if !fichas.is_empty() && self.modo == Modo::ComPrs {
            detalhe.push_str(&format!(
                "\nSai do prs.list: {} (@me é dinâmico: salvar o troca por lista fixa, e PRs novas deixam de entrar sozinhas).",
                fichas.join(" ")
            ));
        }
        detalhe.push_str("\nPR empilhada traz a stack abaixo.");
        if aplicar {
            detalhe.push_str(&format!(
                "\nDepois roda o update.sh (refaz a branch, recompila, reinicia). {REFAZ}"
            ));
        } else {
            detalhe.push_str("\nO ambiente só muda ao Atualizar.");
        }
        Pedido::new("select")
            .arg("mode", self.modo.arg())
            .arg(
                "prs",
                Valor::Lista(self.sel.iter().map(|n| Value::from(*n)).collect()),
            )
            .arg("apply", aplicar)
            .confirmar(
                Confirmacao::new(if aplicar {
                    "Salvar e atualizar o ambiente?"
                } else {
                    "Salvar a seleção?"
                })
                .detalhe(detalhe)
                .rotulo(if aplicar {
                    "Salvar e atualizar"
                } else {
                    "Salvar"
                }),
            )
    }
}

/// Um fio da trança.
#[derive(Clone, Debug, PartialEq)]
pub struct Fio {
    pub numero: Option<u64>,
    pub rotulo: String,
    pub titulo: String,
    pub nota: &'static str,
    pub estado: FioState,
}

/// A trança (`rows`, `code.tsx:136`): a base, depois as PRs marcadas e as aplicadas, em ordem.
pub fn tranca(b: &Branch, s: &Selecao) -> Vec<Fio> {
    let marcadas: BTreeSet<u64> = match s.modo {
        Modo::ComPrs => s.sel.clone(),
        Modo::SoBase => BTreeSet::new(),
    };
    let aplicadas = b.aplicadas();
    let conjunto = b.no_conjunto();
    let mut out = vec![Fio {
        numero: None,
        rotulo: b.nome_base.clone(),
        titulo: b.sha_curto().unwrap_or_else(|| b.base.clone()),
        nota: "base",
        estado: FioState::Medido,
    }];
    for n in marcadas.union(&aplicadas) {
        let (on, era) = (marcadas.contains(n), aplicadas.contains(n));
        let info = b.prs.iter().find(|p| p.numero == *n);
        let sobre = info
            .filter(|p| p.base != "-" && !p.base.is_empty())
            .map(|p| format!("sobre #{} · ", p.base))
            .unwrap_or_default();
        let titulo = info
            .map(|p| p.titulo.clone())
            .or_else(|| s.vistos.get(n).cloned())
            .unwrap_or_default();
        out.push(Fio {
            numero: Some(*n),
            rotulo: format!("#{n}"),
            titulo: format!("{sobre}{titulo}"),
            nota: match (on, era) {
                (true, true) => "na branch",
                (true, false) if conjunto.contains(n) => "entra ao atualizar",
                (true, false) => "entra ao salvar e atualizar",
                (false, _) if s.alterada => "sai ao salvar e atualizar",
                (false, _) => "sai ao atualizar",
            },
            estado: match (on, era) {
                (true, true) => FioState::Medido,
                (true, false) => FioState::Fiando,
                _ => FioState::Parado,
            },
        });
    }
    out
}

/// A linha de estado do topo: o principal e o resto (com tom de aviso/ruim quando cabe).
pub fn linha_de_estado(b: &Branch, s: &Selecao) -> (String, Vec<String>) {
    let n = if b.so_base { 0 } else { b.prs.len() as u64 };
    let principal = if n > 0 {
        format!("hades/local = {} + {}", b.nome_base, plural(n, "PR", "PRs"))
    } else {
        format!("hades/local = só a {}", b.nome_base)
    };
    let mut resto = Vec::new();
    match b.novos {
        Some(0) => resto.push(format!("em dia com a {}", b.nome_base)),
        Some(k) => resto.push(format!(
            "{} na {} que a hades/local não tem",
            plural(k, "commit", "commits"),
            b.nome_base
        )),
        None => {}
    }
    if b.conflitos > 0 {
        resto.push(plural(b.conflitos, "conflito", "conflitos"));
    }
    if s.alterada {
        resto.push("seleção alterada, falta salvar".into());
    }
    (principal, resto)
}

/// O resumo do cartão hades/local.
pub fn resumo_local(b: &Branch, s: &Selecao) -> &'static str {
    let (c, a) = (b.no_conjunto(), b.aplicadas());
    if s.alterada {
        "seleção alterada, ainda não salva"
    } else if c != a {
        "salva, falta atualizar"
    } else {
        "aplicada (igual ao prs.list)"
    }
}

/// O que segura os botões: ciclo em curso ou nada marcado.
pub fn motivo_trava(ocupado: bool, s: &Selecao, b: &Branch) -> Option<String> {
    if ocupado {
        Some("Ciclo em curso: salvar volta quando ele terminar.".into())
    } else if s.travada() {
        Some(format!("Marque uma PR ou escolha só a {}.", b.nome_base))
    } else {
        None
    }
}

/// A linha "commit atual …" com os selos de compilado.
pub fn linha_commit(b: &Branch) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    if let Some(st) = b.servicos {
        out.push((
            if st {
                "serviços desatualizados"
            } else {
                "serviços compilados"
            }
            .to_owned(),
            st,
        ));
    }
    if let Some(st) = b.front {
        out.push((
            if st {
                "front desatualizado"
            } else {
                "front compilado"
            }
            .to_owned(),
            st,
        ));
    }
    out.push((
        plural(b.conflitos, "conflito", "conflitos"),
        b.conflitos > 0,
    ));
    out
}

/// O fetch da base, com a confirmação do web.
pub fn pedido_fetch() -> Pedido {
    Pedido::new("fetch").confirmar(
        Confirmacao::new("Fetch da base?")
            .detalhe("git fetch origin --prune. Só atualiza a referência da base: não muda a branch nem o ambiente.")
            .rotulo("Fetch"),
    )
}

/// Os documentos da branch (menu de `code.tsx:162`): rótulo, fonte do log e título.
pub const DOCUMENTOS: [(&str, &str, &str); 4] = [
    (
        "rebuild.report",
        "doc:rebuild.report",
        "resultado da última reconstrução",
    ),
    (
        "conflicts.log",
        "doc:conflicts.log",
        "conflitos resolvidos e como",
    ),
    ("notes.md", "doc:notes.md", "ações sugeridas"),
    ("STATUS.md", "doc:STATUS.md", "estado das PRs"),
];

#[cfg(test)]
#[path = "code_vm_tests.rs"]
mod tests;
