//! View-model da tela Logs (`kit/panel/ui/pages/logs.tsx`), sem gpui: as categorias (serviços, builds, processos,
//! containers e documentos) montadas da amostra e do `log-files`, o filtro por nome e o aviso de serviço parado.

use serde_json::Value;

use crate::vm::Tom;

/// `LOG_CATS` de `logs.tsx`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Categoria {
    Svc,
    Build,
    Unit,
    Docker,
    Doc,
}

pub const CATEGORIAS: [Categoria; 5] = [
    Categoria::Svc,
    Categoria::Build,
    Categoria::Unit,
    Categoria::Docker,
    Categoria::Doc,
];

/// Os documentos do ambiente (`DOCS_ALLOWED`).
pub const DOCUMENTOS: [&str; 5] = [
    "STATUS.md",
    "notes.md",
    "conflicts.log",
    "rebuild.report",
    "prs.list",
];

impl Categoria {
    pub fn rotulo(self) -> &'static str {
        match self {
            Self::Svc => "Serviços",
            Self::Build => "Builds e ciclos",
            Self::Unit => "Processos",
            Self::Docker => "Containers",
            Self::Doc => "Documentos",
        }
    }

    pub fn descricao(self) -> &'static str {
        match self {
            Self::Svc => "logs/<serviço>.log",
            Self::Build => "build, migrate, update, seed",
            Self::Unit => "journalctl das units",
            Self::Docker => "docker logs",
            Self::Doc => "STATUS, notas",
        }
    }

    /// `EMPTY` de `logs.tsx`.
    pub fn vazio(self) -> &'static str {
        match self {
            Self::Svc => "Nenhum serviço registrado.",
            Self::Build => "Nenhum build rodou ainda.",
            Self::Unit => "Nenhuma unit encontrada.",
            Self::Docker => "Nenhum container do projeto rodando: suba a infra na Visão geral.",
            Self::Doc => "Nenhum documento ainda.",
        }
    }

    /// O prefixo das fontes da categoria (`build` lê `file:`).
    fn prefixo(self) -> &'static str {
        match self {
            Self::Svc => "svc",
            Self::Build => "file",
            Self::Unit => "unit",
            Self::Docker => "docker",
            Self::Doc => "doc",
        }
    }

    /// A categoria de uma fonte.
    pub fn de_fonte(src: &str) -> Option<Self> {
        let p = src.split(':').next()?;
        CATEGORIAS.into_iter().find(|c| c.prefixo() == p)
    }
}

/// Um log da lista.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub src: String,
    pub rotulo: String,
    /// O ponto de estado (serviço, container) e a palavra para quem não vê a cor.
    pub ponto: Option<(Tom, &'static str)>,
    pub desligado: bool,
    /// Erros nos últimos 15 min.
    pub erros: u64,
}

impl Item {
    fn simples(src: String, rotulo: String) -> Self {
        Self {
            src,
            rotulo,
            ponto: None,
            desligado: false,
            erros: 0,
        }
    }
}

fn s(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_owned()
}

fn arr(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

/// As listas de cada categoria (`items` de `logs.tsx`), da amostra (`services`, `containers`, `unitPrefix`) e dos
/// arquivos de log.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Logs {
    pub svc: Vec<Item>,
    pub build: Vec<Item>,
    pub unit: Vec<Item>,
    pub docker: Vec<Item>,
    pub doc: Vec<Item>,
    /// Nomes dos containers, que o `read_log` aceita em `docker:`.
    pub containers: Vec<String>,
}

impl Logs {
    pub fn de(amostra: &Value, arquivos: &Value) -> Self {
        let mut servicos: Vec<&Value> = arr(&amostra["services"]).iter().collect();
        servicos.sort_by(|a, b| {
            let on = |x: &Value| x["enabled"] == true;
            on(b).cmp(&on(a)).then(s(a, "name").cmp(&s(b, "name")))
        });
        let nomes_svc: Vec<String> = servicos
            .iter()
            .map(|x| format!("{}.log", s(x, "name")))
            .collect();
        let svc = servicos
            .iter()
            .map(|x| {
                let ativo = x["state"] == "active";
                let ponto = if ativo {
                    if x["ready"] == true {
                        (Tom::Ok, "ativo")
                    } else {
                        (Tom::Aviso, "subindo")
                    }
                } else {
                    (Tom::Parado, "parado")
                };
                Item {
                    src: format!("svc:{}", s(x, "name")),
                    rotulo: s(x, "name"),
                    ponto: Some(ponto),
                    desligado: x["enabled"] != true,
                    erros: x["logs"]["errors"].as_u64().unwrap_or(0),
                }
            })
            .collect();
        let build = arr(arquivos)
            .iter()
            .filter_map(Value::as_str)
            .filter(|f| !nomes_svc.iter().any(|n| n == f))
            .map(|f| Item::simples(format!("file:{f}"), f.to_owned()))
            .collect();
        let hu = Some(s(amostra, "unitPrefix"))
            .filter(|h| !h.is_empty())
            .unwrap_or_else(|| "hds".into());
        let mut units = vec![format!("{hu}-panel"), format!("{hu}-devtunnel")];
        for u in arr(&amostra["plugin"]["logUnits"])
            .iter()
            .filter_map(Value::as_str)
        {
            if !units.iter().any(|x| x == u) {
                units.push(u.to_owned());
            }
        }
        let unit = units
            .into_iter()
            .map(|u| Item::simples(format!("unit:{u}"), u))
            .collect();
        let vivos: Vec<&Value> = arr(&amostra["containers"])
            .iter()
            .filter(|c| c["state"] != "ausente")
            .collect();
        let docker = vivos
            .iter()
            .map(|c| Item {
                src: format!("docker:{}", s(c, "name")),
                rotulo: Some(s(c, "service"))
                    .filter(|x| !x.is_empty())
                    .unwrap_or_else(|| s(c, "name")),
                ponto: Some(if c["state"] == "running" {
                    (Tom::Ok, "ativo")
                } else {
                    (Tom::Parado, "parado")
                }),
                desligado: false,
                erros: 0,
            })
            .collect();
        let doc = DOCUMENTOS
            .iter()
            .map(|f| Item::simples(format!("doc:{f}"), (*f).to_owned()))
            .collect();
        Self {
            svc,
            build,
            unit,
            docker,
            doc,
            containers: arr(&amostra["containers"])
                .iter()
                .map(|c| s(c, "name"))
                .collect(),
        }
    }

    pub fn da(&self, c: Categoria) -> &[Item] {
        match c {
            Categoria::Svc => &self.svc,
            Categoria::Build => &self.build,
            Categoria::Unit => &self.unit,
            Categoria::Docker => &self.docker,
            Categoria::Doc => &self.doc,
        }
    }

    /// A categoria a mostrar: a pedida, ou a primeira com itens quando a pedida está vazia (`useEffect` de
    /// `logs.tsx:52-57`).
    pub fn categoria(&self, pedida: Categoria) -> Categoria {
        if !self.da(pedida).is_empty() {
            return pedida;
        }
        CATEGORIAS
            .into_iter()
            .find(|c| !self.da(*c).is_empty())
            .unwrap_or(pedida)
    }

    /// Os itens da categoria com `q` no rótulo, sem diferenciar maiúsculas.
    pub fn filtrados(&self, c: Categoria, q: &str) -> Vec<Item> {
        let q = q.to_lowercase();
        self.da(c)
            .iter()
            .filter(|i| i.rotulo.to_lowercase().contains(&q))
            .cloned()
            .collect()
    }
}

/// A fonte aberta: a escolhida, se é da categoria; senão a primeira da lista (`cur` de `logs.tsx:59`).
pub fn atual(escolhida: Option<&str>, c: Categoria, lista: &[Item]) -> Option<String> {
    escolhida
        .filter(|s| Categoria::de_fonte(s) == Some(c))
        .map(str::to_owned)
        .or_else(|| lista.first().map(|i| i.src.clone()))
}

/// `Missing` de `logs.tsx`: o serviço da fonte parado, com o nome para subir quando está ligado.
pub fn parado(amostra: &Value, src: &str) -> Option<(String, Option<String>)> {
    let nome = src.strip_prefix("svc:")?;
    let svc = arr(&amostra["services"])
        .iter()
        .find(|x| x["name"] == nome)?;
    if svc["state"] == "active" {
        return None;
    }
    let ligado = svc["enabled"] == true;
    Some((
        format!(
            "{nome} está parado{}.",
            if ligado { "" } else { " e desligado" }
        ),
        ligado.then(|| nome.to_owned()),
    ))
}

#[cfg(test)]
#[path = "logs_vm_tests.rs"]
mod tests;
