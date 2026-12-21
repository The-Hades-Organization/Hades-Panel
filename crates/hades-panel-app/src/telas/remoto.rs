//! Tela Acesso remoto (`kit/panel/ui/pages/remote.tsx` e `widget-apk.tsx`): o túnel do painel (publicar, reler a URL,
//! parar), a chave de acesso (mostrar, copiar, trocar), o token do widget (gerar, mostrado uma vez, revogar), o túnel
//! do widget e o APK (gerar, salvar). Túnel, chave e APK passam pelas ações `panel-tunnel` e `widget-apk`; o token é
//! escrito aqui mesmo (`remoto::widget_token`), como a rota `/api/widget/token` do web.

use super::acoes_ui;
use super::remoto_vm::{self, Apk, Remoto};
use super::{panel_env, recarga_periodica, tone};
use crate::acoes::Pedido;
use crate::casca;
use crate::casca_vm::Aviso;
use crate::confirmacao::Confirmacao;
use crate::tours::{self, Ancorar, ancora};
use crate::vm::{Tarefa, Tom};
use gpui::{
    AnyElement, ClipboardItem, Context, IntoElement, ParentElement, Render, SharedString, Styled,
    Window, div, px,
};
use hades_core::Env;
use hades_panel_core::remoto;
use hades_panel_core::vivo::Sistema;
use hades_ui::components::{
    Button, ButtonKind, ButtonSize, Card, CopyButton, EmptyState, Page, PageHeader, StatusBadge,
};
use hades_ui::tokens::{FONT_MONO, size};
use hades_ui::{IconName, palette};

const DESCRICAO: &str =
    "Abrir o painel fora da máquina pelo túnel, com a conta do GitHub e a chave de acesso";

/// Quem entra pelo túnel do painel (`TRAVAS`).
const TRAVAS: [(&str, &str); 3] = [
    ("Conta do GitHub", "só a conta dona do túnel passa."),
    (
        "Chave de acesso",
        "pedida mesmo logado; vale 30 dias neste navegador, depois pede de novo. Oito erros em 10 min bloqueiam novas tentativas por um tempo.",
    ),
    ("Só daqui", "túnel e chave só se mudam no painel local."),
];

struct Leitura {
    remoto: Remoto,
    apk: Apk,
}

fn agora_s() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or_default()
}

fn ler(env: Env) -> Result<Leitura, String> {
    let e = panel_env(env)?;
    let d = remoto::painel(&e, &Sistema);
    let r = Remoto::de(&d, &remoto::utc_iso(agora_s()));
    Ok(Leitura {
        apk: Apk::de(&remoto::apk_info(&e), r.gerando_apk),
        remoto: r,
    })
}

pub struct RemotoView {
    env: Env,
    dados: Option<Result<Leitura, String>>,
    tarefa: Tarefa,
    mostrar_chave: bool,
    /// O token recém-criado: só existe aqui, o arquivo guarda o hash.
    novo_token: Option<String>,
}

impl RemotoView {
    pub fn new(env: Env, cx: &mut Context<Self>) -> Self {
        let mut v = Self {
            env,
            dados: None,
            tarefa: Tarefa::default(),
            mostrar_chave: false,
            novo_token: None,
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
                .spawn(async move { ler(env) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.tarefa.concluir(g) {
                    v.dados = Some(r);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Roda uma ação do painel e relê ao terminar.
    fn acao(&mut self, p: Pedido, cx: &mut Context<Self>) {
        let ent = cx.entity().downgrade();
        casca::lancar_com(p, cx, move |_, cx| {
            let _ = ent.update(cx, |v, cx| v.recarregar(cx));
        });
        self.recarregar(cx);
    }

    fn token(&mut self, op: &'static str, cx: &mut Context<Self>) {
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    let e = panel_env(env)?;
                    remoto::widget_token(&e, op, agora_s()).map_err(|e| e.message)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                match r {
                    Ok(x) => {
                        v.novo_token = x["token"].as_str().map(str::to_owned);
                    }
                    Err(e) => casca::avisar(
                        Aviso::new(
                            Tom::Ruim,
                            if op == "create" {
                                "Gerar token: não deu"
                            } else {
                                "Revogar: não deu"
                            },
                        )
                        .detalhe(e),
                        cx,
                    ),
                }
                v.recarregar(cx);
            });
        })
        .detach();
    }

    fn gerar_token(&mut self, existe: bool, cx: &mut Context<Self>) {
        if !existe {
            self.token("create", cx);
            return;
        }
        let ent = cx.entity().downgrade();
        casca::confirmar(
            Confirmacao::new("Gerar outro token?")
                .detalhe("O token atual deixa de valer na hora; o widget precisa do novo.")
                .rotulo("Gerar")
                .perigo(),
            move |_, cx| {
                let _ = ent.update(cx, |v, cx| v.token("create", cx));
            },
            cx,
        );
    }

    fn revogar_token(&mut self, cx: &mut Context<Self>) {
        let ent = cx.entity().downgrade();
        casca::confirmar(
            Confirmacao::new("Revogar o token do widget?")
                .detalhe("O widget para de atualizar e GET /api/widget passa a responder 404.")
                .rotulo("Revogar")
                .perigo(),
            move |_, cx| {
                let _ = ent.update(cx, |v, cx| v.token("revoke", cx));
            },
            cx,
        );
    }

    /// "Baixar APK": o painel nativo salva uma cópia onde você escolher.
    fn salvar_apk(&mut self, origem: String, cx: &mut Context<Self>) {
        let env = self.env.clone();
        cx.spawn(async move |_, cx| {
            let nome = cx
                .background_executor()
                .spawn(async move {
                    panel_env(env)
                        .map(|e| remoto::nome_download(&remoto::apk_info(&e)))
                        .unwrap_or_else(|_| "hades-widget.apk".into())
                })
                .await;
            let pasta = dirs_download();
            let rx = cx.update(|cx| cx.prompt_for_new_path(&pasta, Some(&nome)));
            let Ok(Ok(Some(destino))) = rx.await else {
                return;
            };
            let d = destino.clone();
            let r = cx
                .background_executor()
                .spawn(async move { std::fs::copy(&origem, &d) })
                .await;
            cx.update(|cx| match r {
                Ok(_) => casca::avisar(
                    Aviso::new(Tom::Ok, "APK salvo").detalhe(destino.display().to_string()),
                    cx,
                ),
                Err(e) => casca::avisar(
                    Aviso::new(Tom::Ruim, "Não foi possível salvar o APK").detalhe(e.to_string()),
                    cx,
                ),
            });
        })
        .detach();
    }

    fn tunel(&self, r: &Remoto, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let t = &r.tunel;
        let mut card = Card::new()
            .title("Túnel do painel")
            .action(StatusBadge::new(t.estado.1, tone(t.estado.0)))
            .child(
                div()
                    .text_color(p.muted_fg)
                    .child("Abre o painel fora da máquina por um devtunnel próprio, que vence 30 dias depois de criado."),
            );
        if let Some(url) = &t.url {
            card = card
                .child(ancora("remote-url", valor("rm-url", url, "Copiar URL", cx)))
                .child(acoes_ui::meta(&p, t.dica));
        }
        let mut acoes = div()
            .flex()
            .flex_wrap()
            .gap(px(8.0))
            .ancora_tour("remote-acoes");
        if t.ativo {
            let ent = cx.entity();
            let mut reler = Button::new("rm-reler", "Reler URL")
                .icon(IconName::RefreshCw)
                .kind(ButtonKind::Secondary);
            let ent2 = cx.entity();
            let mut parar = Button::new("rm-parar", "Parar")
                .icon(IconName::CircleStop)
                .kind(ButtonKind::GhostDestructive);
            if t.mexendo {
                reler = reler.disabled("Mexendo no túnel");
                parar = parar.disabled("Mexendo no túnel");
            } else {
                reler = reler.on_click(move |_, _, cx| {
                    ent.update(cx, |v, cx| {
                        v.acao(Pedido::new("panel-tunnel").op("url"), cx)
                    })
                });
                parar = parar.on_click(move |_, _, cx| {
                    ent2.update(cx, |v, cx| {
                        v.acao(
                            Pedido::new("panel-tunnel").op("stop").confirmar(
                                Confirmacao::new("Parar o túnel do painel?")
                                    .detalhe("O painel deixa de abrir fora da máquina. URL e chave voltam ao publicar de novo.")
                                    .rotulo("Parar")
                                    .perigo(),
                            ),
                            cx,
                        )
                    })
                });
            }
            acoes = acoes.child(reler).child(parar);
        } else {
            let ent = cx.entity();
            let texto = t.publicar.clone();
            acoes = acoes.child(
                Button::new("rm-publicar", t.rotulo_publicar)
                    .primary()
                    .icon(IconName::Earth)
                    .loading(t.mexendo)
                    .on_click(move |_, _, cx| {
                        let texto = texto.clone();
                        ent.update(cx, |v, cx| {
                            v.acao(
                                Pedido::new("panel-tunnel").op("start").confirmar(
                                    Confirmacao::new("Publicar o painel?")
                                        .detalhe(texto)
                                        .rotulo("Publicar"),
                                ),
                                cx,
                            )
                        })
                    }),
            );
        }
        let travas = div()
            .ancora_tour("remote-travas")
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(p.border)
            .children(TRAVAS.iter().map(|(k, v)| {
                div()
                    .flex()
                    .gap(px(12.0))
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        div()
                            .w(px(136.0))
                            .flex_none()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(*k),
                    )
                    .child(div().flex_1().min_w_0().text_color(p.muted_fg).child(*v))
            }));
        card.child(acoes).child(travas).into_any_element()
    }

    fn chave(&self, r: &Remoto, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let mut card = Card::new()
            .title("Chave de acesso")
            .action(StatusBadge::new(
                if r.chave.is_some() {
                    "criada"
                } else {
                    "sem chave"
                },
                tone(if r.chave.is_some() {
                    Tom::Ok
                } else {
                    Tom::Parado
                }),
            ))
            .child(
                div()
                    .text_color(p.muted_fg)
                    .child("Cole no navegador remoto. Trocar a chave derruba as sessões remotas."),
            );
        let Some(k) = &r.chave else {
            return card
                .child(EmptyState::new("Sem chave ainda.").hint("Nasce ao publicar o painel."))
                .into_any_element();
        };
        let mostrar = self.mostrar_chave;
        let ent = cx.entity();
        let texto = if mostrar { k.clone() } else { "•".repeat(24) };
        card = card.child(
            div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .pl(px(12.0))
                .pr(px(4.0))
                .py(px(4.0))
                .bg(p.popover)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(FONT_MONO)
                        .child(texto),
                )
                .child(
                    Button::new(
                        "rm-olho",
                        if mostrar {
                            "Esconder a chave"
                        } else {
                            "Mostrar a chave"
                        },
                    )
                    .kind(ButtonKind::Ghost)
                    .size(ButtonSize::Icon)
                    .icon(if mostrar {
                        IconName::EyeOff
                    } else {
                        IconName::Eye
                    })
                    .on_click(move |_, _, cx| {
                        ent.update(cx, |v, cx| {
                            v.mostrar_chave = !v.mostrar_chave;
                            cx.notify();
                        })
                    }),
                )
                .child(
                    CopyButton::new("rm-copiar-chave", SharedString::from(k.clone())).icon_only(),
                ),
        );
        let ent = cx.entity();
        card.child(
            div().child(
                Button::new("rm-trocar", "Trocar chave")
                    .kind(ButtonKind::Secondary)
                    .icon(IconName::KeySquare)
                    .on_click(move |_, _, cx| {
                        ent.update(cx, |v, cx| {
                            v.acao(
                                Pedido::new("panel-tunnel").op("rotate").confirmar(
                                    Confirmacao::new("Trocar a chave de acesso?")
                                        .detalhe("Quem está no painel remoto precisa entrar de novo com a chave nova.")
                                        .rotulo("Trocar")
                                        .perigo(),
                                ),
                                cx,
                            )
                        })
                    }),
            ),
        )
        .into_any_element()
    }

    fn widget(&self, l: &Leitura, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let r = &l.remoto;
        // token
        let mut token = secao("Token do widget", Some((
            if r.token_ativo { "ativo" } else { "sem token" },
            if r.token_ativo { Tom::Ok } else { Tom::Parado },
        )))
        .ancora_tour("remote-token")
        .child(
            div()
                .text_color(p.muted_fg)
                .child("Só lê GET /api/widget: agentes, perguntas e eventos recentes. Aparece uma vez, ao gerar."),
        );
        if let Some(t) = &self.novo_token {
            token = token.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .p(px(12.0))
                    .bg(p.popover)
                    .border_l_2()
                    .border_color(p.warn)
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
                                    .font_family(FONT_MONO)
                                    .child(t.clone()),
                            )
                            .child(
                                CopyButton::new("rm-copiar-token", SharedString::from(t.clone()))
                                    .label("Copiar token"),
                            ),
                    )
                    .child(acoes_ui::meta(&p, "Copie agora: não aparece de novo.")),
            );
        } else if let Some(c) = &r.token_criado {
            token = token.child(div().child(c.clone()));
        }
        let ent = cx.entity();
        let existe = r.token_ativo;
        let mut botoes = div().flex().flex_wrap().gap(px(8.0)).child(
            Button::new(
                "rm-token",
                if existe {
                    "Gerar outro token"
                } else {
                    "Gerar token"
                },
            )
            .kind(ButtonKind::Secondary)
            .icon(IconName::KeySquare)
            .on_click(move |_, _, cx| ent.update(cx, |v, cx| v.gerar_token(existe, cx))),
        );
        if existe {
            let ent = cx.entity();
            botoes = botoes.child(
                Button::new("rm-revogar", "Revogar")
                    .kind(ButtonKind::GhostDestructive)
                    .icon(IconName::Ban)
                    .on_click(move |_, _, cx| ent.update(cx, |v, cx| v.revogar_token(cx))),
            );
        }
        token = token.child(botoes);
        // túnel do widget
        let w = &r.widget;
        let mut tunel = secao("Túnel do widget", Some((w.estado.1, w.estado.0)))
            .ancora_tour("remote-widget-tunel");
        tunel = match &w.url {
            Some(u) => tunel.child(valor("rm-widget-url", u, "Copiar URL do widget", cx)),
            None => tunel.child(div().text_color(p.muted_fg).child(
                "Sem URL. No terminal: tunnel.sh widget-create, depois tunnel.sh widget-publish-cmds.",
            )),
        };
        tunel = tunel.child(acoes_ui::meta(&p, w.nota.clone()));
        // APK
        let a = &l.apk;
        let mut apk = secao("App do widget", Some((a.estado.1, a.estado.0)))
            .ancora_tour("remote-apk")
            .child(
                div()
                    .text_color(p.muted_fg)
                    .child("Widget Android: baixe e instale direto no celular."),
            );
        if a.existe {
            let mut dl = div().flex().flex_col().gap(px(4.0));
            for (k, v) in &a.linhas {
                dl = dl.child(linha_meta(&p, k, div().child(v.clone())));
            }
            if let Some(sha) = &a.sha {
                dl = dl.child(linha_meta(&p, "SHA-256", hash("rm-sha", sha)));
            }
            if let Some(c) = &a.certificado {
                dl = dl.child(linha_meta(&p, "Certificado", hash("rm-cert", c)));
            }
            apk = apk.child(dl);
        } else {
            apk = apk.child(
                div().child("Ainda não há APK neste ambiente.").child(
                    div()
                        .text_color(p.muted_fg)
                        .child("Gerar precisa de Docker e leva alguns minutos."),
                ),
            );
        }
        if let Some(d) = &a.desatualizado {
            apk = apk.child(div().text_color(p.warn).child(d.clone()));
        }
        let mut botoes = div().flex().flex_wrap().gap(px(8.0));
        if a.existe {
            let ent = cx.entity();
            let origem = a.caminho.clone();
            let caminho = a.caminho.clone();
            botoes = botoes
                .child(
                    Button::new("rm-baixar", "Salvar APK")
                        .primary()
                        .icon(IconName::Download)
                        .on_click(move |_, _, cx| {
                            let o = origem.clone();
                            ent.update(cx, |v, cx| v.salvar_apk(o, cx))
                        }),
                )
                .child(
                    Button::new("rm-caminho", "Copiar caminho")
                        .kind(ButtonKind::Ghost)
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(caminho.clone()))
                        }),
                );
        }
        let ent = cx.entity();
        let mut gerar = Button::new("rm-gerar-apk", a.botao)
            .kind(ButtonKind::Secondary)
            .icon(IconName::Hammer)
            .loading(r.gerando_apk);
        if !r.gerando_apk {
            gerar = gerar.on_click(move |_, _, cx| {
                ent.update(cx, |v, cx| v.acao(Pedido::new("widget-apk"), cx))
            });
        }
        apk = apk.child(botoes.child(gerar)).child(acoes_ui::meta(
            &p,
            "Instalar: permita instalar apps desconhecidos para o app que abre o arquivo e abra o APK. Instala por cima do anterior, mantendo a configuração do widget.",
        ));
        ancora(
            "remote-widget",
            Card::new()
                .title("Widget Android")
                .meta("o celular lê sem abrir o painel")
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_start()
                        .gap(px(24.0))
                        .pt(px(12.0))
                        .border_t_1()
                        .border_color(p.border)
                        .child(token)
                        .child(tunel)
                        .child(apk),
                ),
        )
        .into_any_element()
    }
}

/// Pasta sugerida para salvar o APK: Downloads, senão a home.
fn dirs_download() -> std::path::PathBuf {
    let home = std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "/".into());
    let d = home.join("Downloads");
    if d.is_dir() { d } else { home }
}

/// Uma das três colunas do Widget Android, com o selo do estado.
fn secao(titulo: &'static str, estado: Option<(&'static str, Tom)>) -> gpui::Div {
    let mut cab = div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(div().text_size(px(size::SECTION)).child(titulo));
    if let Some((t, tom)) = estado {
        cab = cab.child(StatusBadge::new(t, tone(tom)));
    }
    div()
        .flex_1()
        .min_w(px(260.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(cab)
}

fn linha_meta(p: &hades_ui::Palette, k: &str, v: impl IntoElement) -> gpui::Div {
    div()
        .flex()
        .gap(px(16.0))
        .child(
            div()
                .w(px(96.0))
                .flex_none()
                .text_color(p.muted_fg)
                .child(k.to_owned()),
        )
        .child(div().flex_1().min_w_0().child(v))
}

fn hash(id: &'static str, sha: &str) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(4.0))
        .child(div().font_family(FONT_MONO).child(remoto_vm::curto(sha)))
        .child(CopyButton::new(id, SharedString::from(sha.to_owned())).icon_only())
}

/// `Valor`: texto mono numa linha com o botão de copiar à direita.
fn valor(
    id: &'static str,
    texto: &str,
    rotulo: &'static str,
    cx: &Context<RemotoView>,
) -> gpui::Div {
    let p = palette(cx);
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .pl(px(12.0))
        .pr(px(4.0))
        .min_h(px(32.0))
        .bg(p.popover)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_family(FONT_MONO)
                .text_size(px(size::META))
                .child(texto.to_owned()),
        )
        .child(CopyButton::new(id, SharedString::from(texto.to_owned())).label(rotulo))
}

impl Render for RemotoView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let header = ancora(
            "tour-remote",
            PageHeader::new("Acesso remoto")
                .description(DESCRICAO)
                .action(tours::botao("remote", cx)),
        );
        let corpo: Vec<AnyElement> = match &self.dados {
            None => vec![EmptyState::new("Lendo o acesso remoto…").into_any_element()],
            Some(Err(e)) => vec![
                EmptyState::new("Sem dados do Hades")
                    .hint(e.clone())
                    .into_any_element(),
            ],
            Some(Ok(l)) if l.remoto.remoto => vec![
                EmptyState::new("Você está no acesso remoto.")
                    .hint("Túnel e chave só se controlam pelo painel local.")
                    .into_any_element(),
            ],
            Some(Ok(l)) => {
                let resto: Vec<String> = l.remoto.resto.iter().map(|x| (*x).to_owned()).collect();
                let r = l.remoto.clone();
                vec![
                    ancora(
                        "remote-estado",
                        super::ui::linha_de_estado(&p, l.remoto.principal, &resto),
                    )
                    .into_any_element(),
                    div()
                        .flex()
                        .flex_wrap()
                        .items_start()
                        .gap(px(24.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(420.0))
                                .ancora_tour("remote-tunel")
                                .child(self.tunel(&r, cx)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(340.0))
                                .ancora_tour("remote-chave")
                                .child(self.chave(&r, cx)),
                        )
                        .into_any_element(),
                ]
            }
        };
        let mut pagina = Page::new("remote").header(header).children(corpo);
        if let Some(Ok(l)) = &self.dados
            && !l.remoto.remoto
        {
            let w = self.widget(l, cx);
            pagina = pagina.child(w);
        }
        pagina
    }
}
