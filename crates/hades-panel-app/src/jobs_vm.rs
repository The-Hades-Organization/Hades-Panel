//! View-model dos jobs do painel (`kit/panel/ui/pages/jobs.tsx` e a folha de job de `app.tsx:2068`), sem gpui: o JSON
//! de `hades_panel_core::jobs` vira o que a folha e a página Execuções mostram.

use std::collections::HashMap;
use std::time::Duration;

use serde_json::Value;

use crate::telas::dur;
use crate::vm::Tom;

/// Releitura do log: 1 s enquanto roda, 4 s depois (`Terminal`, `app.tsx:1547`).
pub fn intervalo(rodando: bool) -> Duration {
    Duration::from_millis(if rodando { 1000 } else { 4000 })
}

/// `JOB_ST` (`app.tsx:1148`).
pub fn estado(state: &str) -> (&'static str, Tom) {
    match state {
        "rodando" => ("Rodando", Tom::Ocupado),
        "ok" => ("Concluída", Tom::Ok),
        "falhou" => ("Falhou", Tom::Ruim),
        _ => ("Interrompida", Tom::Parado),
    }
}

/// Um job lido.
#[derive(Clone, Debug, PartialEq)]
pub struct JobVm {
    pub id: String,
    pub titulo: String,
    /// Primeira linha do comando.
    pub comando: String,
    pub state: String,
    pub rc: Option<String>,
    pub fase: Option<String>,
    pub inicio: f64,
    pub fim: Option<f64>,
    pub exclusiva: bool,
    pub cwd: Option<String>,
}

fn s(v: &Value, k: &str) -> String {
    match v.get(k) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

impl JobVm {
    pub fn de(v: &Value) -> Self {
        let opt = |k: &str| Some(s(v, k)).filter(|x| !x.is_empty());
        Self {
            id: s(v, "id"),
            titulo: s(v, "title"),
            comando: s(v, "cmd").lines().next().unwrap_or_default().to_owned(),
            state: s(v, "state"),
            rc: opt("rc"),
            fase: opt("fase"),
            inicio: v["started"].as_f64().unwrap_or(0.0),
            fim: v["ended"].as_f64(),
            exclusiva: v["exclusive"].as_bool().unwrap_or(false),
            cwd: opt("cwd"),
        }
    }

    pub fn rodando(&self) -> bool {
        self.state == "rodando"
    }

    pub fn rotulo(&self) -> &'static str {
        estado(&self.state).0
    }

    pub fn tom(&self) -> Tom {
        estado(&self.state).1
    }

    /// Selo da lista: o estado e, se falhou, a saída.
    pub fn selo(&self) -> String {
        match (&*self.state, &self.rc) {
            ("falhou", Some(rc)) => format!("Falhou · saída {rc}"),
            _ => self.rotulo().to_owned(),
        }
    }

    /// Quanto levou (ou leva, se ainda roda).
    pub fn duracao(&self, agora_s: f64) -> String {
        dur(Some(self.fim.unwrap_or(agora_s) - self.inicio))
    }

    /// Linha da folha (`app.tsx:2068`): estado e duração.
    pub fn meta(&self, agora_s: f64) -> String {
        format!("{} · {}", self.rotulo(), self.duracao(agora_s))
    }

    /// Linha de estado da execução escolhida (`Selected` de `jobs.tsx:18-35`).
    pub fn linha(&self, agora_s: f64) -> String {
        let levou = self.duracao(agora_s);
        let principal = if self.rodando() {
            match &self.fase {
                Some(f) => format!("fase {f} · rodando há {levou}"),
                None => format!("rodando há {levou}"),
            }
        } else {
            let mut m = self.rotulo().to_lowercase();
            if self.state == "falhou" {
                m = format!("{m} · saída {}", self.rc.as_deref().unwrap_or("?"));
            }
            m
        };
        let mut partes = vec![principal];
        if !self.rodando() {
            partes.push(format!("levou {levou}"));
        }
        if self.exclusiva {
            partes.push("exclusiva (bloqueia outras ações do ciclo)".into());
        }
        partes.join(" · ")
    }
}

/// Resumo do topo da página (`jobs.tsx:48-51`).
pub fn resumo(jobs: &[JobVm], agora_s: f64, unidade: &str) -> String {
    let rodando = jobs.iter().filter(|j| j.rodando()).count();
    let ruins = jobs
        .iter()
        .filter(|j| j.state == "falhou" && agora_s - j.fim.unwrap_or(j.inicio) < 3600.0)
        .count();
    let mut partes = vec![if rodando > 0 {
        format!("{rodando} rodando")
    } else {
        "nada rodando".to_owned()
    }];
    if ruins > 0 {
        partes.push(format!(
            "{ruins} {} na última hora",
            if ruins == 1 { "falhou" } else { "falharam" }
        ));
    }
    partes.push(format!("{} no histórico", jobs.len()));
    partes.push(format!("units {unidade}-* continuam se o painel reiniciar"));
    partes.join(" · ")
}

/// Um job que deixou de rodar desde a última leitura (`app.tsx:1957-1966`).
#[derive(Clone, Debug, PartialEq)]
pub struct Terminou {
    pub id: String,
    pub tom: Tom,
    pub titulo: String,
    pub detalhe: String,
}

/// Compara com o estado anterior (`antes`, por id) e atualiza; devolve os que passaram de `rodando` a outro estado.
pub fn terminados(antes: &mut HashMap<String, String>, jobs: &[JobVm]) -> Vec<Terminou> {
    let mut out = Vec::new();
    for j in jobs {
        if antes.get(&j.id).map(String::as_str) == Some("rodando") && !j.rodando() {
            let (titulo, tom) = match &*j.state {
                "ok" => ("Concluída".to_owned(), Tom::Ok),
                "falhou" => (
                    format!("Falhou (saída {})", j.rc.as_deref().unwrap_or("?")),
                    Tom::Ruim,
                ),
                _ => ("Interrompida".to_owned(), Tom::Aviso),
            };
            out.push(Terminou {
                id: j.id.clone(),
                tom,
                titulo,
                detalhe: j.titulo.clone(),
            });
        }
        antes.insert(j.id.clone(), j.state.clone());
    }
    out
}

#[cfg(test)]
#[path = "jobs_vm_tests.rs"]
mod tests;
