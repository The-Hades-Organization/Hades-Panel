//! View-model dos cartões da página Consumo que vêm da Moirai e do rtk (`pages/usage.tsx:107-307`, 474), sem gpui:
//! "Estimado × real" (`GET /api/moirai/plan`), "Orquestrador: acompanhamento × decisão", "Contexto fixo",
//! "Sessões reaproveitadas × novas" (`moirai_core::consumo`) e "Resumidores (rtk)" (`GET /api/rtk-trust`).

use moirai_core::budget::BudgetLevel;
use moirai_core::consumo::{
    Acompanhamento, ContextoFixo, EstimadoReal, GeometriaDaFaixa, Reaproveitamento, rotulo_do_nivel,
};
use serde_json::Value;

use super::consumo::{ddmm, rotulo_papel};
use super::revisoes_vm::usd as usd2;
use super::{decimal_pt, ktok, milhar, num, texto, usd};
use crate::vm::Tom;

/// Uma unidade do plano na tabela do "Estimado × real".
#[derive(Clone, Debug, PartialEq)]
pub struct LinhaEstimado {
    pub unidade: String,
    pub trabalhando: bool,
    pub detalhe: Option<String>,
    pub faixa: Option<GeometriaDaFaixa>,
    pub tom_real: Tom,
    pub estimado: String,
    pub real: String,
    pub pct: String,
    /// O selo quando passou do p75.
    pub selo: Option<(&'static str, Tom)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlanoVm {
    pub registro: String,
    pub arquivo: String,
    /// "plano alterado após a aprovação".
    pub alterado: bool,
    pub linhas: Vec<LinhaEstimado>,
}

fn tom_nivel(l: Option<BudgetLevel>) -> Tom {
    match l {
        Some(BudgetLevel::Ask) => Tom::Ruim,
        Some(BudgetLevel::Warn) => Tom::Aviso,
        _ => Tom::Ok,
    }
}

/// O cartão "Estimado × real": a descrição e os planos com unidade; `None` some com o cartão.
pub fn estimado(e: &EstimadoReal) -> Option<(String, Vec<PlanoVm>)> {
    let planos: Vec<PlanoVm> = e
        .com_unidades()
        .map(|p| PlanoVm {
            registro: p.registry.clone(),
            arquivo: p.arquivo().to_owned(),
            alterado: !p.approved,
            linhas: p
                .units
                .iter()
                .map(|u| {
                    let est = u.estimate.as_ref();
                    let estimado = match est.and_then(|e| e.cost_p75) {
                        Some(p75) => format!(
                            "{} – {}",
                            est.and_then(|e| e.cost_p25).map_or("—".into(), usd2),
                            usd2(p75)
                        ),
                        None => "—".into(),
                    };
                    let selo = match u.level {
                        Some(l @ (BudgetLevel::Warn | BudgetLevel::Ask)) => {
                            Some((rotulo_do_nivel(Some(l)), tom_nivel(Some(l))))
                        }
                        _ => None,
                    };
                    LinhaEstimado {
                        unidade: u.unit.clone(),
                        trabalhando: u.trabalhando(),
                        detalhe: u.detalhe(),
                        faixa: u.faixa(),
                        tom_real: tom_nivel(u.level),
                        estimado,
                        real: u.real.as_ref().map_or("—".into(), |r| usd2(r.cost_usd)),
                        pct: u.pct_texto().unwrap_or_else(|| "—".into()),
                        selo,
                    }
                })
                .collect(),
        })
        .collect();
    (!planos.is_empty()).then(|| (e.descricao(), planos))
}

/// "Orquestrador: acompanhamento × decisão": o resumo e as linhas (grupo, turnos, %, contexto médio, custo).
pub fn acompanhamento(a: &Acompanhamento, dias: u32) -> (String, Vec<Vec<String>>) {
    let linha = |rotulo: &str, g: &moirai_core::consumo::GrupoDeTurnos| {
        vec![
            rotulo.to_owned(),
            milhar(g.turns as i64),
            a.pct(g).map_or("—".into(), |p| format!("{p}%")),
            ktok(Some(g.ctx_avg as f64)),
            usd(Some(g.cost)),
        ]
    };
    (
        format!("{} turnos em {dias} dias", milhar(a.turnos() as i64)),
        vec![
            linha("Acompanhamento", &a.follow),
            linha("Decisão e escrita", &a.decision),
        ],
    )
}

/// Um grupo (repositório, papel, modelo) do "Contexto fixo".
#[derive(Clone, Debug, PartialEq)]
pub struct GrupoFixoVm {
    pub repo: String,
    pub valor: String,
    pub meta: String,
    pub partes: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct FixoVm {
    pub resumo: String,
    /// Rótulo, valor e dica de cada número do topo.
    pub numeros: Vec<(&'static str, String, Option<String>)>,
    pub metodo: String,
    /// Dia (dd/mm), mediana e fração da barra sobre o pico.
    pub dias: Vec<(String, String, f32)>,
    pub grupos: Vec<GrupoFixoVm>,
}

/// O cartão "Contexto fixo" (`ContextoFixo`, `usage.tsx:233`).
pub fn fixo(f: &ContextoFixo, dias: u32) -> FixoVm {
    let pico = f.pico_diario();
    let v = f.to_value();
    FixoVm {
        resumo: format!(
            "{} sessões em {dias} dias",
            milhar(f.spread.sessions as i64)
        ),
        numeros: vec![
            ("Mediana", ktok(Some(f.spread.median)), None),
            ("p90", ktok(Some(f.spread.p90)), None),
            (
                "Piso do custo",
                f.floor
                    .share
                    .map_or("—".into(), |s| format!("{}%", decimal_pt(s))),
                Some(format!(
                    "{} de {}",
                    usd(Some(f.floor.floor_cost)),
                    usd(Some(f.floor.cost))
                )),
            ),
            (
                "Sessões medidas",
                milhar(f.floor.sessions as i64),
                Some(format!("{} turnos", milhar(f.floor.turns as i64))),
            ),
        ],
        metodo: format!("Contexto fixo × custo: {}.", texto(&v["floor"]["method"])),
        dias: f
            .by_day
            .iter()
            .map(|d| {
                (
                    ddmm(&d.day),
                    ktok(Some(d.spread.median)),
                    (d.spread.median / pico).clamp(0.0, 1.0) as f32,
                )
            })
            .collect(),
        grupos: f
            .groups
            .iter()
            .map(|g| GrupoFixoVm {
                repo: g.repo.clone(),
                valor: format!(
                    "{} · p90 {}",
                    ktok(Some(g.spread.median)),
                    ktok(Some(g.spread.p90))
                ),
                meta: format!(
                    "{} · {} · {} sessões",
                    rotulo_papel(&g.role),
                    g.model,
                    milhar(g.spread.sessions as i64)
                ),
                partes: g
                    .parts
                    .filter(|p| !p.vazia())
                    .map(|p| format!("{} (estimativa por tamanho)", p.texto())),
            })
            .collect(),
    }
}

/// "Sessões reaproveitadas × novas": (sessão, unidades, sessões, turnos, custo).
pub fn reaproveitamento(r: &Reaproveitamento) -> Vec<Vec<String>> {
    [("Reaproveitadas", &r.reused), ("Novas", &r.fresh)]
        .into_iter()
        .map(|(rotulo, b)| {
            vec![
                rotulo.to_owned(),
                milhar(b.units as i64),
                milhar(b.sessions as i64),
                milhar(b.turns as i64),
                usd(Some(b.cost)),
            ]
        })
        .collect()
}

/// O cartão "Resumidores (rtk)" (`ResumidoresRtk`, `usage.tsx:281`).
#[derive(Clone, Debug, PartialEq)]
pub struct RtkVm {
    pub resumo: String,
    /// Comando e estado de cada worktree mostrada.
    pub linhas: Vec<(String, &'static str)>,
    pub mais: Option<String>,
}

/// `None` quando o rtk não está disponível (o cartão some).
pub fn rtk(v: &Value) -> Option<RtkVm> {
    if v["available"].as_bool() != Some(true) {
        return None;
    }
    let n = num(&v["count"]).unwrap_or(0.0) as u64;
    let mais = num(&v["more"]).unwrap_or(0.0) as u64;
    Some(RtkVm {
        resumo: match n {
            0 => "todas as worktrees confiadas".into(),
            1 => "1 worktree sem confiança".into(),
            n => format!("{n} worktrees sem confiança"),
        },
        linhas: v["shown"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|w| {
                (
                    texto(&w["command"]),
                    if texto(&w["state"]) == "alterado" {
                        "filtro mudou depois de confiado"
                    } else {
                        "filtro gerado, ainda não confiado"
                    },
                )
            })
            .collect(),
        mais: (mais > 0).then(|| format!("+{mais} outras; rode hades rtk status em cada pasta.")),
    })
}

#[cfg(test)]
#[path = "consumo_cartoes_tests.rs"]
mod tests;
