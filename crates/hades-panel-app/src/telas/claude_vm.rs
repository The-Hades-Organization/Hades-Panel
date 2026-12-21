//! View-model da página Claude (`pages/claude.tsx`): a visão das conversas do `chat::overview` e o redutor dos eventos
//! do fluxo (`chatReduce`), sem gpui.

use serde_json::Value;

use super::{dur, num, sim, texto};

/// Uma conversa da lista.
#[derive(Clone, Debug, PartialEq)]
pub struct Sessao {
    pub id: String,
    pub titulo: String,
    pub atualizada: Option<f64>,
    pub remota: bool,
    pub custo: Option<f64>,
    pub rodando: bool,
    pub sessao_claude: Option<String>,
}

/// `GET /api/claude`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Visao {
    pub ligado: bool,
    pub max: u64,
    pub ativas: u64,
    pub modelo: Option<String>,
    pub esforco: Option<String>,
    pub clone: Option<String>,
    pub sessoes: Vec<Sessao>,
}

fn opt_txt(v: &Value) -> Option<String> {
    Some(texto(v)).filter(|s| !s.is_empty())
}

impl Visao {
    pub fn de(v: &Value) -> Self {
        let sessoes = v["sessions"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|s| Sessao {
                        id: texto(&s["id"]),
                        titulo: opt_txt(&s["title"]).unwrap_or_else(|| "(sem título)".into()),
                        atualizada: num(&s["updated"]),
                        remota: sim(&s["remote"]),
                        custo: num(&s["cost"]),
                        rodando: sim(&s["running"]),
                        sessao_claude: opt_txt(&s["claudeSession"]),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            ligado: sim(&v["enabled"]),
            max: v["max"].as_u64().unwrap_or(2),
            ativas: v["active"].as_u64().unwrap_or(0),
            modelo: opt_txt(&v["model"]),
            esforco: opt_txt(&v["effort"]),
            clone: opt_txt(&v["clone"]),
            sessoes,
        }
    }

    pub fn sessao(&self, id: &str) -> Option<&Sessao> {
        self.sessoes.iter().find(|s| s.id == id)
    }

    pub fn respondendo(&self) -> usize {
        self.sessoes.iter().filter(|s| s.rodando).count()
    }

    /// Resumo do cabeçalho: modelo, esforço e auto mode.
    pub fn como(&self) -> String {
        let mut p = Vec::new();
        if let Some(m) = &self.modelo {
            p.push(rotulo_modelo(m));
        }
        if let Some(e) = &self.esforco {
            p.push(format!("esforço {}", esforco(e)));
        }
        p.push("auto mode".into());
        p.join(" · ")
    }
}

/// `modelLabel` (`app.tsx:1693`): `claude-opus-5-5` vira `Opus 5.5`.
pub fn rotulo_modelo(m: &str) -> String {
    let partes: Vec<&str> = m.split('-').collect();
    if let ["claude", nome, a, b] = partes.as_slice()
        && !nome.is_empty()
        && nome.chars().all(|c| c.is_ascii_lowercase())
        && a.chars().all(|c| c.is_ascii_digit())
        && b.chars().all(|c| c.is_ascii_digit())
        && !a.is_empty()
        && !b.is_empty()
    {
        let mut c = nome.chars();
        let primeira = c.next().map(|x| x.to_ascii_uppercase()).unwrap_or_default();
        return format!("{primeira}{} {a}.{b}", c.as_str());
    }
    m.to_owned()
}

fn esforco(e: &str) -> &str {
    match e {
        "low" => "baixo",
        "medium" => "médio",
        "high" => "alto",
        "max" => "máximo",
        outro => outro,
    }
}

/// `usd4`: centavos com duas casas; abaixo de um centavo, quatro.
pub fn usd4(v: Option<f64>) -> String {
    match v {
        None => "—".into(),
        Some(v) => format!("US$ {:.*}", if v < 0.01 { 4 } else { 2 }, v).replace('.', ","),
    }
}

/// `ntok`: tokens com k.
pub fn ntok(v: f64) -> String {
    if v >= 10_000.0 {
        format!("{}k", (v / 1000.0).round())
    } else if v >= 1000.0 {
        format!("{:.1}k", v / 1000.0).replace('.', ",")
    } else {
        format!("{}", v.round())
    }
}

/// `tokLine`.
pub fn linha_tokens(t: &Tokens) -> String {
    let mut s = format!("{} entrada · {} saída", ntok(t.entrada), ntok(t.saida));
    if t.cache_leitura > 0.0 || t.cache_escrita > 0.0 {
        s.push_str(&format!(
            " · {} cache",
            ntok(t.cache_leitura + t.cache_escrita)
        ));
    }
    s
}

/// `ago`: "agora" abaixo de 45 s, senão "há <dur>".
pub fn ha(t: Option<f64>, agora_s: f64) -> String {
    match t {
        None => "—".into(),
        Some(t) if agora_s - t < 45.0 => "agora".into(),
        Some(t) => format!("há {}", dur(Some(agora_s - t))),
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tokens {
    pub entrada: f64,
    pub saida: f64,
    pub cache_leitura: f64,
    pub cache_escrita: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResultadoFerramenta {
    pub texto: String,
    pub erro: bool,
    pub negada: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Resultado {
    pub ok: bool,
    pub subtipo: Option<String>,
    pub custo: Option<f64>,
    pub tokens: Option<Tokens>,
    pub ms: Option<f64>,
    /// (ferramenta, entrada) que o auto mode recusou.
    pub recusas: Vec<(String, String)>,
    pub texto: Option<String>,
}

impl Resultado {
    /// A linha de rodapé: custo, tokens e duração.
    pub fn linha(&self) -> String {
        let mut p = vec![usd4(self.custo)];
        if let Some(t) = &self.tokens {
            p.push(linha_tokens(t));
        }
        if let Some(ms) = self.ms {
            p.push(dur(Some(ms / 1000.0)));
        }
        p.join(" · ")
    }

    /// Mensagem do erro, com o subtipo em palavras.
    pub fn erro(&self) -> String {
        if let Some(t) = self.texto.as_ref().filter(|t| !t.is_empty()) {
            return t.clone();
        }
        let sub = self.subtipo.as_deref().unwrap_or_default();
        let sub = match sub {
            "error_max_turns" => "teto de turnos",
            "error_max_budget_usd" => "teto de custo",
            s => s,
        };
        format!("Erro na resposta ({sub}).")
    }
}

/// Um item da conversa.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Usuario {
        texto: String,
        remoto: bool,
    },
    Assistente {
        texto: String,
        sub: bool,
    },
    Ferramenta {
        id: String,
        nome: String,
        entrada: String,
        sub: bool,
        resultado: Option<ResultadoFerramenta>,
    },
    Aviso(String),
    Stderr(String),
    Fim {
        rc: Option<i64>,
        parada: bool,
    },
    Resultado(Resultado),
}

impl Item {
    /// Estado da ferramenta em palavras.
    pub fn estado_ferramenta(r: Option<&ResultadoFerramenta>) -> &'static str {
        match r {
            None => "rodando",
            Some(r) if r.negada => "recusada",
            Some(r) if r.erro => "com erro",
            Some(_) => "feita",
        }
    }

    /// Texto do fim anormal da resposta.
    pub fn texto_fim(rc: Option<i64>, parada: bool) -> String {
        if parada {
            "Resposta interrompida.".into()
        } else {
            format!(
                "A resposta parou com erro (saída {}). Mande de novo ou veja o log em Execuções.",
                rc.map_or_else(|| "null".into(), |r| r.to_string())
            )
        }
    }
}

/// O estado do redutor (`CHAT0`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Conversa {
    pub itens: Vec<Item>,
    /// Texto da mensagem em curso (deltas).
    pub ao_vivo: String,
    pub rodando: bool,
    ultimo_resultado: bool,
}

fn tokens_de(v: &Value) -> Option<Tokens> {
    v.as_object().map(|_| Tokens {
        entrada: num(&v["input"]).unwrap_or(0.0),
        saida: num(&v["output"]).unwrap_or(0.0),
        cache_leitura: num(&v["cacheRead"]).unwrap_or(0.0),
        cache_escrita: num(&v["cacheWrite"]).unwrap_or(0.0),
    })
}

impl Conversa {
    /// `chatReduce`: um evento do fluxo muda a conversa.
    pub fn aplicar(&mut self, e: &Value) {
        match e["t"].as_str().unwrap_or_default() {
            "reset" => *self = Self::default(),
            "user" => {
                self.itens.push(Item::Usuario {
                    texto: texto(&e["text"]),
                    remoto: sim(&e["remote"]),
                });
                self.ao_vivo.clear();
                self.rodando = true;
                self.ultimo_resultado = false;
            }
            "delta" => self.ao_vivo.push_str(&texto(&e["text"])),
            "text" => {
                self.ao_vivo.clear();
                self.itens.push(Item::Assistente {
                    texto: texto(&e["text"]),
                    sub: sim(&e["sub"]),
                });
            }
            "tool" => {
                self.ao_vivo.clear();
                self.itens.push(Item::Ferramenta {
                    id: texto(&e["id"]),
                    nome: texto(&e["name"]),
                    entrada: texto(&e["input"]),
                    sub: sim(&e["sub"]),
                    resultado: None,
                });
            }
            "tool_result" => {
                let alvo = texto(&e["id"]);
                for it in &mut self.itens {
                    if let Item::Ferramenta { id, resultado, .. } = it
                        && *id == alvo
                    {
                        *resultado = Some(ResultadoFerramenta {
                            texto: texto(&e["text"]),
                            erro: sim(&e["error"]),
                            negada: sim(&e["denied"]),
                        });
                    }
                }
            }
            "warn" => self.itens.push(Item::Aviso(texto(&e["text"]))),
            "stderr" => self.itens.push(Item::Stderr(texto(&e["text"]))),
            "result" => {
                self.ao_vivo.clear();
                self.ultimo_resultado = true;
                let recusas = e["denials"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .map(|d| (texto(&d["tool"]), texto(&d["input"])))
                            .collect()
                    })
                    .unwrap_or_default();
                self.itens.push(Item::Resultado(Resultado {
                    ok: sim(&e["ok"]),
                    subtipo: opt_txt(&e["subtype"]),
                    custo: num(&e["cost"]),
                    tokens: tokens_de(&e["tokens"]),
                    ms: num(&e["ms"]),
                    recusas,
                    texto: opt_txt(&e["text"]),
                }));
            }
            "end" => {
                // o texto que já tinha chegado fica, mesmo se a resposta foi interrompida
                if !self.ao_vivo.is_empty() {
                    let t = std::mem::take(&mut self.ao_vivo);
                    self.itens.push(Item::Assistente {
                        texto: t,
                        sub: false,
                    });
                }
                let parada = sim(&e["stopped"]);
                let rc = e["rc"].as_i64();
                if !(self.ultimo_resultado && !parada && rc.unwrap_or(0) == 0) {
                    self.itens.push(Item::Fim { rc, parada });
                }
                self.rodando = false;
            }
            _ => {}
        }
    }

    /// `turnText`: as falas do Claude (não de subagente) desde a última pergunta antes do item `i`.
    pub fn texto_do_turno(&self, i: usize) -> String {
        let mut out = Vec::new();
        for it in self.itens[..i.min(self.itens.len())].iter().rev() {
            match it {
                Item::Usuario { .. } => break,
                Item::Assistente { texto, sub: false } => out.push(texto.clone()),
                _ => {}
            }
        }
        out.reverse();
        out.join("\n\n")
    }
}

/// Tamanho legível do anexo (`kb`).
pub fn kb(n: u64) -> String {
    if n >= 1_048_576 {
        format!("{:.1} MB", n as f64 / 1_048_576.0).replace('.', ",")
    } else {
        format!("{} KB", ((n as f64 / 1024.0).round() as u64).max(1))
    }
}

/// Um anexo pronto para a próxima mensagem.
#[derive(Clone, Debug, PartialEq)]
pub struct Anexo {
    pub arquivo: String,
    pub nome: String,
    pub bytes: u64,
}

impl Anexo {
    /// A resposta do `chat::anexar`; devolve também o id e se é rascunho.
    pub fn de(v: &Value) -> (Self, String, bool) {
        (
            Self {
                arquivo: texto(&v["file"]),
                nome: texto(&v["name"]),
                bytes: v["bytes"].as_u64().unwrap_or(0),
            },
            texto(&v["id"]),
            sim(&v["draft"]),
        )
    }
}

#[cfg(test)]
#[path = "claude_vm_tests.rs"]
mod tests;
