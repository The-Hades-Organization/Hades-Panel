//! Anexos do chat (`panel/chat-attach.ts`): o arquivo vai para `$D/claude/attach/<sessão>/`, nunca para dentro do
//! repositório. O app nativo copia do disco (o web manda em base64); as regras de nome, tipo e limite são as mesmas.

use std::fs;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Códigos estáveis da recusa (`ATTACH_CODES`).
pub mod codigos {
    pub const DESLIGADO: &str = "attach_disabled";
    pub const PEDIDO: &str = "attach_bad_request";
    pub const GRANDE: &str = "attach_too_large";
    pub const TIPO: &str = "attach_bad_type";
    pub const MUITOS: &str = "attach_too_many";
    pub const SESSAO: &str = "attach_unknown_session";
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recusa {
    pub codigo: &'static str,
    pub mensagem: String,
}

impl Recusa {
    fn new(codigo: &'static str, mensagem: impl Into<String>) -> Self {
        Self {
            codigo,
            mensagem: mensagem.into(),
        }
    }
}

pub const PADRAO_MB: u64 = 5;
pub const MAX_ARQUIVOS: usize = 20;
const NOME_MAX: usize = 80;
const MB: u64 = 1024 * 1024;
const NUL_SCAN: usize = 8192;
const RASCUNHO_IDADE: Duration = Duration::from_secs(24 * 3600);
const TEXTO: &[&str] = &[
    "txt", "md", "json", "log", "csv", "tsv", "yaml", "yml", "toml", "ini", "diff", "patch", "ts",
    "tsx", "js", "jsx", "mjs", "py", "sh", "rs", "go", "java", "kt", "c", "h", "cpp", "css",
    "html", "sql", "xml", "env",
];

/// O que foi guardado.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guardado {
    pub nome: String,
    pub bytes: u64,
    pub tipo: &'static str,
    pub caminho: PathBuf,
    /// Nome guardado (`xxxx-nome`), o que o envio cita.
    pub arquivo: String,
}

/// Letras latinas com acento do NFKD: a base seguida de um sinal combinante (que o saneamento troca por `_`).
/// Sem tabela Unicode completa: fora desta lista o caractere inteiro vira `_`, como já viraria um não latino.
fn nfkd(s: &str) -> String {
    const BASES: [(&str, char); 12] = [
        ("àáâãäå", 'a'),
        ("ÀÁÂÃÄÅ", 'A'),
        ("èéêë", 'e'),
        ("ÈÉÊË", 'E'),
        ("ìíîï", 'i'),
        ("ÌÍÎÏ", 'I'),
        ("òóôõö", 'o'),
        ("ÒÓÔÕÖ", 'O'),
        ("ùúûü", 'u'),
        ("ÙÚÛÜ", 'U'),
        ("çñý", 'c'),
        ("ÇÑÝ", 'C'),
    ];
    let mut out = String::new();
    for c in s.chars() {
        let base = BASES.iter().find_map(|(l, b)| {
            l.chars().position(|x| x == c).map(|i| match (*b, i) {
                ('c', 1) => 'n',
                ('c', 2) => 'y',
                ('C', 1) => 'N',
                ('C', 2) => 'Y',
                (b, _) => b,
            })
        });
        match base {
            Some(b) => {
                out.push(b);
                out.push('\u{301}');
            }
            None => out.push(c),
        }
    }
    out
}

/// Id de sessão ou rascunho: 8 hex minúsculos.
pub fn id_valido(id: &str) -> bool {
    id.len() == 8
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Nome sem pasta, sem `..` e só com `[A-Za-z0-9._-]`; vazio vira `arquivo`. A extensão (minúscula) decide o tipo.
pub fn nome_seguro(raw: &str) -> (String, String) {
    let ultimo = raw.rsplit(['/', '\\']).next().unwrap_or_default();
    let mut nome = String::new();
    let mut troca = false;
    for c in nfkd(ultimo).chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
            nome.push(c);
            troca = false;
        } else if !troca {
            nome.push('_');
            troca = true;
        }
    }
    // `..`+ vira `.`
    let mut sem_pontos = String::new();
    for c in nome.chars() {
        if c == '.' && sem_pontos.ends_with('.') {
            continue;
        }
        sem_pontos.push(c);
    }
    let aparado = sem_pontos.trim_start_matches(['.', '_', '-']);
    let total = aparado.chars().count();
    let mut nome: String = aparado
        .chars()
        .skip(total.saturating_sub(NOME_MAX))
        .collect();
    if nome.is_empty() {
        nome = "arquivo".into();
    }
    let ext = match nome.rfind('.') {
        Some(i) if i > 0 => nome[i + 1..].to_lowercase(),
        _ => String::new(),
    };
    (nome, ext)
}

/// `imagem` pela assinatura, `texto` pela extensão e sem byte nulo no começo.
pub fn tipo_anexo(ext: &str, b: &[u8]) -> Result<&'static str, Recusa> {
    let at = |i: usize| b.get(i).copied().unwrap_or(0);
    let imagem = match ext {
        "png" => Some(at(0) == 0x89 && at(1) == 0x50 && at(2) == 0x4e && at(3) == 0x47),
        "jpg" | "jpeg" => Some(at(0) == 0xff && at(1) == 0xd8 && at(2) == 0xff),
        "gif" => Some(at(0) == 0x47 && at(1) == 0x49 && at(2) == 0x46 && at(3) == 0x38),
        "webp" => Some(
            at(0) == 0x52
                && at(1) == 0x49
                && at(2) == 0x46
                && at(3) == 0x46
                && at(8) == 0x57
                && at(9) == 0x45
                && at(10) == 0x42
                && at(11) == 0x50,
        ),
        _ => None,
    };
    if let Some(ok) = imagem {
        return if ok {
            Ok("imagem")
        } else {
            Err(Recusa::new(
                codigos::TIPO,
                "o conteúdo não é a imagem que a extensão diz",
            ))
        };
    }
    if ext.is_empty() || !TEXTO.contains(&ext) {
        return Err(Recusa::new(
            codigos::TIPO,
            "só imagem (png, jpg, gif, webp) ou arquivo de texto",
        ));
    }
    if b[..b.len().min(NUL_SCAN)].contains(&0) {
        return Err(Recusa::new(
            codigos::TIPO,
            "o arquivo de texto tem bytes binários",
        ));
    }
    Ok("texto")
}

/// `HADES_CHAT_ATTACH_MB` em bytes; inválido ou não positivo vale o padrão.
pub fn limite_bytes(mb: Option<&str>) -> u64 {
    let n = mb
        .map(str::trim)
        .and_then(|s| {
            let d: String = s.chars().take_while(char::is_ascii_digit).collect();
            d.parse::<u64>().ok()
        })
        .filter(|n| *n > 0)
        .unwrap_or(PADRAO_MB);
    n * MB
}

fn nome_guardado(f: &str) -> bool {
    let Some((pre, resto)) = f.split_once('-') else {
        return false;
    };
    pre.len() == 4
        && pre
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        && (1..=NOME_MAX).contains(&resto.len())
        && resto
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// A pasta de anexos de `$D/claude`.
pub struct Anexos {
    base: PathBuf,
}

impl Anexos {
    pub fn new(raiz: &Path) -> Self {
        Self {
            base: raiz.join("attach"),
        }
    }

    fn pasta(&self, id: &str) -> Result<PathBuf, Recusa> {
        if !id_valido(id) {
            return Err(Recusa::new(codigos::PEDIDO, "sessão inválida"));
        }
        Ok(self.base.join(id))
    }

    /// Copia `origem` para a pasta da sessão ou rascunho `id`; `aleatorio` dá os 4 hex do prefixo.
    pub fn guardar(
        &self,
        id: &str,
        origem: &Path,
        limite: u64,
        aleatorio: &str,
    ) -> Result<Guardado, Recusa> {
        let meta = fs::metadata(origem)
            .map_err(|e| Recusa::new(codigos::PEDIDO, format!("não li o arquivo: {e}")))?;
        if !meta.is_file() {
            return Err(Recusa::new(codigos::PEDIDO, "não é um arquivo"));
        }
        if meta.len() > limite {
            return Err(Recusa::new(
                codigos::GRANDE,
                format!("arquivo acima de {} MB", limite / MB),
            ));
        }
        let bytes = fs::read(origem)
            .map_err(|e| Recusa::new(codigos::PEDIDO, format!("não li o arquivo: {e}")))?;
        if bytes.is_empty() {
            return Err(Recusa::new(codigos::PEDIDO, "arquivo vazio"));
        }
        if bytes.len() as u64 > limite {
            return Err(Recusa::new(
                codigos::GRANDE,
                format!("arquivo acima de {} MB", limite / MB),
            ));
        }
        let bruto = origem
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let (nome, ext) = nome_seguro(&bruto);
        let tipo = tipo_anexo(&ext, &bytes)?;
        let dir = self.pasta(id)?;
        let erro_io = |e: std::io::Error| Recusa::new(codigos::PEDIDO, e.to_string());
        fs::create_dir_all(&dir).map_err(erro_io)?;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).map_err(erro_io)?;
        if fs::read_dir(&dir).map(|d| d.count()).unwrap_or(0) >= MAX_ARQUIVOS {
            return Err(Recusa::new(
                codigos::MUITOS,
                format!("no máximo {MAX_ARQUIVOS} anexos por conversa"),
            ));
        }
        let arquivo = format!("{aleatorio}-{nome}");
        let caminho = dir.join(&arquivo);
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&caminho)
            .map_err(erro_io)?;
        std::io::Write::write_all(&mut f, &bytes).map_err(erro_io)?;
        let caminho = fs::canonicalize(&caminho).unwrap_or(caminho);
        Ok(Guardado {
            nome,
            bytes: bytes.len() as u64,
            tipo,
            caminho,
            arquivo,
        })
    }

    /// Caminhos absolutos dos anexos citados, conferidos dentro da pasta da sessão.
    pub fn resolver(&self, id: &str, arquivos: &[String]) -> Result<Vec<PathBuf>, Recusa> {
        let dir = self.pasta(id)?;
        arquivos
            .iter()
            .map(|f| {
                let p = dir.join(f);
                if !nome_guardado(f) || !p.exists() {
                    return Err(Recusa::new(codigos::PEDIDO, "anexo desconhecido"));
                }
                Ok(fs::canonicalize(&p).unwrap_or(p))
            })
            .collect()
    }

    pub fn remover(&self, id: &str) {
        if let Ok(d) = self.pasta(id) {
            let _ = fs::remove_dir_all(d);
        }
    }

    pub fn existe(&self, id: &str) -> bool {
        id_valido(id) && self.base.join(id).exists()
    }

    /// Rascunhos que ninguém reivindicou em 24 h.
    pub fn varrer(&self, registrada: impl Fn(&str) -> bool, agora: SystemTime) {
        let Ok(ids) = fs::read_dir(&self.base) else {
            return;
        };
        for e in ids.flatten() {
            let id = e.file_name().to_string_lossy().into_owned();
            if !id_valido(&id) || registrada(&id) {
                continue;
            }
            let dir = e.path();
            let recente = fs::read_dir(&dir)
                .map(|d| {
                    d.flatten()
                        .filter_map(|f| f.metadata().ok()?.modified().ok())
                        .max()
                })
                .ok()
                .flatten()
                .unwrap_or(SystemTime::UNIX_EPOCH);
            if agora.duration_since(recente).unwrap_or_default() > RASCUNHO_IDADE {
                let _ = fs::remove_dir_all(dir);
            }
        }
    }
}
