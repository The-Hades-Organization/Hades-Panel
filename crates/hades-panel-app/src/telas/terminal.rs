//! Terminal interativo do painel (`term.tsx`, `herdr-term.tsx`): uma grade vt100 desenhada em gpui, com teclado,
//! colagem, rolagem do histórico e cores do tema. Três fontes:
//! - PTY (`portable-pty`): o processo roda aqui (shell na pasta, cliente do herdr, `claude --resume`) e segue o
//!   tamanho da área;
//! - pane do herdr: o quadro visível lido pelo socket (`pane.read` visible ansi), relido com recuo de 100 ms a 1 s
//!   como o `/api/herdr/stream`, e a entrada pelo `pane.send_input`; a grade é a do pane (não redimensiona);
//! - texto ANSI fixo (o histórico do pane).
//!
//! Leitura e escrita rodam em threads próprias; a interface só olha a marca de "mudou" a cada quadro.

use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{
    App, Bounds, ClipboardItem, Context, FocusHandle, Font, FontStyle, FontWeight, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Pixels, Render,
    ScrollEvent, SharedString, StrikethroughStyle, Styled, StyledText, TextRun, UnderlineStyle,
    Window, canvas, div, font, px, rgb,
};
use hades_core::Env;
use hades_panel_core::herdr_acoes;
use hades_ui::tokens::{FONT_MONO, size};
use hades_ui::{Palette, palette};
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};

use super::panel_env;
use super::terminal_vm::{self as tvm, Cor, EntradaHerdr, Estilo, Gesto, Tecla};

/// Tamanho da fonte da grade.
const FONTE: f32 = 13.0;
/// Altura de linha da grade.
const LINHA: f32 = 17.0;
/// Histórico guardado do PTY, em linhas.
const HISTORICO: usize = 5000;
/// Quadro da interface: quanto espera para olhar se a grade mudou.
const QUADRO: Duration = Duration::from_millis(33);
/// Releituras curtas depois de uma entrada no herdr (`ECHO_RETRY_MS`).
const ECO_MS: u64 = 30;

type Grade = Arc<Mutex<vt100::Parser>>;
/// Área medida no último desenho e a largura de uma célula.
type Medida = Arc<Mutex<Option<(Bounds<Pixels>, f32)>>>;

fn parser(linhas: u16, cols: u16, historico: usize) -> vt100::Parser {
    vt100::Parser::new(
        NonZeroU16::new(linhas.max(1)).unwrap_or(NonZeroU16::MIN),
        NonZeroU16::new(cols.max(1)).unwrap_or(NonZeroU16::MIN),
        historico,
    )
}

/// Estado comum às threads e à view.
#[derive(Clone)]
struct Compartilhado {
    grade: Grade,
    mudou: Arc<AtomicBool>,
    vivo: Arc<AtomicBool>,
    saiu: Arc<AtomicBool>,
    aviso: Arc<Mutex<Option<String>>>,
    /// Próximo intervalo de releitura do herdr; 0 pede releitura já.
    acordar: Arc<AtomicU64>,
}

impl Compartilhado {
    fn novo(p: vt100::Parser) -> Self {
        Self {
            grade: Arc::new(Mutex::new(p)),
            mudou: Arc::new(AtomicBool::new(true)),
            vivo: Arc::new(AtomicBool::new(true)),
            saiu: Arc::new(AtomicBool::new(false)),
            aviso: Arc::new(Mutex::new(None)),
            acordar: Arc::new(AtomicU64::new(0)),
        }
    }

    fn avisar(&self, m: Option<String>) {
        if let Ok(mut a) = self.aviso.lock() {
            *a = m;
        }
        self.mudou.store(true, Ordering::Release);
    }
}

struct Pty {
    escritor: Box<dyn Write + Send>,
    mestre: Box<dyn MasterPty + Send>,
    matador: Box<dyn ChildKiller + Send + Sync>,
}

enum Fonte {
    Pty(Pty),
    Herdr { envio: Sender<EntradaHerdr> },
    Fixa,
    Falhou,
}

pub struct TerminalView {
    c: Compartilhado,
    fonte: Fonte,
    foco: FocusHandle,
    /// Linhas e colunas atuais da grade.
    tamanho: (u16, u16),
    /// Área medida no último desenho e a largura de uma célula.
    medida: Medida,
    rolagem: usize,
    /// Descrição curta da fonte, para o cabeçalho de quem usa.
    pub titulo: String,
}

impl TerminalView {
    fn base(
        c: Compartilhado,
        fonte: Fonte,
        tamanho: (u16, u16),
        titulo: String,
        cx: &mut Context<Self>,
    ) -> Self {
        let v = Self {
            c,
            fonte,
            foco: cx.focus_handle(),
            tamanho,
            medida: Arc::new(Mutex::new(None)),
            rolagem: 0,
            titulo,
        };
        Self::vigiar(cx);
        v
    }

    /// Roda `argv` num PTY em `cwd`, com `TERM=xterm-256color`.
    pub fn pty(argv: Vec<String>, cwd: PathBuf, cx: &mut Context<Self>) -> Self {
        let (linhas, cols) = (24, 80);
        let c = Compartilhado::novo(parser(linhas, cols, HISTORICO));
        let titulo = argv.join(" ");
        match abrir_pty(&argv, &cwd, linhas, cols, &c) {
            Ok(p) => Self::base(c, Fonte::Pty(p), (linhas, cols), titulo, cx),
            Err(e) => {
                c.avisar(Some(e));
                c.saiu.store(true, Ordering::Release);
                Self::base(c, Fonte::Falhou, (linhas, cols), titulo, cx)
            }
        }
    }

    /// O pane `pane` da sessão `sessao` do herdr, ao vivo.
    pub fn herdr(env: Env, sessao: String, pane: String, cx: &mut Context<Self>) -> Self {
        let c = Compartilhado::novo(parser(24, 80, 0));
        let (tx, rx) = mpsc::channel();
        let titulo = format!("{sessao} · {pane}");
        let leitor = c.clone();
        let (e2, s2, p2) = (env.clone(), sessao.clone(), pane.clone());
        std::thread::spawn(move || ler_herdr(e2, s2, p2, leitor));
        let escritor = c.clone();
        std::thread::spawn(move || escrever_herdr(env, sessao, pane, rx, escritor));
        Self::base(c, Fonte::Herdr { envio: tx }, (24, 80), titulo, cx)
    }

    /// Texto ANSI fixo (o histórico do pane), em `cols` colunas.
    pub fn ansi(texto: &str, cols: u16, cx: &mut Context<Self>) -> Self {
        let linhas = texto.lines().count().clamp(1, usize::from(u16::MAX)) as u16;
        let mut p = parser(linhas, cols, 0);
        p.process(texto.replace("\r\n", "\n").replace('\n', "\r\n").as_bytes());
        let c = Compartilhado::novo(p);
        Self::base(c, Fonte::Fixa, (linhas, cols), "histórico".into(), cx)
    }

    /// O processo do PTY terminou (ou o pane do herdr saiu).
    pub fn saiu(&self) -> bool {
        self.c.saiu.load(Ordering::Acquire)
    }

    /// Mata o processo do PTY; no herdr só para de ler.
    pub fn encerrar(&mut self, cx: &mut Context<Self>) {
        self.c.vivo.store(false, Ordering::Release);
        if let Fonte::Pty(p) = &mut self.fonte {
            let _ = p.matador.kill();
        }
        self.c.saiu.store(true, Ordering::Release);
        cx.notify();
    }

    pub fn aviso(&self) -> Option<String> {
        self.c.aviso.lock().ok().and_then(|a| a.clone())
    }

    /// Colunas e linhas que cabem na área desenhada (para fixar o tamanho do pane do herdr).
    pub fn grade_visivel(&self) -> Option<(u16, u16)> {
        let (b, cel) = (*self.medida.lock().ok()?)?;
        Some(tvm::grade(
            f32::from(b.size.width),
            f32::from(b.size.height),
            cel,
            LINHA,
        ))
    }

    /// O texto visível da grade, para copiar.
    pub fn texto(&self) -> String {
        self.c
            .grade
            .lock()
            .map(|g| g.screen().contents())
            .unwrap_or_default()
    }

    pub fn focar(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.foco, cx);
    }

    /// A cada quadro: redesenha se a grade mudou e acompanha o tamanho da área no PTY.
    fn vigiar(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(QUADRO).await;
                let r = this.update(cx, |v, cx| {
                    v.acompanhar_tamanho();
                    if v.c.mudou.swap(false, Ordering::AcqRel) {
                        cx.notify();
                    }
                });
                if r.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn acompanhar_tamanho(&mut self) {
        let Fonte::Pty(p) = &self.fonte else { return };
        let Some((cols, linhas)) = self.grade_visivel() else {
            return;
        };
        if (linhas, cols) == self.tamanho {
            return;
        }
        self.tamanho = (linhas, cols);
        let _ = p.mestre.resize(PtySize {
            rows: linhas,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        });
        if let Ok(mut g) = self.c.grade.lock() {
            g.set_size(
                NonZeroU16::new(linhas).unwrap_or(NonZeroU16::MIN),
                NonZeroU16::new(cols).unwrap_or(NonZeroU16::MIN),
            );
        }
        self.c.mudou.store(true, Ordering::Release);
    }

    fn enviar(&mut self, bytes: &[u8]) {
        self.rolagem = 0;
        if let Ok(mut g) = self.c.grade.lock() {
            g.screen_mut().set_scrollback(0);
        }
        match &mut self.fonte {
            Fonte::Pty(p) => {
                let _ = p.escritor.write_all(bytes);
                let _ = p.escritor.flush();
            }
            Fonte::Herdr { envio } => {
                if let Some(e) = tvm::entrada_herdr(bytes) {
                    let _ = envio.send(e);
                }
            }
            Fonte::Fixa | Fonte::Falhou => {}
        }
    }

    /// Texto ou teclas nomeadas direto para o herdr (os botões da página usam o mesmo caminho do teclado).
    pub fn mandar_herdr(&mut self, e: EntradaHerdr) {
        if let Fonte::Herdr { envio } = &self.fonte {
            let _ = envio.send(e);
        }
    }

    fn tecla(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        let t = Tecla {
            nome: &k.key,
            caractere: k.key_char.as_deref(),
            ctrl: k.modifiers.control,
            alt: k.modifiers.alt,
            shift: k.modifiers.shift,
            super_: k.modifiers.platform,
        };
        let (cursor_app, colchetes) = self
            .c
            .grade
            .lock()
            .map(|g| {
                (
                    g.screen().application_cursor(),
                    g.screen().bracketed_paste(),
                )
            })
            .unwrap_or_default();
        match tvm::gesto(&t, cursor_app) {
            Some(Gesto::Bytes(b)) => {
                self.enviar(&b);
                cx.stop_propagation();
            }
            Some(Gesto::Colar) => {
                if let Some(t) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    let b = tvm::colagem(&t, colchetes);
                    self.enviar(&b);
                }
                cx.stop_propagation();
            }
            Some(Gesto::Copiar) => {
                cx.write_to_clipboard(ClipboardItem::new_string(self.texto()));
                cx.stop_propagation();
            }
            None => {}
        }
    }

    fn rolar(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) {
        let dy = f32::from(ev.delta.pixel_delta(px(LINHA)).y);
        let passos = (dy / LINHA).round() as isize;
        if passos == 0 {
            return;
        }
        let Ok(mut g) = self.c.grade.lock() else {
            return;
        };
        let atual = g.screen().scrollback() as isize;
        g.screen_mut()
            .set_scrollback((atual + passos).max(0) as usize);
        self.rolagem = g.screen().scrollback();
        drop(g);
        cx.notify();
    }
}

impl Drop for TerminalView {
    fn drop(&mut self) {
        self.c.vivo.store(false, Ordering::Release);
        if let Fonte::Pty(p) = &mut self.fonte {
            let _ = p.matador.kill();
        }
    }
}

fn abrir_pty(
    argv: &[String],
    cwd: &PathBuf,
    linhas: u16,
    cols: u16,
    c: &Compartilhado,
) -> Result<Pty, String> {
    let (bin, resto) = argv.split_first().ok_or("comando vazio")?;
    let par = native_pty_system()
        .openpty(PtySize {
            rows: linhas,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| format!("o PTY não abriu: {e}"))?;
    let mut cmd = CommandBuilder::new(bin);
    cmd.args(resto);
    cmd.cwd(cwd);
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    let mut filho = par
        .slave
        .spawn_command(cmd)
        .map_err(|e| format!("{bin} não subiu: {e}"))?;
    drop(par.slave);
    let matador = filho.clone_killer();
    let fim = c.clone();
    std::thread::spawn(move || {
        // recolhe o processo (sem zumbi) e marca a saída mesmo se o leitor seguir preso
        let _ = filho.wait();
        fim.saiu.store(true, Ordering::Release);
        fim.mudou.store(true, Ordering::Release);
    });
    let mut leitor = par
        .master
        .try_clone_reader()
        .map_err(|e| format!("o PTY não abriu: {e}"))?;
    let escritor = par
        .master
        .take_writer()
        .map_err(|e| format!("o PTY não abriu: {e}"))?;
    let c = c.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 16 * 1024];
        loop {
            match leitor.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if let Ok(mut g) = c.grade.lock() {
                        g.process(&buf[..n]);
                    }
                    c.mudou.store(true, Ordering::Release);
                }
            }
        }
        c.saiu.store(true, Ordering::Release);
        c.mudou.store(true, Ordering::Release);
    });
    Ok(Pty {
        escritor,
        mestre: par.master,
        matador,
    })
}

/// Espera até `ms`, acordando antes se uma entrada pediu releitura ou a view foi fechada.
fn esperar(c: &Compartilhado, ms: u64) {
    let mut passou = 0;
    while passou < ms && c.vivo.load(Ordering::Acquire) {
        if c.acordar.load(Ordering::Acquire) == 0 {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
        passou += 10;
    }
}

/// Lê o quadro do pane com recuo (`nextPollMs`); a entrada encurta a espera (`nudge`).
fn ler_herdr(env: Env, sessao: String, pane: String, c: Compartilhado) {
    let Ok(e) = panel_env(env) else {
        c.avisar(Some(crate::service::SEM_DADOS.into()));
        return;
    };
    let mut socket = None;
    let mut anterior: Option<herdr_acoes::Quadro> = None;
    let mut intervalo = 100;
    let mut falhas = 0;
    while c.vivo.load(Ordering::Acquire) {
        c.acordar.store(intervalo, Ordering::Release);
        if socket.is_none() {
            socket = herdr_acoes::socket_de(&e, &sessao);
            if socket.is_none() {
                c.avisar(Some("servidor herdr desta sessão fora do ar".into()));
                intervalo = 3000;
                esperar(&c, intervalo);
                continue;
            }
        }
        let Some(s) = socket.as_ref() else { continue };
        match herdr_acoes::quadro(s, &pane, None) {
            Ok(q) => {
                falhas = 0;
                let mudou = anterior.as_ref() != Some(&q);
                if mudou {
                    if let Ok(mut g) = c.grade.lock() {
                        let (l, col) = g.screen().size();
                        if (l.get(), col.get()) != (q.linhas, q.cols) {
                            *g = parser(q.linhas, q.cols, 0);
                        }
                        g.process(&tvm::quadro_em_bytes(&q.ansi, q.cursor));
                    }
                    c.avisar(None);
                    anterior = Some(q);
                }
                intervalo = tvm::proximo_intervalo(intervalo, mudou);
            }
            Err(err) if err.codigo == "pane_not_found" => {
                c.avisar(Some("O pane saiu.".into()));
                c.saiu.store(true, Ordering::Release);
                return;
            }
            Err(err) => {
                falhas += 1;
                socket = None;
                if falhas >= 3 {
                    c.avisar(Some(format!("Sem fluxo ao vivo: {}", err.mensagem)));
                }
                intervalo = 3000;
            }
        }
        esperar(&c, intervalo);
    }
}

/// Fila de entrada: um envio por vez, textos seguidos viram um só; cada envio acorda a leitura do quadro.
fn escrever_herdr(
    env: Env,
    sessao: String,
    pane: String,
    rx: Receiver<EntradaHerdr>,
    c: Compartilhado,
) {
    let Ok(e) = panel_env(env) else { return };
    let mut socket = None;
    let mut registrado = false;
    while let Ok(primeira) = rx.recv() {
        let mut fila = vec![primeira];
        fila.extend(rx.try_iter());
        if socket.is_none() {
            socket = herdr_acoes::socket_de(&e, &sessao);
        }
        let Some(s) = socket.clone() else {
            c.avisar(Some("servidor herdr desta sessão fora do ar".into()));
            continue;
        };
        for item in tvm::juntar(fila) {
            let r = herdr_acoes::entrada(&s, &pane, &item.texto, &item.teclas);
            if !registrado || r.is_err() {
                herdr_acoes::registrar_entrada(&e, &sessao, &pane, r.is_ok());
                registrado = true;
            }
            if let Err(m) = r {
                c.avisar(Some(m));
                socket = None;
                break;
            }
        }
        // o eco do herdr chega 100–200 ms depois: relê já e de novo logo em seguida
        c.acordar.store(0, Ordering::Release);
        std::thread::sleep(Duration::from_millis(ECO_MS));
        c.acordar.store(0, Ordering::Release);
    }
}

/// As 16 cores do terminal sobre os tokens do tema; as outras são da saída do programa.
fn cor_hsla(p: &Palette, c: Cor, frente: bool) -> Hsla {
    match c {
        Cor::Padrao => {
            if frente {
                p.term_fg
            } else {
                p.term
            }
        }
        Cor::Ansi(i) => match i % 8 {
            0 => {
                if i < 8 {
                    p.term
                } else {
                    p.term_mute
                }
            }
            1 => p.term_bad,
            2 => p.ok,
            3 => p.term_warn,
            4 | 6 => p.info,
            5 => p.primary,
            _ => {
                if i < 8 {
                    p.term_mute
                } else {
                    p.term_fg
                }
            }
        },
        Cor::Rgb(r, g, b) => rgb((u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)).into(),
    }
}

fn run(p: &Palette, base: &Font, texto: &str, e: &Estilo) -> TextRun {
    let (mut f, mut b) = (cor_hsla(p, e.frente, true), cor_hsla(p, e.fundo, false));
    if e.inverso {
        std::mem::swap(&mut f, &mut b);
        if e.frente == Cor::Padrao && e.fundo == Cor::Padrao {
            (f, b) = (p.term, p.term_fg);
        }
    }
    if e.fraco {
        f = f.opacity(0.6);
    }
    let mut fonte = base.clone();
    if e.negrito {
        fonte.weight = FontWeight::BOLD;
    }
    if e.italico {
        fonte.style = FontStyle::Italic;
    }
    TextRun {
        len: texto.len(),
        font: fonte,
        color: f,
        background_color: (b != p.term).then_some(b),
        underline: e.sublinhado.then(|| UnderlineStyle {
            thickness: px(1.0),
            color: Some(f),
            wavy: false,
        }),
        strikethrough: None::<StrikethroughStyle>,
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let base = font(FONT_MONO);
        let focado = self.foco.is_focused(window);
        let linhas: Vec<StyledText> = match self.c.grade.lock() {
            Ok(g) => {
                let tela = g.screen();
                let (n, _) = tela.size();
                let cursor = (tela.scrollback() == 0 && !tela.hide_cursor() && focado)
                    .then(|| tela.cursor_position());
                (0..n.get())
                    .map(|l| {
                        let trechos = tvm::linha(tela, l, cursor);
                        let texto: String = trechos.iter().map(|(s, _)| s.as_str()).collect();
                        let runs = trechos.iter().map(|(s, e)| run(&p, &base, s, e)).collect();
                        StyledText::new(SharedString::from(texto)).with_runs(runs)
                    })
                    .collect()
            }
            Err(_) => Vec::new(),
        };
        let medida = self.medida.clone();
        let medidor = canvas(
            move |bounds, window, _| {
                let id = window.text_system().resolve_font(&font(FONT_MONO));
                let cel = window
                    .text_system()
                    .advance(id, px(FONTE), 'm')
                    .map(|s| f32::from(s.width))
                    .unwrap_or(FONTE * 0.6);
                if let Ok(mut m) = medida.lock() {
                    *m = Some((bounds, cel));
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let aviso = self.aviso();
        let mut caixa = div()
            .id("terminal")
            .track_focus(&self.foco)
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h(px(160.0))
            .overflow_hidden()
            .bg(p.term)
            .text_color(p.term_fg)
            .font_family(FONT_MONO)
            .text_size(px(FONTE))
            .line_height(px(LINHA))
            .p(px(6.0))
            .border_1()
            .border_color(if focado { p.primary } else { p.term })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, _, window, cx| v.focar(window, cx)),
            )
            .on_key_down(cx.listener(|v, ev: &KeyDownEvent, _, cx| v.tecla(ev, cx)))
            .on_scroll(cx.listener(|v, ev: &ScrollEvent, _, cx| v.rolar(ev, cx)))
            .child(
                div().relative().flex_1().min_h_0().child(medidor).children(
                    linhas
                        .into_iter()
                        .map(|t| div().h(px(LINHA)).whitespace_nowrap().child(t)),
                ),
            );
        if self.rolagem > 0 {
            caixa = caixa.child(
                div()
                    .absolute()
                    .top(px(6.0))
                    .right(px(10.0))
                    .px(px(6.0))
                    .bg(p.popover)
                    .text_color(p.muted_fg)
                    .text_size(px(size::META))
                    .child(format!("histórico: {} linhas acima", self.rolagem)),
            );
        }
        if let Some(a) = aviso {
            caixa = caixa.child(
                div()
                    .px(px(4.0))
                    .text_size(px(size::META))
                    .text_color(p.term_warn)
                    .child(a),
            );
        }
        caixa
    }
}
