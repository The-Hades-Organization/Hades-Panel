//! Ajudas das telas com ação: rodar algo no executor de fundo e devolver à entidade, chamar o CLI `hades` e lançar
//! um lote de ações com uma confirmação só (o `for` de `reviews.tsx:270-273`).

use gpui::Context;
use hades_core::proc::{RunOptions, run};

use crate::acoes::{self, Pedido, Resultado};
use crate::casca;
use crate::casca_vm::Aviso;
use crate::vm::Tom;

/// Roda `f` fora da thread da interface e chama `depois` na entidade com o resultado (se ela ainda existir).
pub fn em_fundo<V: 'static, R: Send + 'static>(
    cx: &mut Context<V>,
    f: impl FnOnce() -> R + Send + 'static,
    depois: impl FnOnce(&mut V, R, &mut Context<V>) + 'static,
) {
    cx.spawn(async move |this, cx| {
        let r = cx.background_executor().spawn(async move { f() }).await;
        let _ = this.update(cx, |v, cx| depois(v, r, cx));
    })
    .detach();
}

/// Roda `hades <args>` e devolve a saída (stdout, ou stderr quando vazio). Bloqueia: chame no executor de fundo.
pub fn hades(args: &[&str], cwd: Option<std::path::PathBuf>) -> Result<String, String> {
    let r = run(
        "hades",
        args,
        &RunOptions {
            cwd,
            timeout: Some(std::time::Duration::from_secs(30)),
            ..RunOptions::default()
        },
    );
    let saida = if r.stdout.trim().is_empty() {
        r.stderr.trim().to_owned()
    } else {
        r.stdout.trim().to_owned()
    };
    if r.status == 0 {
        Ok(saida)
    } else if saida.is_empty() {
        Err(format!("hades {} saiu com {}", args.join(" "), r.status))
    } else {
        Err(saida)
    }
}

/// Lança os pedidos em sequência, sem outra confirmação (a tela já confirmou o lote), e avisa um toast por falha.
/// `depois` recebe quantos foram lançados e o último job.
pub fn lancar_lote<V: 'static>(
    pedidos: Vec<(String, Pedido)>,
    cx: &mut Context<V>,
    depois: impl FnOnce(&mut V, usize, Option<String>, &mut Context<V>) + 'static,
) {
    em_fundo(
        cx,
        move || {
            pedidos
                .into_iter()
                .map(|(rotulo, p)| (rotulo, acoes::lancar(&p)))
                .collect::<Vec<_>>()
        },
        move |v, rs, cx| {
            let mut ok = 0;
            let mut ultimo = None;
            for (rotulo, r) in rs {
                match r {
                    Resultado::Lancada { job, .. } => {
                        ok += 1;
                        ultimo = Some(job);
                    }
                    Resultado::Recusada { erro, .. } => casca::avisar(
                        Aviso::new(Tom::Ruim, format!("{rotulo}: não foi possível iniciar"))
                            .detalhe(erro),
                        cx,
                    ),
                    Resultado::Indisponivel => casca::avisar(
                        Aviso::new(Tom::Ruim, format!("{rotulo}: não foi possível iniciar"))
                            .detalhe(acoes::INDISPONIVEL),
                        cx,
                    ),
                    Resultado::Falhou(e) => casca::avisar(
                        Aviso::new(Tom::Ruim, format!("{rotulo}: não foi possível iniciar"))
                            .detalhe(e),
                        cx,
                    ),
                }
            }
            depois(v, ok, ultimo, cx);
        },
    );
}
