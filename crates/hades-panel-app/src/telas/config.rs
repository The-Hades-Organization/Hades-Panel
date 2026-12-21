//! Tela Configurações (`kit/panel/ui/pages/config.tsx`): o catálogo em grupos, com a origem de cada valor
//! (ambiente, arquivo ou padrão), a busca e os filtros, exportar e importar `KEY=VALUE`, o cartão do que falta
//! aplicar depois de salvar, o padrão herdado do `settings.json` e as ferramentas do canal de notificação. Grava pelo
//! `config` do core, que segura o `flock` do `config.env`, depois de mostrar a prévia do `plan` num `Sheet`.

use std::collections::HashMap;

use gpui::{
    AnyElement, AppContext, ClipboardItem, Context, Entity, IntoElement, ParentElement,
    PathPromptOptions, Render, SharedString, Styled, Window, div, px,
};
use gpui_component::input::{InputEvent, InputState};
use hades_core::Env;
use hades_panel_core::{ambiente, config, gestao, remoto};
use hades_ui::components::{
    Button, ButtonKind, ButtonSize, Card, EmptyState, MarkdownView, Page, PageHeader, Select,
    SelectOption, SettingRow, SettingsBar, SettingsGroup, Sheet, Switch, TextField,
};
use hades_ui::tokens::{FONT_MONO, size};
use hades_ui::{IconName, palette};
use serde_json::Value;

use super::acoes_ui;
use super::config_vm::{
    self, Config, Controle, IMPORTAR_MAX, Item, Passo, Pendente, Previa, ligado, texto_plano,
};
use super::panel_env;
use crate::acoes::Pedido;
use crate::casca;
use crate::casca_vm::Aviso;
use crate::confirmacao::Confirmacao;
use crate::tours::{self, Ancorar, ancora};
use crate::vm::{Tarefa, Tom, plural};

const DESCRICAO: &str = "Memória, builds, subida, plantão, túnel, painel e o que o projeto declara";

/// A prévia aberta: o plano lido do core e as mudanças que ele cobre.
struct Gravacao {
    mudancas: Vec<(String, String)>,
    previa: Option<Result<Previa, String>>,
    gravando: bool,
    /// Veio de um arquivo importado: as recusas são só aviso.
    importada: bool,
}

/// O "Exportar configurações": as opções e o texto gerado para elas.
struct Exportar {
    tudo: bool,
    identidade: bool,
    texto: Option<Result<String, String>>,
}

/// O canal do celular (`NotifyTools`).
struct Notificacao {
    assinatura: Result<String, &'static str>,
    qr: Option<Vec<Vec<bool>>>,
}

fn agora_s() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or_default()
}

pub struct ConfigView {
    env: Env,
    dados: Option<Result<Config, String>>,
    tarefa: Tarefa,
    /// Campos de texto e número, criados na render (precisam da janela) a cada leitura nova.
    campos: HashMap<String, Entity<InputState>>,
    /// Switch e Select editados e ainda não gravados.
    escolhas: HashMap<String, String>,
    gravacao: Option<Gravacao>,
    salvo: bool,
    erro: Option<String>,
    busca: Option<Entity<InputState>>,
    so_alterados: bool,
    so_falta: bool,
    /// Chaves gravadas nesta sessão (`fix`) e os modos que ainda pedem aplicar (`pending`).
    salvas: Vec<String>,
    aplicar: Vec<String>,
    exportar: Option<Exportar>,
    herdado: Option<String>,
    notificacao: Option<Notificacao>,
    /// `HADES_NOTIFY_EV_*` fixadas pelo ambiente do painel.
    fixadas: Vec<String>,
}

impl ConfigView {
    pub fn new(env: Env, cx: &mut Context<Self>) -> Self {
        let mut v = Self {
            env,
            dados: None,
            tarefa: Tarefa::default(),
            campos: HashMap::new(),
            escolhas: HashMap::new(),
            gravacao: None,
            salvo: false,
            erro: None,
            busca: None,
            so_alterados: false,
            so_falta: false,
            salvas: Vec::new(),
            aplicar: Vec::new(),
            exportar: None,
            herdado: None,
            notificacao: None,
            fixadas: Vec::new(),
        };
        v.recarregar(cx);
        v.ler_extras(cx);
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
                    let raw = env.clone();
                    let e = panel_env(env)?;
                    let estado = config::state_json(&e).map_err(|e| e.to_string())?;
                    Ok(Config::de(&estado, &|k| raw.get_raw(k).map(str::to_owned)))
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.tarefa.concluir(g) {
                    v.dados = Some(r.map(|mut c| {
                        c.fixar(&v.fixadas);
                        c
                    }));
                    v.campos.clear();
                    v.escolhas.clear();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// O padrão herdado e o estado do canal de notificação (o `notify.sh status` é lento: fica fora da recarga).
    fn ler_extras(&mut self, cx: &mut Context<Self>) {
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let (herdado, notify) = cx
                .background_executor()
                .spawn(async move {
                    let herdado = config_vm::herdado(&config::inherited_json(&env));
                    let notify = panel_env(env)
                        .ok()
                        .and_then(|e| ambiente::notify_status(&e).ok());
                    (herdado, notify)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.herdado = Some(herdado);
                let n = notify.unwrap_or(Value::Null);
                v.fixadas = gestao::eventos_fixados(&n);
                let assinatura = config_vm::assinatura(&n);
                let qr = assinatura.as_ref().ok().and_then(|s| gestao::qr(s).ok());
                v.notificacao = Some(Notificacao { assinatura, qr });
                if let Some(Ok(c)) = v.dados.as_mut() {
                    c.fixar(&v.fixadas);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn garantir_campos(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Ok(c)) = &self.dados else {
            return;
        };
        let faltam: Vec<(String, String)> = c
            .itens()
            .filter(|i| matches!(i.controle, Controle::Texto | Controle::Numero(..)))
            .filter(|i| !self.campos.contains_key(&i.chave))
            .map(|i| (i.chave.clone(), i.valor.clone()))
            .collect();
        for (chave, valor) in faltam {
            let campo = cx.new(|cx| InputState::new(window, cx).default_value(valor));
            cx.subscribe(&campo, |v: &mut Self, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    v.salvo = false;
                    cx.notify();
                }
            })
            .detach();
            self.campos.insert(chave, campo);
        }
        let busca = acoes_ui::campo(
            &mut self.busca,
            "Buscar por nome, chave ou descrição",
            window,
            cx,
        );
        // a busca pedida por outra tela (o "Configurar: <grupo>" dos Plugins)
        if let Some(b) = casca::tomar_busca("config", cx) {
            busca.update(cx, |s, cx| s.set_value(b, window, cx));
        }
    }

    fn editado(&self, i: &Item, cx: &gpui::App) -> Option<String> {
        match &i.controle {
            Controle::Texto | Controle::Numero(..) => self
                .campos
                .get(&i.chave)
                .map(|c| c.read(cx).value().to_string()),
            _ => self.escolhas.get(&i.chave).cloned(),
        }
    }

    fn pendentes(&self, cx: &gpui::App) -> Vec<(String, String)> {
        match &self.dados {
            Some(Ok(c)) => c.pendentes(&|i| self.editado(i, cx)),
            _ => Vec::new(),
        }
    }

    fn escolher(&mut self, chave: String, valor: String, cx: &mut Context<Self>) {
        self.escolhas.insert(chave, valor);
        self.salvo = false;
        cx.notify();
    }

    fn descartar(&mut self, cx: &mut Context<Self>) {
        self.campos.clear();
        self.escolhas.clear();
        cx.notify();
    }

    fn restaurar(&mut self, i: &Item, window: &mut Window, cx: &mut Context<Self>) {
        match self.campos.get(&i.chave) {
            Some(c) => c.update(cx, |s, cx| s.set_value(i.padrao.clone(), window, cx)),
            None => {
                self.escolhas.insert(i.chave.clone(), i.padrao.clone());
            }
        }
        cx.notify();
    }

    /// Lê a prévia do `plan` no fundo; nada é gravado ainda.
    fn previa(&mut self, cx: &mut Context<Self>) {
        let mudancas = self.pendentes(cx);
        if mudancas.is_empty() {
            return;
        }
        self.planejar(texto_plano(&mudancas), mudancas, false, cx);
    }

    fn planejar(
        &mut self,
        texto: String,
        mudancas: Vec<(String, String)>,
        importada: bool,
        cx: &mut Context<Self>,
    ) {
        self.gravacao = Some(Gravacao {
            mudancas,
            previa: None,
            gravando: false,
            importada,
        });
        cx.notify();
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    let e = panel_env(env)?;
                    config::plan(&config::store(&e), &texto, &[])
                        .map(|p| Previa::de(&p))
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if let Some(g) = v.gravacao.as_mut() {
                    if g.importada
                        && let Ok(p) = &r
                    {
                        g.mudancas = p.pares.clone();
                    }
                    g.previa = Some(r);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn gravar(&mut self, cx: &mut Context<Self>) {
        let Some(g) = self.gravacao.as_mut() else {
            return;
        };
        g.gravando = true;
        let importada = g.importada;
        let mudancas = g.mudancas.clone();
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let chaves: Vec<String> = mudancas.iter().map(|(k, _)| k.clone()).collect();
            let r = cx
                .background_executor()
                .spawn(async move {
                    let e = panel_env(env)?;
                    let pares: Vec<(&str, &str)> = mudancas
                        .iter()
                        .map(|(k, v)| (k.as_str(), v.as_str()))
                        .collect();
                    config::save_validated(&config::store(&e), &pares, &[])
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.gravacao = None;
                match r {
                    Ok(modos) => {
                        v.salvo = true;
                        v.erro = None;
                        for k in chaves {
                            if !v.salvas.contains(&k) {
                                v.salvas.push(k);
                            }
                        }
                        for m in &modos {
                            if !v.aplicar.contains(m) {
                                v.aplicar.push(m.clone());
                            }
                        }
                        casca::avisar(
                            Aviso::new(
                                Tom::Ok,
                                if importada {
                                    "Configurações importadas"
                                } else {
                                    "Configurações salvas"
                                },
                            )
                            .detalhe(config_vm::nota_aplicar(&modos)),
                            cx,
                        );
                        v.recarregar(cx);
                    }
                    Err(e) => v.erro = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------------ exportar e importar

    fn abrir_exportar(&mut self, cx: &mut Context<Self>) {
        self.exportar = Some(Exportar {
            tudo: false,
            identidade: false,
            texto: None,
        });
        self.gerar_export(cx);
    }

    fn gerar_export(&mut self, cx: &mut Context<Self>) {
        let Some(x) = self.exportar.as_mut() else {
            return;
        };
        x.texto = None;
        let opcoes = config::ExportOptions {
            all: x.tudo,
            identity: x.identidade,
        };
        let (tudo, identidade) = (x.tudo, x.identidade);
        cx.notify();
        let env = self.env.clone();
        cx.spawn(async move |this, cx| {
            let r = cx
                .background_executor()
                .spawn(async move {
                    let raw = env.clone();
                    let e = panel_env(env)?;
                    config::export_text(
                        &raw,
                        &config::store(&e),
                        opcoes,
                        (agora_s() * 1000.0) as i64,
                    )
                    .map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if let Some(x) = v.exportar.as_mut()
                    && x.tudo == tudo
                    && x.identidade == identidade
                {
                    x.texto = Some(r);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn salvar_export(&mut self, texto: String, cx: &mut Context<Self>) {
        let nome = config_vm::nome_export(&remoto::utc_iso(agora_s()));
        cx.spawn(async move |this, cx| {
            let pasta = std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| "/".into());
            let rx = cx.update(|cx| cx.prompt_for_new_path(&pasta, Some(&nome)));
            let Ok(Ok(Some(destino))) = rx.await else {
                return;
            };
            let d = destino.clone();
            let r = cx
                .background_executor()
                .spawn(async move { std::fs::write(&d, texto) })
                .await;
            let _ = this.update(cx, |v, cx| match r {
                Ok(()) => {
                    v.exportar = None;
                    casca::avisar(
                        Aviso::new(Tom::Ok, "Configurações exportadas")
                            .detalhe(destino.display().to_string()),
                        cx,
                    );
                    cx.notify();
                }
                Err(e) => casca::avisar(
                    Aviso::new(Tom::Ruim, "Não deu para exportar").detalhe(e.to_string()),
                    cx,
                ),
            });
        })
        .detach();
    }

    fn importar(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let rx = cx.update(|cx| {
                cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("Importar".into()),
                })
            });
            let Ok(Ok(Some(caminhos))) = rx.await else {
                return;
            };
            let Some(arquivo) = caminhos.into_iter().next() else {
                return;
            };
            let r = cx
                .background_executor()
                .spawn(async move {
                    let tam = std::fs::metadata(&arquivo)
                        .map_err(|e| e.to_string())?
                        .len();
                    if tam > IMPORTAR_MAX {
                        return Err("arquivo grande demais".to_owned());
                    }
                    std::fs::read_to_string(&arquivo).map_err(|e| e.to_string())
                })
                .await;
            let _ = this.update(cx, |v, cx| match r {
                Ok(texto) => v.planejar(texto, Vec::new(), true, cx),
                Err(e) => casca::avisar(
                    Aviso::new(Tom::Ruim, "Não deu para ler o arquivo").detalhe(e),
                    cx,
                ),
            });
        })
        .detach();
    }

    // ------------------------------------------------------------------ aplicar depois de salvar

    fn feito(&mut self, modo: &str, cx: &mut Context<Self>) {
        self.aplicar.retain(|m| m != modo);
        cx.notify();
    }

    fn aplicar_modo(&mut self, p: &Pendente, cx: &mut Context<Self>) {
        let porta = match &self.dados {
            Some(Ok(c)) => c
                .itens()
                .find(|i| i.chave == "HADES_PANEL_PORT")
                .map(|i| i.valor.clone())
                .unwrap_or_else(|| remoto::PORTA_PAINEL.into()),
            _ => remoto::PORTA_PAINEL.into(),
        };
        let pedido = match p.passo {
            Passo::ConfigApply(op) => Pedido::new("config-apply").op(op),
            Passo::Servicos => Pedido::new("svc")
                .op("restart")
                .lista("targets", Vec::<String>::new())
                .confirmar(
                    Confirmacao::new("Reiniciar os serviços habilitados?")
                        .detalhe("Todos ficam indisponíveis por alguns segundos.")
                        .rotulo("Reiniciar")
                        .perigo(),
                ),
            Passo::Painel => Pedido::new("panel").op("restart").confirmar(
                Confirmacao::new("Reiniciar o painel?")
                    .detalhe(format!(
                        "O painel volta em http://127.0.0.1:{porta}. Se a porta mudou, use o endereço novo."
                    ))
                    .rotulo("Reiniciar"),
            ),
            Passo::Watch => {
                self.feito(&p.modo, cx);
                return;
            }
            Passo::Outro => return,
        };
        let modo = p.modo.clone();
        let ent = cx.entity().downgrade();
        casca::lancar_com(pedido, cx, move |r, cx| {
            if matches!(r, Some(crate::acoes::Resultado::Lancada { .. })) {
                let _ = ent.update(cx, |v, cx| v.feito(&modo, cx));
            }
        });
    }

    fn cartao_aplicar(&self, c: &Config, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = palette(cx);
        let modos: Vec<&String> = self
            .aplicar
            .iter()
            .filter(|m| config_vm::aplicavel(m))
            .collect();
        if modos.is_empty() {
            return None;
        }
        let linhas = modos.into_iter().enumerate().map(|(n, m)| {
            let pend = Pendente::de(m, c, &self.salvas);
            let mut l = div()
                .flex()
                .items_center()
                .gap(px(12.0))
                .py(px(8.0))
                .border_b_1()
                .border_color(p.border)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().child(pend.texto.clone()))
                        .child(acoes_ui::meta(&p, pend.itens.clone())),
                );
            if let Some(rotulo) = pend.botao {
                let ent = cx.entity();
                let mut b = Button::new(("cfg-aplicar", n), rotulo).size(ButtonSize::Xs);
                b = match pend.passo {
                    Passo::Watch => b.kind(ButtonKind::Ghost),
                    Passo::ConfigApply("slice") => b.primary().icon(IconName::Zap),
                    Passo::Servicos | Passo::Painel => b.icon(IconName::RotateCw),
                    _ => b.icon(IconName::Zap),
                };
                l = l.child(b.on_click(move |_, _, cx| {
                    let pend = pend.clone();
                    ent.update(cx, |v, cx| v.aplicar_modo(&pend, cx))
                }));
            }
            l
        });
        Some(
            ancora(
                "config-aplicar",
                Card::new()
                    .title("Falta aplicar")
                    .meta("o valor está salvo; vale depois do passo abaixo")
                    .children(linhas),
            )
            .into_any_element(),
        )
    }

    // ------------------------------------------------------------------ linhas e grupos

    fn linha(&self, i: &Item, n: usize, cx: &mut Context<Self>) -> SettingRow {
        let rotulo = i.rotulo.clone();
        let atual = self.editado(i, cx).unwrap_or_else(|| i.valor.clone());
        let ent = cx.entity();
        let chave = i.chave.clone();
        let row = match &i.controle {
            Controle::Switch => SettingRow::switch(("cfg", n), rotulo, ligado(&atual)).on_change(
                move |on, _, cx| {
                    let v = if on { "1" } else { "0" }.to_owned();
                    let k = chave.clone();
                    ent.update(cx, |s, cx| s.escolher(k, v, cx));
                },
            ),
            Controle::Select(opcoes) => {
                let sel = Select::new(
                    ("cfg-sel", n),
                    opcoes
                        .iter()
                        .map(|o| SelectOption::new(o.clone(), o.clone())),
                )
                .value(atual.clone())
                .disabled(!i.editavel())
                .on_change(move |v, _, cx| {
                    let (k, v) = (chave.clone(), v.to_string());
                    ent.update(cx, |s, cx| s.escolher(k, v, cx));
                });
                SettingRow::select(("cfg", n), rotulo, sel)
            }
            Controle::Numero(min, max) => match self.campos.get(&i.chave) {
                Some(c) => SettingRow::number(("cfg", n), rotulo, c, *min, *max),
                None => SettingRow::switch(("cfg", n), rotulo, false).disabled(true),
            },
            Controle::Texto => match self.campos.get(&i.chave) {
                Some(c) => SettingRow::text(("cfg", n), rotulo, c),
                None => SettingRow::switch(("cfg", n), rotulo, false).disabled(true),
            },
            Controle::Segredo => {
                SettingRow::switch(("cfg", n), rotulo, !i.valor.is_empty()).disabled(true)
            }
        };
        let item = i.clone();
        let ent = cx.entity();
        let mut desc = i.descricao.clone();
        if !i.aplica.is_empty() {
            desc = if desc.is_empty() {
                format!("Aplica: {}", i.aplica)
            } else {
                format!("{desc} · aplica: {}", i.aplica)
            };
        }
        if i.fixada {
            desc = format!(
                "{desc}{}Fixo por variável exportada no ambiente do painel: mudar aqui não tem efeito. Tire {} do ambiente.",
                if desc.is_empty() { "" } else { " · " },
                i.chave
            );
        }
        row.key(i.chave.clone())
            .description(desc)
            .default_value(i.padrao.clone())
            .origin(i.origem)
            .modified(atual != i.valor)
            .disabled(!i.editavel())
            .on_reset(move |_, window, cx| {
                let item = item.clone();
                ent.update(cx, |s, cx| s.restaurar(&item, window, cx));
            })
    }

    fn falta(&self, i: &Item) -> bool {
        self.salvas.contains(&i.chave)
            && self.aplicar.contains(&i.aplica)
            && config_vm::aplicavel(&i.aplica)
    }

    /// As ferramentas do grupo Notificações: testar, trocar o tópico e assinar no celular.
    fn notificacoes(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let ent = cx.entity();
        let ent2 = cx.entity();
        let botoes = div()
            .flex()
            .flex_wrap()
            .gap(px(8.0))
            .child(
                Button::new("cfg-notify-testar", "Testar notificação")
                    .size(ButtonSize::Xs)
                    .icon(IconName::Bell)
                    .on_click(move |_, _, cx| {
                        let ent = ent.downgrade();
                        casca::lancar_com(Pedido::new("notify").op("test"), cx, move |_, cx| {
                            let _ = ent.update(cx, |v, cx| v.ler_extras(cx));
                        })
                    }),
            )
            .child(
                Button::new("cfg-notify-girar", "Trocar tópico")
                    .size(ButtonSize::Xs)
                    .icon(IconName::RefreshCw)
                    .on_click(move |_, _, cx| {
                        let ent = ent2.downgrade();
                        casca::lancar_com(
                            Pedido::new("notify").op("rotate").confirmar(
                                Confirmacao::new("Trocar o tópico do ntfy?")
                                    .detalhe("O tópico atual deixa de receber; assine o novo no celular.")
                                    .rotulo("Trocar")
                                    .perigo(),
                            ),
                            cx,
                            move |_, cx| {
                                let _ = ent.update(cx, |v, cx| v.ler_extras(cx));
                            },
                        )
                    }),
            );
        let mut caixa = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .py(px(12.0))
            .child(botoes);
        caixa = match &self.notificacao {
            None => caixa.child(acoes_ui::meta(&p, "Lendo o canal…")),
            Some(Notificacao {
                assinatura: Err(motivo),
                ..
            }) => caixa.child(acoes_ui::meta(&p, *motivo)),
            Some(Notificacao {
                assinatura: Ok(url),
                qr,
            }) => {
                let mut l = div().flex().flex_wrap().items_start().gap(px(16.0));
                if let Some(m) = qr {
                    l = l.child(acoes_ui::qr(m, 112.0));
                }
                caixa.child(
                    l.child(
                        div()
                            .flex_1()
                            .min_w(px(224.0))
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(acoes_ui::meta(
                                &p,
                                "Assine no app ntfy ou escaneie o QR. Este endereço é segredo.",
                            ))
                            .child(
                                div()
                                    .font_family(FONT_MONO)
                                    .text_size(px(size::META))
                                    .child(url.clone()),
                            ),
                    ),
                )
            }
        };
        caixa.into_any_element()
    }

    // ------------------------------------------------------------------ sheets

    fn sheet(&self, g: &Gravacao, cx: &mut Context<Self>) -> Sheet {
        let p = palette(cx);
        let fechar = cx.entity();
        let gravar = cx.entity();
        let pode = match &g.previa {
            Some(Ok(pv)) if g.importada => !pv.mudancas.is_empty(),
            Some(Ok(pv)) => pv.pode_gravar(),
            _ => false,
        };
        let rotulo = match &g.previa {
            Some(Ok(pv)) if g.importada && !pv.mudancas.is_empty() => {
                format!(
                    "Gravar {}",
                    plural(pv.mudancas.len(), "mudança", "mudanças")
                )
            }
            _ => "Gravar".to_owned(),
        };
        let mut botao = Button::new("cfg-gravar", rotulo)
            .primary()
            .icon(IconName::Save)
            .loading(g.gravando);
        if pode {
            botao = botao.on_click(move |_, _, cx| gravar.update(cx, |v, cx| v.gravar(cx)));
        } else {
            botao = botao.disabled("Nada a gravar ou há valores recusados");
        }
        let linhas = |titulo: &str, l: &[String], cor| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(size::META))
                        .text_color(p.muted_fg)
                        .child(SharedString::from(titulo.to_owned())),
                )
                .children(
                    l.iter()
                        .map(|x| div().text_color(cor).child(SharedString::from(x.clone()))),
                )
        };
        let corpo: AnyElement = match &g.previa {
            None => EmptyState::new("Conferindo os valores…").into_any_element(),
            Some(Err(e)) => EmptyState::new("Não foi possível conferir")
                .hint(e.clone())
                .into_any_element(),
            Some(Ok(pv)) => {
                let mut d = div().flex().flex_col().gap(px(16.0));
                if g.importada {
                    d = d.child(acoes_ui::meta(&p, pv.resumo_importar()));
                }
                if !pv.mudancas.is_empty() {
                    d = d.child(linhas("Muda", &pv.mudancas, p.fg));
                } else if g.importada {
                    d = d.child(acoes_ui::meta(&p, "Nenhuma mudança."));
                }
                if !pv.recusas.is_empty() {
                    let titulo = if g.importada { "Ignorado" } else { "Recusado" };
                    d = d.child(linhas(titulo, &pv.recusas, p.bad));
                }
                if !pv.aplicar.is_empty() {
                    d = d.child(linhas("Para aplicar", &pv.aplicar, p.muted_fg));
                }
                d.into_any_element()
            }
        };
        let titulo = if g.importada {
            "Importar configurações"
        } else {
            "Gravar configurações"
        };
        Sheet::new("cfg-previa", titulo)
            .width(600.0)
            .footer(botao)
            .on_close(move |_, cx| {
                fechar.update(cx, |v, cx| {
                    v.gravacao = None;
                    cx.notify();
                })
            })
            .child(div().px(px(24.0)).py(px(20.0)).child(corpo))
    }

    fn sheet_exportar(&self, x: &Exportar, cx: &mut Context<Self>) -> Sheet {
        let p = palette(cx);
        let ent = cx.entity();
        let ent2 = cx.entity();
        let opcoes = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                Switch::new("cfg-exp-tudo", x.tudo)
                    .label("Exportar tudo, não só o que difere do padrão")
                    .on_change(move |on, _, cx| {
                        ent.update(cx, |v, cx| {
                            if let Some(x) = v.exportar.as_mut() {
                                x.tudo = on;
                            }
                            v.gerar_export(cx);
                        })
                    }),
            )
            .child(
                Switch::new("cfg-exp-id", x.identidade)
                    .label("Incluir contas, e-mails e caminhos desta máquina")
                    .on_change(move |on, _, cx| {
                        ent2.update(cx, |v, cx| {
                            if let Some(x) = v.exportar.as_mut() {
                                x.identidade = on;
                            }
                            v.gerar_export(cx);
                        })
                    }),
            );
        let (corpo, texto): (AnyElement, Option<String>) = match &x.texto {
            None => (EmptyState::new("Gerando…").into_any_element(), None),
            Some(Err(e)) => (
                EmptyState::new("Não deu para exportar")
                    .hint(e.clone())
                    .into_any_element(),
                None,
            ),
            Some(Ok(t)) => (
                MarkdownView::new(SharedString::from(format!("```\n{t}\n```"))).into_any_element(),
                Some(t.clone()),
            ),
        };
        let mut rodape = div().flex().gap(px(8.0));
        if let Some(t) = texto {
            let copiar = t.clone();
            let ent = cx.entity();
            rodape = rodape
                .child(
                    Button::new("cfg-exp-copiar", "Copiar")
                        .icon(IconName::Copy)
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copiar.clone()))
                        }),
                )
                .child(
                    Button::new("cfg-exp-salvar", "Salvar arquivo")
                        .primary()
                        .icon(IconName::Download)
                        .on_click(move |_, _, cx| {
                            let t = t.clone();
                            ent.update(cx, |v, cx| v.salvar_export(t, cx))
                        }),
                );
        }
        let fechar = cx.entity();
        Sheet::new("cfg-exportar", "Exportar configurações")
            .meta("Arquivo KEY=VALUE. Segredos nunca entram.")
            .width(640.0)
            .footer(rodape)
            .on_close(move |_, cx| {
                fechar.update(cx, |v, cx| {
                    v.exportar = None;
                    cx.notify();
                })
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    .px(px(24.0))
                    .py(px(20.0))
                    .child(opcoes)
                    .child(div().text_color(p.fg).child(corpo)),
            )
    }

    fn barra_de_busca(&self, c: &Config, mostrados: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let filtro =
            |id: &'static str, rotulo: &'static str, ligado: bool, ent: Entity<Self>, qual: u8| {
                let mut b = Button::new(id, rotulo).size(ButtonSize::Xs);
                if ligado {
                    b = b.icon(IconName::Check);
                }
                b.on_click(move |_, _, cx| {
                    ent.update(cx, |v, cx| {
                        if qual == 0 {
                            v.so_alterados = !v.so_alterados;
                        } else {
                            v.so_falta = !v.so_falta;
                        }
                        cx.notify();
                    })
                })
            };
        let total = c.itens().count();
        let mut barra = div().flex().flex_wrap().items_center().gap(px(8.0));
        if let Some(b) = &self.busca {
            barra = barra.child(
                div()
                    .w(px(320.0))
                    .ancora_tour("config-busca")
                    .child(TextField::new(b)),
            );
        }
        barra = barra
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .ancora_tour("config-filtros")
                    .child(filtro(
                        "cfg-f-alt",
                        "Só fora do padrão",
                        self.so_alterados,
                        cx.entity(),
                        0,
                    ))
                    .child(filtro(
                        "cfg-f-falta",
                        "Falta aplicar",
                        self.so_falta,
                        cx.entity(),
                        1,
                    )),
            )
            .child(acoes_ui::meta(
                &p,
                format!("{mostrados} de {total} · {} fora do padrão", c.alterados()),
            ))
            .child(div().flex_1());
        let ent = cx.entity();
        let ent2 = cx.entity();
        let botoes = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .ancora_tour("config-exportar")
            .child(
                Button::new("cfg-importar", "Importar")
                    .size(ButtonSize::Xs)
                    .icon(IconName::Upload)
                    .on_click(move |_, _, cx| ent.update(cx, |v, cx| v.importar(cx))),
            )
            .child(
                Button::new("cfg-exportar", "Exportar")
                    .size(ButtonSize::Xs)
                    .icon(IconName::Download)
                    .on_click(move |_, _, cx| ent2.update(cx, |v, cx| v.abrir_exportar(cx))),
            );
        barra.child(botoes).into_any_element()
    }
}

impl Render for ConfigView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.garantir_campos(window, cx);
        let mut header = PageHeader::new("Configurações")
            .description(DESCRICAO)
            .action(tours::botao("config", cx));
        let corpo: Vec<AnyElement> = match self.dados.clone() {
            None => vec![EmptyState::new("Lendo as configurações…").into_any_element()],
            Some(Err(e)) => vec![
                EmptyState::new("Sem dados do Hades")
                    .hint(e)
                    .into_any_element(),
            ],
            Some(Ok(c)) => {
                header = header.meta(c.caminho.clone());
                let busca = acoes_ui::valor(&self.busca, cx);
                let grupos = c.filtrar(
                    &busca,
                    self.so_alterados,
                    &|i| self.falta(i),
                    self.so_falta,
                    &|i| self.editado(i, cx).unwrap_or_else(|| i.valor.clone()),
                );
                let mostrados: usize = grupos.iter().map(|g| g.itens.len()).sum();
                let mut out: Vec<AnyElement> = vec![self.barra_de_busca(&c, mostrados, cx)];
                if let Some(cartao) = self.cartao_aplicar(&c, cx) {
                    out.push(cartao);
                }
                if let Some(e) = &self.erro {
                    let p = palette(cx);
                    out.push(
                        div()
                            .text_color(p.bad)
                            .child(SharedString::from(format!("Não gravou: {e}")))
                            .into_any_element(),
                    );
                }
                if grupos.is_empty() {
                    out.push(
                        EmptyState::new("Nenhuma configuração com esse filtro.").into_any_element(),
                    );
                }
                // índice estável por chave, para o id das linhas não mudar com o filtro
                let indice: HashMap<&str, usize> = c
                    .itens()
                    .enumerate()
                    .map(|(n, i)| (i.chave.as_str(), n))
                    .collect();
                // `config-indice` não tem alvo aqui: o app não tem o índice fixo das seções do web, e o tour mostra o
                // fallback do passo. A primeira seção é o alvo de `config-grupo` e de `config-linha` (a linha é
                // desenhada dentro do `SettingsGroup`, que não marca linha a linha).
                for (gi, g) in grupos.iter().enumerate() {
                    let alterados = g
                        .itens
                        .iter()
                        .filter(|i| {
                            self.editado(i, cx).unwrap_or_else(|| i.valor.clone()) != i.padrao
                        })
                        .count();
                    let mut meta = plural(g.itens.len(), "configuração", "configurações");
                    if alterados > 0 {
                        meta.push_str(&format!(" · {alterados} fora do padrão"));
                    }
                    let mut grupo = SettingsGroup::new(g.nome.clone()).meta(meta);
                    if g.nome == "Modelos por papel"
                        && let Some(h) = &self.herdado
                    {
                        grupo = grupo.description(h.clone());
                    }
                    for i in &g.itens {
                        let n = indice.get(i.chave.as_str()).copied().unwrap_or_default();
                        grupo = grupo.row(self.linha(i, n, cx));
                    }
                    let mut bloco = div().flex().flex_col().child(grupo);
                    if g.nome == "Notificações" {
                        bloco = bloco.child(self.notificacoes(cx));
                    }
                    if gi == 0 {
                        bloco = bloco.ancora_tour("config-grupo config-linha");
                    }
                    out.push(bloco.into_any_element());
                }
                out
            }
        };
        let pendentes = self.pendentes(cx).len();
        let salvar = cx.entity();
        let descartar = cx.entity();
        let barra = SettingsBar::new(pendentes)
            .saving(self.gravacao.as_ref().is_some_and(|g| g.gravando))
            .saved(self.salvo && pendentes == 0)
            .on_save(move |_, _, cx| salvar.update(cx, |v, cx| v.previa(cx)))
            .on_discard(move |_, _, cx| descartar.update(cx, |v, cx| v.descartar(cx)));
        let sheet = match (&self.gravacao, &self.exportar) {
            (Some(g), _) => Some(self.sheet(g, cx)),
            (None, Some(x)) => Some(self.sheet_exportar(x, cx)),
            _ => None,
        };
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                div().flex_1().min_h_0().flex().child(
                    Page::new("config")
                        .header(ancora("tour-config config-rodape", header))
                        .children(corpo),
                ),
            )
            .child(ancora("config-salvar", barra))
            .children(sheet)
    }
}
