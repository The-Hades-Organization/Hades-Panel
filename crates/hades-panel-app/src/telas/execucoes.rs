//! Tela Execuções (`kit/panel/ui/pages/jobs.tsx`): o histórico das ações disparadas pelo painel à esquerda e, à
//! direita, a escolhida com o comando, a linha de estado, Interromper e o log ao vivo (`JobAoVivo`). Janela estreita
//! (abaixo de 1024 px, `useWide(1024)`) não tem a coluna do log: a execução abre na folha de job da casca.

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};
use hades_core::Env;
use hades_panel_core::jobs;
use hades_panel_core::vivo::Sistema;
use hades_ui::components::{
    Button, ButtonKind, ButtonSize, Card, EmptyState, Page, PageHeader, StatusBadge,
};
use hades_ui::tokens::{FONT_MONO, size};
use hades_ui::{IconName, palette};

use super::{panel_env, recarga_periodica, tone};
use crate::casca;
use crate::job_ao_vivo::JobAoVivo;
use crate::jobs_vm::{self, JobVm};
use crate::tours::{self, Ancorar, ancora};
use crate::vm::Tarefa;

const TITULO: &str = "Execuções";
const DESCRICAO: &str = "Ações disparadas pelo painel, com o log de cada uma";
/// Largura da janela a partir da qual a página mostra o log ao lado (`useWide(1024)`).
const LARGA: f32 = 1024.0;

struct Lista {
    jobs: Vec<JobVm>,
    agora_s: f64,
    unidade: String,
}

pub struct ExecucoesView {
    env: Env,
    dados: Option<Result<Lista, String>>,
    tarefa: Tarefa,
    /// A execução escolhida; sem escolha vale a mais nova.
    escolhida: Option<String>,
    log: Option<Entity<JobAoVivo>>,
}

impl ExecucoesView {
    pub fn new(env: Env, cx: &mut Context<Self>) -> Self {
        let mut v = Self {
            env,
            dados: None,
            tarefa: Tarefa::default(),
            escolhida: None,
            log: None,
        };
        v.recarregar(cx);
        recarga_periodica(cx, Self::recarregar);
        v
    }

    fn recarregar(&mut self, cx: &mut Context<Self>) {
        let Some(g) = self.tarefa.iniciar() else {
            return;
        };
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    panel_env(env).map(|e| Lista {
                        jobs: jobs::listar(&e, &Sistema, jobs::LISTA_PADRAO)
                            .iter()
                            .map(JobVm::de)
                            .collect(),
                        agora_s: e.now_ms().map_or(0.0, |ms| ms as f64 / 1000.0),
                        unidade: jobs::unidade(&e),
                    })
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.tarefa.concluir(g) {
                    v.dados = Some(r);
                    v.acompanhar(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn atual(&self) -> Option<&JobVm> {
        let Some(Ok(l)) = &self.dados else {
            return None;
        };
        self.escolhida
            .as_ref()
            .and_then(|id| l.jobs.iter().find(|j| &j.id == id))
            .or_else(|| l.jobs.first())
    }

    /// Mantém o `JobAoVivo` da coluna do log no job escolhido.
    fn acompanhar(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.atual().map(|j| j.id.clone()) else {
            self.log = None;
            return;
        };
        if self.log.as_ref().is_some_and(|l| l.read(cx).id == id) {
            return;
        }
        let env = self.env.clone();
        self.log = Some(cx.new(|cx| JobAoVivo::new(env, id, cx)));
    }

    fn escolher(&mut self, id: String, larga: bool, cx: &mut Context<Self>) {
        if !larga {
            casca::abrir_job(id, cx);
            return;
        }
        self.escolhida = Some(id);
        self.acompanhar(cx);
        cx.notify();
    }

    fn historico(&self, l: &Lista, larga: bool, cx: &mut Context<Self>) -> Card {
        let p = palette(cx);
        let atual = self.atual().map(|j| j.id.clone());
        let linhas = l.jobs.iter().enumerate().map(|(i, j)| {
            let ent = cx.entity();
            let id = j.id.clone();
            let ativa = larga && atual.as_deref() == Some(j.id.as_str());
            div()
                .id(("execucao", i))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .px(px(8.0))
                .py(px(8.0))
                .border_b_1()
                .border_color(p.border)
                .cursor_pointer()
                .when(ativa, |s| s.bg(p.accent))
                .hover(|s| s.bg(p.hover))
                .on_click(move |_, _, cx| {
                    let id = id.clone();
                    ent.update(cx, |v, cx| v.escolher(id, larga, cx));
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(SharedString::from(j.titulo.clone())),
                        )
                        .child(StatusBadge::new(
                            SharedString::from(j.selo()),
                            tone(j.tom()),
                        )),
                )
                .child(
                    div()
                        .text_size(px(size::META))
                        .text_color(p.muted_fg)
                        .child(SharedString::from(j.duracao(l.agora_s))),
                )
        });
        Card::new()
            .title("Histórico")
            .meta(l.jobs.len().to_string())
            .child(div().flex().flex_col().children(linhas))
    }

    fn escolhida(&self, j: &JobVm, agora_s: f64, cx: &mut Context<Self>) -> Card {
        let p = palette(cx);
        let mut topo = div().flex().items_start().gap(px(12.0)).child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(size::SECTION))
                        .truncate()
                        .text_color(if j.state == "falhou" { p.bad } else { p.fg })
                        .child(SharedString::from(j.titulo.clone())),
                )
                .child(
                    div()
                        .font_family(FONT_MONO)
                        .text_size(px(size::META))
                        .text_color(p.muted_fg)
                        .truncate()
                        .child(SharedString::from(j.comando.clone())),
                ),
        );
        if j.rodando() {
            let (id, titulo) = (j.id.clone(), j.titulo.clone());
            topo = topo.child(ancora(
                "jobs-interromper",
                Button::new("execucao-parar", "Interromper")
                    .kind(ButtonKind::GhostDestructive)
                    .size(ButtonSize::Xs)
                    .icon(IconName::CircleStop)
                    .on_click(move |_, _, cx| casca::parar_job(id.clone(), titulo.clone(), cx)),
            ));
        }
        // o "Abrir terminal" do web: shell na pasta da execução, na mesa da página Herdr
        if let Some(pasta) = j
            .cwd
            .clone()
            .filter(|c| c.starts_with('/') && std::path::Path::new(c).is_dir())
        {
            topo = topo.child(ancora(
                "jobs-terminal",
                Button::new("execucao-terminal", "Abrir terminal")
                    .kind(ButtonKind::Ghost)
                    .size(ButtonSize::Xs)
                    .icon(IconName::SquareTerminal)
                    .on_click(move |_, _, cx| {
                        casca::ir(
                            "herdr",
                            Some(format!("{}{pasta}", super::herdr::SHELL_EM)),
                            cx,
                        )
                    }),
            ));
        }
        let id = j.id.clone();
        topo = topo.child(
            Button::new("execucao-folha", "Abrir na folha")
                .kind(ButtonKind::Ghost)
                .size(ButtonSize::Xs)
                .on_click(move |_, _, cx| casca::abrir_job(id.clone(), cx)),
        );
        Card::new().child(
            div().flex().flex_col().gap(px(8.0)).child(topo).child(
                div()
                    .ancora_tour("jobs-fio")
                    .text_size(px(size::BODY))
                    .text_color(p.muted_fg)
                    .child(SharedString::from(j.linha(agora_s))),
            ),
        )
    }
}

impl Render for ExecucoesView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let larga = f32::from(window.viewport_size().width) >= LARGA;
        let header = PageHeader::new(TITULO)
            .description(DESCRICAO)
            .action(tours::botao("jobs", cx));
        let corpo: Vec<AnyElement> = match &self.dados {
            None => vec![EmptyState::new("Lendo…").into_any_element()],
            Some(Err(e)) => vec![
                EmptyState::new("Sem dados do Hades")
                    .hint(e.clone())
                    .into_any_element(),
            ],
            Some(Ok(l)) if l.jobs.is_empty() => vec![
                EmptyState::new("Nenhuma execução ainda")
                    .hint("As ações do ciclo (subir, atualizar, build, diagnóstico) disparadas no painel aparecem aqui, com o log ao vivo.")
                    .into_any_element(),
            ],
            Some(Ok(l)) => {
                let resumo = jobs_vm::resumo(&l.jobs, l.agora_s, &l.unidade);
                let historico = self.historico(l, larga, cx);
                let mut direita = div().flex().flex_col().gap(px(16.0)).flex_1().min_w_0();
                if let Some(j) = self.atual().cloned() {
                    direita = direita.child(ancora("jobs-execucao", self.escolhida(&j, l.agora_s, cx)));
                }
                if larga && let Some(log) = &self.log {
                    direita = direita.child(
                        div()
                            .ancora_tour("jobs-log")
                            .h(px(520.0))
                            .flex()
                            .child(log.clone()),
                    );
                }
                vec![
                    div()
                        .ancora_tour("jobs-estado")
                        .text_size(px(size::META))
                        .text_color(p.muted_fg)
                        .child(SharedString::from(resumo))
                        .into_any_element(),
                    div()
                        .flex()
                        .items_start()
                        .gap(px(24.0))
                        .child(
                            div()
                                .ancora_tour("jobs-historico")
                                .w(px(320.0))
                                .flex_none()
                                .child(historico),
                        )
                        .child(direita)
                        .into_any_element(),
                ]
            }
        };
        div().relative().flex_1().min_w_0().flex().child(
            Page::new("execucoes")
                .header(ancora("tour-jobs", header))
                .children(corpo),
        )
    }
}
