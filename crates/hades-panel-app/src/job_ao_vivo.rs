//! Um job do painel acompanhado ao vivo (`Terminal` de `kit/panel/ui/app.tsx:1528-1570`): o estado do job e o log lido
//! aos pedaços pelo offset (`GET /api/log?src=job:<id>&offset=`), de 1 em 1 s enquanto roda e de 4 em 4 s depois.
//! A mesma entidade serve à folha de job da casca e à coluna do log da página Execuções; a releitura para quando a
//! entidade cai.

use gpui::{
    AnyElement, Context, IntoElement, ParentElement, Render, SharedString, Styled, Window, div, px,
};
use hades_core::Env;
use hades_panel_core::vivo::Sistema;
use hades_panel_core::{jobs, logs};
use hades_ui::components::{CopyButton, Dot, LogBuffer, LogView};
use hades_ui::tokens::{FONT_MONO, size};
use hades_ui::{Tone, palette};

use crate::jobs_vm::{JobVm, intervalo};
use crate::telas::panel_env;

pub struct JobAoVivo {
    env: Env,
    pub id: String,
    job: Option<JobVm>,
    log: LogBuffer,
    seguir: bool,
    erro: Option<String>,
    agora_s: f64,
}

struct Leitura {
    job: Option<JobVm>,
    texto: String,
    offset: u64,
    agora_s: f64,
}

fn ler(env: Env, id: &str, offset: u64) -> Result<Leitura, String> {
    let e = panel_env(env)?;
    let job = jobs::job(&e, &Sistema, id).map(|v| JobVm::de(&v));
    let v = logs::read_log(
        &e,
        &format!("job:{id}"),
        "200",
        Some(&offset.to_string()),
        &[],
    )
    .map_err(|e| e.message)?;
    Ok(Leitura {
        job,
        texto: v["text"].as_str().unwrap_or_default().to_owned(),
        offset: v["offset"].as_u64().unwrap_or(0),
        agora_s: e.now_ms().map_or(0.0, |ms| ms as f64 / 1000.0),
    })
}

impl JobAoVivo {
    /// Começa a ler o job `id`; `seguir` começa ligado, como na folha.
    pub fn new(env: Env, id: impl Into<String>, cx: &mut Context<Self>) -> Self {
        let v = Self {
            env,
            id: id.into(),
            job: None,
            log: LogBuffer::default(),
            seguir: true,
            erro: None,
            agora_s: 0.0,
        };
        Self::acompanhar(cx);
        v
    }

    fn acompanhar(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                let Ok((env, id, offset)) =
                    this.update(cx, |v, _| (v.env.clone(), v.id.clone(), v.log.offset))
                else {
                    break;
                };
                let r = cx
                    .background_executor()
                    .spawn(async move { ler(env, &id, offset) })
                    .await;
                let Ok(rodando) = this.update(cx, |v, cx| {
                    match r {
                        Ok(l) => {
                            v.log.apply(&l.texto, l.offset);
                            if l.job.is_some() {
                                v.job = l.job;
                            }
                            v.agora_s = l.agora_s;
                            v.erro = None;
                        }
                        Err(e) => v.erro = Some(e),
                    }
                    cx.notify();
                    v.job.as_ref().is_none_or(JobVm::rodando)
                }) else {
                    break;
                };
                cx.background_executor().timer(intervalo(rodando)).await;
            }
        })
        .detach();
    }

    /// O job, depois da primeira leitura.
    pub fn job(&self) -> Option<&JobVm> {
        self.job.as_ref()
    }

    pub fn texto(&self) -> &str {
        &self.log.text
    }

    /// Segundos do relógio do painel na última leitura (`HADES_NOW` nos testes e capturas).
    pub fn agora_s(&self) -> f64 {
        self.agora_s
    }

    /// Título e linha de estado para quem mostra o job por fora (folha, página).
    pub fn titulo(&self) -> String {
        self.job
            .as_ref()
            .map(|j| j.titulo.clone())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "Execução".into())
    }

    pub fn meta(&self) -> String {
        self.job
            .as_ref()
            .map_or_else(|| self.id.clone(), |j| j.meta(self.agora_s))
    }
}

impl Render for JobAoVivo {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let rodando = self.job.as_ref().is_some_and(JobVm::rodando);
        let caminho = format!("logs/panel-jobs/{}.log", self.id);
        let mut topo = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .font_family(FONT_MONO)
            .text_size(px(size::META))
            .text_color(p.muted_fg);
        if rodando {
            topo = topo.child(Dot::new("job-rodando", Tone::Busy).pulse(true));
        }
        topo = topo.child(div().flex_1().min_w_0().truncate().child(caminho));
        if !self.log.text.is_empty() {
            topo = topo.child(
                CopyButton::new(
                    SharedString::from(format!("job-copiar-{}", self.id)),
                    SharedString::from(self.log.text.clone()),
                )
                .label("Copiar log")
                .icon_only(),
            );
        }
        let alvo = cx.entity();
        let log = LogView::new(
            SharedString::from(format!("job-log-{}", self.id)),
            SharedString::from(self.log.text.clone()),
        )
        .placeholder(if self.erro.is_some() {
            "sem log"
        } else {
            "carregando…"
        })
        .follow(self.seguir)
        .on_follow(move |seguir, _, cx| {
            alvo.update(cx, |v, cx| {
                v.seguir = seguir;
                cx.notify();
            });
        });
        let mut caixa = div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .size_full()
            .min_h_0()
            .child(topo);
        if let Some(e) = &self.erro {
            caixa = caixa.child(
                div()
                    .text_size(px(size::META))
                    .text_color(p.bad)
                    .child(SharedString::from(e.clone())),
            );
        }
        let corpo: AnyElement = div().flex_1().min_h_0().child(log).into_any_element();
        caixa.child(corpo)
    }
}
