//! Confirmação antes de uma ação, com as travas do painel web (`kit/panel/ui/app.tsx:120-190`): `HADES_CONFIRM_HOLD`
//! (segurar 1,2 s o botão das ações perigosas) e `HADES_CONFIRM_TYPED` (digitar o nome do alvo). Sem gpui: o
//! diálogo é desenhado pela casca (`crate::casca`), que lê as preferências da configuração.
//!
//! Para pedir uma confirmação de uma tela:
//!
//! ```ignore
//! let c = Confirmacao::new("Apagar a sessão?")
//!     .detalhe("O herdr fecha os panes e apaga o estado.")
//!     .rotulo("Apagar")
//!     .perigo()          // segura 1,2 s com HADES_CONFIRM_HOLD ligado (padrão)
//!     .digitar("minha-sessao"); // com HADES_CONFIRM_TYPED ligado, só libera depois de digitar o nome
//! crate::casca::confirmar(c, |window, cx| { /* confirmado */ }, cx);
//! ```
//!
//! Ou junto do lançamento de uma ação: `Pedido::new(..).confirmar(c)` e `crate::casca::lancar`.

use std::collections::HashMap;

/// Tempo de segurar o botão (`holdTime` de `HoldConfirm`, `app.tsx:178`).
pub const SEGURAR_MS: u64 = 1200;

/// As travas ligadas (`confirmPrefs`). Antes da primeira leitura, ou se ela falhar, ficam as duas ligadas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prefs {
    pub segurar: bool,
    pub digitar: bool,
}

impl Prefs {
    /// `CONFIRM_SAFE`.
    pub const SEGURAS: Self = Self {
        segurar: true,
        digitar: true,
    };

    /// `confirmPrefsOf`: cada trava ligada salvo quando o valor efetivo é `"0"`.
    pub fn de(valores: &HashMap<String, String>) -> Self {
        let ligada = |k: &str| valores.get(k).map(String::as_str) != Some("0");
        Self {
            segurar: ligada("HADES_CONFIRM_HOLD"),
            digitar: ligada("HADES_CONFIRM_TYPED"),
        }
    }
}

impl Default for Prefs {
    fn default() -> Self {
        Self::SEGURAS
    }
}

/// O diálogo pedido por uma tela (`confirm({title, description, danger, confirmLabel})` do web).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirmacao {
    pub titulo: String,
    pub detalhe: Option<String>,
    /// Caminho ou alvo, em mono.
    pub alvo: Option<String>,
    pub rotulo: String,
    /// Ação destrutiva: botão vermelho e, com a trava ligada, segurar para confirmar.
    pub perigo: bool,
    /// Nome que a trava de digitar pede (o `confirmName` do web).
    pub nome: Option<String>,
}

impl Confirmacao {
    pub fn new(titulo: impl Into<String>) -> Self {
        Self {
            titulo: titulo.into(),
            detalhe: None,
            alvo: None,
            rotulo: "Executar".into(),
            perigo: false,
            nome: None,
        }
    }

    pub fn detalhe(mut self, d: impl Into<String>) -> Self {
        self.detalhe = Some(d.into());
        self
    }

    pub fn alvo(mut self, a: impl Into<String>) -> Self {
        self.alvo = Some(a.into());
        self
    }

    pub fn rotulo(mut self, r: impl Into<String>) -> Self {
        self.rotulo = r.into();
        self
    }

    pub fn perigo(mut self) -> Self {
        self.perigo = true;
        self
    }

    /// Pede o nome `nome` digitado quando a trava de digitar está ligada.
    pub fn digitar(mut self, nome: impl Into<String>) -> Self {
        self.nome = Some(nome.into());
        self
    }

    /// Segura para confirmar: só ação perigosa e com `HADES_CONFIRM_HOLD` ligado.
    pub fn segura(&self, p: Prefs) -> bool {
        self.perigo && p.segurar
    }

    /// O nome a digitar, quando a trava pede.
    pub fn nome_pedido(&self, p: Prefs) -> Option<&str> {
        self.nome.as_deref().filter(|_| p.digitar)
    }

    /// O detalhe com a instrução de digitar no fim (`herdr.tsx:195`).
    pub fn detalhe_com(&self, p: Prefs) -> Option<String> {
        match (self.detalhe.as_deref(), self.nome_pedido(p)) {
            (d, Some(n)) => Some(match d {
                Some(d) => format!("{d}\n\nDigite {n} para confirmar."),
                None => format!("Digite {n} para confirmar."),
            }),
            (d, None) => d.map(str::to_owned),
        }
    }

    /// O botão libera quando o nome pedido foi digitado igual.
    pub fn liberada(&self, p: Prefs, digitado: &str) -> bool {
        self.nome_pedido(p).is_none_or(|n| n == digitado)
    }

    /// `Segure 1,2 s: <rótulo>` com a trava de segurar; o rótulo puro sem ela (`plainLabel`).
    pub fn rotulo_botao(&self, p: Prefs) -> String {
        if self.segura(p) {
            format!("Segure 1,2 s: {}", self.rotulo)
        } else {
            self.rotulo.clone()
        }
    }
}

/// Progresso de segurar o botão: `None` solto; `Some(ms)` desde que apertou.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Segurar {
    pub desde_ms: Option<u64>,
}

impl Segurar {
    pub fn apertar(&mut self, agora_ms: u64) {
        self.desde_ms = Some(agora_ms);
    }

    pub fn soltar(&mut self) {
        self.desde_ms = None;
    }

    /// Fração de 0 a 1 já segurada.
    pub fn progresso(&self, agora_ms: u64) -> f32 {
        self.desde_ms.map_or(0.0, |d| {
            (agora_ms.saturating_sub(d) as f32 / SEGURAR_MS as f32).min(1.0)
        })
    }

    /// Segurou o tempo todo.
    pub fn completo(&self, agora_ms: u64) -> bool {
        self.desde_ms
            .is_some_and(|d| agora_ms.saturating_sub(d) >= SEGURAR_MS)
    }
}

#[cfg(test)]
#[path = "confirmacao_tests.rs"]
mod tests;
