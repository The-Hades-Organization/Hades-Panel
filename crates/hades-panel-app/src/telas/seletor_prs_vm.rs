//! View-model do seletor de PRs (`PrPicker` de `kit/panel/ui/app.tsx:1391-1525`): a página de `GET
//! /api/github/prs` (`hades_panel_core::github::prs`), o filtro de autor, a mensagem de erro do `gh` e as marcas de
//! quem já está na branch. Sem gpui.

use std::collections::BTreeSet;

use serde_json::Value;

use super::{desde_iso, dur, num, texto};
use crate::vm::plural;

/// PRs por página (`per` do `PrPicker`).
pub const POR_PAGINA: u32 = 15;

/// `ago` de `app.tsx:1223`: "agora" abaixo de 45 s, senão "há <dur>".
pub fn ago(s: Option<f64>) -> String {
    match s {
        None => "—".into(),
        Some(s) if s < 45.0 => "agora".into(),
        Some(s) => format!("há {}", dur(Some(s))),
    }
}

/// Uma PR da lista.
#[derive(Clone, Debug, PartialEq)]
pub struct PrItem {
    pub numero: u64,
    pub titulo: String,
    pub autor: String,
    pub rascunho: bool,
    pub atualizada: String,
    pub comentarios: u64,
    pub rotulos: Vec<String>,
    pub url: String,
}

impl PrItem {
    pub fn de(v: &Value, agora_s: f64) -> Option<Self> {
        let numero = num(&v["number"])? as u64;
        Some(Self {
            numero,
            titulo: texto(&v["title"]),
            autor: texto(&v["author"]),
            rascunho: v["draft"].as_bool().unwrap_or(false),
            atualizada: ago(desde_iso(&texto(&v["updatedAt"]), agora_s)),
            comentarios: num(&v["comments"]).unwrap_or(0.0) as u64,
            rotulos: v["labels"]
                .as_array()
                .into_iter()
                .flatten()
                .take(3)
                .map(|l| texto(&l["name"]))
                .filter(|n| !n.is_empty())
                .collect(),
            url: texto(&v["url"]),
        })
    }

    /// A linha de baixo: rascunho, autor, atualizada, comentários e rótulos.
    pub fn meta(&self) -> String {
        let mut m = Vec::new();
        if self.rascunho {
            m.push("rascunho".to_owned());
        }
        if !self.autor.is_empty() {
            m.push(self.autor.clone());
        }
        m.push(format!("atualizada {}", self.atualizada));
        if self.comentarios > 0 {
            m.push(plural(
                self.comentarios as usize,
                "comentário",
                "comentários",
            ));
        }
        m.extend(self.rotulos.iter().cloned());
        m.join(" · ")
    }
}

/// Uma página de PRs como a rota devolve.
#[derive(Clone, Debug, PartialEq)]
pub struct PaginaPrs {
    pub itens: Vec<PrItem>,
    pub total: u64,
    pub do_cache: bool,
    pub ha: String,
    pub vencido: bool,
    /// Erro com resultado (o cache vencido) ainda assim mostrado.
    pub erro: Option<String>,
}

impl PaginaPrs {
    pub fn de(v: &Value, agora_s: f64) -> Self {
        let cached = num(&v["cachedAt"]);
        Self {
            itens: v["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|i| PrItem::de(i, agora_s))
                .collect(),
            total: num(&v["total"]).unwrap_or(0.0) as u64,
            do_cache: v["fromCache"].as_bool().unwrap_or(false),
            ha: ago(cached.map(|c| agora_s - c)),
            vencido: v["stale"].as_bool().unwrap_or(false),
            erro: v["error"].as_str().map(str::to_owned),
        }
    }

    pub fn paginas(&self) -> u32 {
        (self.total.div_ceil(u64::from(POR_PAGINA))).max(1) as u32
    }

    pub fn numeros(&self) -> Vec<u64> {
        self.itens.iter().map(|p| p.numero).collect()
    }

    /// "N PRs abertas de <quem> · do cache, há 2 min".
    pub fn resumo(&self, autor: &str, me: Option<&str>) -> String {
        let quem = if autor == "@me" {
            me.unwrap_or("você").to_owned()
        } else {
            autor.to_owned()
        };
        let de = if autor.is_empty() {
            " no repositório".to_owned()
        } else {
            format!(" de {quem}")
        };
        let origem = if self.do_cache {
            "do cache"
        } else {
            "direto do GitHub"
        };
        let mut s = format!(
            "{}{de} · {origem}, {}",
            plural(self.total as usize, "PR aberta", "PRs abertas"),
            self.ha
        );
        if self.vencido {
            s.push_str(" · cache vencido: o GitHub não respondeu");
        }
        s
    }
}

/// `ghError` (`app.tsx:1380`): a frase para o dono a partir do erro do `gh`.
pub fn erro_gh(e: &str) -> &'static str {
    let tem = |s: &str| e.to_lowercase().contains(&s.to_lowercase());
    if tem("HTTP 401") || tem("auth login") || tem("not logged") {
        "O gh não está autenticado: rode gh auth login no terminal."
    } else if tem("HTTP 403") || tem("rate limit") {
        "O GitHub limitou as consultas: espere alguns minutos e tente de novo."
    } else if e.contains("HTTP 422") {
        "O GitHub recusou a busca: confira o autor e o texto do filtro."
    } else {
        "O GitHub não devolveu a lista de PRs."
    }
}

/// `{me, recent}` de `GET /api/github/authors`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Autores {
    pub me: Option<String>,
    pub recentes: Vec<String>,
}

impl Autores {
    pub fn de(v: &Value) -> Self {
        Self {
            me: v["me"].as_str().map(str::to_owned),
            recentes: v["recent"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect(),
        }
    }
}

/// As opções do filtro de autor (valor, rótulo): Minhas, Todas, até 6 recentes e o atual se não estiver entre elas.
pub fn opcoes_autor(atual: &str, a: &Autores) -> Vec<(String, String)> {
    let mut o = vec![
        ("@me".to_owned(), "Minhas".to_owned()),
        (String::new(), "Todas".to_owned()),
    ];
    o.extend(
        a.recentes
            .iter()
            .filter(|r| Some(r.as_str()) != a.me.as_deref())
            .take(6)
            .map(|r| (r.clone(), r.clone())),
    );
    if !o.iter().any(|(v, _)| v == atual) {
        o.push((atual.to_owned(), atual.to_owned()));
    }
    o
}

/// O login digitado no campo "outro autor": aparado e sem o `@` (menos `@me`); vazio não filtra.
pub fn autor_digitado(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        return None;
    }
    Some(if t == "@me" {
        t.to_owned()
    } else {
        t.trim_start_matches('@').to_owned()
    })
}

/// A marca da PR: já na branch, ou no conjunto (`prs.list`) mas fora da branch.
pub fn marca(
    n: u64,
    aplicadas: &BTreeSet<u64>,
    no_conjunto: &BTreeSet<u64>,
) -> Option<&'static str> {
    if aplicadas.contains(&n) {
        Some("na branch")
    } else if no_conjunto.contains(&n) {
        Some("no conjunto, fora da branch (prs.list)")
    } else {
        None
    }
}

/// O vazio da lista.
pub fn vazio(texto_busca: &str, rascunhos: bool) -> (String, Option<&'static str>) {
    let t = if texto_busca.is_empty() {
        "Nenhuma PR aberta neste filtro.".to_owned()
    } else {
        format!("Nenhuma PR aberta com \"{texto_busca}\".")
    };
    (
        t,
        (!rascunhos).then_some("Rascunhos ocultos: ligue \"rascunhos\"."),
    )
}

#[cfg(test)]
#[path = "seletor_prs_vm_tests.rs"]
mod tests;
