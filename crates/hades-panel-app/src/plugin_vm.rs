//! Plugin do projeto no app (`src/panel/plugin.ts`, `pluginNav` e `pluginCommand` de `kit/panel/ui/app.tsx`), sem gpui:
//! o que o `$D/plugin/plugin.json → panel` declara e o app desenha nativo, e o que só existe como script do painel web.
//!
//! Declarativo, nativo aqui: as páginas no trilho (id, rótulo, ícone, grupo, `after`), os comandos da paleta (`action`
//! com `confirm`, `url`, `page`, `dialog`), as ações (`panel.actions`, lançadas pelo CLI como as do núcleo) e as rotas
//! `GET /api/plugin/<rota>`, que o app lê do painel web e mostra como tabela, campos ou markdown. Extensão só do app:
//! `panel.dialogs[]` (`{id, title, description, action, label, confirm, fields[]}`) desenha um diálogo de formulário
//! que lança a ação com os campos (`fields[]`: `{key, label, type: text|number|bool|select, options, default, hint,
//! required}`); o web ignora a chave.
//!
//! Só script (`registerPage`/`registerDialog` em `$D/plugin/panel/ui/*.js`, componentes React): o corpo da página e os
//! diálogos. O app acha os ids dos diálogos lendo o fonte dos scripts e oferece "Abrir no painel web" e o lançador
//! genérico das ações do plugin.

use hades_ui::IconName;
use serde_json::Value;

use crate::acoes::{Pedido, Valor};
use crate::confirmacao::Confirmacao;

/// `NAME` de `plugin.ts`: `^[A-Za-z][\w-]{0,40}$`.
pub fn nome_valido(s: &str) -> bool {
    let mut c = s.chars();
    c.next().is_some_and(|p| p.is_ascii_alphabetic())
        && s.len() <= 41
        && c.all(|x| x.is_ascii_alphanumeric() || x == '_' || x == '-')
}

/// `ROUTE` de `plugin.ts`: `^[a-z0-9-]{1,40}$`.
pub fn rota_valida(s: &str) -> bool {
    (1..=40).contains(&s.len())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// `PLUGIN_SCRIPT` de `app.tsx`: `^[\w-]+\.js$`.
pub fn script_valido(s: &str) -> bool {
    s.strip_suffix(".js").is_some_and(|b| {
        !b.is_empty()
            && b.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    })
}

/// O ícone lucide pelo nome (`I[nome]`); desconhecido vira `Puzzle`, como no web.
pub fn icone(nome: Option<&str>) -> IconName {
    nome.and_then(|n| IconName::ALL.iter().copied().find(|i| i.name() == n))
        .unwrap_or(IconName::Puzzle)
}

fn texto(v: &Value, k: &str) -> Option<String> {
    v.get(k)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Uma página do plugin no trilho.
#[derive(Clone, Debug, PartialEq)]
pub struct PaginaPlugin {
    pub id: String,
    pub rotulo: String,
    pub icone: IconName,
    /// Grupo do trilho (id ou rótulo do web); `Projeto` sem grupo.
    pub grupo: String,
    pub depois: Option<String>,
    pub descricao: String,
    pub script: Option<String>,
}

/// O que um comando da paleta faz (`pluginCommand`).
#[derive(Clone, Debug, PartialEq)]
pub enum Destino {
    Acao(Pedido),
    Url(String),
    Pagina(String),
    Dialogo(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ComandoPlugin {
    pub grupo: String,
    pub rotulo: String,
    pub icone: IconName,
    pub destino: Destino,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rota {
    pub metodo: String,
    pub caminho: String,
    /// Só responde no painel local.
    pub local: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TipoCampo {
    Texto,
    Numero,
    Booleano,
    /// (valor, rótulo).
    Escolha(Vec<(String, String)>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Campo {
    pub chave: String,
    pub rotulo: String,
    pub tipo: TipoCampo,
    pub padrao: Option<Value>,
    pub dica: Option<String>,
    pub obrigatorio: bool,
}

impl Campo {
    /// O valor inicial do campo como texto (texto, número e escolha).
    pub fn padrao_texto(&self) -> String {
        match (&self.padrao, &self.tipo) {
            (Some(Value::String(s)), _) => s.clone(),
            (Some(Value::Number(n)), _) => n.to_string(),
            (None, TipoCampo::Escolha(o)) => o.first().map(|x| x.0.clone()).unwrap_or_default(),
            _ => String::new(),
        }
    }

    pub fn padrao_bool(&self) -> bool {
        matches!(self.padrao, Some(Value::Bool(true)))
    }
}

/// Um diálogo declarado em `panel.dialogs[]` (extensão do app).
#[derive(Clone, Debug, PartialEq)]
pub struct DialogoDecl {
    pub id: String,
    pub titulo: String,
    pub descricao: Option<String>,
    /// A ação com os argumentos fixos; os campos entram depois.
    pub acao: Pedido,
    pub rotulo: String,
    pub campos: Vec<Campo>,
}

/// O valor digitado ou marcado num campo.
#[derive(Clone, Debug, PartialEq)]
pub enum ValorCampo {
    Texto(String),
    Bool(bool),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Manifesto {
    pub nome: Option<String>,
    pub paginas: Vec<PaginaPlugin>,
    pub comandos: Vec<ComandoPlugin>,
    /// `panel.actions`: lançadas por `hades panel action <nome>`.
    pub acoes: Vec<String>,
    pub rotas: Vec<Rota>,
    /// Scripts do painel web (`pages[].script` e `scripts[]`), na ordem, sem repetir.
    pub scripts: Vec<String>,
    /// Diálogos que os scripts registram (`registerDialog('<id>', …)`), achados no fonte.
    pub dialogos_script: Vec<String>,
    pub dialogos: Vec<DialogoDecl>,
    /// `panel.runFlags`: passos opcionais do `run-hades` no diálogo Subir, sem `tunnel` e `rebuild` (do núcleo).
    pub run_flags: Vec<RunFlag>,
}

/// Um passo ligável do `run-hades` (`--<chave>` e `--no-<chave>`); o padrão vem da chave `config`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RunFlag {
    pub chave: String,
    pub rotulo: String,
    pub dica: String,
    pub config: Option<String>,
}

impl Manifesto {
    /// Lê o `plugin.json` inteiro; sem `panel`, vazio. Entrada inválida fica de fora, como no web.
    pub fn de(plugin: &Value) -> Self {
        let panel = &plugin["panel"];
        let lista = |k: &str| -> Vec<&Value> {
            panel[k]
                .as_array()
                .map(|a| a.iter().filter(|x| x.is_object()).collect())
                .unwrap_or_default()
        };
        let paginas = lista("pages")
            .into_iter()
            .filter_map(|p| {
                let id = texto(p, "id")?;
                Some(PaginaPlugin {
                    rotulo: texto(p, "label").unwrap_or_else(|| id.clone()),
                    icone: icone(p["icon"].as_str()),
                    grupo: texto(p, "group").unwrap_or_else(|| "Projeto".into()),
                    depois: texto(p, "after"),
                    descricao: texto(p, "desc").unwrap_or_default(),
                    script: texto(p, "script"),
                    id,
                })
            })
            .collect::<Vec<_>>();
        let comandos = lista("commands").into_iter().filter_map(comando).collect();
        let acoes = panel["actions"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .filter(|a| nome_valido(a))
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let rotas = lista("routes")
            .into_iter()
            .filter_map(|r| {
                let metodo = r["method"].as_str().unwrap_or("GET").to_ascii_uppercase();
                let caminho = texto(r, "path").filter(|p| rota_valida(p))?;
                let fn_ok = r["fn"].as_str().is_some_and(nome_valido);
                (fn_ok && (metodo == "GET" || metodo == "POST")).then(|| Rota {
                    metodo,
                    caminho,
                    local: r["local"] == Value::Bool(true),
                })
            })
            .collect();
        let mut scripts: Vec<String> = Vec::new();
        let soltos = panel["scripts"].as_array().cloned().unwrap_or_default();
        for s in paginas
            .iter()
            .filter_map(|p| p.script.clone())
            .chain(soltos.iter().filter_map(|s| s.as_str().map(str::to_owned)))
        {
            if script_valido(&s) && !scripts.contains(&s) {
                scripts.push(s);
            }
        }
        let dialogos = lista("dialogs").into_iter().filter_map(dialogo).collect();
        let run_flags = lista("runFlags")
            .into_iter()
            .filter_map(|f| {
                let chave = texto(f, "key").filter(|k| rota_valida(k))?;
                (chave != "tunnel" && chave != "rebuild").then(|| RunFlag {
                    rotulo: texto(f, "label").unwrap_or_else(|| chave.clone()),
                    dica: texto(f, "hint").unwrap_or_default(),
                    config: texto(f, "config"),
                    chave,
                })
            })
            .collect();
        Self {
            nome: texto(plugin, "name"),
            paginas,
            comandos,
            acoes,
            rotas,
            scripts,
            dialogos_script: Vec::new(),
            dialogos,
            run_flags,
        }
    }

    /// Junta os diálogos que os scripts registram, lendo o fonte de cada um.
    pub fn com_fontes<'a>(mut self, fontes: impl IntoIterator<Item = &'a str>) -> Self {
        for f in fontes {
            for id in dialogos_registrados(f) {
                if !self.dialogos_script.contains(&id) {
                    self.dialogos_script.push(id);
                }
            }
        }
        self
    }

    /// Há um diálogo `id` (declarado ou de script): o "Carregar dados" aparece com `data`.
    pub fn tem_dialogo(&self, id: &str) -> bool {
        self.dialogo(id).is_some() || self.dialogos_script.iter().any(|d| d == id)
    }

    pub fn dialogo(&self, id: &str) -> Option<&DialogoDecl> {
        self.dialogos.iter().find(|d| d.id == id)
    }

    /// As páginas que entram no trilho: id fora do núcleo, sem repetir.
    pub fn paginas_validas(&self, nucleo: &[&str]) -> Vec<&PaginaPlugin> {
        let mut out: Vec<&PaginaPlugin> = Vec::new();
        for p in &self.paginas {
            if !nucleo.contains(&p.id.as_str()) && !out.iter().any(|x| x.id == p.id) {
                out.push(p);
            }
        }
        out
    }

    /// As rotas GET que a página mostra: as de caminho `<id>` ou `<id>-…`; sem nenhuma, todas as GET.
    pub fn rotas_da_pagina(&self, pagina: &str) -> Vec<&Rota> {
        let get: Vec<&Rota> = self.rotas.iter().filter(|r| r.metodo == "GET").collect();
        let minhas: Vec<&Rota> = get
            .iter()
            .copied()
            .filter(|r| {
                r.caminho == pagina
                    || r.caminho
                        .strip_prefix(pagina)
                        .is_some_and(|s| s.starts_with('-'))
            })
            .collect();
        if minhas.is_empty() { get } else { minhas }
    }
}

fn comando(c: &Value) -> Option<ComandoPlugin> {
    let rotulo = texto(c, "label")?;
    let destino = if c["action"].is_object() {
        let mut p = pedido_de(&c["action"])?;
        if c["confirm"].is_object() {
            p = p.confirmar(confirmacao_de(&c["confirm"], &rotulo));
        }
        Destino::Acao(p)
    } else if let Some(u) =
        texto(c, "url").filter(|u| u.starts_with("http://") || u.starts_with("https://"))
    {
        Destino::Url(u)
    } else if let Some(p) = texto(c, "page") {
        Destino::Pagina(p)
    } else if let Some(d) = texto(c, "dialog") {
        Destino::Dialogo(d)
    } else {
        return None;
    };
    Some(ComandoPlugin {
        grupo: texto(c, "group").unwrap_or_else(|| "Projeto".into()),
        rotulo,
        icone: icone(c["icon"].as_str()),
        destino,
    })
}

/// O corpo de `run(body)` (`{action, ...}`) como pedido ao CLI.
pub fn pedido_de(corpo: &Value) -> Option<Pedido> {
    let m = corpo.as_object()?;
    let id = m.get("action")?.as_str().filter(|s| !s.is_empty())?;
    let mut p = Pedido::new(id);
    for (k, v) in m.iter().filter(|(k, _)| k.as_str() != "action") {
        if let Some(v) = valor(v) {
            p = p.arg(k.clone(), v);
        }
    }
    Some(p)
}

/// Um valor JSON como argumento `k=v`; nulo fica de fora.
pub fn valor(v: &Value) -> Option<Valor> {
    Some(match v {
        Value::Null => return None,
        Value::Bool(b) => Valor::Bool(*b),
        Value::Number(n) => Valor::Num(n.as_f64()?),
        Value::String(s) => Valor::Texto(s.clone()),
        Value::Array(a) => Valor::Lista(a.clone()),
        Value::Object(_) => Valor::Texto(v.to_string()),
    })
}

/// O `confirm` do comando (`{title, description, confirmLabel, danger}`).
pub fn confirmacao_de(c: &Value, rotulo: &str) -> Confirmacao {
    let mut k = Confirmacao::new(texto(c, "title").unwrap_or_else(|| format!("{rotulo}?")));
    if let Some(d) = texto(c, "description").or_else(|| texto(c, "desc")) {
        k = k.detalhe(d);
    }
    if let Some(r) = texto(c, "confirmLabel") {
        k = k.rotulo(r);
    }
    if c["danger"] == Value::Bool(true) {
        k = k.perigo();
    }
    k
}

fn dialogo(d: &Value) -> Option<DialogoDecl> {
    let id = texto(d, "id").filter(|i| nome_valido(i))?;
    let acao = match &d["action"] {
        Value::String(s) if nome_valido(s) => Pedido::new(s.clone()),
        o @ Value::Object(_) => pedido_de(o)?,
        _ => return None,
    };
    let titulo = texto(d, "title").unwrap_or_else(|| id.clone());
    let mut acao = acao;
    if d["confirm"].is_object() {
        acao = acao.confirmar(confirmacao_de(&d["confirm"], &titulo));
    }
    let campos = d["fields"]
        .as_array()
        .map(|a| a.iter().filter_map(campo).collect())
        .unwrap_or_default();
    Some(DialogoDecl {
        rotulo: texto(d, "label").unwrap_or_else(|| "Lançar".into()),
        descricao: texto(d, "description"),
        titulo,
        acao,
        campos,
        id,
    })
}

fn campo(c: &Value) -> Option<Campo> {
    let chave = texto(c, "key").filter(|k| nome_valido(k))?;
    let tipo = match c["type"].as_str().unwrap_or("text") {
        "text" => TipoCampo::Texto,
        "number" => TipoCampo::Numero,
        "bool" | "boolean" => TipoCampo::Booleano,
        "select" => {
            let o: Vec<(String, String)> = c["options"]
                .as_array()?
                .iter()
                .filter_map(|o| match o {
                    Value::String(s) => Some((s.clone(), s.clone())),
                    Value::Object(_) => {
                        let v = texto(o, "value")?;
                        Some((v.clone(), texto(o, "label").unwrap_or(v)))
                    }
                    _ => None,
                })
                .collect();
            if o.is_empty() {
                return None;
            }
            TipoCampo::Escolha(o)
        }
        _ => return None,
    };
    Some(Campo {
        rotulo: texto(c, "label").unwrap_or_else(|| chave.clone()),
        padrao: Some(c["default"].clone()).filter(|v| !v.is_null()),
        dica: texto(c, "hint"),
        obrigatorio: c["required"] == Value::Bool(true),
        chave,
        tipo,
    })
}

/// O pedido do diálogo com os valores dos campos, na ordem; campo obrigatório vazio, número inválido ou escolha fora
/// da lista é erro com o rótulo do campo.
pub fn pedido_do_dialogo(d: &DialogoDecl, valores: &[ValorCampo]) -> Result<Pedido, String> {
    let mut p = d.acao.clone();
    for (c, v) in d.campos.iter().zip(valores) {
        match (&c.tipo, v) {
            (TipoCampo::Booleano, ValorCampo::Bool(b)) => p = p.arg(c.chave.clone(), *b),
            (_, ValorCampo::Texto(t)) => {
                let t = t.trim();
                if t.is_empty() {
                    if c.obrigatorio {
                        return Err(format!("{}: obrigatório", c.rotulo));
                    }
                    continue;
                }
                p = match &c.tipo {
                    TipoCampo::Numero => {
                        let n: f64 = t
                            .replace(',', ".")
                            .parse()
                            .map_err(|_| format!("{}: número inválido", c.rotulo))?;
                        p.arg(c.chave.clone(), n)
                    }
                    TipoCampo::Escolha(o) if !o.iter().any(|(v, _)| v == t) => {
                        return Err(format!("{}: escolha fora da lista", c.rotulo));
                    }
                    _ => p.arg(c.chave.clone(), t),
                };
            }
            (_, ValorCampo::Bool(_)) => return Err(format!("{}: valor inválido", c.rotulo)),
        }
    }
    Ok(p)
}

/// Os ids de `registerDialog('<id>', …)` no fonte de um script (menos `run` e `update`, que o web recusa).
pub fn dialogos_registrados(fonte: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (i, _) in fonte.match_indices("registerDialog(") {
        let resto = fonte[i + "registerDialog(".len()..].trim_start();
        let Some(aspa) = resto
            .chars()
            .next()
            .filter(|c| matches!(c, '\'' | '"' | '`'))
        else {
            continue;
        };
        let corpo = &resto[1..];
        let Some(fim) = corpo.find(aspa) else {
            continue;
        };
        let id = &corpo[..fim];
        if nome_valido(id) && id != "run" && id != "update" && !out.iter().any(|x| x == id) {
            out.push(id.to_owned());
        }
    }
    out
}

/// Os argumentos do lançador genérico (`k=v` separados por espaço, como no `hades panel action <id> k=v ...`):
/// `true`/`false` viram booleano e `[...]` JSON vira lista; sem `=` é erro.
pub fn args_de_texto(id: &str, texto: &str) -> Result<Pedido, String> {
    let mut p = Pedido::new(id);
    for a in texto.split_whitespace() {
        let Some((k, v)) = a.split_once('=').filter(|(k, _)| !k.is_empty()) else {
            return Err(format!("argumento sem k=v: {a}"));
        };
        let v = match v {
            "true" => Valor::Bool(true),
            "false" => Valor::Bool(false),
            _ => match serde_json::from_str::<Value>(v) {
                Ok(Value::Array(l)) if v.starts_with('[') => Valor::Lista(l),
                _ => Valor::Texto(v.to_owned()),
            },
        };
        p = p.arg(k, v);
    }
    Ok(p)
}

// ------------------------------------------------------------------ trilho

/// Um grupo do trilho do núcleo: título, apelidos (id e rótulo do grupo no web) e os ids das páginas.
#[derive(Clone, Debug, PartialEq)]
pub struct GrupoTrilho {
    pub titulo: String,
    pub apelidos: Vec<String>,
    pub ids: Vec<String>,
}

/// Os grupos com as páginas do plugin encaixadas (`pluginNav`): no grupo que declaram (pelo id ou rótulo), depois do
/// `after` se ele está lá; grupo desconhecido vira grupo novo antes do último (Sistema).
pub fn encaixar(mut grupos: Vec<GrupoTrilho>, paginas: &[&PaginaPlugin]) -> Vec<GrupoTrilho> {
    for p in paginas {
        let g = p.grupo.as_str();
        let at = grupos
            .iter()
            .position(|x| x.titulo == g || x.apelidos.iter().any(|a| a == g));
        let at = at.unwrap_or_else(|| {
            let pos = grupos.len().saturating_sub(1);
            grupos.insert(
                pos,
                GrupoTrilho {
                    titulo: g.to_owned(),
                    apelidos: vec![format!("plugin-{}", slug(g))],
                    ids: Vec::new(),
                },
            );
            pos
        });
        let ids = &mut grupos[at].ids;
        let depois = p
            .depois
            .as_ref()
            .and_then(|d| ids.iter().position(|x| x == d));
        match depois {
            Some(i) => ids.insert(i + 1, p.id.clone()),
            None => ids.push(p.id.clone()),
        }
    }
    grupos
}

fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out
}

// ------------------------------------------------------------------ dados das rotas

/// Como mostrar o JSON de uma rota do plugin.
#[derive(Clone, Debug, PartialEq)]
pub enum Vista {
    Vazio,
    /// Texto (markdown).
    Texto(String),
    Tabela {
        colunas: Vec<String>,
        linhas: Vec<Vec<String>>,
    },
    /// Campos simples (chave, valor) e, depois, os blocos aninhados.
    Campos {
        pares: Vec<(String, String)>,
        blocos: Vec<(String, Vista)>,
    },
}

/// Linhas de tabela mostradas.
pub const LINHAS_MAX: usize = 200;
/// Colunas de tabela mostradas.
pub const COLUNAS_MAX: usize = 12;

fn celula(v: &Value) -> String {
    match v {
        Value::Null => "—".into(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => if *b { "sim" } else { "não" }.into(),
        Value::Number(n) => n.to_string(),
        _ => {
            let t = v.to_string();
            if t.chars().count() > 80 {
                format!("{}…", t.chars().take(79).collect::<String>())
            } else {
                t
            }
        }
    }
}

pub fn vista(v: &Value) -> Vista {
    vista_em(v, 0)
}

fn vista_em(v: &Value, nivel: usize) -> Vista {
    match v {
        Value::Null => Vista::Vazio,
        Value::String(s) if s.trim().is_empty() => Vista::Vazio,
        Value::String(s) => Vista::Texto(s.clone()),
        Value::Bool(_) | Value::Number(_) => Vista::Texto(celula(v)),
        Value::Array(a) if a.is_empty() => Vista::Vazio,
        Value::Array(a) if a.iter().all(Value::is_object) => {
            let mut colunas: Vec<String> = Vec::new();
            for o in a.iter().filter_map(Value::as_object) {
                for k in o.keys() {
                    if colunas.len() < COLUNAS_MAX && !colunas.contains(k) {
                        colunas.push(k.clone());
                    }
                }
            }
            let linhas = a
                .iter()
                .take(LINHAS_MAX)
                .map(|o| colunas.iter().map(|c| celula(&o[c])).collect())
                .collect();
            Vista::Tabela { colunas, linhas }
        }
        Value::Array(a) => Vista::Texto(
            a.iter()
                .map(|x| format!("- {}", celula(x)))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        Value::Object(m) => {
            let mut pares = Vec::new();
            let mut blocos = Vec::new();
            for (k, x) in m {
                match x {
                    Value::Array(_) | Value::Object(_) if nivel < 1 => {
                        blocos.push((k.clone(), vista_em(x, nivel + 1)))
                    }
                    _ => pares.push((k.clone(), celula(x))),
                }
            }
            if pares.is_empty() && blocos.is_empty() {
                Vista::Vazio
            } else {
                Vista::Campos { pares, blocos }
            }
        }
    }
}

/// A resposta de `curl -w '\n%{http_code}'` a `GET /api/plugin/<rota>`: 200 é o JSON; outro código, o `error` do corpo.
pub fn resposta_rota(saida: &str) -> Result<Value, String> {
    let (corpo, codigo) = saida.rsplit_once('\n').unwrap_or(("", saida));
    let codigo: u16 = codigo.trim().parse().unwrap_or(0);
    let json: Option<Value> = serde_json::from_str(corpo.trim()).ok();
    match (codigo, json) {
        (200, Some(v)) => Ok(v),
        (200, None) => Ok(Value::String(corpo.to_owned())),
        (0, _) => Err("o painel web não respondeu".into()),
        (c, j) => Err(j.as_ref().and_then(|j| j["error"].as_str()).map_or_else(
            || format!("o painel web respondeu {c}"),
            |e| format!("{e} ({c})"),
        )),
    }
}

#[cfg(test)]
#[path = "plugin_vm_tests.rs"]
mod tests;
