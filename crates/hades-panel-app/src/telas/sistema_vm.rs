//! View-model das telas de lista dos grupos Sistema e Ambiente (Qualidade e Extensões aqui; Onboarding, Notificações e
//! Branch e PRs em `ambiente_vm`): o JSON das rotas vira grupos de linhas que abrem um arquivo e carregam os botões e
//! interruptores do web. O que cada botão faz é um [`Efeito`], que a tela executa fora da thread da interface.

use hades_panel_core::gestao::{Onboard, Qualidade};
use hades_ui::IconName;
use serde_json::Value;

use crate::confirmacao::Confirmacao;
use crate::vm::{Tom, plural};

/// Uma linha clicável: `abre` é o que a tela pede ao core para mostrar no `Sheet`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Linha {
    pub titulo: String,
    pub detalhe: String,
    pub selo: Option<(String, Tom)>,
    pub abre: Option<Abrir>,
    /// Liga/desliga à esquerda (regra, extensão).
    pub interruptor: Option<Interruptor>,
    pub botoes: Vec<Botao>,
    /// Comando para copiar (passo do onboarding).
    pub copiar: Option<String>,
}

/// O que um botão ou interruptor faz.
#[derive(Clone, Debug, PartialEq)]
pub enum Efeito {
    Qualidade(Qualidade),
    Extensao {
        ligar: bool,
        nome: String,
    },
    Onboard(Onboard),
    /// Abre a página do trilho (`go` do web).
    Ir(String),
    /// Roda o comando de tour da página (registrado na paleta pelo dono `tour`).
    Tour(String),
    /// Relê a página ("Verificar de novo").
    Recarregar,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tipo {
    Primario,
    #[default]
    Secundario,
    Fantasma,
    Perigo,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Botao {
    pub rotulo: String,
    pub icone: Option<IconName>,
    pub tipo: Tipo,
    pub efeito: Efeito,
    pub confirmacao: Option<Confirmacao>,
    /// O aviso de sucesso (`toast` do web); `None` não avisa.
    pub aviso: Option<String>,
}

impl Botao {
    pub fn new(rotulo: impl Into<String>, efeito: Efeito) -> Self {
        Self {
            rotulo: rotulo.into(),
            icone: None,
            tipo: Tipo::default(),
            efeito,
            confirmacao: None,
            aviso: None,
        }
    }

    pub fn icone(mut self, i: IconName) -> Self {
        self.icone = Some(i);
        self
    }

    pub fn tipo(mut self, t: Tipo) -> Self {
        self.tipo = t;
        self
    }

    pub fn confirmar(mut self, c: Confirmacao) -> Self {
        self.confirmacao = Some(c);
        self
    }

    pub fn aviso(mut self, a: impl Into<String>) -> Self {
        self.aviso = Some(a.into());
        self
    }
}

/// Um interruptor: o estado e o que cada lado faz.
#[derive(Clone, Debug, PartialEq)]
pub struct Interruptor {
    pub ligado: bool,
    pub ligar: Botao,
    pub desligar: Botao,
}

impl Interruptor {
    /// O botão do lado para onde o interruptor vai.
    pub fn para(&self, ligar: bool) -> &Botao {
        if ligar { &self.ligar } else { &self.desligar }
    }
}

/// O que a linha abre: um documento da skill (`doc`), uma fonte de log (`log`) ou um texto já montado (`Texto`, em
/// markdown).
#[derive(Clone, Debug, PartialEq)]
pub enum Abrir {
    Doc(String),
    Log(String),
    /// Texto já pronto em markdown (passo do onboarding).
    Texto(String),
    /// Leitura de um pane do herdr.
    Pane {
        sessao: String,
        id: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grupo {
    pub titulo: String,
    pub linhas: Vec<Linha>,
    /// Resumo à direita do título; vazio mostra a contagem.
    pub meta: String,
    pub botoes: Vec<Botao>,
}

/// O estado de uma tela: a linha de resumo, os botões da página e os grupos.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lista {
    pub linha: String,
    pub grupos: Vec<Grupo>,
    pub botoes: Vec<Botao>,
}

/// `cfgNorm` do web: minúsculas e sem acento, para a busca.
pub fn normalizar(t: &str) -> String {
    t.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

impl Lista {
    /// Só as linhas com todos os termos de `busca` no título, no detalhe ou no grupo; grupo sem linha sai.
    pub fn filtrada(&self, busca: &str) -> Self {
        let termos: Vec<String> = normalizar(busca)
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        if termos.is_empty() {
            return self.clone();
        }
        let grupos = self
            .grupos
            .iter()
            .filter_map(|g| {
                let linhas: Vec<Linha> = g
                    .linhas
                    .iter()
                    .filter(|l| {
                        let feno = normalizar(&format!("{} {} {}", l.titulo, l.detalhe, g.titulo));
                        termos.iter().all(|t| feno.contains(t.as_str()))
                    })
                    .cloned()
                    .collect();
                (!linhas.is_empty()).then(|| Grupo {
                    linhas,
                    ..g.clone()
                })
            })
            .collect();
        Self {
            grupos,
            ..self.clone()
        }
    }

    pub fn total(&self) -> usize {
        self.grupos.iter().map(|g| g.linhas.len()).sum()
    }
}

fn s(v: &Value, k: &str) -> String {
    v.get(k)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn arr(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

/// `Q_GROUP` de `quality.tsx`: o rótulo do grupo de regras.
pub fn rotulo_grupo(g: &str) -> &str {
    match g {
        "linguagem" => "Linguagem",
        "framework" => "Framework",
        "praticas" => "Práticas",
        "estilo" => "Estilo",
        "testes" => "Testes",
        "banco" => "Banco",
        _ => g,
    }
}

/// `Q_SEV` de `quality.tsx`: a palavra e o tom da severidade efetiva.
fn severidade(nivel: &str) -> (&'static str, Tom) {
    match nivel {
        "bloqueante" => ("bloqueante", Tom::Ruim),
        "alta" => ("alta", Tom::Aviso),
        "baixa" => ("baixa", Tom::Parado),
        _ => ("média", Tom::Parado),
    }
}

/// `Q_PACK` de `quality.tsx`.
fn estado_pacote(e: &str) -> (&'static str, Tom) {
    match e {
        "on" => ("ligado", Tom::Ok),
        "partial" => ("parcial", Tom::Aviso),
        _ => ("desligado", Tom::Parado),
    }
}

fn liga_desliga(ligado: bool, nome: &str, efeito: impl Fn(bool) -> Efeito) -> Interruptor {
    Interruptor {
        ligado,
        ligar: Botao::new(format!("Ligar {nome}"), efeito(true)),
        desligar: Botao::new(format!("Desligar {nome}"), efeito(false)),
    }
}

/// `quality` (`quality_state`, `quality.tsx`): os pacotes com o interruptor, os conflitos com o projeto e as regras por
/// grupo, na ordem de `groups`, cada regra com o interruptor e a severidade efetiva; cada grupo liga e desliga inteiro e
/// a página liga, desliga e volta tudo ao padrão.
pub fn qualidade(v: &Value) -> Lista {
    let regras = arr(&v["rules"]);
    let mut ordem: Vec<String> = arr(&v["groups"])
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    for r in regras {
        let g = s(r, "group");
        if !ordem.contains(&g) {
            ordem.push(g);
        }
    }
    let ligadas = regras.iter().filter(|r| s(r, "state") == "on").count();
    let mut grupos = Vec::new();
    let pacotes = arr(&v["packs"]);
    if !pacotes.is_empty() {
        let on = pacotes.iter().filter(|k| s(k, "state") == "on").count();
        grupos.push(Grupo {
            titulo: "Pacotes".into(),
            meta: format!("{on} de {} ligados", pacotes.len()),
            linhas: pacotes
                .iter()
                .map(|k| {
                    let (palavra, tom) = estado_pacote(&s(k, "state"));
                    let id = s(k, "id");
                    let titulo = s(k, "title");
                    let mut detalhe = format!(
                        "{} de {} ligadas",
                        k["on"].as_u64().unwrap_or(0),
                        k["total"].as_u64().unwrap_or(0)
                    );
                    let fora = arr(&k["missing"]).len();
                    if fora > 0 {
                        detalhe = format!("{detalhe} · {fora} fora do catálogo");
                    }
                    if s(k, "source") == "usuario" {
                        detalhe = format!("{detalhe} · criado por você");
                    }
                    let texto = s(k, "text");
                    if !texto.is_empty() {
                        detalhe = format!("{detalhe} · {texto}");
                    }
                    let ligar_rotulo = titulo.clone();
                    let mut i = liga_desliga(s(k, "state") == "on", &titulo, |on| {
                        Efeito::Qualidade(Qualidade::Pacote(on, id.clone()))
                    });
                    i.ligar.aviso = Some(format!("{ligar_rotulo} ligado"));
                    i.desligar.aviso = Some(format!("{ligar_rotulo} desligado"));
                    Linha {
                        titulo,
                        detalhe,
                        selo: Some((palavra.into(), tom)),
                        interruptor: Some(i),
                        ..Linha::default()
                    }
                })
                .collect(),
            botoes: Vec::new(),
        });
    }
    let conflitos = arr(&v["conflicts"]);
    if !conflitos.is_empty() {
        grupos.push(Grupo {
            titulo: "Conflitos com o projeto".into(),
            meta: format!("o perfil de {} contraria regras ligadas", {
                let p = s(v, "project");
                if p.is_empty() {
                    "projeto".to_owned()
                } else {
                    p
                }
            }),
            linhas: conflitos
                .iter()
                .map(|c| {
                    let nota = s(c, "note");
                    let mut detalhe = format!("{}.", s(c, "detail"));
                    if !nota.is_empty() {
                        detalhe = format!("{detalhe} {nota}");
                    }
                    Linha {
                        titulo: s(c, "id"),
                        detalhe,
                        selo: Some((s(c, "kind"), Tom::Aviso)),
                        ..Linha::default()
                    }
                })
                .collect(),
            botoes: Vec::new(),
        });
    }
    for g in ordem {
        let do_grupo: Vec<&Value> = regras.iter().filter(|r| s(r, "group") == g).collect();
        if do_grupo.is_empty() {
            continue;
        }
        let on = do_grupo.iter().filter(|r| s(r, "state") == "on").count();
        let linhas = do_grupo
            .iter()
            .map(|r| {
                let id = s(r, "id");
                let (palavra, tom) = severidade(&s(r, "effSeverity"));
                let mut meta: Vec<String> = Vec::new();
                let subida = s(r, "raisedBy");
                if !subida.is_empty() {
                    meta.push(format!("severidade subida por {subida}"));
                }
                if r["chosen"].as_bool().unwrap_or(false) {
                    meta.push("mudada por você".into());
                }
                if !r["check"].is_null() {
                    meta.push("checagem sugerida".into());
                }
                meta.extend(
                    arr(&r["tags"])
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned),
                );
                let texto = s(r, "text");
                Linha {
                    titulo: if texto.is_empty() {
                        id.clone()
                    } else {
                        format!("{id} — {texto}")
                    },
                    detalhe: meta.join(" · "),
                    selo: Some((palavra.into(), tom)),
                    interruptor: Some(liga_desliga(s(r, "state") == "on", &id, |on| {
                        Efeito::Qualidade(Qualidade::Regras(on, vec![id.clone()]))
                    })),
                    ..Linha::default()
                }
            })
            .collect();
        let rotulo = rotulo_grupo(&g).to_owned();
        grupos.push(Grupo {
            meta: format!("{on} de {} ligadas", do_grupo.len()),
            botoes: vec![
                Botao::new(
                    "Ligar grupo",
                    Efeito::Qualidade(Qualidade::Grupo(true, g.clone())),
                )
                .tipo(Tipo::Fantasma)
                .aviso(format!("{rotulo}: grupo ligado")),
                Botao::new(
                    "Desligar grupo",
                    Efeito::Qualidade(Qualidade::Grupo(false, g.clone())),
                )
                .tipo(Tipo::Fantasma)
                .aviso(format!("{rotulo}: grupo desligado")),
            ],
            titulo: rotulo,
            linhas,
        });
    }
    let mut partes = vec![format!(
        "{ligadas} de {} ligadas",
        plural(regras.len(), "regra", "regras")
    )];
    let bloqueantes = regras
        .iter()
        .filter(|r| s(r, "state") == "on" && s(r, "effSeverity") == "bloqueante")
        .count();
    if bloqueantes > 0 {
        partes.push(plural(bloqueantes, "bloqueante", "bloqueantes"));
    }
    let escolhidas = regras
        .iter()
        .filter(|r| r["chosen"].as_bool().unwrap_or(false))
        .count();
    partes.push(if escolhidas > 0 {
        format!(
            "{escolhidas} mudada{} por você",
            if escolhidas > 1 { "s" } else { "" }
        )
    } else {
        "tudo no padrão".into()
    });
    let projeto = s(v, "project");
    if !projeto.is_empty() {
        partes.push(format!("projeto {projeto}"));
    }
    if !conflitos.is_empty() {
        partes.push(plural(conflitos.len(), "conflito", "conflitos"));
    }
    Lista {
        linha: partes.join(" · "),
        grupos,
        botoes: vec![
            Botao::new("Ligar todas", Efeito::Qualidade(Qualidade::Todas(true)))
                .icone(IconName::ToggleRight)
                .aviso("Todas ligadas"),
            Botao::new("Desligar todas", Efeito::Qualidade(Qualidade::Todas(false)))
                .icone(IconName::ToggleLeft)
                .tipo(Tipo::Perigo)
                .confirmar(
                    Confirmacao::new("Desligar todas as regras?")
                        .detalhe("Inclusive as bloqueantes. Os briefs, a entrega e a revisão deixam de receber as regras.")
                        .rotulo("Desligar todas")
                        .perigo(),
                )
                .aviso("Todas desligadas"),
            Botao::new("Voltar ao padrão", Efeito::Qualidade(Qualidade::Padrao(Vec::new())))
                .icone(IconName::RotateCcw)
                .tipo(Tipo::Fantasma)
                .confirmar(
                    Confirmacao::new("Voltar ao padrão?")
                        .detalhe("Desfaz as suas escolhas: cada regra volta ao estado do catálogo.")
                        .rotulo("Voltar ao padrão"),
                )
                .aviso("Padrão restaurado"),
        ],
    }
}

#[cfg(test)]
#[path = "sistema_vm_tests.rs"]
mod tests;

/// `EXT_CAP` de `pages/extensoes.tsx`: capacidade do manifesto em palavras.
fn capacidade(c: &str) -> &str {
    match c {
        "canvas.terminal" => "terminal no canvas",
        "canvas.diagram" => "diagrama no canvas",
        "voice" => "voz",
        "window" => "janela do desktop",
        _ => c,
    }
}

/// `extWord` e o selo ligada/desligada de `pages/extensoes.tsx`, num selo só.
fn selo_extensao(e: &Value) -> (String, Tom) {
    let ligada = e["enabled"].as_bool().unwrap_or(false);
    let instalada = e["installed"].as_bool().unwrap_or(false);
    let problemas = !arr(&e["problems"]).is_empty();
    let (estado, tom) = if !instalada {
        ("não instalada", Tom::Parado)
    } else if problemas {
        ("com problema", Tom::Aviso)
    } else {
        ("instalada", Tom::Ok)
    };
    let tom = if ligada { tom } else { Tom::Parado };
    let chave = if ligada { "Ligada" } else { "Desligada" };
    (format!("{chave} · {estado}"), tom)
}

fn versao_extensao(e: &Value) -> String {
    let versao = e["version"].as_str().unwrap_or("desconhecida");
    match e["minVersion"].as_str() {
        Some(m) => format!("versão {versao} (mínima {m})"),
        None => format!("versão {versao} (sem versão mínima)"),
    }
}

/// O detalhe do `Sheet`: o que a linha de `ExtRow` mostra, com as chaves próprias e o valor efetivo de cada uma.
fn texto_extensao(e: &Value, valores: &Value) -> String {
    let mut t = format!("{}\n\n{}", s(e, "description"), versao_extensao(e));
    if let Some(p) = e["path"].as_str() {
        t.push_str(&format!(" · `{p}`"));
    }
    let caps: Vec<&str> = arr(&e["capabilities"])
        .iter()
        .filter_map(Value::as_str)
        .map(capacidade)
        .collect();
    let caps = if caps.is_empty() {
        "nenhuma".to_owned()
    } else {
        caps.join(" · ")
    };
    t.push_str(&format!("\n\n**Capacidades:** {caps}"));
    let problemas = arr(&e["problems"]);
    if !problemas.is_empty() {
        t.push_str("\n\n## Problemas\n");
        for p in problemas {
            t.push_str(&format!("\n- {} `{}`", s(p, "message"), s(p, "code")));
        }
    }
    t.push_str(&format!(
        "\n\n## Instalar (passo seu)\n\n{}\n\nA Hades não executa a instalação: copie e rode você mesmo.",
        s(e, "install")
    ));
    let chaves: Vec<&str> = arr(&e["configKeys"])
        .iter()
        .filter_map(Value::as_str)
        .collect();
    if chaves.is_empty() {
        t.push_str("\n\nSem chaves próprias.");
    } else {
        t.push_str("\n\n## Chaves próprias (edite em Configurações)\n");
        for k in chaves {
            let v = match valores.get(k).and_then(Value::as_str) {
                None => "(sem valor)".to_owned(),
                Some("") => "(vazio)".to_owned(),
                Some(v) => format!("`{v}`"),
            };
            t.push_str(&format!("\n- `{k}` = {v}"));
        }
    }
    t
}

/// Os valores efetivos (`items[].key` → `value`) do `config` do painel, para as chaves próprias das extensões.
pub fn valores_config(config: &Value) -> Value {
    let m = arr(&config["items"])
        .iter()
        .filter_map(|i| Some((i["key"].as_str()?.to_owned(), i.get("value")?.clone())))
        .collect();
    Value::Object(m)
}

/// `hades ext list --json` (o mesmo JSON de `GET /api/extensions`): uma linha por extensão, que abre o detalhe.
/// `valores` é o mapa chave → valor efetivo de [`valores_config`].
pub fn extensoes(v: &Value, valores: &Value) -> Lista {
    let lista = arr(&v["extensions"]);
    let ligadas = lista
        .iter()
        .filter(|e| e["enabled"].as_bool() == Some(true))
        .count();
    let com_problema = lista
        .iter()
        .filter(|e| {
            e["enabled"].as_bool() == Some(true)
                && e["installed"].as_bool() == Some(true)
                && !arr(&e["problems"]).is_empty()
        })
        .count();
    let mut partes = vec![format!("{ligadas} de {} ligadas", lista.len())];
    if com_problema > 0 {
        partes.push(format!("{com_problema} com problema"));
    }
    partes.push("ferramentas externas, não plugins".to_owned());
    let linhas: Vec<Linha> = lista
        .iter()
        .map(|e| {
            let mut detalhe = versao_extensao(e);
            if let Some(p) = e["path"].as_str() {
                detalhe = format!("{detalhe} · {p}");
            }
            let nome = s(e, "name");
            let mut i = liga_desliga(e["enabled"].as_bool() == Some(true), &nome, |ligar| {
                Efeito::Extensao {
                    ligar,
                    nome: nome.clone(),
                }
            });
            i.desligar.confirmacao = Some(
                Confirmacao::new(format!("Desligar {nome}?"))
                    .detalhe("A Hades passa a tratá-la como ausente onde consulta as extensões. O binário não é tocado.")
                    .rotulo("Desligar")
                    .perigo(),
            );
            Linha {
                titulo: format!("{nome} — {}", s(e, "description")),
                detalhe,
                selo: Some(selo_extensao(e)),
                abre: Some(Abrir::Texto(texto_extensao(e, valores))),
                interruptor: Some(i),
                copiar: Some(s(e, "install")).filter(|t| !t.is_empty()),
                ..Linha::default()
            }
        })
        .collect();
    let grupos = if linhas.is_empty() {
        Vec::new()
    } else {
        vec![Grupo {
            titulo: "Extensões".to_owned(),
            linhas,
            ..Grupo::default()
        }]
    };
    Lista {
        linha: partes.join(" · "),
        grupos,
        botoes: Vec::new(),
    }
}
