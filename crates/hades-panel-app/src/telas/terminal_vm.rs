//! Regras puras do terminal interativo (`term.tsx`, `herdr-term.tsx`): tecla → bytes do PTY, bytes → entrada do
//! `pane.send_input` do herdr, cores do vt100 e as linhas da grade em trechos de mesmo estilo.

/// Uma tecla como o gpui entrega: nome (`enter`, `a`, `f5`…), o caractere digitado e os modificadores.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tecla<'a> {
    pub nome: &'a str,
    pub caractere: Option<&'a str>,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub super_: bool,
}

/// O que a tecla faz fora do PTY: colar e copiar ficam com Ctrl+Shift, como nos terminais do Linux.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gesto {
    Bytes(Vec<u8>),
    Colar,
    Copiar,
}

fn modificador(t: &Tecla) -> u8 {
    1 + u8::from(t.shift) + 2 * u8::from(t.alt) + 4 * u8::from(t.ctrl)
}

/// Tecla → bytes do xterm (`TERM=xterm-256color`). `cursor_app` é o DECCKM ligado (setas em `ESC O`).
pub fn gesto(t: &Tecla, cursor_app: bool) -> Option<Gesto> {
    if t.super_ {
        return None;
    }
    if t.ctrl && t.shift {
        match t.nome {
            "v" => return Some(Gesto::Colar),
            "c" => return Some(Gesto::Copiar),
            _ => {}
        }
    }
    let m = modificador(t);
    let seta = |c: char| -> Vec<u8> {
        if m > 1 {
            format!("\x1b[1;{m}{c}").into_bytes()
        } else if cursor_app {
            format!("\x1bO{c}").into_bytes()
        } else {
            format!("\x1b[{c}").into_bytes()
        }
    };
    let til = |n: u8| -> Vec<u8> {
        if m > 1 {
            format!("\x1b[{n};{m}~").into_bytes()
        } else {
            format!("\x1b[{n}~").into_bytes()
        }
    };
    let bytes: Vec<u8> = match t.nome {
        "enter" => {
            if t.alt {
                b"\x1b\r".to_vec()
            } else {
                b"\r".to_vec()
            }
        }
        "tab" => {
            if t.shift {
                b"\x1b[Z".to_vec()
            } else {
                b"\t".to_vec()
            }
        }
        "backspace" => {
            if t.ctrl {
                b"\x08".to_vec()
            } else if t.alt {
                b"\x1b\x7f".to_vec()
            } else {
                b"\x7f".to_vec()
            }
        }
        "escape" => b"\x1b".to_vec(),
        "up" => seta('A'),
        "down" => seta('B'),
        "right" => seta('C'),
        "left" => seta('D'),
        "home" => seta('H'),
        "end" => seta('F'),
        "insert" => til(2),
        "delete" => til(3),
        "pageup" => til(5),
        "pagedown" => til(6),
        "f1" => b"\x1bOP".to_vec(),
        "f2" => b"\x1bOQ".to_vec(),
        "f3" => b"\x1bOR".to_vec(),
        "f4" => b"\x1bOS".to_vec(),
        "f5" => til(15),
        "f6" => til(17),
        "f7" => til(18),
        "f8" => til(19),
        "f9" => til(20),
        "f10" => til(21),
        "f11" => til(23),
        "f12" => til(24),
        "space" if t.ctrl => vec![0],
        nome => {
            if t.ctrl {
                let c = nome.chars().next().filter(|_| nome.chars().count() == 1)?;
                let b = match c.to_ascii_lowercase() {
                    l @ 'a'..='z' => l as u8 - b'a' + 1,
                    '[' | '3' => 0x1b,
                    '\\' | '4' => 0x1c,
                    ']' | '5' => 0x1d,
                    '^' | '6' => 0x1e,
                    '_' | '-' | '7' => 0x1f,
                    '@' | '2' => 0,
                    _ => return None,
                };
                if t.alt { vec![0x1b, b] } else { vec![b] }
            } else {
                let texto = t
                    .caractere
                    .filter(|c| !c.is_empty())
                    .map(str::to_owned)
                    .or_else(|| (nome == "space").then(|| " ".to_owned()))?;
                let mut v = Vec::new();
                if t.alt {
                    v.push(0x1b);
                }
                v.extend(texto.into_bytes());
                v
            }
        }
    };
    Some(Gesto::Bytes(bytes))
}

/// Texto colado: com o modo de colagem entre colchetes ligado, vai cercado; quebras de linha viram `\r`.
pub fn colagem(texto: &str, colchetes: bool) -> Vec<u8> {
    let t = texto.replace("\r\n", "\r").replace('\n', "\r");
    if colchetes {
        format!("\x1b[200~{t}\x1b[201~").into_bytes()
    } else {
        t.into_bytes()
    }
}

/// O contrato `{ text?, keys? }` do `pane.send_input` (`bytesToInput` de `herdr-term.tsx`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EntradaHerdr {
    pub texto: String,
    pub teclas: Vec<String>,
}

/// Teclas que o herdr recusa (`invalid_key`): não vão.
const RECUSADAS: &[&str] = &["Home", "End", "PageUp", "PageDown", "Delete"];

/// Bytes de terminal → entrada do herdr: tecla nomeada, Ctrl+letra ou texto; `None` se não há o que enviar.
pub fn entrada_herdr(bytes: &[u8]) -> Option<EntradaHerdr> {
    let nomeada = match bytes {
        b"\x1b" => Some("Escape"),
        b"\t" => Some("Tab"),
        b"\r" => Some("Enter"),
        b"\x7f" => Some("Backspace"),
        b"\x1b[Z" => Some("Shift+Tab"),
        b"\x1b[A" | b"\x1bOA" => Some("Up"),
        b"\x1b[B" | b"\x1bOB" => Some("Down"),
        b"\x1b[C" | b"\x1bOC" => Some("Right"),
        b"\x1b[D" | b"\x1bOD" => Some("Left"),
        b"\x1b[H" | b"\x1bOH" => Some("Home"),
        b"\x1b[F" | b"\x1bOF" => Some("End"),
        b"\x1b[5~" => Some("PageUp"),
        b"\x1b[6~" => Some("PageDown"),
        b"\x1b[3~" => Some("Delete"),
        _ => None,
    };
    if let Some(n) = nomeada {
        return (!RECUSADAS.contains(&n)).then(|| EntradaHerdr {
            texto: String::new(),
            teclas: vec![n.to_owned()],
        });
    }
    if let [b @ 0x01..=0x1a] = bytes {
        return Some(EntradaHerdr {
            texto: String::new(),
            teclas: vec![format!("Ctrl+{}", (b + 64) as char)],
        });
    }
    if bytes.is_empty()
        || bytes.starts_with(b"\x1b")
        || bytes
            .iter()
            .any(|b| *b < 0x20 && *b != b'\r' && *b != b'\n' && *b != b'\t')
    {
        // sequência que o contrato não tem (F5, Alt+x…): o herdr leria como texto colado
        return None;
    }
    Some(EntradaHerdr {
        texto: String::from_utf8_lossy(bytes).into_owned(),
        teclas: Vec::new(),
    })
}

/// Junta a fila: textos seguidos viram um envio só, a ordem se mantém (`takeInputBatch`).
pub fn juntar(fila: Vec<EntradaHerdr>) -> Vec<EntradaHerdr> {
    let mut out: Vec<EntradaHerdr> = Vec::new();
    for e in fila {
        match out.last_mut() {
            Some(u) if u.teclas.is_empty() && e.teclas.is_empty() => u.texto.push_str(&e.texto),
            _ => out.push(e),
        }
    }
    out
}

/// Próximo intervalo de releitura do quadro (`nextPollMs`): volta ao mínimo quando mudou, dobra até o teto quando não.
pub fn proximo_intervalo(anterior_ms: u64, mudou: bool) -> u64 {
    const MIN: u64 = 100;
    const MAX: u64 = 1000;
    if mudou {
        MIN
    } else {
        (anterior_ms.max(MIN) * 2).min(MAX)
    }
}

/// O quadro do herdr em linhas separadas por `\n` vira bytes de terminal: cada linha volta à coluna 0.
pub fn quadro_em_bytes(ansi: &str, cursor: Option<(u16, u16, bool)>) -> Vec<u8> {
    let mut s = String::from("\x1b[0m\x1b[H\x1b[2J");
    s.push_str(&ansi.replace("\r\n", "\n").replace('\n', "\r\n"));
    match cursor {
        Some((l, c, visivel)) => {
            s.push_str(&format!("\x1b[0m\x1b[{};{}H", l + 1, c + 1));
            s.push_str(if visivel { "\x1b[?25h" } else { "\x1b[?25l" });
        }
        None => s.push_str("\x1b[?25l"),
    }
    s.into_bytes()
}

/// Cor de uma célula: a padrão do terminal, uma das 16 do tema ou RGB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cor {
    Padrao,
    Ansi(u8),
    Rgb(u8, u8, u8),
}

/// `vt100::Color` → `Cor`; os índices 16–255 do xterm viram RGB (cubo 6×6×6 e cinzas).
pub fn cor(c: vt100::Color) -> Cor {
    match c {
        vt100::Color::Default => Cor::Padrao,
        vt100::Color::Idx(i) if i < 16 => Cor::Ansi(i),
        vt100::Color::Idx(i) if i < 232 => {
            let n = i - 16;
            let nivel = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Cor::Rgb(nivel(n / 36), nivel((n / 6) % 6), nivel(n % 6))
        }
        vt100::Color::Idx(i) => {
            let g = 8 + (i - 232) * 10;
            Cor::Rgb(g, g, g)
        }
        vt100::Color::Rgb(r, g, b) => Cor::Rgb(r, g, b),
    }
}

/// Estilo de um trecho de linha.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Estilo {
    pub frente: Cor,
    pub fundo: Cor,
    pub negrito: bool,
    pub fraco: bool,
    pub italico: bool,
    pub sublinhado: bool,
    /// Vídeo inverso, ou o cursor nesta célula: frente e fundo trocam na view.
    pub inverso: bool,
}

/// Uma linha da grade em trechos de mesmo estilo; célula vazia vira espaço, a continuação de caractere largo some.
pub fn linha(tela: &vt100::Screen, l: u16, cursor: Option<(u16, u16)>) -> Vec<(String, Estilo)> {
    let (_, cols) = tela.size();
    let mut out: Vec<(String, Estilo)> = Vec::new();
    for c in 0..cols.get() {
        let Some(cel) = tela.cell(l, c) else { continue };
        if cel.is_wide_continuation() {
            continue;
        }
        let e = Estilo {
            frente: cor(cel.fgcolor()),
            fundo: cor(cel.bgcolor()),
            inverso: cel.inverse() != (cursor == Some((l, c))),
            negrito: cel.bold(),
            fraco: cel.dim(),
            italico: cel.italic(),
            sublinhado: cel.underline(),
        };
        let t = if cel.has_contents() {
            cel.contents()
        } else {
            " "
        };
        match out.last_mut() {
            Some((s, u)) if *u == e => s.push_str(t),
            _ => out.push((t.to_owned(), e)),
        }
    }
    out
}

/// Colunas e linhas que cabem na área (descontado o respiro), com os mínimos de um terminal usável.
pub fn grade(largura: f32, altura: f32, cel_l: f32, cel_a: f32) -> (u16, u16) {
    if cel_l <= 0.0 || cel_a <= 0.0 {
        return (80, 24);
    }
    let cols = (largura / cel_l).floor().clamp(20.0, 1000.0) as u16;
    let linhas = (altura / cel_a).floor().clamp(5.0, 500.0) as u16;
    (cols, linhas)
}

#[cfg(test)]
#[path = "terminal_vm_tests.rs"]
mod tests;
