//! Regra pura do tour por página (`kit/panel/ui/tour-logic.tsx` e o `place`/`union` de `tour.tsx`), sem gpui: o
//! catálogo dos tours (gerado dos `pages/<id>.tour.tsx` por `scripts/gerar-tours.ts`), a prévia de exemplo com as
//! datas remontadas na hora, o progresso por página no mesmo formato do `localStorage` do web, a posição do popover e
//! o atalho `Shift+?`. O desenho fica em `crate::tours`.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde_json::Value;

/// Lado preferido do popover (`TourSide`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lado {
    Cima,
    #[default]
    Baixo,
    Esquerda,
    Direita,
}

impl Lado {
    pub fn de(s: &str) -> Option<Self> {
        Some(match s {
            "top" => Self::Cima,
            "bottom" => Self::Baixo,
            "left" => Self::Esquerda,
            "right" => Self::Direita,
            _ => return None,
        })
    }
}

/// Um passo (`TourStepDef`, e o `route` dos passos do tour geral).
#[derive(Clone, Debug, PartialEq)]
pub struct Passo {
    /// A âncora: o id que a página marca com `tours::ancora` (o `data-tour-step-id` do web).
    pub id: String,
    pub titulo: String,
    pub corpo: String,
    /// Equivalente de terminal, em mono, com copiar.
    pub comando: Option<String>,
    /// Seção da referência; o link leva à página Documentação.
    pub referencia: Option<String>,
    /// Mostrado quando o alvo não está na tela.
    pub fallback: Option<String>,
    pub lado: Option<Lado>,
    /// Página que o passo abre antes de medir (só o tour geral).
    pub rota: Option<&'static str>,
}

/// O tour de uma página.
#[derive(Clone, Debug, PartialEq)]
pub struct Tour {
    pub pagina: String,
    pub passos: Vec<Passo>,
    /// Dados de exemplo (o formato da rota que a página lê), com datas marcadas `@agora±ms`.
    pub previa: Option<Value>,
}

/// O catálogo gerado de `kit/panel/ui/pages/*.tour.tsx` (sem as ferramentas: Argos, Caronte, Cerberus, Thanatos).
const CATALOGO: &str = include_str!("tours/tours.json");

/// O relógio parado com que a prévia foi gerada (`T0` de `scripts/gerar-tours.ts`).
pub const T0_MS: i64 = 2_000_000_000_000;
/// Distância de T0 em que um número ou data conta como "agora" (a mesma janela do gerador).
const JANELA_MS: i64 = 400 * 24 * 3600 * 1000;

/// Valida e lê um tour como o `register` do web: passo sem id, título ou corpo, lado inválido ou id repetido falha.
pub fn tour_de(v: &Value) -> Result<Tour, String> {
    let pagina = v["pagina"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or("tour sem página")?
        .to_owned();
    let passos = v["passos"]
        .as_array()
        .filter(|a| !a.is_empty())
        .ok_or_else(|| format!("{pagina}: steps vazio"))?;
    let mut vistos = Vec::new();
    let mut out = Vec::new();
    for p in passos {
        let texto = |k: &str| {
            p[k].as_str()
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned)
        };
        let (Some(id), Some(titulo), Some(corpo)) = (texto("id"), texto("title"), texto("body"))
        else {
            return Err(format!("{pagina}: todo passo tem id, title e body"));
        };
        let lado = match &p["side"] {
            Value::Null => None,
            Value::String(s) => {
                Some(Lado::de(s).ok_or_else(|| format!("{pagina}: passo {id}: side inválido"))?)
            }
            _ => return Err(format!("{pagina}: passo {id}: side inválido")),
        };
        if vistos.contains(&id) {
            return Err(format!("{pagina}: passo repetido: {id}"));
        }
        vistos.push(id.clone());
        out.push(Passo {
            id,
            titulo,
            corpo,
            comando: texto("command"),
            referencia: texto("ref"),
            fallback: texto("fallback"),
            lado,
            rota: None,
        });
    }
    Ok(Tour {
        pagina,
        passos: out,
        previa: Some(v["previa"].clone()).filter(|p| !p.is_null()),
    })
}

/// Os tours embutidos. Um tour malformado fica de fora (os testes garantem que nenhum está).
pub fn catalogo() -> &'static [Tour] {
    static C: OnceLock<Vec<Tour>> = OnceLock::new();
    C.get_or_init(|| {
        let v: Value = serde_json::from_str(CATALOGO).unwrap_or_default();
        v["tours"]
            .as_array()
            .map(|a| a.iter().filter_map(|t| tour_de(t).ok()).collect())
            .unwrap_or_default()
    })
}

/// O tour da página, se ela tem um.
pub fn tour(pagina: &str) -> Option<&'static Tour> {
    catalogo().iter().find(|t| t.pagina == pagina)
}

/// O tour geral do Hades (`HADES_TOUR` de `tour.tsx`): Visão geral, Loop e o que falta no Onboarding.
pub fn tour_geral() -> Vec<Passo> {
    let passo = |id: &str, rota, titulo: &str, corpo: &str, lado| Passo {
        id: id.into(),
        titulo: titulo.into(),
        corpo: corpo.into(),
        comando: None,
        referencia: None,
        fallback: None,
        lado,
        rota: Some(rota),
    };
    vec![
        passo(
            "tour-overview",
            "overview",
            "Serviços no ar",
            "Serviços, memória e infra do ambiente. Subir e pausar ficam aqui; nada sobe sem você pedir.",
            None,
        ),
        passo(
            "tour-loop",
            "loop",
            "Da spec à PR",
            "O que o /hades está fazendo: escalações que esperam você, entregas, PRs e agentes.",
            None,
        ),
        passo(
            "tour-onboard-pending",
            "onboard",
            "O que falta preparar",
            "Escolha os recursos que quer agora; os passos pendentes aparecem aqui. Nada muda na sua máquina sem a sua aprovação.",
            Some(Lado::Baixo),
        ),
    ]
}

/// A prévia com o relógio de agora: `@agora±ms` vira ISO e números perto de T0 (em segundos ou ms) andam junto.
pub fn remontar(v: &Value, agora_ms: i64) -> Value {
    let delta = agora_ms - T0_MS;
    match v {
        Value::Array(a) => Value::Array(a.iter().map(|x| remontar(x, agora_ms)).collect()),
        Value::Object(m) => Value::Object(
            m.iter()
                .map(|(k, x)| (k.clone(), remontar(x, agora_ms)))
                .collect(),
        ),
        Value::String(s) => match s.strip_prefix("@agora").and_then(|d| d.parse::<i64>().ok()) {
            Some(d) => Value::from(hades_core::journal::iso_ms(agora_ms + d)),
            None => v.clone(),
        },
        Value::Number(n) => {
            let Some(x) = n.as_f64() else {
                return v.clone();
            };
            let t0 = T0_MS as f64;
            let janela = JANELA_MS as f64;
            if (x - t0).abs() < janela {
                num(x + delta as f64)
            } else if (x - t0 / 1000.0).abs() < janela / 1000.0 {
                num(x + delta as f64 / 1000.0)
            } else {
                v.clone()
            }
        }
        _ => v.clone(),
    }
}

fn num(x: f64) -> Value {
    if x.fract() == 0.0 {
        Value::from(x as i64)
    } else {
        Value::from(x)
    }
}

// ------------------------------------------------------------------ progresso

/// Chave do `localStorage` do web (`TOUR_PROGRESS_KEY`); o app grava o mesmo JSON num arquivo com este nome.
pub const CHAVE_PROGRESSO: &str = "hades-tour-pages";

/// O que o dono fez com o tour da página (`TourVerb`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visto {
    Visto,
    Pulado,
}

impl Visto {
    pub fn verbo(self) -> &'static str {
        match self {
            Self::Visto => "seen",
            Self::Pulado => "skip",
        }
    }
}

/// `{página: "seen"|"skip"}`, como `readProgress`: texto ilegível ou outro formato vira vazio.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progresso(pub BTreeMap<String, Visto>);

impl Progresso {
    pub fn ler(texto: &str) -> Self {
        let Ok(Value::Object(m)) = serde_json::from_str::<Value>(texto) else {
            return Self::default();
        };
        Self(
            m.iter()
                .filter_map(|(k, v)| match v.as_str()? {
                    "seen" => Some((k.clone(), Visto::Visto)),
                    "skip" => Some((k.clone(), Visto::Pulado)),
                    _ => None,
                })
                .collect(),
        )
    }

    pub fn texto(&self) -> String {
        let m: serde_json::Map<String, Value> = self
            .0
            .iter()
            .map(|(k, v)| (k.clone(), Value::from(v.verbo())))
            .collect();
        Value::Object(m).to_string()
    }

    /// Concluir marca visto; fechar antes do fim marca pulado, salvo se já foi visto (`close` do `PageTour`).
    pub fn marcar(&mut self, pagina: &str, v: Visto) {
        if v == Visto::Pulado && self.0.get(pagina) == Some(&Visto::Visto) {
            return;
        }
        self.0.insert(pagina.to_owned(), v);
    }

    /// Nem visto nem pulado: o botão `[ ? ]` leva o ponto.
    pub fn novo(&self, pagina: &str) -> bool {
        !self.0.contains_key(pagina)
    }
}

// ------------------------------------------------------------------ andamento

/// Um tour em curso: os passos e onde está.
#[derive(Clone, Debug, PartialEq)]
pub struct Corrida {
    /// A página dona (tour de página) ou `None` (tour geral).
    pub pagina: Option<String>,
    pub passos: Vec<Passo>,
    pub indice: usize,
}

/// O que o "Próximo" fez.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Avanco {
    Andou,
    Concluiu,
}

impl Corrida {
    pub fn passo(&self) -> &Passo {
        &self.passos[self.indice.min(self.passos.len() - 1)]
    }

    pub fn ultimo(&self) -> bool {
        self.indice + 1 >= self.passos.len()
    }

    pub fn proximo(&mut self) -> Avanco {
        if self.ultimo() {
            Avanco::Concluiu
        } else {
            self.indice += 1;
            Avanco::Andou
        }
    }

    pub fn anterior(&mut self) {
        self.indice = self.indice.saturating_sub(1);
    }

    /// "2 de 8".
    pub fn contagem(&self) -> String {
        format!("{} de {}", self.indice + 1, self.passos.len())
    }
}

/// `Shift+?` abre o tour da página: com tour, sem outro rodando, sem Ctrl/Alt/Meta e fora de campo de texto.
pub fn abre_tour(
    tecla: &str,
    shift: bool,
    mods: bool,
    tem_tour: bool,
    rodando: bool,
    digitando: bool,
) -> bool {
    let interrogacao = tecla == "?" || (tecla == "/" && shift);
    tem_tour && !rodando && interrogacao && !mods && !digitando
}

/// Tecla dentro do tour (`onKey` de `tour.tsx`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeclaTour {
    Fechar,
    Proximo,
    Anterior,
}

pub fn tecla_tour(tecla: &str, mods: bool) -> Option<TeclaTour> {
    match tecla {
        "escape" => Some(TeclaTour::Fechar),
        "right" if !mods => Some(TeclaTour::Proximo),
        "left" if !mods => Some(TeclaTour::Anterior),
        _ => None,
    }
}

// ------------------------------------------------------------------ posição

/// Distância entre alvo e popover (`GAP`).
pub const VAO: f32 = 12.0;
/// Margem da janela (`MARGIN`).
pub const MARGEM: f32 = 12.0;
/// Largura máxima do popover (`POPOVER_MAX`).
pub const POPOVER_MAX: f32 = 384.0;

/// Um retângulo em pixels da janela.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ret {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Ret {
    pub fn direita(&self) -> f32 {
        self.x + self.w
    }
    pub fn baixo(&self) -> f32 {
        self.y + self.h
    }
}

/// A caixa que contém todos os alvos (`union`).
pub fn uniao(rs: &[Ret]) -> Option<Ret> {
    let x = rs.iter().map(|r| r.x).reduce(f32::min)?;
    let y = rs.iter().map(|r| r.y).reduce(f32::min)?;
    let d = rs.iter().map(Ret::direita).reduce(f32::max)?;
    let b = rs.iter().map(Ret::baixo).reduce(f32::max)?;
    Some(Ret {
        x,
        y,
        w: d - x,
        h: b - y,
    })
}

/// Largura do popover na janela (`min(384, vw - 24)`).
pub fn largura(vw: f32) -> f32 {
    POPOVER_MAX.min(vw - 2.0 * MARGEM).max(0.0)
}

/// Canto superior esquerdo do popover (`place`): o lado pedido, senão o primeiro que cabe (baixo, cima, direita,
/// esquerda); sem alvo, no centro; alvo maior que a tela, no rodapé.
pub fn posicao(
    alvo: Option<Ret>,
    w: f32,
    h: f32,
    vw: f32,
    vh: f32,
    lado: Option<Lado>,
) -> (f32, f32) {
    let centro = (MARGEM.max((vw - w) / 2.0), MARGEM.max((vh - h) / 2.0));
    let Some(a) = alvo else {
        return centro;
    };
    let clamp = |v: f32, lo: f32, hi: f32| v.min(hi).max(lo);
    let (mx, my) = (a.x + a.w / 2.0, a.y + a.h / 2.0);
    let lugar = |l: Lado| -> ((f32, f32), bool) {
        match l {
            Lado::Baixo => (
                (
                    clamp(mx - w / 2.0, MARGEM, vw - w - MARGEM),
                    a.baixo() + VAO,
                ),
                a.baixo() + VAO + h <= vh - MARGEM,
            ),
            Lado::Cima => (
                (clamp(mx - w / 2.0, MARGEM, vw - w - MARGEM), a.y - VAO - h),
                a.y - VAO - h >= MARGEM,
            ),
            Lado::Direita => (
                (
                    a.direita() + VAO,
                    clamp(my - h / 2.0, MARGEM, vh - h - MARGEM),
                ),
                a.direita() + VAO + w <= vw - MARGEM,
            ),
            Lado::Esquerda => (
                (a.x - VAO - w, clamp(my - h / 2.0, MARGEM, vh - h - MARGEM)),
                a.x - VAO - w >= MARGEM,
            ),
        }
    };
    let ordem = [
        lado,
        Some(Lado::Baixo),
        Some(Lado::Cima),
        Some(Lado::Direita),
        Some(Lado::Esquerda),
    ];
    let (x, y) = ordem
        .into_iter()
        .flatten()
        .map(lugar)
        .find(|(_, cabe)| *cabe)
        .map_or((centro.0, MARGEM.max(vh - h - MARGEM)), |(p, _)| p);
    // alvo fora da área visível (rolado para baixo ou para cima): o popover fica dentro da janela, na borda mais perto
    (
        x.min(vw - w - MARGEM).max(MARGEM),
        y.min(vh - h - MARGEM).max(MARGEM),
    )
}

/// O véu em volta do alvo: os quatro retângulos que escurecem a janela menos a caixa `alvo` (com `folga`).
pub fn veu(alvo: Option<Ret>, vw: f32, vh: f32, folga: f32) -> Vec<Ret> {
    let Some(a) = alvo else {
        return vec![Ret {
            x: 0.0,
            y: 0.0,
            w: vw,
            h: vh,
        }];
    };
    let (x0, y0) = ((a.x - folga).max(0.0), (a.y - folga).max(0.0));
    let (x1, y1) = ((a.direita() + folga).min(vw), (a.baixo() + folga).min(vh));
    [
        Ret {
            x: 0.0,
            y: 0.0,
            w: vw,
            h: y0,
        },
        Ret {
            x: 0.0,
            y: y1,
            w: vw,
            h: vh - y1,
        },
        Ret {
            x: 0.0,
            y: y0,
            w: x0,
            h: y1 - y0,
        },
        Ret {
            x: x1,
            y: y0,
            w: vw - x1,
            h: y1 - y0,
        },
    ]
    .into_iter()
    .filter(|r| r.w > 0.0 && r.h > 0.0)
    .collect()
}

#[cfg(test)]
#[path = "tours_vm_tests.rs"]
mod tests;
