//! View-model da casca (`crate::casca`), sem gpui: a pilha de avisos (toasts), o aviso de cada resultado de ação, os
//! comandos fixos da paleta (serviços, STATUS.md, congelar, tema, trilho) e os atalhos de teclado.

use hades_ui::IconName;
use hades_ui::components::PaletteItem;
use serde_json::Value;

use crate::acoes::{INDISPONIVEL, Resultado};
use crate::vm::Tom;

/// Um toast. `job` põe o botão "Ver execução", que abre a folha do job.
#[derive(Clone, Debug, PartialEq)]
pub struct Aviso {
    pub tom: Tom,
    pub titulo: String,
    pub detalhe: Option<String>,
    pub job: Option<String>,
}

impl Aviso {
    pub fn new(tom: Tom, titulo: impl Into<String>) -> Self {
        Self {
            tom,
            titulo: titulo.into(),
            detalhe: None,
            job: None,
        }
    }

    pub fn detalhe(mut self, d: impl Into<String>) -> Self {
        self.detalhe = Some(d.into()).filter(|d: &String| !d.is_empty());
        self
    }

    pub fn job(mut self, id: impl Into<String>) -> Self {
        self.job = Some(id.into());
        self
    }

    /// Quanto fica na tela (`app.tsx:1931`): 9 s se ruim, 6 s nos outros.
    pub fn dura_ms(&self) -> u64 {
        if self.tom == Tom::Ruim { 9000 } else { 6000 }
    }
}

/// O aviso de um lançamento (`useActions`, `app.tsx:933-944`). `rotulo` é o título da confirmação sem `?`, ou o id.
pub fn aviso_lancamento(r: &Resultado, rotulo: &str) -> Aviso {
    match r {
        Resultado::Lancada { job, exclusiva, .. } => {
            let mut a = Aviso::new(Tom::Ocupado, "Ação iniciada").job(job.clone());
            a.detalhe = Some(if *exclusiva {
                format!("{rotulo} · exclusiva no ambiente")
            } else {
                rotulo.to_owned()
            });
            a
        }
        Resultado::Recusada { erro, codigo } => {
            let d = if codigo.is_empty() {
                erro.clone()
            } else {
                format!("{erro} ({codigo})")
            };
            Aviso::new(Tom::Ruim, "Não foi possível iniciar").detalhe(d)
        }
        Resultado::Indisponivel => Aviso::new(Tom::Aviso, INDISPONIVEL),
        Resultado::Falhou(e) => {
            Aviso::new(Tom::Ruim, "Não foi possível iniciar").detalhe(e.clone())
        }
    }
}

/// Até quatro avisos na tela, cada um com um id para o fechamento por tempo (`toasts.slice(-3)` + o novo).
#[derive(Clone, Debug, Default)]
pub struct Avisos {
    proximo: u64,
    pub itens: Vec<(u64, Aviso)>,
}

pub const AVISOS_MAX: usize = 4;

impl Avisos {
    /// Empilha e devolve o id.
    pub fn push(&mut self, a: Aviso) -> u64 {
        self.proximo += 1;
        self.itens.push((self.proximo, a));
        let sobra = self.itens.len().saturating_sub(AVISOS_MAX);
        self.itens.drain(..sobra);
        self.proximo
    }

    pub fn fechar(&mut self, id: u64) {
        self.itens.retain(|(i, _)| *i != id);
    }
}

/// O título da confirmação sem o `?` do fim, como o toast do web usa.
pub fn sem_interrogacao(t: &str) -> &str {
    t.strip_suffix('?').unwrap_or(t)
}

// ------------------------------------------------------------------ paleta

const CASCA: &str = "casca:";

/// Um comando fixo da casca na paleta.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComandoCasca {
    /// `svc op=restart targets=[nome]`.
    Reiniciar(String),
    /// Log do serviço (`svc:<nome>`).
    Log(String),
    /// `doc:STATUS.md`.
    VerStatus,
    Congelar,
    Tema,
    Trilho,
}

/// Os itens fixos da casca (`app.tsx:1745-1762`): os do painel (congelar, tema, trilho) e, com a amostra lida, Ver
/// STATUS.md e Reiniciar/Log de cada serviço do `snapshot.services`.
pub fn itens_casca(snapshot: Option<&Value>, congelado: bool, recolhida: bool) -> Vec<PaletteItem> {
    let mut out = Vec::new();
    if let Some(s) = snapshot {
        out.push(PaletteItem::new(
            format!("{CASCA}status"),
            "Ambiente",
            "Ver STATUS.md",
            IconName::FileText,
        ));
        for svc in s["services"].as_array().into_iter().flatten() {
            let Some(n) = svc["name"].as_str().filter(|n| !n.is_empty()) else {
                continue;
            };
            out.push(PaletteItem::new(
                format!("{CASCA}reiniciar?{n}"),
                "Serviços",
                format!("Reiniciar {n}"),
                IconName::RotateCw,
            ));
            out.push(PaletteItem::new(
                format!("{CASCA}log?{n}"),
                "Serviços",
                format!("Log de {n}"),
                IconName::ScrollText,
            ));
        }
    }
    out.push(PaletteItem::new(
        format!("{CASCA}congelar"),
        "Painel",
        if congelado {
            "Voltar a atualizar"
        } else {
            "Congelar a tela"
        },
        if congelado {
            IconName::Play
        } else {
            IconName::Snowflake
        },
    ));
    out.push(PaletteItem::new(
        format!("{CASCA}tema"),
        "Painel",
        "Alternar tema",
        IconName::Moon,
    ));
    out.push(
        PaletteItem::new(
            format!("{CASCA}trilho"),
            "Painel",
            if recolhida {
                "Expandir o trilho"
            } else {
                "Recolher o trilho"
            },
            if recolhida {
                IconName::PanelLeftOpen
            } else {
                IconName::PanelLeftClose
            },
        )
        .shortcut("Ctrl B"),
    );
    out
}

/// O comando de um id montado por [`itens_casca`].
pub fn comando_casca(id: &str) -> Option<ComandoCasca> {
    let r = id.strip_prefix(CASCA)?;
    Some(match r.split_once('?') {
        Some(("reiniciar", n)) => ComandoCasca::Reiniciar(n.to_owned()),
        Some(("log", n)) => ComandoCasca::Log(n.to_owned()),
        Some(_) => return None,
        None => match r {
            "status" => ComandoCasca::VerStatus,
            "congelar" => ComandoCasca::Congelar,
            "tema" => ComandoCasca::Tema,
            "trilho" => ComandoCasca::Trilho,
            _ => return None,
        },
    })
}

/// Prefixo dos ids dos comandos que as páginas registram (`crate::casca::registrar_comandos`).
pub const PAGINA: &str = "pagina:";

/// O id na paleta do comando `id` registrado por `dono`.
pub fn id_comando(dono: &str, id: &str) -> String {
    format!("{PAGINA}{dono}:{id}")
}

/// Dono e id de um comando de página escolhido na paleta.
pub fn comando_pagina(id: &str) -> Option<(&str, &str)> {
    id.strip_prefix(PAGINA)?.split_once(':')
}

/// Ctrl B (ou Cmd B), sem Shift nem Alt: recolhe ou expande o trilho (`app.tsx:1916-1919`).
pub fn recolhe_trilho(tecla: &str, ctrl: bool, plataforma: bool, shift: bool, alt: bool) -> bool {
    (ctrl || plataforma) && !shift && !alt && tecla.eq_ignore_ascii_case("b")
}

#[cfg(test)]
#[path = "casca_vm_tests.rs"]
mod tests;
