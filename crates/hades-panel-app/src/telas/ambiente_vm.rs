//! View-model de Branch e PRs, Notificações, Onboarding e Herdr (`pages/code.tsx`, `notify.tsx`, `onboard.tsx`,
//! `herdr.tsx`): o JSON do core vira os grupos de linhas do `sistema_vm`, com os botões do Onboarding.

use hades_panel_core::gestao::Onboard;
use hades_ui::IconName;
use serde_json::Value;

use super::sistema_vm::{Abrir, Botao, Efeito, Grupo, Linha, Lista, Tipo};
use crate::confirmacao::Confirmacao;
use crate::vm::{Tom, plural};

fn t(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

fn s(v: &Value, k: &str) -> String {
    t(&v[k])
}

fn arr(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn juntar(partes: &[String]) -> String {
    partes
        .iter()
        .filter(|p| !p.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join(" · ")
}

fn linha(titulo: String, detalhe: String, selo: Option<(String, Tom)>) -> Linha {
    Linha {
        titulo,
        detalhe,
        selo,
        ..Linha::default()
    }
}

fn grupo(titulo: &str, linhas: Vec<Linha>, grupos: &mut Vec<Grupo>) {
    if !linhas.is_empty() {
        grupos.push(Grupo {
            titulo: titulo.into(),
            linhas,
            ..Grupo::default()
        });
    }
}

fn curto(sha: &str) -> String {
    sha.chars().take(8).collect()
}

/// `branch` da amostra (`code.tsx`): a base, as PRs incluídas, os conflitos e os documentos do rebuild.
pub fn code(b: &Value) -> Lista {
    let d = &b["develop"];
    let novos = d["newCommits"].as_u64().unwrap_or(0);
    let prs = arr(&b["prs"]);
    let conflitos = arr(&b["conflicts"]);
    let mut grupos = Vec::new();
    let base = s(b, "base");
    if !base.is_empty() || !d.is_null() {
        let selo = (novos > 0).then(|| {
            (
                plural(novos as usize, "commit novo", "commits novos"),
                Tom::Aviso,
            )
        });
        grupo(
            "Base",
            vec![linha(
                juntar(&[s(b, "baseName"), curto(&s(d, "sha"))]),
                juntar(&[s(d, "subject"), s(d, "date")]),
                selo,
            )],
            &mut grupos,
        );
    }
    let linhas = prs
        .iter()
        .map(|p| {
            linha(
                format!("#{} {}", s(p, "number"), s(p, "title")),
                juntar(&[s(p, "base"), curto(&s(p, "sha"))]),
                None,
            )
        })
        .collect();
    grupo("PRs incluídas", linhas, &mut grupos);
    let linhas = conflitos
        .iter()
        .map(|c| {
            let titulo = match c {
                Value::Object(_) => {
                    juntar(&[s(c, "pr"), s(c, "number"), s(c, "title"), s(c, "file")])
                }
                _ => t(c),
            };
            linha(titulo, String::new(), Some(("Conflito".into(), Tom::Ruim)))
        })
        .collect();
    grupo("Conflitos", linhas, &mut grupos);
    let docs = [
        ("Relatório do rebuild", "doc:rebuild.report"),
        ("Log de conflitos", "doc:conflicts.log"),
    ]
    .into_iter()
    .map(|(titulo, src)| Linha {
        abre: Some(Abrir::Log(src.into())),
        ..linha(titulo.into(), src.into(), None)
    })
    .collect();
    grupo("Documentos", docs, &mut grupos);
    let mut resumo = vec![plural(prs.len(), "PR incluída", "PRs incluídas")];
    if !conflitos.is_empty() {
        resumo.push(plural(conflitos.len(), "conflito", "conflitos"));
    }
    Lista {
        linha: juntar(&resumo),
        grupos,
        ..Lista::default()
    }
}

/// `falhou` de `notify.tsx`: o canal falhou quando o resultado não é ok, enviado, silêncio nem `-`.
pub fn falhou(v: &str) -> bool {
    let v = v.trim().to_lowercase();
    !["ok", "enviad", "silêncio", "silencio", "-"]
        .iter()
        .any(|p| v.starts_with(p))
}

fn liga(v: &Value) -> (String, Tom) {
    if v.as_bool().unwrap_or(false) {
        ("Ligado".into(), Tom::Ok)
    } else {
        ("Desligado".into(), Tom::Parado)
    }
}

/// `notify` (`notify.tsx`): estado, canais, fontes e o histórico.
pub fn notify(v: &Value) -> Lista {
    let mut grupos = Vec::new();
    let vigia = juntar(&[s(v, "unit"), s(v, "unitState")]);
    let quiet = if v["quietNow"].as_bool().unwrap_or(false) {
        format!("silêncio agora ({})", s(v, "quiet"))
    } else {
        s(v, "quiet")
    };
    grupo(
        "Canais",
        vec![
            linha("Notificações".into(), vigia, Some(liga(&v["enabled"]))),
            linha("Desktop".into(), String::new(), Some(liga(&v["desktop"]))),
            linha(
                "ntfy".into(),
                juntar(&[s(v, "server"), s(v, "topic")]),
                Some(liga(&v["ntfy"])),
            ),
            linha("Silêncio".into(), quiet, None),
        ],
        &mut grupos,
    );
    let fontes = v["sources"]
        .as_object()
        .map(|m| {
            m.iter()
                .map(|(k, f)| {
                    let err = s(f, "err");
                    let selo = if err.is_empty() {
                        ("Ok".into(), Tom::Ok)
                    } else {
                        ("Erro".into(), Tom::Ruim)
                    };
                    linha(k.clone(), err, Some(selo))
                })
                .collect()
        })
        .unwrap_or_default();
    grupo("Fontes", fontes, &mut grupos);
    let historico = arr(&v["history"]);
    let linhas = historico
        .iter()
        .map(|h| {
            let canais = h["channels"].as_object();
            let ruins: Vec<String> = canais
                .map(|m| {
                    m.iter()
                        .filter(|(_, r)| falhou(&t(r)))
                        .map(|(k, _)| k.clone())
                        .collect()
                })
                .unwrap_or_default();
            let selo = if ruins.is_empty() {
                (s(h, "sev"), Tom::Ok)
            } else {
                (format!("falhou: {}", ruins.join(", ")), Tom::Ruim)
            };
            linha(
                s(h, "text"),
                juntar(&[s(h, "ts"), s(h, "event"), s(h, "obj")]),
                Some(selo),
            )
        })
        .collect();
    grupo("Últimas notificações", linhas, &mut grupos);
    let estado = if v["enabled"].as_bool().unwrap_or(false) {
        "ligadas"
    } else {
        "desligadas"
    };
    Lista {
        linha: juntar(&[
            estado.into(),
            plural(historico.len(), "no histórico", "no histórico"),
        ]),
        grupos,
        ..Lista::default()
    }
}

fn passo_estado(estado: &str) -> (&'static str, Tom) {
    match estado {
        "feito" => ("feito", Tom::Ok),
        "pendente" => ("pendente", Tom::Aviso),
        _ => ("não se aplica", Tom::Parado),
    }
}

/// `OB_CHOICE` de `onboard.tsx`.
fn escolha(c: &str) -> &'static str {
    match c {
        "selecionada" => "escolhida",
        "pulada" => "pulada",
        _ => "não escolhida",
    }
}

fn sim(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::String(s) => !s.is_empty(),
        Value::Null => false,
        _ => true,
    }
}

/// Um passo (`ObStep`): o estado, quem faz, a nota e o detalhe, o comando para copiar enquanto não feito e os botões
/// Executar pelo Hades, Marcar como feito, Desmarcar e Abrir a página.
fn passo(p: &Value, escolhida: bool) -> Linha {
    let estado = s(p, "state");
    let (rotulo, tom) = passo_estado(&estado);
    let aberto = estado == "pendente";
    // pendente de recurso não escolhido fica quieto: o âmbar só nas escolhidas
    let tom = if aberto && !escolhida {
        Tom::Parado
    } else {
        tom
    };
    let id = s(p, "id");
    let nome = s(p, "name");
    let comando = s(p, "command");
    let nota = s(p, "note");
    let detalhe = s(p, "detail");
    let quem = if s(p, "who") == "dono" {
        "você faz"
    } else {
        "o Hades faz"
    };
    let texto = [
        detalhe.clone(),
        if comando.is_empty() {
            String::new()
        } else {
            format!("```\n{comando}\n```")
        },
    ]
    .into_iter()
    .filter(|x| !x.is_empty())
    .collect::<Vec<_>>()
    .join("\n\n");
    let mut botoes = Vec::new();
    if sim(&p["runnable"]) && aberto {
        botoes.push(
            Botao::new(
                "Executar pelo Hades",
                Efeito::Onboard(Onboard::Rodar(id.clone())),
            )
            .icone(IconName::Play)
            .tipo(if escolhida {
                Tipo::Primario
            } else {
                Tipo::Secundario
            })
            .confirmar(
                Confirmacao::new("Executar este passo?")
                    .detalhe(nome.clone())
                    .alvo(comando.clone())
                    .rotulo("Executar"),
            ),
        );
    }
    if sim(&p["manual"]) && aberto {
        botoes.push(
            Botao::new(
                "Marcar como feito",
                Efeito::Onboard(Onboard::Feito(id.clone())),
            )
            .icone(IconName::Check),
        );
    }
    if sim(&p["manual"]) && estado == "feito" {
        botoes.push(
            Botao::new("Desmarcar", Efeito::Onboard(Onboard::Desfeito(id.clone())))
                .tipo(Tipo::Fantasma),
        );
    }
    let pagina = s(p, "page");
    if !pagina.is_empty() {
        botoes.push(
            Botao::new("Abrir a página", Efeito::Ir(pagina))
                .icone(IconName::ArrowUpRight)
                .tipo(Tipo::Fantasma),
        );
    }
    let resto = [nota, s(p, "doc")]
        .into_iter()
        .filter(|x| !x.is_empty())
        .collect::<Vec<_>>();
    Linha {
        titulo: nome,
        detalhe: juntar(&[[quem.to_owned()].as_slice(), resto.as_slice()].concat()),
        selo: Some((rotulo.into(), tom)),
        abre: (!texto.is_empty()).then_some(Abrir::Texto(texto)),
        botoes,
        copiar: (!comando.is_empty() && estado != "feito").then(|| {
            if sim(&p["interactive"]) {
                format!("! {comando}")
            } else {
                comando
            }
        }),
        ..Linha::default()
    }
}

fn contagem(v: &Value) -> usize {
    v.as_array()
        .map_or_else(|| v.as_u64().unwrap_or(0) as usize, Vec::len)
}

fn nomes(v: &Value) -> String {
    arr(v).iter().map(t).collect::<Vec<_>>().join(", ")
}

/// `onboard status` (`onboard.tsx`): um grupo por recurso, com Escolher e Pular; cada passo com os botões dele; a
/// página com Fazer o tour e Verificar de novo.
pub fn onboard(v: &Value) -> Lista {
    let mut feitos = 0;
    let mut aplicaveis = 0;
    let grupos = arr(&v["features"])
        .iter()
        .map(|f| {
            let escolhida = s(f, "choice") == "selecionada";
            let passos = arr(&f["steps"]);
            let aplic = passos.iter().filter(|p| s(p, "state") != "na").count();
            let feito = passos.iter().filter(|p| s(p, "state") == "feito").count();
            feitos += feito;
            aplicaveis += aplic;
            let id = s(f, "id");
            let mut botoes = Vec::new();
            if !escolhida {
                botoes.push(
                    Botao::new(
                        "Escolher",
                        Efeito::Onboard(Onboard::Escolher(vec![id.clone()])),
                    )
                    .icone(IconName::Plus),
                );
            }
            if s(f, "choice") != "pulada" {
                botoes.push(
                    Botao::new("Pular", Efeito::Onboard(Onboard::Pular(vec![id.clone()])))
                        .tipo(Tipo::Fantasma),
                );
            }
            Grupo {
                titulo: s(f, "label"),
                meta: format!("{} · {feito} de {aplic} feitos", escolha(&s(f, "choice"))),
                linhas: passos.iter().map(|p| passo(p, escolhida)).collect(),
                botoes,
            }
        })
        .collect();
    let pr = &v["progress"];
    let linha = if v["complete"].as_bool().unwrap_or(false) {
        format!("Onboarding completo · {feitos} passos feitos")
    } else {
        let mut faltam = Vec::new();
        if contagem(&pr["unchosen"]) > 0 {
            let n = nomes(&pr["unchosen"]);
            faltam.push(if n.is_empty() {
                plural(
                    contagem(&pr["unchosen"]),
                    "recurso sem escolha",
                    "recursos sem escolha",
                )
            } else {
                format!("escolher o que preparar ({n})")
            });
        }
        let pendentes = contagem(&pr["pending"]);
        if pendentes > 0 {
            let em = nomes(&pr["pendingFeatures"]);
            let p = plural(pendentes, "passo pendente", "passos pendentes");
            faltam.push(if em.is_empty() {
                p
            } else {
                format!("{p} em {em}")
            });
        }
        if pr["tourDone"] == false {
            faltam.push("fazer o tour do painel".into());
        }
        let mut partes = vec![format!("{feitos} de {aplicaveis} passos feitos")];
        partes.extend(
            faltam
                .into_iter()
                .enumerate()
                .map(|(i, m)| if i == 0 { format!("falta {m}") } else { m }),
        );
        partes.join(" · ")
    };
    Lista {
        linha,
        grupos,
        botoes: vec![
            Botao::new("Fazer o tour", Efeito::Tour("onboard".into())).icone(IconName::Compass),
            Botao::new("Verificar de novo", Efeito::Recarregar)
                .icone(IconName::RefreshCw)
                .tipo(Tipo::Fantasma),
        ],
    }
}

fn agente_estado(estado: &str) -> (&'static str, Tom) {
    match estado {
        "working" => ("Trabalhando", Tom::Ocupado),
        "blocked" => ("Pede você", Tom::Aviso),
        "idle" | "done" => ("Parado", Tom::Parado),
        _ => ("Sem agente", Tom::Parado),
    }
}

/// `herdr overview` (`herdr.tsx`, lista): as sessões e a árvore da sessão escolhida; cada pane abre a leitura.
pub fn herdr(v: &Value) -> Result<Lista, String> {
    if v["available"] == Value::Bool(false) {
        return Err(s(v, "reason"));
    }
    let sessao = s(v, "session");
    let mut grupos = Vec::new();
    let sessoes = arr(&v["sessions"]);
    let linhas = sessoes
        .iter()
        .map(|x| {
            let selo = if x["running"].as_bool().unwrap_or(false) {
                ("Rodando".into(), Tom::Ok)
            } else {
                ("Parada".into(), Tom::Parado)
            };
            let detalhe = juntar(&[
                plural(
                    x["agents"].as_u64().unwrap_or(0) as usize,
                    "agente",
                    "agentes",
                ),
                format!("{} trabalhando", x["working"].as_u64().unwrap_or(0)),
                format!("{} pedem você", x["blocked"].as_u64().unwrap_or(0)),
            ]);
            linha(s(x, "name"), detalhe, Some(selo))
        })
        .collect();
    grupo("Sessões", linhas, &mut grupos);
    for w in arr(&v["tree"]) {
        let linhas = arr(&w["tabs"])
            .iter()
            .flat_map(|tab| arr(&tab["panes"]).iter().map(move |p| (tab, p)))
            .map(|(tab, p)| {
                let titulo = [s(p, "name"), s(p, "title"), s(p, "id")]
                    .into_iter()
                    .find(|x| !x.is_empty())
                    .unwrap_or_default();
                let (r, tom) = agente_estado(&s(p, "status"));
                Linha {
                    titulo,
                    detalhe: juntar(&[s(tab, "label"), s(p, "agent"), s(p, "cwd")]),
                    selo: Some((r.into(), tom)),
                    abre: Some(Abrir::Pane {
                        sessao: sessao.clone(),
                        id: s(p, "id"),
                    }),
                    ..Linha::default()
                }
            })
            .collect();
        let titulo = [s(w, "label"), s(&w["worktree"], "repo"), s(w, "id")]
            .into_iter()
            .find(|x| !x.is_empty())
            .unwrap_or_default();
        grupo(&titulo, linhas, &mut grupos);
    }
    let mut resumo = vec![plural(sessoes.len(), "sessão", "sessões")];
    if !sessao.is_empty() {
        resumo.push(format!("árvore de {sessao}"));
    }
    resumo.push(s(v, "reason"));
    Ok(Lista {
        linha: juntar(&resumo),
        grupos,
        ..Lista::default()
    })
}

#[cfg(test)]
#[path = "ambiente_vm_tests.rs"]
mod tests;
