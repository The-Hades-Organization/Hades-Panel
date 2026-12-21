//! View-model da página Herdr (`pages/herdr.tsx`): sessões, a árvore workspace → aba → pane com filtro por estado e
//! busca, o estado do agente em palavras, a ordem de quem pede você primeiro e os diálogos de gerência.

use serde_json::Value;

use super::{arr, sim, texto};
use crate::vm::Tom;

/// `HERDR_ST`: estado do agente em palavras e o tom do ponto.
pub fn estado(status: &str) -> (&'static str, Tom) {
    match status {
        "working" => ("trabalhando", Tom::Ocupado),
        "blocked" => ("espera por você", Tom::Aviso),
        "idle" => ("ocioso", Tom::Ok),
        "done" => ("concluído", Tom::Parado),
        _ => ("sem agente", Tom::Parado),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessaoVm {
    pub nome: String,
    pub rodando: bool,
    pub padrao: bool,
    pub agentes: u64,
    pub trabalhando: u64,
    pub bloqueados: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaneVm {
    pub id: String,
    pub workspace: String,
    pub aba: String,
    pub nome: String,
    pub agente: String,
    pub status: String,
    pub titulo: String,
    /// Pasta em primeiro plano, senão a do pane.
    pub cwd: String,
    pub foco: bool,
}

impl PaneVm {
    /// `pane.name || pane.agent || 'terminal'`.
    pub fn rotulo(&self) -> String {
        [&self.nome, &self.agente]
            .into_iter()
            .find(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| "terminal".into())
    }

    pub fn tem_agente(&self) -> bool {
        !self.agente.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AbaVm {
    pub id: String,
    pub rotulo: String,
    /// O nome que fechar pede digitado: o rótulo do herdr, senão o ID.
    pub confirmar: String,
    pub panes: Vec<PaneVm>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceVm {
    pub id: String,
    pub rotulo: String,
    /// O nome que fechar pede digitado: o rótulo do herdr, senão o ID.
    pub confirmar: String,
    pub worktree: String,
    pub abas: Vec<AbaVm>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HerdrVm {
    pub sessoes: Vec<SessaoVm>,
    pub sessao: String,
    pub arvore: Vec<WorkspaceVm>,
    /// Por que a árvore está vazia (servidor fora do ar, nenhuma sessão).
    pub motivo: String,
}

fn rotulo(v: &Value, num: &str, prefixo: &str) -> String {
    let l = texto(&v["label"]);
    if !l.is_empty() {
        return l;
    }
    let n = texto(&v["number"]);
    if n.is_empty() {
        texto(&v[num])
    } else {
        format!("{prefixo} {n}")
    }
}

fn confirmar(v: &Value) -> String {
    let l = texto(&v["label"]);
    if l.is_empty() { texto(&v["id"]) } else { l }
}

/// O JSON de `herdr::overview`; `available: false` vira o erro com o motivo.
pub fn de(v: &Value) -> Result<HerdrVm, String> {
    if v["available"] == Value::Bool(false) {
        return Err(texto(&v["reason"]));
    }
    let sessoes = arr(&v["sessions"])
        .iter()
        .map(|s| SessaoVm {
            nome: texto(&s["name"]),
            rodando: sim(&s["running"]),
            padrao: sim(&s["default"]),
            agentes: s["agents"].as_u64().unwrap_or(0),
            trabalhando: s["working"].as_u64().unwrap_or(0),
            bloqueados: s["blocked"].as_u64().unwrap_or(0),
        })
        .collect();
    let arvore = arr(&v["tree"])
        .iter()
        .map(|w| {
            let wid = texto(&w["id"]);
            WorkspaceVm {
                id: wid.clone(),
                rotulo: rotulo(w, "id", "workspace"),
                confirmar: confirmar(w),
                worktree: texto(&w["worktree"]["path"]),
                abas: arr(&w["tabs"])
                    .iter()
                    .map(|t| {
                        let tid = texto(&t["id"]);
                        AbaVm {
                            id: tid.clone(),
                            rotulo: rotulo(t, "id", "aba"),
                            confirmar: confirmar(t),
                            panes: arr(&t["panes"])
                                .iter()
                                .map(|p| PaneVm {
                                    id: texto(&p["id"]),
                                    workspace: wid.clone(),
                                    aba: tid.clone(),
                                    nome: texto(&p["name"]),
                                    agente: texto(&p["agent"]),
                                    status: texto(&p["status"]),
                                    titulo: texto(&p["title"]),
                                    cwd: texto(&p["cwd"]),
                                    foco: sim(&p["focused"]),
                                })
                                .collect(),
                        }
                    })
                    .collect(),
            }
        })
        .collect();
    Ok(HerdrVm {
        sessoes,
        sessao: texto(&v["session"]),
        arvore,
        motivo: texto(&v["reason"]),
    })
}

/// Filtro por estado do agente (`?state=`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filtro {
    #[default]
    Todos,
    Esperando,
    Trabalhando,
}

impl Filtro {
    /// `state=blocked` do link direto (notificação, Visão geral); o resto vale "todos".
    pub fn de_link(estado: &str) -> Self {
        match estado {
            "blocked" => Self::Esperando,
            "working" => Self::Trabalhando,
            _ => Self::Todos,
        }
    }

    pub fn indice(self) -> usize {
        self as usize
    }

    pub fn de_indice(i: usize) -> Self {
        match i {
            1 => Self::Esperando,
            2 => Self::Trabalhando,
            _ => Self::Todos,
        }
    }

    fn aceita(self, p: &PaneVm) -> bool {
        match self {
            Self::Todos => true,
            Self::Esperando => p.status == "blocked",
            Self::Trabalhando => p.status == "working",
        }
    }
}

impl HerdrVm {
    pub fn panes(&self) -> impl Iterator<Item = &PaneVm> {
        self.arvore
            .iter()
            .flat_map(|w| w.abas.iter().flat_map(|a| a.panes.iter()))
    }

    pub fn pane(&self, id: &str) -> Option<&PaneVm> {
        self.panes().find(|p| p.id == id)
    }

    pub fn aba(&self, id: &str) -> Option<&AbaVm> {
        self.arvore
            .iter()
            .flat_map(|w| w.abas.iter())
            .find(|a| a.id == id)
    }

    pub fn workspace(&self, id: &str) -> Option<&WorkspaceVm> {
        self.arvore.iter().find(|w| w.id == id)
    }

    /// Quantos esperam você e quantos trabalham.
    pub fn contagem(&self) -> (usize, usize) {
        let n = |s: &str| self.panes().filter(|p| p.status == s).count();
        (n("blocked"), n("working"))
    }

    /// A árvore podada pelo filtro e pela busca (nome, agente, título, pasta, aba, workspace); abas e workspaces sem
    /// pane que passe somem.
    pub fn filtrada(&self, filtro: Filtro, busca: &str) -> Vec<WorkspaceVm> {
        let q = busca.trim().to_lowercase();
        let casa = |w: &WorkspaceVm, a: &AbaVm, p: &PaneVm| {
            q.is_empty()
                || [
                    &p.id,
                    &p.nome,
                    &p.agente,
                    &p.titulo,
                    &p.cwd,
                    &a.rotulo,
                    &w.rotulo,
                    &w.worktree,
                ]
                .iter()
                .any(|s| s.to_lowercase().contains(&q))
        };
        self.arvore
            .iter()
            .filter_map(|w| {
                let abas: Vec<AbaVm> = w
                    .abas
                    .iter()
                    .filter_map(|a| {
                        let panes: Vec<PaneVm> = a
                            .panes
                            .iter()
                            .filter(|p| filtro.aceita(p) && casa(w, a, p))
                            .cloned()
                            .collect();
                        (!panes.is_empty()).then(|| AbaVm { panes, ..a.clone() })
                    })
                    .collect();
                let vazio_sem_filtro = filtro == Filtro::Todos && q.is_empty();
                (!abas.is_empty() || vazio_sem_filtro).then(|| WorkspaceVm { abas, ..w.clone() })
            })
            .collect()
    }

    /// O pane que abre sozinho: quem espera você, depois quem trabalha, depois o primeiro (`FIRST`).
    pub fn primeiro(&self, filtro: Filtro) -> Option<String> {
        let todos: Vec<&PaneVm> = self.panes().filter(|p| filtro.aceita(p)).collect();
        ["blocked", "working"]
            .iter()
            .find_map(|s| todos.iter().find(|p| p.status == *s))
            .or(todos.first())
            .map(|p| p.id.clone())
    }
}

/// O que um diálogo de gerência pede (`askWorkspaceTab`, `askPaneSplit`…).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gerencia {
    WorkspaceCriar,
    WorkspaceRenomear,
    WorkspaceFechar,
    AbaCriar,
    AbaRenomear,
    AbaFechar,
    PaneDividir,
    PaneRenomear,
    PaneFechar,
    AgenteIniciar,
}

/// Campos do formulário de gerência.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Campo {
    Rotulo,
    Pasta,
    Direcao,
    Nome,
    Tipo,
    Args,
}

impl Gerencia {
    pub fn titulo(self) -> &'static str {
        match self {
            Self::WorkspaceCriar => "Novo workspace",
            Self::WorkspaceRenomear => "Renomear workspace",
            Self::WorkspaceFechar => "Fechar workspace",
            Self::AbaCriar => "Nova aba",
            Self::AbaRenomear => "Renomear aba",
            Self::AbaFechar => "Fechar aba",
            Self::PaneDividir => "Dividir painel",
            Self::PaneRenomear => "Renomear painel",
            Self::PaneFechar => "Fechar painel",
            Self::AgenteIniciar => "Iniciar agente",
        }
    }

    pub fn descricao(self) -> &'static str {
        match self {
            Self::WorkspaceCriar => {
                "Cria um workspace na sessão; a pasta (opcional) fica dentro do home."
            }
            Self::WorkspaceFechar => "Fecha o workspace e todos os terminais dele.",
            Self::AbaFechar => "Fecha a aba e todos os terminais dela.",
            Self::PaneFechar => "Fecha o painel e o processo que roda nele.",
            Self::PaneDividir => "Abre um painel novo ao lado deste.",
            Self::AgenteIniciar => "Sobe um agente neste painel (herdr agent start).",
            _ => "O nome aparece na árvore e no cliente do herdr.",
        }
    }

    pub fn campos(self) -> &'static [Campo] {
        match self {
            Self::WorkspaceCriar => &[Campo::Rotulo, Campo::Pasta],
            Self::WorkspaceRenomear | Self::AbaCriar | Self::AbaRenomear | Self::PaneRenomear => {
                &[Campo::Rotulo]
            }
            Self::PaneDividir => &[Campo::Direcao],
            Self::AgenteIniciar => &[Campo::Nome, Campo::Tipo, Campo::Args],
            Self::WorkspaceFechar | Self::AbaFechar | Self::PaneFechar => &[],
        }
    }

    pub fn rotulo_obrigatorio(self) -> bool {
        matches!(
            self,
            Self::WorkspaceRenomear | Self::AbaRenomear | Self::PaneRenomear
        )
    }

    pub fn destrutiva(self) -> bool {
        matches!(
            self,
            Self::WorkspaceFechar | Self::AbaFechar | Self::PaneFechar
        )
    }
}

/// Os valores digitados no diálogo.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Formulario {
    pub rotulo: String,
    pub pasta: String,
    pub direcao: String,
    pub nome: String,
    pub tipo: String,
    pub args: String,
}

/// O pedido de gerência para o core, com o alvo (workspace, aba ou pane) do diálogo.
pub fn admin(g: Gerencia, alvo: &str, f: &Formulario) -> hades_panel_core::herdr_acoes::Admin {
    use hades_panel_core::herdr_acoes::Admin as A;
    let alvo = alvo.to_owned();
    let rotulo = f.rotulo.clone();
    match g {
        Gerencia::WorkspaceCriar => A::WorkspaceCriar {
            rotulo,
            cwd: f.pasta.clone(),
        },
        Gerencia::WorkspaceRenomear => A::WorkspaceRenomear {
            workspace: alvo,
            rotulo,
        },
        Gerencia::WorkspaceFechar => A::WorkspaceFechar { workspace: alvo },
        Gerencia::AbaCriar => A::AbaCriar {
            workspace: alvo,
            rotulo,
        },
        Gerencia::AbaRenomear => A::AbaRenomear { aba: alvo, rotulo },
        Gerencia::AbaFechar => A::AbaFechar { aba: alvo },
        Gerencia::PaneDividir => A::PaneDividir {
            pane: alvo,
            direcao: if f.direcao.is_empty() {
                "right".into()
            } else {
                f.direcao.clone()
            },
        },
        Gerencia::PaneRenomear => A::PaneRenomear { pane: alvo, rotulo },
        Gerencia::PaneFechar => A::PaneFechar { pane: alvo },
        Gerencia::AgenteIniciar => A::AgenteIniciar {
            pane: alvo,
            nome: f.nome.trim().to_owned(),
            tipo: if f.tipo.is_empty() {
                "claude".into()
            } else {
                f.tipo.clone()
            },
            args: f.args.split_whitespace().map(str::to_owned).collect(),
        },
    }
}

/// O nome que a confirmação digitada pede para fechar (`confirmName`): rótulo, senão o ID; no pane, o nome do agente.
pub fn nome_para_confirmar(vm: &HerdrVm, g: Gerencia, alvo: &str) -> Option<String> {
    match g {
        Gerencia::WorkspaceFechar => vm.workspace(alvo).map(|w| w.confirmar.clone()),
        Gerencia::AbaFechar => vm.aba(alvo).map(|a| a.confirmar.clone()),
        Gerencia::PaneFechar => vm.pane(alvo).map(|p| {
            if p.nome.is_empty() {
                p.id.clone()
            } else {
                p.nome.clone()
            }
        }),
        _ => None,
    }
}

/// Teclas que pedem confirmação antes (`HERDR_KEYS[3]`): podem interromper o agente.
pub fn tecla_perigosa(t: &str) -> bool {
    matches!(t, "Escape" | "Ctrl+C")
}

/// Rótulo do botão da tecla.
pub fn rotulo_tecla(t: &str) -> &str {
    match t {
        "Escape" => "Esc",
        "Up" => "↑",
        "Down" => "↓",
        "Left" => "←",
        "Right" => "→",
        outro => outro,
    }
}

#[cfg(test)]
#[path = "herdr_vm_tests.rs"]
mod tests;
