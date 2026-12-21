//! View-model das ações e cartões da Visão geral (`kit/panel/ui/pages/overview.tsx`) que o resumo de `crate::vm` não
//! cobre, sem gpui: os botões do ciclo (subir, atualizar, pausar/retomar), "Agora" com as execuções do painel, a
//! lista "Atenção", os endereços, o diagnóstico (`doctor.json`), o disco (`clean.sh`) e o túnel público.

use hades_ui::components::FioState;
use serde_json::Value;

use super::{GB, arr, dur, gb, num, sim, texto};
use crate::acoes::Pedido;
use crate::confirmacao::Confirmacao;
use crate::vm::Tom;

/// Linhas do "Agora" (`NOW_ROWS`, `overview.tsx:15`).
pub const LINHAS_AGORA: usize = 6;
/// Memória do slice: âmbar acima de 65%, vermelha acima de 85% (`MEM_WARN`, `MEM_BAD`).
const MEM_AVISO: f64 = 65.0;
const MEM_RUIM: f64 = 85.0;
/// Linhas da prévia da limpeza na confirmação (`overview.tsx:432`).
const PREVIA_LINHAS: usize = 14;

/// Um botão do ciclo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ciclo {
    Subir,
    Atualizar,
    /// `true` quando o Hades está pausado (o botão é "Retomar").
    Pausa(bool),
}

impl Ciclo {
    pub fn rotulo(self) -> &'static str {
        match self {
            Self::Subir => "Subir Hades",
            Self::Atualizar => "Atualizar Hades",
            Self::Pausa(true) => "Retomar",
            Self::Pausa(false) => "Pausar",
        }
    }
}

/// O Hades está ocupado: execução exclusiva rodando ou processo da skill no ar (`busy`, `overview.tsx:500`).
pub fn ocupado(snapshot: &Value, jobs: &[Value]) -> bool {
    jobs.iter()
        .any(|j| texto(&j["state"]) == "rodando" && sim(&j["exclusive"]))
        || !arr(&snapshot["skillProcs"]).is_empty()
}

/// A ordem dos botões e qual é o primário: retomar se pausado, subir se parado; no ar, nenhum (`Estado`, `:96-98`).
pub fn botoes_ciclo(snapshot: &Value) -> (Vec<Ciclo>, Option<Ciclo>) {
    let pausado = sim(&snapshot["paused"]);
    let todos = [Ciclo::Subir, Ciclo::Atualizar, Ciclo::Pausa(pausado)];
    let primeiro = if pausado {
        Some(Ciclo::Pausa(true))
    } else if texto(&snapshot["overall"]) == "stopped" {
        Some(Ciclo::Subir)
    } else {
        None
    };
    let mut ordem: Vec<Ciclo> = primeiro.into_iter().collect();
    ordem.extend(todos.into_iter().filter(|c| Some(*c) != primeiro));
    (ordem, primeiro)
}

/// Pausar ou retomar (`pause op=pause|resume`) com a confirmação do web.
pub fn pedido_pausa(pausado: bool) -> Pedido {
    if pausado {
        Pedido::new("pause").op("resume").confirmar(
            Confirmacao::new("Retomar o Hades?")
                .detalhe("Religa infra, serviços e ambiente do projeto, nessa ordem.")
                .rotulo("Retomar"),
        )
    } else {
        Pedido::new("pause").op("pause").confirmar(
            Confirmacao::new("Pausar o Hades?")
                .detalhe("Para serviços, containers e ambiente do projeto. Os dados ficam.")
                .rotulo("Pausar")
                .perigo(),
        )
    }
}

/// `ACTION_LABEL` (`overview.tsx:22`).
pub fn rotulo_acao(a: &str) -> String {
    match a {
        "run-hades" => "Subida",
        "update" => "Atualização",
        "pause" => "Pausa",
        "doctor" => "Diagnóstico",
        "clean" => "Limpeza",
        "status" => "STATUS",
        "review" => "Revisão",
        "usage" => "Consumo",
        outro => return outro.to_owned(),
    }
    .to_owned()
}

/// Uma linha do "Agora" (`NowRow`, `overview.tsx:166`).
#[derive(Clone, Debug, PartialEq)]
pub struct LinhaAgora {
    pub tipo: String,
    pub nome: String,
    pub quando: String,
    pub fio: FioState,
    pub quem: String,
    pub falhou: bool,
    /// O job que a linha abre; sem job, a página (`queue`, `herdr`).
    pub job: Option<String>,
    pub pagina: Option<&'static str>,
}

fn linha_job(j: &Value, agora_s: f64) -> LinhaAgora {
    let state = texto(&j["state"]);
    let inicio = num(&j["started"]).unwrap_or(agora_s);
    let fim = num(&j["ended"]);
    let levou = dur(Some(fim.unwrap_or(agora_s) - inicio));
    let rodando = state == "rodando";
    let (fio, quem) = match state.as_str() {
        "rodando" => (FioState::Fiando, "rodando".to_owned()),
        "ok" => (FioState::Medido, "concluído".to_owned()),
        "falhou" => (
            FioState::Cortado,
            format!("falhou · saída {}", texto(&j["rc"])),
        ),
        _ => (FioState::Parado, "parado".to_owned()),
    };
    let quando = if rodando {
        levou
    } else {
        super::seletor_prs_vm::ago(Some(agora_s - fim.unwrap_or(inicio)))
    };
    LinhaAgora {
        tipo: rotulo_acao(&texto(&j["action"])),
        nome: texto(&j["title"]),
        quando,
        fio,
        quem,
        falhou: state == "falhou",
        job: Some(texto(&j["id"])),
        pagina: None,
    }
}

/// O "Agora": as execuções vivas, os gates, os agentes do herdr trabalhando e, até [`LINHAS_AGORA`], as que
/// acabaram. `jobs` vem de `hades_panel_core::jobs::listar` (o snapshot não traz os jobs).
pub fn agora(snapshot: &Value, jobs: &[Value], agora_s: f64) -> (String, Vec<LinhaAgora>) {
    let (vivos, feitos): (Vec<&Value>, Vec<&Value>) =
        jobs.iter().partition(|j| texto(&j["state"]) == "rodando");
    let mut linhas: Vec<LinhaAgora> = vivos.iter().map(|j| linha_job(j, agora_s)).collect();
    for g in arr(&snapshot["gates"]) {
        let rodando = texto(&g["state"]) == "running";
        linhas.push(LinhaAgora {
            tipo: "gate".into(),
            nome: texto(&g["label"]),
            quando: dur(num(if rodando { &g["runningFor"] } else { &g["age"] })),
            fio: if rodando {
                FioState::Fiando
            } else {
                FioState::Parado
            },
            quem: if rodando { "rodando" } else { "na fila" }.into(),
            falhou: false,
            job: None,
            pagina: Some("queue"),
        });
    }
    let trabalhando = num(&snapshot["herdr"]["working"]).unwrap_or(0.0) as usize;
    if trabalhando > 0 {
        linhas.push(LinhaAgora {
            tipo: "agentes".into(),
            nome: format!("{trabalhando} trabalhando"),
            quando: String::new(),
            fio: FioState::Fiando,
            quem: "herdr".into(),
            falhou: false,
            job: None,
            pagina: Some("herdr"),
        });
    }
    let falta = LINHAS_AGORA.saturating_sub(linhas.len());
    linhas.extend(feitos.iter().take(falta).map(|j| linha_job(j, agora_s)));
    let n = |f: FioState| linhas.iter().filter(|l| l.fio == f).count();
    let mut resumo = vec![match n(FioState::Fiando) {
        0 => "nada rodando".to_owned(),
        k => format!("{k} rodando"),
    }];
    if n(FioState::Cortado) > 0 {
        resumo.push(format!("{} falhou", n(FioState::Cortado)));
    }
    let fila = arr(&snapshot["gates"])
        .iter()
        .filter(|g| texto(&g["state"]) != "running")
        .count();
    if fila > 0 {
        resumo.push(format!("{fila} na fila"));
    }
    (resumo.join(" · "), linhas)
}

/// Um endereço (`endpointList`, `overview.tsx:31`).
#[derive(Clone, Debug, PartialEq)]
pub struct Endereco {
    pub nome: String,
    pub url: Option<String>,
    pub addr: Option<String>,
    pub tom: Tom,
    pub fora: bool,
    pub caido: bool,
}

/// Parado ou pausado, endereço calado é o esperado (`resting`).
pub fn em_repouso(snapshot: &Value) -> bool {
    texto(&snapshot["overall"]) == "stopped" || sim(&snapshot["paused"])
}

/// Os endereços: os do plugin com sonda (`snapshot.plugin.endpoints` + `snapshot.endpoints`) e o túnel público.
pub fn enderecos(snapshot: &Value) -> Vec<Endereco> {
    let repouso = em_repouso(snapshot);
    let sondas = &snapshot["endpoints"];
    let mut out: Vec<Endereco> = arr(&snapshot["plugin"]["endpoints"])
        .iter()
        .map(|e| {
            let nome = texto(&e["name"]);
            let fora = sondas.get(&nome).is_none();
            let code = num(&sondas[&nome]);
            let caido = !fora && code.is_none_or(|c| c >= 500.0);
            Endereco {
                nome: Some(texto(&e["label"]))
                    .filter(|l| !l.is_empty())
                    .unwrap_or(nome),
                url: Some(texto(&e["url"])).filter(|u| !u.is_empty()),
                addr: Some(texto(&e["addr"])).filter(|u| !u.is_empty()),
                tom: tom_endereco(fora, repouso, caido),
                fora,
                caido,
            }
        })
        .collect();
    let ativo = texto(&snapshot["extras"]["tunnel"]["state"]) == "active";
    out.push(Endereco {
        nome: "Túnel público".into(),
        url: Some(texto(&snapshot["tunnelUrl"])).filter(|u| !u.is_empty()),
        addr: None,
        tom: tom_endereco(!ativo, repouso, false),
        fora: !ativo,
        caido: false,
    });
    out
}

fn tom_endereco(fora: bool, repouso: bool, caido: bool) -> Tom {
    if fora || repouso {
        Tom::Parado
    } else if caido {
        Tom::Ruim
    } else {
        Tom::Ok
    }
}

/// "N de M respondendo" ou "Hades parado".
pub fn resumo_enderecos(snapshot: &Value, e: &[Endereco]) -> String {
    let ligados: Vec<&Endereco> = e.iter().filter(|x| !x.fora).collect();
    if ligados.is_empty() || em_repouso(snapshot) {
        return "Hades parado".into();
    }
    let ok = ligados.iter().filter(|x| !x.caido).count();
    format!("{ok} de {} respondendo", ligados.len())
}

/// Um item da lista "Atenção" (`attentionItems`, `overview.tsx:216`).
#[derive(Clone, Debug, PartialEq)]
pub struct ItemAtencao {
    pub tom: Tom,
    pub texto: String,
    pub quando: Option<String>,
    pub copiar: Option<String>,
    /// Página e rótulo do link.
    pub ir: Option<(&'static str, &'static str)>,
}

fn pct(a: Option<f64>, b: Option<f64>) -> f64 {
    match (a, b) {
        (Some(a), Some(b)) if b > 0.0 => (a / b * 100.0).clamp(0.0, 100.0),
        _ => 0.0,
    }
}

/// O que pede uma ação sua: serviço caído, memória alta, erros nos logs, endereço calado, versão nova.
pub fn atencao(snapshot: &Value, enderecos: &[Endereco]) -> Vec<ItemAtencao> {
    let mut out = Vec::new();
    let servicos = arr(&snapshot["services"]);
    for s in servicos
        .iter()
        .filter(|s| sim(&s["enabled"]) && texto(&s["state"]) == "failed")
    {
        out.push(ItemAtencao {
            tom: Tom::Ruim,
            texto: format!("{} caiu", texto(&s["name"])),
            quando: None,
            copiar: None,
            ir: None,
        });
    }
    let used = num(&snapshot["slice"]["used"]);
    let max = num(&snapshot["slice"]["max"]);
    let p = pct(used, max);
    if p > MEM_AVISO {
        out.push(ItemAtencao {
            tom: if p > MEM_RUIM { Tom::Ruim } else { Tom::Aviso },
            texto: format!("Memória em {}% do teto de {}", p.round(), gb(max)),
            quando: None,
            copiar: None,
            ir: None,
        });
    }
    let mut ruidosos: Vec<(&Value, f64)> = servicos
        .iter()
        .filter_map(|s| {
            num(&s["logs"]["errors"])
                .filter(|e| *e > 0.0)
                .map(|e| (s, e))
        })
        .collect();
    if !ruidosos.is_empty() {
        ruidosos.sort_by(|a, b| b.1.total_cmp(&a.1));
        let total: f64 = ruidosos.iter().map(|(_, e)| e).sum();
        out.push(ItemAtencao {
            tom: Tom::Ruim,
            texto: format!(
                "{total} erro{} nos logs em 15 min",
                if total > 1.0 { "s" } else { "" }
            ),
            quando: Some(
                ruidosos
                    .iter()
                    .take(3)
                    .map(|(s, _)| {
                        let n = texto(&s["name"]);
                        n.strip_prefix("ms-").unwrap_or(&n).to_owned()
                    })
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
            copiar: None,
            ir: Some(("logs", "Abrir os logs")),
        });
    }
    if !em_repouso(snapshot) {
        for e in enderecos.iter().filter(|e| !e.fora && e.caido) {
            out.push(ItemAtencao {
                tom: Tom::Aviso,
                texto: format!("{} não responde", e.nome),
                quando: e.url.clone().or_else(|| e.addr.clone()),
                copiar: None,
                ir: None,
            });
        }
    }
    let ck = &snapshot["versionCheck"];
    if sim(&ck["update"]) {
        out.push(ItemAtencao {
            tom: Tom::Ocupado,
            texto: format!(
                "Versão {} disponível; você está na {}",
                texto(&ck["remote"]),
                texto(&ck["local"])
            ),
            quando: None,
            copiar: Some(texto(&ck["command"])).filter(|c| !c.is_empty()),
            ir: None,
        });
    }
    out
}

/// Um item do diagnóstico.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemDiagnostico {
    pub tom: Tom,
    pub grupo: String,
    pub msg: String,
    pub fix: Option<String>,
}

/// O diagnóstico (`doctor.json`): o resumo da gaveta e os itens, os ruins primeiro.
#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostico {
    pub resumo: String,
    pub tom: Tom,
    pub itens: Vec<ItemDiagnostico>,
    pub mtime: f64,
}

/// `Diagnostico` (`overview.tsx:350`): sem `items`, "ainda não rodou". A hora do web vira "há X".
pub fn diagnostico(v: &Value, agora_s: f64) -> Diagnostico {
    let mtime = num(&v["mtime"]).unwrap_or(0.0);
    let Some(itens) = v["items"].as_array() else {
        return Diagnostico {
            resumo: "ainda não rodou".into(),
            tom: Tom::Parado,
            itens: Vec::new(),
            mtime,
        };
    };
    let s = &v["summary"];
    let (ok, warn, err) = (
        num(&s["ok"]).unwrap_or(0.0) as usize,
        num(&s["warn"]).unwrap_or(0.0) as usize,
        num(&s["error"]).unwrap_or(0.0) as usize,
    );
    let mut r = vec![format!("{ok} ok")];
    if warn > 0 {
        r.push(format!("{warn} aviso{}", if warn > 1 { "s" } else { "" }));
    }
    if err > 0 {
        r.push(format!("{err} erro{}", if err > 1 { "s" } else { "" }));
    }
    if let Some(t) = num(&v["time"]) {
        r.push(super::seletor_prs_vm::ago(Some(agora_s - t)));
    }
    if sim(&v["quick"]) {
        r.push("rápido (sem checagens lentas)".into());
    }
    let item = |x: &Value| {
        let nivel = texto(&x["level"]);
        ItemDiagnostico {
            tom: match nivel.as_str() {
                "ok" => Tom::Ok,
                "warn" => Tom::Aviso,
                _ => Tom::Ruim,
            },
            grupo: texto(&x["group"]),
            msg: texto(&x["msg"]),
            fix: Some(texto(&x["fix"])).filter(|f| !f.is_empty()),
        }
    };
    let mut lista: Vec<ItemDiagnostico> = itens
        .iter()
        .filter(|x| texto(&x["level"]) != "ok")
        .map(item)
        .collect();
    lista.extend(
        itens
            .iter()
            .filter(|x| texto(&x["level"]) == "ok")
            .map(item),
    );
    Diagnostico {
        resumo: r.join(" · "),
        tom: if err > 0 {
            Tom::Ruim
        } else if warn > 0 {
            Tom::Aviso
        } else {
            Tom::Ok
        },
        itens: lista,
        mtime,
    }
}

/// `hb` (`overview.tsx:404`): B, KB, MB ou GB.
pub fn hb(b: Option<f64>) -> String {
    // `+ 0.0` tira o -0 (a soma de uma lista vazia de f64 dá -0.0)
    let Some(b) = b.map(|b| b + 0.0) else {
        return "—".into();
    };
    if b >= GB {
        gb(Some(b))
    } else if b >= 1024.0 * 1024.0 {
        format!("{} MB", (b / 1024.0 / 1024.0).round())
    } else if b >= 1024.0 {
        format!("{} KB", (b / 1024.0).round())
    } else {
        format!("{b} B")
    }
}

/// Uma categoria do disco.
#[derive(Clone, Debug, PartialEq)]
pub struct CategoriaDisco {
    pub id: String,
    pub rotulo: String,
    pub detalhe: String,
    pub tamanho: String,
    /// Fração da barra sobre a maior categoria.
    pub fracao: f32,
    /// "libera X", "libera X · irreversível", "só informa" ou "nada a liberar", e o tom.
    pub libera: (String, Tom),
    /// Categoria "confirma" com algo a liberar: botão "Apagar…".
    pub apagar: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Disco {
    pub resumo: String,
    /// Bytes que a limpeza segura libera.
    pub livre: f64,
    pub categorias: Vec<CategoriaDisco>,
    pub rodape: String,
}

/// `Disco` (`overview.tsx:406`).
pub fn disco(v: &Value) -> Disco {
    let cats = arr(&v["cats"]);
    let bytes = |c: &Value| num(&c["bytes"]).unwrap_or(0.0);
    let reclaim = |c: &Value| num(&c["reclaim"]).unwrap_or(0.0);
    let total: f64 = cats.iter().map(bytes).sum();
    let topo = cats.iter().map(bytes).fold(1.0, f64::max);
    let livre: f64 = cats
        .iter()
        .filter(|c| texto(&c["mode"]) == "seguro")
        .map(reclaim)
        .sum();
    let timer = &v["timer"];
    let auto = if texto(&timer["state"]) == "ativo" {
        let last = texto(&timer["last"]);
        if last != "-" && !last.is_empty() {
            format!("ligada · última {last}")
        } else {
            "ligada".into()
        }
    } else {
        "desligada (Configurações → Limpeza)".into()
    };
    Disco {
        resumo: if livre > 0.0 {
            format!("{} a liberar", hb(Some(livre)))
        } else {
            "nada a liberar".into()
        },
        livre,
        categorias: cats
            .iter()
            .map(|c| {
                let modo = texto(&c["mode"]);
                let r = reclaim(c);
                let libera = if r > 0.0 {
                    if modo == "seguro" {
                        (format!("libera {}", hb(Some(r))), Tom::Ok)
                    } else {
                        (format!("libera {} · irreversível", hb(Some(r))), Tom::Aviso)
                    }
                } else if modo == "info" {
                    ("só informa".into(), Tom::Parado)
                } else {
                    ("nada a liberar".into(), Tom::Parado)
                };
                CategoriaDisco {
                    id: texto(&c["id"]),
                    rotulo: texto(&c["label"]),
                    detalhe: texto(&c["detail"]),
                    tamanho: hb(Some(bytes(c))),
                    fracao: (bytes(c) / topo).clamp(0.0, 1.0) as f32,
                    libera,
                    apagar: modo == "confirma" && r > 0.0,
                }
            })
            .collect(),
        rodape: format!("{} no total. Limpeza automática: {auto}", hb(Some(total))),
    }
}

/// A prévia da limpeza na confirmação: até 14 linhas, tabs viram dois espaços (`ask`, `overview.tsx:430-433`).
pub fn previa(texto_previa: &str) -> String {
    let linhas: Vec<String> = texto_previa
        .split('\n')
        .filter(|l| !l.is_empty())
        .map(|l| {
            let mut s = String::new();
            let mut tab = false;
            for c in l.chars() {
                if c == '\t' {
                    if !tab {
                        s.push_str("  ");
                    }
                    tab = true;
                } else {
                    tab = false;
                    s.push(c);
                }
            }
            s
        })
        .collect();
    if linhas.is_empty() {
        return "(nada a tirar)".into();
    }
    let mut out = linhas
        .iter()
        .take(PREVIA_LINHAS)
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    if linhas.len() > PREVIA_LINHAS {
        out.push_str(&format!(
            "\n… e mais {} linha(s)",
            linhas.len() - PREVIA_LINHAS
        ));
    }
    out
}

/// As três limpezas: título, descrição e rótulo da confirmação, e se é perigosa.
pub fn confirmacao_limpeza(op: &str, cat: &CategoriaDisco, livre: f64) -> Confirmacao {
    match op {
        "rotate" => Confirmacao::new("Rotacionar os logs agora?")
            .detalhe("Logs acima do teto viram <nome>.1.gz e são truncados.")
            .rotulo("Rotacionar"),
        "yes" => Confirmacao::new(format!("Apagar: {}?", cat.rotulo.to_lowercase()))
            .detalhe("Só o listado abaixo. Não dá para desfazer.")
            .rotulo("Apagar")
            .perigo(),
        _ => Confirmacao::new("Limpar (seguro)?")
            .detalhe(format!(
                "Logs, histórico de Execuções e cache. Libera ~{}; imagens e worktrees ficam.",
                hb(Some(livre))
            ))
            .rotulo("Limpar"),
    }
}

/// O túnel público (`TunnelCard`, `app.tsx:1201`).
#[derive(Clone, Debug, PartialEq)]
pub struct Tunel {
    pub ativo: bool,
    pub url: Option<String>,
    pub porta: Option<String>,
    pub unidade: String,
    pub descricao: String,
}

pub fn tunel(snapshot: &Value) -> Tunel {
    let porta = Some(texto(&snapshot["config"]["HADES_TUNNEL_PORT"])).filter(|p| !p.is_empty());
    let prefixo = Some(texto(&snapshot["unitPrefix"]))
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| "hds".into());
    Tunel {
        ativo: texto(&snapshot["extras"]["tunnel"]["state"]) == "active",
        url: Some(texto(&snapshot["tunnelUrl"])).filter(|u| !u.is_empty()),
        descricao: format!(
            "Expõe só o front ({}) pelo devtunnel.",
            porta
                .as_ref()
                .map_or("porta HADES_TUNNEL_PORT vazia".to_owned(), |p| format!(
                    ":{p}"
                ))
        ),
        porta,
        unidade: format!("{prefixo}-devtunnel"),
    }
}

/// Os pedidos do túnel: publicar (start), reler a URL e parar, com as confirmações do web.
pub fn pedido_tunel(op: &str, porta: Option<&str>) -> Pedido {
    match op {
        "start" => Pedido::new("tunnel").op("start").confirmar(
            Confirmacao::new("Publicar o front na internet?")
                .detalhe(format!(
                    "Cria acesso ANÔNIMO de 1 dia ao front (:{}) e reinicia os serviços que leem a URL. Quem tiver a URL acessa o Hades.",
                    porta.unwrap_or("")
                ))
                .rotulo("Publicar")
                .perigo(),
        ),
        "stop" => Pedido::new("tunnel").op("stop").confirmar(
            Confirmacao::new("Parar o túnel?")
                .detalhe("A URL pública deixa de responder.")
                .rotulo("Parar")
                .perigo(),
        ),
        _ => Pedido::new("tunnel").op("url"),
    }
}

/// O banner "Espera por você": `None` sem agente bloqueado.
pub fn espera(snapshot: &Value) -> Option<(String, String)> {
    let n = num(&snapshot["herdr"]["blocked"]).unwrap_or(0.0) as usize;
    (n > 0).then(|| {
        (
            format!("Espera por você {n}"),
            if n == 1 {
                "Um agente pede resposta.".into()
            } else {
                format!("{n} agentes pedem resposta.")
            },
        )
    })
}

/// O nome curto de um caminho de endereço (sem `https://`).
pub fn sem_esquema(url: &str) -> String {
    url.trim_start_matches("https://")
        .trim_start_matches("http://")
        .to_owned()
}

/// O diálogo "Subir o Hades" (`RunHadesDialog`, `app.tsx:948`): o padrão do túnel vem de `HADES_RUN_TUNNEL` e o de
/// cada passo do plugin da chave `config` dele; só o que o dono mudou vira flag desta execução.
#[derive(Clone, Debug, PartialEq)]
pub struct Subir {
    pub prs: String,
    pub tunel_padrao: bool,
    pub tunel: bool,
    pub recompilar: bool,
    /// Dica do túnel (`HADES_TUNNEL_PORT`).
    pub dica_tunel: String,
    /// Os passos do plugin (`panel.runFlags`), na ordem do manifesto.
    pub passos: Vec<PassoRun>,
}

/// Um passo ligável do plugin no diálogo Subir.
#[derive(Clone, Debug, PartialEq)]
pub struct PassoRun {
    pub chave: String,
    pub rotulo: String,
    pub dica: String,
    pub padrao: bool,
    pub ligado: bool,
}

impl Subir {
    /// `runFlags` são os passos do plugin; sem chave `config` o padrão é ligado, com ela só `0` desliga.
    pub fn de(snapshot: &Value, run_flags: &[crate::plugin_vm::RunFlag]) -> Self {
        let cfg = &snapshot["config"];
        let padrao = texto(&cfg["HADES_RUN_TUNNEL"]) == "1";
        let porta = texto(&cfg["HADES_TUNNEL_PORT"]);
        Self {
            prs: String::new(),
            tunel_padrao: padrao,
            tunel: padrao,
            recompilar: false,
            dica_tunel: format!(
                "{}. Padrão nas Configurações: {}",
                if porta.is_empty() {
                    "Sem porta do túnel nas Configurações".to_owned()
                } else {
                    format!(
                        "Ligado: acesso anônimo de 1 dia ao front; quem tiver a URL acessa. Desligado: front só local, em :{porta}"
                    )
                },
                if padrao { "ligado" } else { "desligado" }
            ),
            passos: run_flags
                .iter()
                .map(|f| {
                    let padrao = f
                        .config
                        .as_ref()
                        .is_none_or(|k| texto(&cfg[k.as_str()]) != "0");
                    let estado = if padrao { "ligado" } else { "desligado" };
                    PassoRun {
                        chave: f.chave.clone(),
                        rotulo: f.rotulo.clone(),
                        dica: if f.dica.is_empty() {
                            format!("Padrão nas Configurações: {estado}")
                        } else {
                            format!("{}. Padrão nas Configurações: {estado}", f.dica)
                        },
                        padrao,
                        ligado: padrao,
                    }
                })
                .collect(),
        }
    }

    pub fn flags(&self) -> Vec<String> {
        let mut f = Vec::new();
        if self.tunel != self.tunel_padrao {
            f.push(
                if self.tunel {
                    "--tunnel"
                } else {
                    "--no-tunnel"
                }
                .to_owned(),
            );
        }
        for p in self.passos.iter().filter(|p| p.ligado != p.padrao) {
            let prefixo = if p.ligado { "--" } else { "--no-" };
            f.push(format!("{prefixo}{}", p.chave));
        }
        if self.recompilar {
            f.push("--rebuild".into());
        }
        f
    }

    /// `$ run-hades 4937 --no-tunnel`.
    pub fn linha(&self) -> String {
        let mut partes: Vec<String> = Some(self.prs.trim().to_owned())
            .filter(|p| !p.is_empty())
            .into_iter()
            .collect();
        partes.extend(self.flags());
        format!("$ run-hades {}", partes.join(" "))
            .trim_end()
            .to_owned()
    }

    pub fn pedido(&self) -> Pedido {
        Pedido::new("run-hades")
            .arg("prs", self.prs.trim().to_owned())
            .lista("flags", self.flags())
    }
}

/// Acrescenta ao conjunto digitado os números escolhidos no seletor que ainda não estão nele.
pub fn anexar_prs(atual: &str, numeros: &[u64]) -> String {
    let mut partes: Vec<String> = atual.split_whitespace().map(str::to_owned).collect();
    for n in numeros {
        let s = n.to_string();
        if !partes.contains(&s) {
            partes.push(s);
        }
    }
    partes.join(" ")
}

/// "Atualizar o Hades" (`UpdateDialog`, `app.tsx:1005`).
pub fn pedido_atualizar(tudo: bool) -> Pedido {
    Pedido::new("update").arg("all", tudo)
}

#[cfg(test)]
#[path = "visao_geral_vm_tests.rs"]
mod tests;
