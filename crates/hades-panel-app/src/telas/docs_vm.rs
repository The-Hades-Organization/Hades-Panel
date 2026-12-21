//! View-model da tela Documentação (`kit/panel/ui/pages/docs.tsx:7-172`), sem gpui: os grupos do índice, os tópicos
//! (`##` e `###` fora de bloco de código) com o filtro, e o documento partido em seções, uma por tópico, para a
//! navegação por âncora rolar até a seção.

use serde_json::Value;

/// Um documento do índice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub titulo: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grupo {
    pub titulo: String,
    pub itens: Vec<Item>,
}

/// O índice (`GET /api/docs`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Indice {
    pub grupos: Vec<Grupo>,
    /// `versão X · ~/caminho`.
    pub origem: String,
}

/// `plain`: o título sem crase.
pub fn simples(t: &str) -> String {
    t.replace('`', "")
}

fn s(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_owned()
}

impl Indice {
    pub fn de(v: &Value, home: &str) -> Self {
        let grupos = v["groups"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|g| Grupo {
                titulo: s(g, "title"),
                itens: g["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|i| Item {
                        id: s(i, "id"),
                        titulo: simples(&s(i, "title")),
                    })
                    .collect(),
            })
            .collect();
        let mut caminho = s(v, "path");
        if caminho.is_empty() {
            caminho = "~/.claude/skills/hades".into();
        } else if !home.is_empty()
            && let Some(r) = caminho.strip_prefix(home)
        {
            caminho = format!("~{r}");
        }
        let versao = s(v, "version");
        Self {
            grupos,
            origem: if versao.is_empty() {
                caminho
            } else {
                format!("versão {versao} · {caminho}")
            },
        }
    }

    /// O grupo pelo título; senão o primeiro (`g` de `docs.tsx:80`).
    pub fn grupo(&self, titulo: &str) -> Option<&Grupo> {
        self.grupos
            .iter()
            .find(|g| g.titulo == titulo)
            .or_else(|| self.grupos.first())
    }
}

/// O documento aberto: o escolhido se é do grupo, senão o primeiro do grupo (`cur` de `docs.tsx:81`).
pub fn documento(g: &Grupo, escolhido: Option<&str>) -> Option<String> {
    escolhido
        .filter(|id| g.itens.iter().any(|i| i.id == *id))
        .map(str::to_owned)
        .or_else(|| g.itens.first().map(|i| i.id.clone()))
}

/// `slugify` do painel: minúsculas sem acento, o resto vira hífen.
pub fn slug(t: &str) -> String {
    let base = super::sistema_vm::normalizar(t);
    let mut out = String::new();
    for c in base.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_owned()
}

/// Um tópico do documento (`topics`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Topico {
    pub nivel: u8,
    pub titulo: String,
    pub id: String,
    /// A seção de [`secoes`] que começa nele.
    pub secao: usize,
}

fn cabecalho(l: &str) -> Option<(u8, &str)> {
    let n = l.chars().take_while(|c| *c == '#').count();
    if !(2..=3).contains(&n) {
        return None;
    }
    let resto = &l[n..];
    if !resto.starts_with(char::is_whitespace) {
        return None;
    }
    let t = resto.trim();
    (!t.is_empty()).then_some((n as u8, t))
}

/// O documento em seções: cada `##` ou `###` fora de bloco de código abre uma seção; o que vem antes do primeiro fica
/// na seção 0. Devolve as seções e os tópicos, cada um com a seção dele.
pub fn secoes(texto: &str) -> (Vec<String>, Vec<Topico>) {
    let mut partes: Vec<Vec<&str>> = vec![Vec::new()];
    let mut topicos = Vec::new();
    let mut cerca = false;
    for l in texto.split('\n') {
        if l.starts_with("```") {
            cerca = !cerca;
        }
        if !cerca && let Some((nivel, t)) = cabecalho(l) {
            if !partes.last().is_some_and(Vec::is_empty) {
                partes.push(Vec::new());
            }
            topicos.push(Topico {
                nivel,
                titulo: t.replace(['`', '*', '_'], ""),
                id: slug(t),
                secao: partes.len() - 1,
            });
        }
        if let Some(p) = partes.last_mut() {
            p.push(l);
        }
    }
    let secoes = partes.into_iter().map(|p| p.join("\n")).collect();
    (secoes, topicos)
}

/// Os tópicos com `q` no título (sem diferenciar maiúsculas).
pub fn filtrar<'a>(topicos: &'a [Topico], q: &str) -> Vec<&'a Topico> {
    let q = q.to_lowercase();
    topicos
        .iter()
        .filter(|t| t.titulo.to_lowercase().contains(&q))
        .collect()
}

/// A partir de quantos tópicos aparece o filtro (`total > 6`).
pub const COM_FILTRO: usize = 6;

#[cfg(test)]
#[path = "docs_vm_tests.rs"]
mod tests;
