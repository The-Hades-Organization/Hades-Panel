//! View-model da tela Configurações (`kit/panel/ui/pages/config.tsx`), sem gpui: o catálogo de
//! `hades_panel_core::config::state_json` em grupos, com o controle e a origem de cada valor, o que mudou, a busca e
//! os filtros ("Só fora do padrão", "Falta aplicar"), o cartão do que falta aplicar depois de salvar, o padrão herdado
//! do `settings.json` e a prévia de importar.

use hades_ui::components::SettingOrigin;
use serde_json::Value;

fn texto(v: &Value, k: &str) -> String {
    v.get(k)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// O controle de um item, pelo `type` do catálogo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Controle {
    Switch,
    Select(Vec<String>),
    Numero(i64, i64),
    Texto,
    /// Segredo: o painel não mostra nem edita.
    Segredo,
}

impl Controle {
    pub fn de(tipo: &str) -> Self {
        if let Some(opcoes) = tipo.strip_prefix("enum:") {
            return Self::Select(opcoes.split(',').map(str::to_owned).collect());
        }
        if let Some(faixa) = tipo.strip_prefix("int:") {
            let mut f = faixa.split(':').map(str::parse::<i64>);
            if let (Some(Ok(min)), Some(Ok(max))) = (f.next(), f.next()) {
                return Self::Numero(min, max);
            }
            return Self::Texto;
        }
        match tipo {
            "bool" => Self::Switch,
            "secret" => Self::Segredo,
            _ => Self::Texto,
        }
    }
}

/// O valor de um `bool` gravado (`1`/`0`, como o `validate` do core normaliza).
pub fn ligado(valor: &str) -> bool {
    matches!(valor, "1" | "true" | "on" | "sim")
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub chave: String,
    pub rotulo: String,
    pub descricao: String,
    pub aplica: String,
    pub padrao: String,
    pub valor: String,
    pub controle: Controle,
    pub origem: SettingOrigin,
    pub grupo: String,
    /// Fixada por variável exportada no ambiente do painel (`pinned` dos eventos de notificação): só leitura.
    pub fixada: bool,
}

impl Item {
    /// `env_raw` diz o valor que o ambiente do processo define para a chave: ele vence o arquivo e deixa o campo só
    /// leitura.
    pub fn de(i: &Value, env_raw: &dyn Fn(&str) -> Option<String>) -> Self {
        let chave = texto(i, "key");
        let changed = i.get("changed").and_then(Value::as_bool).unwrap_or(false);
        let (origem, valor) = match env_raw(&chave) {
            Some(v) => (SettingOrigin::Env, v),
            None if changed => (SettingOrigin::File, texto(i, "value")),
            None => (SettingOrigin::Default, texto(i, "value")),
        };
        Self {
            rotulo: Some(texto(i, "label"))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| chave.clone()),
            descricao: texto(i, "desc"),
            aplica: texto(i, "apply"),
            padrao: texto(i, "default"),
            controle: Controle::de(&texto(i, "type")),
            grupo: texto(i, "group"),
            fixada: false,
            chave,
            valor,
            origem,
        }
    }

    pub fn editavel(&self) -> bool {
        self.origem != SettingOrigin::Env && self.controle != Controle::Segredo && !self.fixada
    }

    /// O texto da busca (`cfgNorm` de rótulo, chave, descrição e grupo).
    fn palheiro(&self) -> String {
        super::sistema_vm::normalizar(&format!(
            "{} {} {} {}",
            self.rotulo, self.chave, self.descricao, self.grupo
        ))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Grupo {
    pub nome: String,
    pub itens: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub caminho: String,
    pub grupos: Vec<Grupo>,
}

impl Config {
    pub fn de(estado: &Value, env_raw: &dyn Fn(&str) -> Option<String>) -> Self {
        let mut grupos: Vec<Grupo> = Vec::new();
        for i in estado
            .get("items")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let nome = Some(texto(i, "group"))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Outros".to_owned());
            let item = Item::de(i, env_raw);
            match grupos.iter_mut().find(|g| g.nome == nome) {
                Some(g) => g.itens.push(item),
                None => grupos.push(Grupo {
                    nome,
                    itens: vec![item],
                }),
            }
        }
        Self {
            caminho: texto(estado, "path"),
            grupos,
        }
    }

    /// Marca as chaves fixadas pelo ambiente (`eventos_fixados` do core).
    pub fn fixar(&mut self, chaves: &[String]) {
        for g in &mut self.grupos {
            for i in &mut g.itens {
                i.fixada = chaves.contains(&i.chave);
            }
        }
    }

    /// Os grupos com a busca e os filtros (`shown` e `groups` de `config.tsx:292-300`): todos os termos no texto do
    /// item; `alterados` deixa só o fora do padrão (pelo valor editado), `falta` só o que espera aplicar.
    pub fn filtrar(
        &self,
        busca: &str,
        alterados: bool,
        falta: &dyn Fn(&Item) -> bool,
        so_falta: bool,
        valor: &dyn Fn(&Item) -> String,
    ) -> Vec<Grupo> {
        let termos: Vec<String> = super::sistema_vm::normalizar(busca)
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        self.grupos
            .iter()
            .filter_map(|g| {
                let itens: Vec<Item> = g
                    .itens
                    .iter()
                    .filter(|i| {
                        let h = i.palheiro();
                        termos.iter().all(|t| h.contains(t))
                            && (!alterados || valor(i) != i.padrao)
                            && (!so_falta || falta(i))
                    })
                    .cloned()
                    .collect();
                (!itens.is_empty()).then(|| Grupo {
                    nome: g.nome.clone(),
                    itens,
                })
            })
            .collect()
    }

    /// Quantos valores gravados estão fora do padrão.
    pub fn alterados(&self) -> usize {
        self.itens().filter(|i| i.valor != i.padrao).count()
    }

    pub fn itens(&self) -> impl Iterator<Item = &Item> {
        self.grupos.iter().flat_map(|g| g.itens.iter())
    }

    /// As mudanças pendentes: o valor editado de cada chave editável que difere do gravado.
    pub fn pendentes(&self, editado: &dyn Fn(&Item) -> Option<String>) -> Vec<(String, String)> {
        self.itens()
            .filter(|i| i.editavel())
            .filter_map(|i| {
                editado(i)
                    .filter(|v| *v != i.valor)
                    .map(|v| (i.chave.clone(), v))
            })
            .collect()
    }
}

/// As mudanças como o `KEY=VALUE` que o `plan` do core lê.
pub fn texto_plano(mudancas: &[(String, String)]) -> String {
    mudancas.iter().map(|(k, v)| format!("{k}={v}\n")).collect()
}

/// A prévia do `plan`, em linhas: o que muda e o que o core recusou.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Previa {
    pub mudancas: Vec<String>,
    pub recusas: Vec<String>,
    pub aplicar: Vec<String>,
    /// As mudanças como pares, para gravar o que a importação trouxe.
    pub pares: Vec<(String, String)>,
    /// Chaves do arquivo já com o mesmo valor.
    pub iguais: usize,
}

impl Previa {
    pub fn de(p: &hades_panel_core::config::ImportPlan) -> Self {
        let mut recusas: Vec<String> = p.invalid.iter().map(|(k, e)| format!("{k}: {e}")).collect();
        recusas.extend(p.unknown.iter().map(|k| format!("{k}: chave desconhecida")));
        recusas.extend(
            p.secret
                .iter()
                .map(|k| format!("{k}: segredo, não se grava pelo painel")),
        );
        recusas.extend(p.blocked.iter().map(|k| format!("{k}: só local")));
        Self {
            mudancas: p
                .changes
                .iter()
                .map(|c| {
                    let antes = if c.old.is_empty() {
                        "(vazio)"
                    } else {
                        c.old.as_str()
                    };
                    format!("{} ({}): {antes} → {}", c.label, c.key, c.new)
                })
                .collect(),
            recusas,
            aplicar: p.apply.clone(),
            pares: p
                .changes
                .iter()
                .map(|c| (c.key.clone(), c.new.clone()))
                .collect(),
            iguais: p.same.len(),
        }
    }

    pub fn pode_gravar(&self) -> bool {
        !self.mudancas.is_empty() && self.recusas.is_empty()
    }

    /// O resumo da importação (`CfgImportDialog`): o que o arquivo traz e nada gravado ainda. Na importação as
    /// recusas são só aviso: o que passou é gravado.
    pub fn resumo_importar(&self) -> String {
        let n = self.mudancas.len();
        let mut t = crate::vm::plural(n, "mudança", "mudanças");
        if self.iguais > 0 {
            t.push_str(&format!(", {} já com o mesmo valor", self.iguais));
        }
        t.push_str(". Nada gravado ainda.");
        t
    }
}

/// `applyNote` de `config.tsx:57`: o aviso depois de salvar.
pub fn nota_aplicar(modos: &[String]) -> &'static str {
    if modos.is_empty() {
        "Nenhum valor mudou."
    } else if modos.iter().any(|m| aplicavel(m)) {
        "Falta aplicar: veja o cartão no topo."
    } else {
        "Nada a aplicar: já vale ou vale na próxima execução."
    }
}

/// Modo que pede um passo depois de salvar (todos menos `next` e `hooks`).
pub fn aplicavel(modo: &str) -> bool {
    modo != "next" && modo != "hooks"
}

/// O que fazer com um modo pendente (`APPLY_WHAT`, `APPLY_BUTTON` e `applyBtn` de `config.tsx:249-344`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Passo {
    /// `config-apply op=<op>`.
    ConfigApply(&'static str),
    /// `svc op=restart targets=[]`, com confirmação de perigo.
    Servicos,
    /// `panel op=restart`, com confirmação.
    Painel,
    /// O plantão: reiniciar o `watch.sh` à mão e marcar "Já reiniciei".
    Watch,
    /// Modo sem botão conhecido (de plugin): só o aviso.
    Outro,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pendente {
    pub modo: String,
    pub texto: String,
    pub botao: Option<&'static str>,
    pub passo: Passo,
    /// Os rótulos das chaves salvas que pedem este modo.
    pub itens: String,
}

impl Pendente {
    pub fn de(modo: &str, c: &Config, salvas: &[String]) -> Self {
        let (texto, botao, passo) = match modo {
            "slice" => (
                "O teto novo vale ao atualizar o slice",
                Some("Aplicar o teto no slice"),
                Passo::ConfigApply("slice"),
            ),
            "services" => (
                "O heap novo vale ao reiniciar os serviços",
                Some("Reiniciar os serviços"),
                Passo::Servicos,
            ),
            "panel" => (
                "O painel usa o valor novo ao reiniciar",
                Some("Reiniciar o painel"),
                Passo::Painel,
            ),
            "agents" => (
                "Os subagentes usam o modelo novo ao aplicar",
                Some("Aplicar nos subagentes"),
                Passo::ConfigApply("agents"),
            ),
            "autostart" => (
                "O início automático muda ao aplicar no systemd",
                Some("Aplicar o início automático"),
                Passo::ConfigApply("autostart"),
            ),
            "logrotate" => (
                "O timer de limpeza muda ao aplicar",
                Some("Aplicar o timer de limpeza"),
                Passo::ConfigApply("logrotate"),
            ),
            "watch" => (
                "Plantão: reinicie o watch.sh. Na sessão do Claude Code que o mantém, pare o Monitor e rode de novo bash watch.sh (na pasta de dados do Hades).",
                Some("Já reiniciei"),
                Passo::Watch,
            ),
            _ => ("", None, Passo::Outro),
        };
        Self {
            texto: if texto.is_empty() {
                format!("Falta aplicar: {modo}")
            } else {
                texto.to_owned()
            },
            itens: c
                .itens()
                .filter(|i| i.aplica == modo && salvas.contains(&i.chave))
                .map(|i| i.rotulo.clone())
                .collect::<Vec<_>>()
                .join(", "),
            modo: modo.to_owned(),
            botao,
            passo,
        }
    }
}

/// `InheritedDefault` (`config.tsx:213`): o modelo e o esforço que o `~/.claude/settings.json` dá a quem sobe sem
/// `--model`/`--effort`.
pub fn herdado(v: &Value) -> String {
    let t = if v["ok"] != true {
        format!(
            "não consegui ler o settings.json ({})",
            v["reason"].as_str().unwrap_or("sem resposta")
        )
    } else {
        let modelo = Some(texto(v, "model"))
            .filter(|m| !m.is_empty())
            .unwrap_or_else(|| "sem model".into());
        let esforco = texto(v, "effort");
        let herdeiros: Vec<&str> = v["heirs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        format!(
            "{modelo}{} — herdam: {}",
            if esforco.is_empty() {
                String::new()
            } else {
                format!(" · esforço {esforco}")
            },
            herdeiros.join(", ")
        )
    };
    format!("Padrão herdado do settings.json: {t}. A Hades só mostra; quem muda é você.")
}

/// O canal do celular (`NotifyTools`): o endereço de assinatura, ou por que ele não aparece.
pub fn assinatura(v: &Value) -> Result<String, &'static str> {
    match v["subscribe"].as_str().filter(|s| !s.is_empty()) {
        Some(s) => Ok(s.to_owned()),
        None if v["topic"].is_null() && v["hasTopic"] == true => {
            Err("O tópico só aparece no painel local.")
        }
        None => Err("O tópico nasce ao ligar o canal do celular e salvar."),
    }
}

/// O nome do arquivo exportado (`hades-config-AAAA-MM-DD.env`), da data UTC como o web.
pub fn nome_export(agora_iso: &str) -> String {
    format!("hades-config-{}.env", agora_iso.get(..10).unwrap_or("hoje"))
}

/// O teto do arquivo importado (`file.size > 60000`).
pub const IMPORTAR_MAX: u64 = 60_000;

#[cfg(test)]
#[path = "config_vm_tests.rs"]
mod tests;
