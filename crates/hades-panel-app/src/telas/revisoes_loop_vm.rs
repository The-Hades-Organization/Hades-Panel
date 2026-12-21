//! View-model do formulário "Iniciar o loop de revisão", sem gpui: os campos viram os argumentos de
//! `hades review --loop` (todas as opções do CLI), validados com as regras de `parseLoopArgs`
//! (`hades_panel_core::revisoes_loop`), a prévia do comando, a confirmação quando publica e a simulação (`--dry-run`).

use hades_panel_core::jobs::shlex_join;
use hades_panel_core::revisoes_loop::{
    PR_MAX, RODADAS_MAX, analisar, duracao, horario, inteiro, login,
};

/// O escopo: um ou outro, como o CLI decide (`--author` e `--pr` não se combinam).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Escopo {
    /// Sem `--author` nem `--pr`: as PRs com revisão pedida a quem roda (`review-requested:@me`).
    #[default]
    Pedidas,
    Autor,
    Prs,
}

/// Rótulos do `Segmented` do escopo, na ordem de [`Escopo::de_indice`].
pub const ESCOPOS: [&str; 3] = ["Pedidas a mim", "De um autor", "PRs escolhidas"];

impl Escopo {
    pub fn indice(self) -> usize {
        match self {
            Self::Pedidas => 0,
            Self::Autor => 1,
            Self::Prs => 2,
        }
    }

    pub fn de_indice(i: usize) -> Self {
        match i {
            1 => Self::Autor,
            2 => Self::Prs,
            _ => Self::Pedidas,
        }
    }
}

/// Um campo de texto do formulário (o erro aparece embaixo dele).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Campo {
    Autor,
    Prs,
    Intervalo,
    Maximo,
    Ate,
    Rodadas,
    Nota,
    Clone,
}

/// Todos os campos de texto, na ordem da tela.
pub const CAMPOS: [Campo; 8] = [
    Campo::Autor,
    Campo::Prs,
    Campo::Intervalo,
    Campo::Maximo,
    Campo::Ate,
    Campo::Rodadas,
    Campo::Nota,
    Campo::Clone,
];

impl Campo {
    /// O texto de exemplo do campo vazio; o intervalo mostra o padrão.
    pub fn dica(self, intervalo_padrao: u64) -> String {
        match self {
            Self::Autor => "login do GitHub".into(),
            Self::Prs => "12 34 56".into(),
            Self::Intervalo => intervalo(intervalo_padrao),
            Self::Maximo => "sem teto".into(),
            Self::Ate => "18:00".into(),
            Self::Rodadas => "sem limite".into(),
            Self::Nota => "nome da nota".into(),
            Self::Clone => "o worktree do ambiente".into(),
        }
    }
}

/// `30` min em `30m`, `120` em `2h`, `1440` em `1d`.
pub fn intervalo(min: u64) -> String {
    if min > 0 && min.is_multiple_of(1440) {
        format!("{}d", min / 1440)
    } else if min > 0 && min.is_multiple_of(60) {
        format!("{}h", min / 60)
    } else {
        format!("{min}m")
    }
}

/// O formulário inteiro: texto como digitado (sem espaços nas pontas) e as chaves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormLoop {
    pub escopo: Escopo,
    pub autor: String,
    pub prs: String,
    pub intervalo: String,
    pub maximo: String,
    pub ate: String,
    pub rodadas: String,
    pub nota: String,
    pub clone: String,
    /// Sem `--no-post`: o padrão do CLI é publicar.
    pub publicar: bool,
    pub profunda: bool,
    pub rascunhos: bool,
    pub pular_revisadas: bool,
    pub terminais: bool,
}

impl Default for FormLoop {
    fn default() -> Self {
        Self {
            escopo: Escopo::Pedidas,
            autor: String::new(),
            prs: String::new(),
            intervalo: String::new(),
            maximo: String::new(),
            ate: String::new(),
            rodadas: String::new(),
            nota: String::new(),
            clone: String::new(),
            publicar: true,
            profunda: false,
            rascunhos: false,
            pular_revisadas: false,
            terminais: false,
        }
    }
}

/// Os números de "12, #34 56": separados por espaço ou vírgula, `#` opcional; o que não é número volta como erro.
pub fn numeros_prs(t: &str) -> Result<Vec<u64>, String> {
    let mut out = Vec::new();
    for p in t
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|p| !p.is_empty())
    {
        let n = inteiro(p.trim_start_matches('#'), PR_MAX)?;
        if !out.contains(&n) {
            out.push(n);
        }
    }
    Ok(out)
}

impl FormLoop {
    /// O texto de um campo.
    pub fn texto(&self, c: Campo) -> &str {
        match c {
            Campo::Autor => &self.autor,
            Campo::Prs => &self.prs,
            Campo::Intervalo => &self.intervalo,
            Campo::Maximo => &self.maximo,
            Campo::Ate => &self.ate,
            Campo::Rodadas => &self.rodadas,
            Campo::Nota => &self.nota,
            Campo::Clone => &self.clone,
        }
    }

    pub fn definir(&mut self, c: Campo, valor: &str) {
        let v = valor.trim().to_owned();
        match c {
            Campo::Autor => self.autor = v,
            Campo::Prs => self.prs = v,
            Campo::Intervalo => self.intervalo = v,
            Campo::Maximo => self.maximo = v,
            Campo::Ate => self.ate = v,
            Campo::Rodadas => self.rodadas = v,
            Campo::Nota => self.nota = v,
            Campo::Clone => self.clone = v,
        }
    }

    /// O erro de cada campo, com as regras de `parseLoopArgs`; campo vazio é o padrão do CLI, salvo o escopo escolhido.
    /// A mensagem é a do CLI sem o valor citado na frente (o campo já o mostra).
    pub fn erro(&self, c: Campo) -> Option<String> {
        let t = self.texto(c);
        self.erro_cli(c).map(|m| {
            let citado = format!("'{t}' ");
            m.strip_prefix(&citado).map_or(m.clone(), str::to_owned)
        })
    }

    fn erro_cli(&self, c: Campo) -> Option<String> {
        let t = self.texto(c);
        let sem_traco = |t: &str| {
            t.starts_with("--")
                .then(|| "não pode começar com --".to_owned())
        };
        match c {
            Campo::Autor if self.escopo == Escopo::Autor => {
                if t.is_empty() {
                    Some("informe o login".into())
                } else {
                    login(t.trim_start_matches('@')).err()
                }
            }
            Campo::Prs if self.escopo == Escopo::Prs => match numeros_prs(t) {
                Ok(v) if v.is_empty() => Some("informe ao menos uma PR".into()),
                Ok(_) => None,
                Err(e) => Some(e),
            },
            Campo::Autor | Campo::Prs => None,
            _ if t.is_empty() => None,
            Campo::Intervalo => duracao(t).err(),
            Campo::Maximo => inteiro(t, PR_MAX).err(),
            Campo::Ate => horario(t).err(),
            Campo::Rodadas => inteiro(t, RODADAS_MAX).err(),
            Campo::Nota | Campo::Clone => sem_traco(t),
        }
    }

    /// Os campos com erro, na ordem da tela.
    pub fn erros(&self) -> Vec<(Campo, String)> {
        CAMPOS
            .iter()
            .filter_map(|c| self.erro(*c).map(|e| (*c, e)))
            .collect()
    }

    pub fn valido(&self) -> bool {
        self.erros().is_empty()
    }

    /// O clone em que o loop roda: o do campo, senão o worktree do ambiente.
    pub fn clone_efetivo<'a>(&'a self, wt_padrao: &'a str) -> &'a str {
        if self.clone.is_empty() {
            wt_padrao
        } else {
            &self.clone
        }
    }

    /// Os argumentos depois de `hades review --loop`, na ordem do USAGE; o clone vai sempre (`--wt`).
    pub fn args(&self, wt_padrao: &str) -> Vec<String> {
        let mut a: Vec<String> = Vec::new();
        let mut par = |f: &str, v: &str| {
            if !v.is_empty() {
                a.push(f.to_owned());
                a.push(v.to_owned());
            }
        };
        par("--every", &self.intervalo);
        match self.escopo {
            Escopo::Pedidas => {}
            Escopo::Autor => par("--author", self.autor.trim_start_matches('@')),
            Escopo::Prs => {
                for n in numeros_prs(&self.prs).unwrap_or_default() {
                    par("--pr", &n.to_string());
                }
            }
        }
        par("--max", &self.maximo);
        par("--until", &self.ate);
        par("--rounds", &self.rodadas);
        let mut liga = |sim: bool, f: &str| {
            if sim {
                a.push(f.to_owned());
            }
        };
        liga(self.profunda, "--deep");
        // com PRs escolhidas o rascunho já entra: a chave fica desligada
        liga(self.rascunhos && self.escopo != Escopo::Prs, "--drafts");
        liga(self.pular_revisadas, "--skip-reviewed");
        liga(self.terminais, "--terminals");
        liga(!self.publicar, "--no-post");
        let mut par = |f: &str, v: &str| {
            if !v.is_empty() {
                a.push(f.to_owned());
                a.push(v.to_owned());
            }
        };
        par("--note", &self.nota);
        par("--wt", self.clone_efetivo(wt_padrao));
        a
    }

    /// A prévia: `hades review --loop …` como o shell o rodaria.
    pub fn comando(&self, wt_padrao: &str, simular: bool) -> String {
        let mut argv = vec!["hades".to_owned(), "review".into(), "--loop".into()];
        argv.extend(self.args(wt_padrao));
        if simular {
            argv.push("--dry-run".into());
        }
        shlex_join(&argv)
    }

    /// O escopo por extenso: "as PRs pedidas a você", "as PRs de fulano", "#1 #2".
    pub fn escopo_texto(&self) -> String {
        match self.escopo {
            Escopo::Pedidas => "as PRs com revisão pedida a você".into(),
            Escopo::Autor => format!("as PRs de {}", self.autor.trim_start_matches('@')),
            Escopo::Prs => {
                let nums = numeros_prs(&self.prs).unwrap_or_default();
                let lista: Vec<String> = nums.iter().map(|n| format!("#{n}")).collect();
                if nums.len() == 1 {
                    format!("a PR {}", lista.join(" "))
                } else {
                    format!("as PRs {}", lista.join(" "))
                }
            }
        }
    }

    /// "a cada 30 min" (o padrão quando o campo está vazio).
    pub fn cadencia(&self, intervalo_padrao: u64) -> String {
        let min = duracao(&self.intervalo)
            .map(|ms| ms / 60_000)
            .unwrap_or(intervalo_padrao);
        if min.is_multiple_of(60) {
            format!("a cada {} h", min / 60)
        } else {
            format!("a cada {min} min")
        }
    }

    /// Só publicando há confirmação: título e descrição, com o escopo.
    pub fn confirmacao(&self, intervalo_padrao: u64) -> Option<(String, String)> {
        if !self.publicar {
            return None;
        }
        let mut d = format!(
            "Revisa {} {}, só as de head novo desde o último review, e publica um review por PR (só comentário, nunca aprova nem pede mudanças).",
            self.escopo_texto(),
            self.cadencia(intervalo_padrao)
        );
        let mut fim = Vec::new();
        if !self.ate.is_empty() {
            fim.push(format!("até {}", self.ate));
        }
        if !self.rodadas.is_empty() {
            fim.push(format!("por {} rodada(s)", self.rodadas));
        }
        d.push_str("\n\n");
        if fim.is_empty() {
            d.push_str("Roda em segundo plano até você parar o loop.");
        } else {
            d.push_str(&format!(
                "Roda em segundo plano {}, ou até você parar o loop.",
                fim.join(" ou ")
            ));
        }
        Some(("Iniciar o loop e publicar nas PRs?".into(), d))
    }

    /// Confere os argumentos montados com a regra do CLI (a mesma que o core aplica antes de lançar).
    pub fn conferir(&self, wt_padrao: &str, intervalo_padrao: u64) -> Result<(), String> {
        analisar(&self.args(wt_padrao), intervalo_padrao)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// O resultado da simulação: o plano que o CLI imprimiu (stdout) e os avisos (stderr), ou a recusa dele.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Simulacao {
    pub comando: String,
    pub ok: bool,
    pub linhas: Vec<(String, bool)>,
}

impl Simulacao {
    /// `status`, saída e erro do `hades review --loop --dry-run`; as linhas do stderr ficam marcadas.
    pub fn de(comando: String, status: i32, saida: &str, erro: &str) -> Self {
        let mut linhas: Vec<(String, bool)> = saida
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| (l.to_owned(), false))
            .collect();
        linhas.extend(
            erro.lines()
                .filter(|l| !l.trim().is_empty())
                .map(|l| (l.to_owned(), true)),
        );
        if linhas.is_empty() {
            linhas.push((
                if status == 0 {
                    "O CLI não imprimiu nada.".into()
                } else {
                    format!("O CLI saiu com {status} sem dizer o motivo.")
                },
                status != 0,
            ));
        }
        Self {
            comando,
            ok: status == 0,
            linhas,
        }
    }
}

/// O texto do botão de iniciar: diz se publica.
pub fn rotulo_iniciar(f: &FormLoop) -> &'static str {
    if f.publicar {
        "Iniciar e publicar"
    } else {
        "Iniciar o loop"
    }
}

/// O motivo de o botão de iniciar (e o de simular, sem o loop) estar desligado, se estiver. Campo obrigatório vazio
/// diz o que falta; valor inválido aponta os campos marcados.
pub fn bloqueio(f: &FormLoop, loop_ativo: bool) -> Option<String> {
    if loop_ativo {
        return Some("Já há um loop rodando: pare-o antes".into());
    }
    let (c, m) = f.erros().into_iter().next()?;
    if f.texto(c).is_empty() {
        let mut l = m.chars();
        return l.next().map(|p| p.to_uppercase().chain(l).collect());
    }
    Some("Corrija os campos marcados".into())
}

impl FormLoop {
    /// O erro que o campo mostra: o obrigatório vazio não fica vermelho antes de o dono digitar (o botão diz o que
    /// falta).
    pub fn erro_visivel(&self, c: Campo) -> Option<String> {
        if self.texto(c).is_empty() {
            None
        } else {
            self.erro(c)
        }
    }
}

/// O padrão do intervalo dito por extenso na dica do campo.
pub fn dica_intervalo(intervalo_padrao: u64) -> String {
    format!(
        "Entre 1m e 24h (30m, 2h, 1d). Vazio: {}, o padrão das Configurações.",
        intervalo(intervalo_padrao)
    )
}

/// O teto das rodadas e o do máximo, para as dicas.
pub fn dica_rodadas() -> String {
    format!("De 1 a {RODADAS_MAX}. Rodada pausada ou com falha não conta.")
}

#[cfg(test)]
#[path = "revisoes_loop_vm_tests.rs"]
mod tests;
