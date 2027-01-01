# Hades-Panel

[English](README.md) · **Português (Brasil)**

O painel do Hades como app nativo em Rust, com [gpui](https://www.gpui.rs) e o Hades-UI. Lê os mesmos arquivos que o
painel web e não depende dele estar no ar.

**Estado:** todas as páginas e ações do painel web são nativas. O app tem a casca com o trilho em
grupos, a barra de estado, a paleta Ctrl K (páginas, ações, Subir e Atualizar o Hades, tour da página e comandos do
plugin), as folhas de execução com log ao vivo e o tour guiado de cada página, com dados de exemplo onde a página
pode estar vazia. As páginas: Visão geral, Branch e PRs, Loop, Orquestração, Revisões, Fila de gates, Consumo, Claude
(chat e modo terminal), Herdr (terminais interativos e agentes), Execuções, Logs, Notificações, Acesso remoto,
Plugins, Extensões, Qualidade, Configurações, Onboarding e Documentação. As ferramentas linkadas no binário (Moirai,
Thanatos, Caronte, Cerberus, Minos e Argos) abrem dentro da janela, cada uma no seu grupo do trilho. O Argos embutido
fala com o mesmo supervisor (`argos serve`) da janela própria e da CLI, segue o tema do painel e é solto ao sair dele;
"Abrir o Argos em janela própria", na paleta, abre o `argos-app` à parte. Na página Revisões, o loop de revisão sobe pelo painel com todas as opções do
`hades review --loop` (validadas com as regras do CLI, com a prévia do comando e a simulação de uma rodada por
`--dry-run`), roda num job do painel que sobrevive ao app e mostra com que opções subiu, o log e a parada.

Fica só no painel web: o desenho das páginas e diálogos de plugin (scripts React do `panel/ui` do plugin; o app mostra
os dados das rotas e as ações do plugin e abre a página no web) e o download direto do APK do widget pelo navegador.

Se esta ferramenta foi útil para você, considere deixar uma ⭐: ajuda outras pessoas a encontrá-la.

## Crates

| Crate | O que faz |
|---|---|
| `hades-panel-core` | Leitores do núcleo do painel sobre o `hades-core`, sem gpui. `PanelEnv` diz de onde ler: `HADES_DATA`, `HADES_WORK_ROOT`, `HADES_PROC_ROOT` e `HADES_NOW`. |
| `hades-panel-cli` | Binário `hades-panel`. `hades-panel dump <rota>` imprime o JSON de uma rota, como o `hades panel dump` da skill. |
| `hades-panel-app` | A janela gpui. |

Dependências além do `hades-core`, do Hades-UI e do gpui: no core, `minos-core` (página do plano na Orquestração),
`moirai-core` (cartões do Consumo), `qrcode` (QR do tópico do ntfy), `sha2` e `getrandom` (chave de acesso e token do
widget); no app, `portable-pty` e `vt100` (os terminais do Herdr e o modo terminal do Claude) e as ferramentas linkadas
(`moirai-app`, `thanatos-app`, `caronte-app`, `cerberus-app`, `minos-app`, `argos-app`, cada uma atrás de uma
feature).

## Como rodar

```bash
cargo test --workspace --exclude hades-panel-app
HADES_DATA=/caminho/dos/dados cargo run -p hades-panel-cli -- dump config
cargo run -p hades-panel-app            # --dark para o tema escuro
```

O app aceita flags de abertura: `--tela <página>` (o id da página, como `queue` ou `usage`; `herdr?state=blocked`
abre o Herdr filtrado), `--ferramenta <ferramenta>:<tela>` (por exemplo `cerberus:vereditos`), `--detalhe` (abre o
primeiro gate da Fila), `--paleta` e `--tour [passo]` (abre o tour da página, no passo dado, contado do 0).

O app lê as mesmas variáveis do painel web, entre elas `HADES_CHAT` (liga a página Claude), `HADES_CONFIRM_HOLD` e
`HADES_CONFIRM_TYPED` (travas da confirmação) e `HADES_HERDR_BIN`. O progresso dos tours fica em
`$XDG_STATE_HOME/hades-panel/hades-tour-pages.json`.

No Linux, o app precisa das bibliotecas de `scripts/linux-deps.sh`.

## Paridade

`parity/cases.toml` é a matriz que compara `hades-panel dump` com o `hades panel dump` da skill sobre as mesmas
fixtures. O job `parity` do CI roda a matriz contra o sha do Hades-Skill fixado no workflow.

## Capturas

O `hades-panel-app` nos temas claro e escuro. Os dados são fictícios, montados num HOME de exemplo.

| Tela | Claro | Escuro |
| --- | --- | --- |
| Visão geral | ![Visão geral, tema claro](docs/identidade/painel-visao-geral-claro.png) | ![Visão geral, tema escuro](docs/identidade/painel-visao-geral-escuro.png) |
| Fila de gates, com um gate rodando e o detalhe aberto no painel lateral | ![Fila de gates, tema claro](docs/identidade/painel-fila-claro.png) | ![Fila de gates, tema escuro](docs/identidade/painel-fila-escuro.png) |
| Orquestração, com agentes, uma pergunta aberta e uma consolidação | ![Orquestração, tema claro](docs/identidade/painel-orquestracao-claro.png) | ![Orquestração, tema escuro](docs/identidade/painel-orquestracao-escuro.png) |
| Consumo | ![Consumo, tema claro](docs/identidade/painel-consumo-claro.png) | ![Consumo, tema escuro](docs/identidade/painel-consumo-escuro.png) |
| Configurações | ![Configurações, tema claro](docs/identidade/painel-configuracoes-claro.png) | ![Configurações, tema escuro](docs/identidade/painel-configuracoes-escuro.png) |
| Vereditos do Cerberus, ferramenta aberta dentro da janela | ![Vereditos do Cerberus, tema claro](docs/identidade/painel-cerberus-vereditos-claro.png) | ![Vereditos do Cerberus, tema escuro](docs/identidade/painel-cerberus-vereditos-escuro.png) |
| Paleta Ctrl K aberta | ![Paleta Ctrl K, tema claro](docs/identidade/painel-paleta-claro.png) | ![Paleta Ctrl K, tema escuro](docs/identidade/painel-paleta-escuro.png) |

## Licença

MIT.

O código do painel é MIT. O binário compilado com a feature `argos` (padrão) inclui o Argos, que é GPL-3.0-or-later, e por isso é distribuído sob a GPL. Para compilar sem o Argos e manter as outras ferramentas padrão:

```sh
cargo build --release -p hades-panel-app --no-default-features --features moirai,thanatos,caronte,cerberus,minos
```
