# Hades-Panel

**English** · [Português (Brasil)](README.pt-BR.md)

The Hades panel as a native Rust app, built with [gpui](https://www.gpui.rs) and Hades-UI. It reads the same files as
the web panel and does not need the web panel to be running.

**Status:** every page and action of the web panel is native. The app has the shell with a grouped rail,
the status bar, the Ctrl K palette (pages, actions, "Subir o Hades" (start Hades) and "Atualizar o Hades" (update
Hades), the page tour and plugin commands), the run sheets with a live log, and a guided tour of each page, with sample
data where the page may be empty. The pages are: Visão geral (overview), Branch e PRs (branch and PRs), Loop,
Orquestração (orchestration), Revisões (reviews), Fila de gates (gate queue), Consumo (usage), Claude (chat and
terminal mode), Herdr (interactive terminals and agents), Execuções (runs), Logs, Notificações (notifications), Acesso
remoto (remote access), Plugins, Extensões (extensions), Qualidade (quality), Configurações (settings), Onboarding and
Documentação (documentation). The tools linked into the binary (Moirai, Thanatos, Caronte, Cerberus, Minos and Argos)
open inside the window, each in its own rail group. Embedded Argos talks to the same supervisor (`argos serve`) as its
own window and CLI, follows the panel's theme, is dropped when you leave it, and "Abrir o Argos em janela própria" in
the palette opens `argos-app` on its own. On the Revisões page,
the review loop starts from the panel with all the options of `hades review --loop` (validated with the CLI rules, with
a preview of the command and a simulation of one round through `--dry-run`). It runs in a panel job that outlives the
app, and the page shows the options it started with, the log and the stop control.

Two things stay in the web panel only: the rendering of plugin pages and dialogs (React scripts from the plugin's
`panel/ui`; the app shows the route data and the plugin actions, and opens the page on the web) and the direct download
of the widget APK through the browser.

If this tool is useful to you, consider leaving a ⭐: it helps other people find it.

## Crates

| Crate | What it does |
|---|---|
| `hades-panel-core` | Readers for the panel core on top of `hades-core`, without gpui. `PanelEnv` says where to read from: `HADES_DATA`, `HADES_WORK_ROOT`, `HADES_PROC_ROOT` and `HADES_NOW`. |
| `hades-panel-cli` | The `hades-panel` binary. `hades-panel dump <route>` prints the JSON of a route, like the skill's `hades panel dump`. |
| `hades-panel-app` | The gpui window. |

Dependencies besides `hades-core`, Hades-UI and gpui: in the core, `minos-core` (the plan page in Orquestração),
`moirai-core` (the Consumo cards), `qrcode` (the QR code of the ntfy topic), `sha2` and `getrandom` (the access key and
the widget token). In the app, `portable-pty` and `vt100` (the Herdr terminals and Claude's terminal mode) and the
linked tools (`moirai-app`, `thanatos-app`, `caronte-app`, `cerberus-app`, `minos-app`, `argos-app`, each behind a
feature).

## How to run

```bash
cargo test --workspace --exclude hades-panel-app
HADES_DATA=/path/to/data cargo run -p hades-panel-cli -- dump config
cargo run -p hades-panel-app            # --dark for the dark theme
```

The app accepts flags at launch: `--tela <page>` (the page id, such as `queue` or `usage`; `herdr?state=blocked` opens
Herdr filtered), `--ferramenta <tool>:<screen>` (for example `cerberus:vereditos`), `--detalhe` (opens the first gate in
the queue), `--paleta` and `--tour [step]` (opens the page tour at the given step, counted from 0).

The app reads the same variables as the web panel, among them `HADES_CHAT` (turns on the Claude page),
`HADES_CONFIRM_HOLD` and `HADES_CONFIRM_TYPED` (confirmation safeguards) and `HADES_HERDR_BIN`. Tour progress is stored
in `$XDG_STATE_HOME/hades-panel/hades-tour-pages.json`.

On Linux, the app needs the libraries in `scripts/linux-deps.sh`.

## Parity

`parity/cases.toml` is the matrix that compares `hades-panel dump` with the skill's `hades panel dump` over the same
fixtures. The CI `parity` job runs the matrix against the Hades-Skill sha pinned in the workflow.

## Screenshots

`hades-panel-app` in the light and dark themes. The data is fictional, set up in a sample HOME.

| Screen | Light | Dark |
| --- | --- | --- |
| Visão geral (overview) | ![Visão geral, light theme](docs/identidade/painel-visao-geral-claro.png) | ![Visão geral, dark theme](docs/identidade/painel-visao-geral-escuro.png) |
| Fila de gates (gate queue), with a gate running and its detail open in the side panel | ![Fila de gates, light theme](docs/identidade/painel-fila-claro.png) | ![Fila de gates, dark theme](docs/identidade/painel-fila-escuro.png) |
| Orquestração (orchestration), with agents, an open question and a consolidation | ![Orquestração, light theme](docs/identidade/painel-orquestracao-claro.png) | ![Orquestração, dark theme](docs/identidade/painel-orquestracao-escuro.png) |
| Consumo (usage) | ![Consumo, light theme](docs/identidade/painel-consumo-claro.png) | ![Consumo, dark theme](docs/identidade/painel-consumo-escuro.png) |
| Configurações (settings) | ![Configurações, light theme](docs/identidade/painel-configuracoes-claro.png) | ![Configurações, dark theme](docs/identidade/painel-configuracoes-escuro.png) |
| Cerberus Vereditos (verdicts), a tool open inside the window | ![Cerberus Vereditos, light theme](docs/identidade/painel-cerberus-vereditos-claro.png) | ![Cerberus Vereditos, dark theme](docs/identidade/painel-cerberus-vereditos-escuro.png) |
| Ctrl K palette open | ![Ctrl K palette, light theme](docs/identidade/painel-paleta-claro.png) | ![Ctrl K palette, dark theme](docs/identidade/painel-paleta-escuro.png) |

## License

MIT.

The panel's code is MIT. The binary built with the `argos` feature (on by default) includes Argos, which is GPL-3.0-or-later, so that binary is distributed under the GPL. To build without Argos and keep the other default tools:

```sh
cargo build --release -p hades-panel-app --no-default-features --features moirai,thanatos,caronte,cerberus,minos
```
