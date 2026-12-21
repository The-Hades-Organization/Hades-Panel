//! A página Claude (`panel/chat.ts`), nativa: cada mensagem é um `claude -p --output-format stream-json` numa unit
//! transitória `<HU>-chat-<id>` (systemd-run, fora do painel), então sobrevive ao app fechado. A saída crua, mais os
//! marcadores `hds_user`/`hds_end`, fica em `$D/claude/<id>.jsonl` e é lida por offset. O registro (título, custo,
//! tokens, id da sessão do Claude Code para `--resume`) fica em `$D/claude/sessions.json`, no mesmo formato do painel
//! web: os dois veem as mesmas conversas.

pub mod anexos;
pub mod eventos;

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::SystemTime;

use serde_json::{Map, Value, json};

use crate::PanelEnv;
use crate::amostra::Instancia;
use crate::leitura::{config_values, js_num, worktree};

pub use anexos::Recusa;

const MAX_TEXTO: usize = 20_000;
const MAX_SIMULTANEAS: i64 = 2;
const TITULO_MAX: usize = 60;
const BLOCO: u64 = 1 << 20;
const CAUDA: u64 = 4096;
const MODELO_PADRAO: &str = "claude-opus-5-5";
const ESFORCO_PADRAO: &str = "high";
const DESLIGADO: &str = "a página Claude está desligada (Configurações → Sessão Claude)";

/// Exclusão mútua das operações que leem e gravam o registro (o `createMutex` do TS), dentro deste processo.
static TRAVA: Mutex<()> = Mutex::new(());
/// Último conjunto de units vivas: vale quando a listagem do gerenciador falha.
static ULTIMAS: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// Recusa do chat: `ocupado` é o 409 do web (resposta em andamento ou teto de sessões).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ErroChat {
    pub mensagem: String,
    pub ocupado: bool,
}

impl ErroChat {
    fn pedido(m: impl Into<String>) -> Self {
        Self {
            mensagem: m.into(),
            ocupado: false,
        }
    }
    fn ocupado(m: impl Into<String>) -> Self {
        Self {
            mensagem: m.into(),
            ocupado: true,
        }
    }
}

impl From<Recusa> for ErroChat {
    fn from(r: Recusa) -> Self {
        Self::pedido(r.mensagem)
    }
}

/// O que o chat pede ao sistema: listar, lançar e parar units, achar o clone e o binário. Trocável nos testes.
pub trait Servicos: Send + Sync {
    /// Units vivas (sem `.service`) com o prefixo; `Err` quando a listagem falha.
    fn ativos(&self, prefixo: &str) -> Result<Vec<String>, String>;
    /// Roda o argv; devolve o código de saída e a saída de erro.
    fn rodar(&self, argv: &[String]) -> Result<(i32, String), String>;
    fn parar(&self, unit: &str);
    /// O primeiro do `git worktree list`: o clone principal.
    fn clone_principal(&self, worktree: &Path) -> Option<PathBuf>;
    fn which(&self, bin: &str) -> Option<PathBuf>;
}

/// O sistema de verdade: `systemctl --user`, `systemd-run` e `git`.
pub struct Sistema;

/// Nomes das units de um `list-units --plain --no-legend`.
pub fn units_listadas(saida: &str) -> Vec<String> {
    saida
        .lines()
        .filter_map(|l| l.split_whitespace().next())
        .filter_map(|u| u.strip_suffix(".service"))
        .map(str::to_owned)
        .collect()
}

/// O clone de um `git worktree list --porcelain`.
pub fn clone_de_porcelain(saida: &str) -> Option<PathBuf> {
    saida
        .lines()
        .find_map(|l| l.strip_prefix("worktree "))
        .map(PathBuf::from)
}

impl Servicos for Sistema {
    fn ativos(&self, prefixo: &str) -> Result<Vec<String>, String> {
        let o = Command::new("systemctl")
            .args([
                "--user",
                "list-units",
                &format!("{prefixo}*"),
                "--plain",
                "--no-legend",
                "--state=active,activating,deactivating",
            ])
            .stdin(Stdio::null())
            .output()
            .map_err(|e| e.to_string())?;
        if !o.status.success() {
            return Err(String::from_utf8_lossy(&o.stderr).into_owned());
        }
        Ok(units_listadas(&String::from_utf8_lossy(&o.stdout)))
    }

    fn rodar(&self, argv: &[String]) -> Result<(i32, String), String> {
        let (bin, args) = argv.split_first().ok_or("argv vazio")?;
        let o = Command::new(bin)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("{bin}: {e}"))?;
        Ok((
            o.status.code().unwrap_or(1),
            String::from_utf8_lossy(&o.stderr).into_owned(),
        ))
    }

    fn parar(&self, unit: &str) {
        let _ = Command::new("systemctl")
            .args(["--user", "stop", unit])
            .stdin(Stdio::null())
            .output();
    }

    fn clone_principal(&self, wt: &Path) -> Option<PathBuf> {
        let o = Command::new("git")
            .arg("-C")
            .arg(wt)
            .args(["worktree", "list", "--porcelain"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        clone_de_porcelain(&String::from_utf8_lossy(&o.stdout))
    }

    fn which(&self, bin: &str) -> Option<PathBuf> {
        hades_core::proc::which(bin, &std::env::var("PATH").unwrap_or_default())
    }
}

/// `pyJsonDumps` (`lib/kit.ts`): o `json.dumps` do Python com `ensure_ascii` e separadores ", " e ": ".
pub fn py_json_dumps(v: &Value) -> String {
    match v {
        Value::String(s) => py_escape(s),
        Value::Array(a) => format!(
            "[{}]",
            a.iter().map(py_json_dumps).collect::<Vec<_>>().join(", ")
        ),
        Value::Object(m) => format!(
            "{{{}}}",
            m.iter()
                .map(|(k, v)| format!("{}: {}", py_escape(k), py_json_dumps(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        outro => outro.to_string(),
    }
}

fn py_escape(s: &str) -> String {
    let base = serde_json::to_string(s).unwrap_or_default();
    let mut out = String::with_capacity(base.len());
    for c in base.chars() {
        if (c as u32) < 0x7f {
            out.push(c);
        } else {
            let mut buf = [0u16; 2];
            for u in c.encode_utf16(&mut buf) {
                out.push_str(&format!("\\u{u:04x}"));
            }
        }
    }
    out
}

/// `shlex.quote` do Python.
pub fn shlex_quote(s: &str) -> String {
    if s.is_empty() {
        return "''".into();
    }
    let seguro = s
        .chars()
        .all(|c| c.is_alphanumeric() || c == '_' || "@%+=:,./-".contains(c));
    if seguro {
        s.to_owned()
    } else {
        format!("'{}'", s.replace('\'', "'\"'\"'"))
    }
}

/// Título da conversa: a mensagem em uma linha, até 60 caracteres.
pub fn titulo_de(texto: &str) -> String {
    let plano = texto.split_whitespace().collect::<Vec<_>>().join(" ");
    let n = plano.chars().count();
    if n > TITULO_MAX {
        format!(
            "{}…",
            plano.chars().take(TITULO_MAX - 1).collect::<String>()
        )
    } else {
        plano
    }
}

/// Apelido de modelo do provedor claude (`CLAUDE_MODELS`).
pub fn modelo_claude(m: &str) -> String {
    match m {
        "opus" => "claude-opus-5-5",
        "sonnet" => "claude-sonnet-5-5",
        "haiku" => "claude-haiku-5-5",
        outro => outro,
    }
    .to_owned()
}

/// `buildPrintArgv` do claude com a mensagem pelo stdin (`chat.ts`).
pub fn argv_claude(bin: &str, modelo: &str, esforco: &str, retomar: Option<&str>) -> Vec<String> {
    let mut a: Vec<String> = [
        bin,
        "-p",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--permission-mode",
        "auto",
    ]
    .map(str::to_owned)
    .to_vec();
    if !modelo.is_empty() {
        a.extend(["--model".into(), modelo_claude(modelo)]);
    }
    if !esforco.is_empty() {
        a.extend(["--effort".into(), esforco.to_owned()]);
    }
    if let Some(r) = retomar.filter(|r| !r.is_empty()) {
        a.extend(["--resume".into(), r.to_owned()]);
    }
    a
}

/// `buildInteractiveArgv` do claude para o modo terminal (`term.ts`): auto mode, retomando a sessão quando houver.
pub fn argv_interativo(bin: &str, retomar: Option<&str>) -> Vec<String> {
    let mut a = vec![bin.to_owned(), "--permission-mode".into(), "auto".into()];
    if let Some(r) = retomar.filter(|r| !r.is_empty()) {
        a.extend(["--resume".into(), r.to_owned()]);
    }
    a
}

/// `transientArgv` do systemd com o wrapper que grava o `hds_end` (`chat.ts` + `service-manager-systemd.ts`).
pub fn argv_lancamento(
    unit: &str,
    pasta: &Path,
    entrada: &Path,
    saida: &Path,
    ambiente: &[(String, String)],
    argv: &[String],
) -> Vec<String> {
    let out = saida.to_string_lossy();
    let script = format!(
        "\"$@\"; rc=$?; printf '{{\"type\":\"hds_end\",\"rc\":%s}}\\n' \"$rc\" >> {}; exit $rc",
        shlex_quote(&out)
    );
    let mut a: Vec<String> = vec![
        "systemd-run".into(),
        "--user".into(),
        "--quiet".into(),
        "--collect".into(),
        format!("--unit={unit}"),
        format!("--working-directory={}", pasta.display()),
        "-p".into(),
        format!("StandardInput=file:{}", entrada.display()),
        "-p".into(),
        format!("StandardOutput=append:{out}"),
        "-p".into(),
        format!("StandardError=append:{out}"),
    ];
    for (k, v) in ambiente {
        a.extend(["-E".into(), format!("{k}={v}")]);
    }
    a.extend(
        ["/bin/bash", "-c", &script, "hds-chat"]
            .iter()
            .map(|s| (*s).to_owned()),
    );
    a.extend(argv.iter().cloned());
    a
}

fn int_estrito(raw: Option<&str>, padrao: i64) -> i64 {
    match raw.map(str::trim) {
        None | Some("") => padrao,
        Some(s) => s.parse().unwrap_or(padrao),
    }
}

fn executavel(p: &Path) -> bool {
    fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// 8 hex aleatórios (`randomBytes(4)`), de `/dev/urandom`.
pub fn id_aleatorio(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    let lido = fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b));
    if lido.is_err() {
        let t = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        for (i, x) in b.iter_mut().enumerate() {
            *x = (t >> (i * 8)) as u8 ^ (std::process::id() as u8);
        }
    }
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn id_claude(s: &str) -> bool {
    s.len() == 36
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase() || b == b'-')
}

/// Um passo do fluxo da conversa aberta: os eventos novos, o offset depois deles e se a resposta acabou.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Passo {
    pub eventos: Vec<(u64, Value)>,
    pub offset: u64,
    pub fim: bool,
}

/// O chat de um `$D`.
pub struct Chat<'a> {
    env: &'a PanelEnv,
    dir: PathBuf,
    unidade: String,
    cfg: HashMap<String, String>,
    srv: Box<dyn Servicos + 'a>,
}

impl<'a> Chat<'a> {
    pub fn new(env: &'a PanelEnv) -> Self {
        Self::com(env, Box::new(Sistema), config_values(env))
    }

    /// Com serviços e configuração dados (testes).
    pub fn com(
        env: &'a PanelEnv,
        srv: Box<dyn Servicos + 'a>,
        cfg: HashMap<String, String>,
    ) -> Self {
        let unidade = env
            .env()
            .get("HADES_CHAT_UNIT")
            .filter(|u| !u.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{}-chat", instancia(env).hu));
        let dir = env.data().join("claude");
        let _ = fs::create_dir_all(&dir);
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
        Self {
            env,
            dir,
            unidade,
            cfg,
            srv,
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn ligado(&self) -> bool {
        self.cfg.get("HADES_CHAT").map(String::as_str) == Some("1")
    }

    fn saida(&self, sid: &str) -> PathBuf {
        self.dir.join(format!("{sid}.jsonl"))
    }

    fn entrada(&self, sid: &str) -> PathBuf {
        self.dir.join(format!("{sid}.in"))
    }

    fn registro(&self) -> PathBuf {
        self.dir.join("sessions.json")
    }

    fn anexos(&self) -> anexos::Anexos {
        anexos::Anexos::new(&self.dir)
    }

    fn agora_s(&self) -> f64 {
        self.env.now_ms().map_or_else(
            |_| {
                SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs_f64()
            },
            |ms| ms as f64 / 1000.0,
        )
    }

    /// O registro; arquivo ausente ou ilegível vale `{}`.
    pub fn carregar(&self) -> Map<String, Value> {
        fs::read_to_string(self.registro())
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default()
    }

    fn gravar(&self, meta: &Map<String, Value>) -> Result<(), String> {
        let tmp = self.dir.join("sessions.json.tmp");
        let texto = py_json_dumps(&Value::Object(meta.clone()));
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|e| e.to_string())?;
        f.write_all(texto.as_bytes()).map_err(|e| e.to_string())?;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
        fs::rename(&tmp, self.registro()).map_err(|e| e.to_string())
    }

    fn acrescentar(&self, sid: &str, ev: &Value) {
        if let Ok(mut f) = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(self.saida(sid))
        {
            let _ = writeln!(f, "{ev}");
        }
    }

    /// Sem o texto das mensagens: hora, sessão, origem e o que houve.
    fn anotar(&self, sid: &str, oque: &str) {
        let logs = self.env.data().join("logs");
        let _ = fs::create_dir_all(&logs);
        let carimbo = jiff::Zoned::now().strftime("%Y-%m-%d %H:%M:%S").to_string();
        if let Ok(mut f) = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(logs.join("claude-chat.log"))
        {
            let _ = writeln!(f, "{carimbo} sessão={sid} origem=local {oque}");
        }
    }

    /// Ids das conversas com unit viva; listagem falha vale o último conjunto (e `None` no segundo campo).
    fn ativos(&self) -> (HashSet<String>, bool) {
        let prefixo = format!("{}-", self.unidade);
        let mut ultimas = ULTIMAS.lock().unwrap_or_else(|e| e.into_inner());
        match self.srv.ativos(&prefixo) {
            Ok(us) => {
                let s: HashSet<String> = us
                    .iter()
                    .filter_map(|u| u.strip_prefix(&prefixo))
                    .map(str::to_owned)
                    .collect();
                *ultimas = Some(s.clone());
                (s, true)
            }
            Err(_) => (ultimas.clone().unwrap_or_default(), false),
        }
    }

    /// Unit morreu sem o wrapper gravar o fim (Parar, kill, OOM): fecha o turno.
    fn finalizar(&self, sid: &str, vivas: &HashSet<String>, listou: bool) {
        let arq = self.saida(sid);
        if !listou || vivas.contains(sid) {
            return;
        }
        let Ok(mut f) = fs::File::open(&arq) else {
            return;
        };
        let tam = f.metadata().map(|m| m.len()).unwrap_or(0);
        let ini = tam.saturating_sub(CAUDA);
        let mut cauda = Vec::new();
        if f.seek(SeekFrom::Start(ini)).is_err() || f.read_to_end(&mut cauda).is_err() {
            return;
        }
        let texto = String::from_utf8_lossy(&cauda);
        let ultima = texto.split('\n').rfind(|l| !l.trim().is_empty());
        if let Some(l) = ultima
            && !l.contains("\"type\":\"hds_end\"")
        {
            self.acrescentar(
                sid,
                &json!({"type": "hds_end", "rc": null, "stopped": true}),
            );
        }
    }

    /// Lê o que a saída ganhou desde o `off` do registro: id da sessão do Claude Code, custo e tokens.
    pub fn reconciliar(&self, sid: &str, m: &mut Map<String, Value>) -> bool {
        let off = m.get("off").and_then(Value::as_u64).unwrap_or(0);
        let Ok(mut f) = fs::File::open(self.saida(sid)) else {
            return false;
        };
        let tam = f.metadata().map(|m| m.len()).unwrap_or(0);
        if tam <= off {
            return false;
        }
        let mut dados = Vec::new();
        if f.seek(SeekFrom::Start(off)).is_err() || f.read_to_end(&mut dados).is_err() {
            return false;
        }
        let fim = dados.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        for linha in String::from_utf8_lossy(&dados[..fim]).split('\n') {
            let Ok(Value::Object(ev)) = serde_json::from_str::<Value>(linha) else {
                continue;
            };
            let tipo = ev.get("type").and_then(Value::as_str).unwrap_or_default();
            let modelo = || {
                ev.get("model")
                    .filter(|v| crate::leitura::truthy(v))
                    .cloned()
            };
            match tipo {
                "hds_user" => {
                    let r = ev.get("remote").is_some_and(crate::leitura::truthy);
                    m.insert("lastRemote".into(), Value::Bool(r));
                }
                "system"
                    if ev.get("subtype").and_then(Value::as_str) == Some("init")
                        && ev
                            .get("session_id")
                            .and_then(Value::as_str)
                            .is_some_and(id_claude) =>
                {
                    m.insert("claudeSession".into(), ev["session_id"].clone());
                    if let Some(md) = modelo().or_else(|| m.get("model").cloned()) {
                        m.insert("model".into(), md);
                    }
                }
                "result" => {
                    if let Some(r) = eventos::eventos(linha, false).into_iter().next() {
                        self.aplicar_resultado(sid, m, &r);
                    }
                }
                _ => {}
            }
        }
        m.insert("off".into(), js_num((off + fim as u64) as f64));
        true
    }

    fn aplicar_resultado(&self, sid: &str, m: &mut Map<String, Value>, r: &Value) {
        let custo = r["cost"].as_f64().unwrap_or(0.0);
        let antes = m.get("cost").and_then(Value::as_f64).unwrap_or(0.0);
        m.insert("cost".into(), js_num(((antes + custo) * 1e6).round() / 1e6));
        let ant = m
            .get("tokens")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let mut tokens = Map::new();
        if let Some(t) = r["tokens"].as_object() {
            for (k, v) in t {
                let a = ant.get(k).and_then(Value::as_f64).unwrap_or(0.0);
                tokens.insert(k.clone(), js_num(a + v.as_f64().unwrap_or(0.0)));
            }
        }
        m.insert("tokens".into(), Value::Object(tokens));
        let turnos = m.get("turns").and_then(Value::as_f64).unwrap_or(0.0);
        m.insert("turns".into(), js_num(turnos + 1.0));
        m.insert("updated".into(), js_num(self.agora_s()));
        let ok = if r["ok"].as_bool() == Some(true) {
            "sim"
        } else {
            "não"
        };
        self.anotar(sid, &format!("fim custo={custo:.4} ok={ok}"));
    }

    fn sessoes_sem_trava(&self) -> Map<String, Value> {
        let mut meta = self.carregar();
        let (vivas, listou) = self.ativos();
        let mut sujo = false;
        for (sid, m) in meta.iter_mut() {
            self.finalizar(sid, &vivas, listou);
            if let Some(m) = m.as_object_mut() {
                sujo = self.reconciliar(sid, m) || sujo;
            }
        }
        if sujo {
            let _ = self.gravar(&meta);
        }
        meta
    }

    /// O registro reconciliado com a saída de cada conversa.
    pub fn sessoes(&self) -> Map<String, Value> {
        let _g = TRAVA.lock().unwrap_or_else(|e| e.into_inner());
        self.sessoes_sem_trava()
    }

    fn clone(&self) -> Option<PathBuf> {
        self.srv.clone_principal(&worktree(self.env))
    }

    /// `GET /api/claude`.
    pub fn overview(&self) -> Value {
        let meta = self.sessoes();
        let (vivas, _) = self.ativos();
        let mut itens: Vec<&Map<String, Value>> =
            meta.values().filter_map(Value::as_object).collect();
        let upd = |m: &Map<String, Value>| m.get("updated").and_then(Value::as_f64).unwrap_or(0.0);
        itens.sort_by(|a, b| upd(b).total_cmp(&upd(a)));
        let clone = self.clone().map(|c| {
            c.file_name().map_or_else(
                || c.to_string_lossy().into_owned(),
                |n| n.to_string_lossy().into_owned(),
            )
        });
        let g = |k: &str| self.cfg.get(k).cloned().map_or(Value::Null, Value::String);
        let nulo = |m: &Map<String, Value>, k: &str| m.get(k).cloned().unwrap_or(Value::Null);
        let sessoes: Vec<Value> = itens
            .iter()
            .map(|m| {
                let id = m.get("id").and_then(Value::as_str).unwrap_or_default();
                json!({
                    "id": id, "title": nulo(m, "title"), "created": nulo(m, "created"), "updated": nulo(m, "updated"),
                    "remote": m.get("remote").is_some_and(crate::leitura::truthy),
                    "cost": m.get("cost").cloned().unwrap_or(json!(0)),
                    "tokens": nulo(m, "tokens"), "turns": m.get("turns").cloned().unwrap_or(json!(0)),
                    "running": vivas.contains(id), "claudeSession": nulo(m, "claudeSession"),
                })
            })
            .collect();
        json!({
            "enabled": self.ligado(),
            "max": int_estrito(self.cfg.get("HADES_CHAT_MAX").map(String::as_str), MAX_SIMULTANEAS),
            "active": vivas.len(), "model": g("HADES_MODEL_CHAT"), "effort": g("HADES_EFFORT_CHAT"),
            "remote": false, "clone": clone, "notify": self.cfg.get("HADES_NOTIFY").map(String::as_str) == Some("1"),
            "sessions": sessoes,
        })
    }

    fn bin_claude(&self) -> Option<PathBuf> {
        let conf = self
            .cfg
            .get("HADES_CHAT_BIN")
            .map(String::as_str)
            .unwrap_or_default();
        let casa = self.env.env().home();
        let conf = if conf == "~" {
            casa.to_string_lossy().into_owned()
        } else if let Some(r) = conf.strip_prefix("~/") {
            casa.join(r).to_string_lossy().into_owned()
        } else {
            conf.to_owned()
        };
        if conf.is_empty() {
            self.srv.which("claude")
        } else {
            Some(PathBuf::from(conf))
        }
    }

    /// O provedor do papel CHAT (`HADES_AGENT_PROVIDER_CHAT`, senão `HADES_AGENT_PROVIDER`).
    fn provedor(&self) -> String {
        let ler = |k: &str| {
            self.env
                .env()
                .get(k)
                .map(str::to_owned)
                .or_else(|| self.cfg.get(k).cloned())
                .map(|v| v.trim().to_owned())
                .filter(|v| v == "claude" || v == "agy")
        };
        ler("HADES_AGENT_PROVIDER_CHAT")
            .or_else(|| ler("HADES_AGENT_PROVIDER"))
            .unwrap_or_else(|| "claude".into())
    }

    /// argv do Claude Code interativo para o modo terminal, no clone principal.
    pub fn terminal(&self, retomar: Option<&str>) -> Result<(Vec<String>, PathBuf), ErroChat> {
        let bin = self.bin_claude().filter(|b| executavel(b)).ok_or_else(|| {
            ErroChat::pedido(
                "binário claude não encontrado (Configurações → Sessão Claude → Caminho do claude)",
            )
        })?;
        let clone = self
            .clone()
            .filter(|c| c.exists())
            .ok_or_else(|| ErroChat::pedido("clone principal do repositório não encontrado"))?;
        let r = retomar.filter(|r| {
            !r.is_empty()
                && r.len() <= 64
                && r.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        });
        Ok((argv_interativo(&bin.to_string_lossy(), r), clone))
    }

    fn ambiente(&self) -> Vec<(String, String)> {
        let i = instancia(self.env);
        vec![
            ("PATH".into(), std::env::var("PATH").unwrap_or_default()),
            ("NO_COLOR".into(), "1".into()),
            ("TERM".into(), "dumb".into()),
            (
                "HOME".into(),
                self.env.env().home().to_string_lossy().into_owned(),
            ),
            ("HADES_ID".into(), i.id),
            ("HU".into(), i.hu),
            ("HSLICE".into(), i.slice),
            ("HPROJ".into(), i.project),
            (
                "HADES_WT".into(),
                worktree(self.env).to_string_lossy().into_owned(),
            ),
            (
                "HADES_DATA".into(),
                self.env.data().to_string_lossy().into_owned(),
            ),
        ]
    }

    /// `POST /api/claude/send`: `sid` vazio cria a conversa (ou promove o rascunho `rascunho`); devolve o id.
    pub fn enviar(
        &self,
        sid: Option<&str>,
        texto: &str,
        rascunho: Option<&str>,
        arquivos: &[String],
    ) -> Result<String, ErroChat> {
        let _g = TRAVA.lock().unwrap_or_else(|e| e.into_inner());
        if !self.ligado() {
            return Err(ErroChat::pedido(DESLIGADO));
        }
        let texto = texto.trim();
        if texto.is_empty() {
            return Err(ErroChat::pedido("mensagem vazia"));
        }
        if texto.chars().count() > MAX_TEXTO {
            return Err(ErroChat::pedido(format!(
                "mensagem acima de {MAX_TEXTO} caracteres"
            )));
        }
        if arquivos.len() > anexos::MAX_ARQUIVOS {
            return Err(ErroChat::pedido(format!(
                "no máximo {} anexos por mensagem",
                anexos::MAX_ARQUIVOS
            )));
        }
        if self.provedor() != "claude" {
            return Err(ErroChat::pedido(
                "o chat está no provedor agy: o app nativo só lança o claude; use o painel web",
            ));
        }
        let bin = self.bin_claude().filter(|b| executavel(b)).ok_or_else(|| {
            ErroChat::pedido(
                "binário claude não encontrado (Configurações → Sessão Claude → Caminho do claude)",
            )
        })?;
        let clone = self
            .clone()
            .filter(|c| c.exists())
            .ok_or_else(|| ErroChat::pedido("clone principal do repositório não encontrado"))?;
        let mut meta = self.carregar();
        let sid = sid.filter(|s| !s.is_empty());
        let rascunho = rascunho.filter(|s| !s.is_empty());
        if sid.is_none()
            && let Some(r) = rascunho
            && meta.contains_key(r)
        {
            return Err(ErroChat::pedido("rascunho já virou conversa"));
        }
        let id = sid
            .or(rascunho)
            .map(str::to_owned)
            .unwrap_or_else(|| id_aleatorio(4));
        if !anexos::id_valido(&id) {
            return Err(ErroChat::pedido("sessão inválida"));
        }
        let mut enviado = texto.to_owned();
        if !arquivos.is_empty() {
            let caminhos = self.anexos().resolver(&id, arquivos)?;
            let lista: Vec<String> = caminhos
                .iter()
                .map(|p| format!("- {}", p.display()))
                .collect();
            enviado = format!(
                "{texto}\n\nArquivos anexados (leia pelo caminho):\n{}",
                lista.join("\n")
            );
        }
        let (vivas, listou) = self.ativos();
        if let Some(s) = sid {
            let Some(m) = meta.get_mut(s).and_then(Value::as_object_mut) else {
                return Err(ErroChat::pedido("sessão desconhecida"));
            };
            self.finalizar(s, &vivas, listou);
            self.reconciliar(s, m);
            if vivas.contains(s) {
                return Err(ErroChat::ocupado("essa sessão ainda está respondendo"));
            }
        }
        let limite = int_estrito(
            self.cfg.get("HADES_CHAT_MAX").map(String::as_str),
            MAX_SIMULTANEAS,
        );
        let (vivas, _) = self.ativos();
        if vivas.len() as i64 >= limite {
            return Err(ErroChat::ocupado(format!(
                "já há {limite} sessões respondendo; espere uma terminar ou aumente o limite nas Configurações"
            )));
        }
        let agora = js_num(self.agora_s());
        let criada = sid.is_none();
        if criada {
            meta.insert(
                id.clone(),
                json!({"id": id, "title": titulo_de(texto), "created": agora, "remote": false, "off": 0,
                       "cost": 0, "tokens": {}, "turns": 0}),
            );
        }
        let m = meta
            .get_mut(&id)
            .and_then(Value::as_object_mut)
            .expect("conversa no registro");
        m.insert("updated".into(), agora.clone());
        m.insert("lastRemote".into(), Value::Bool(false));
        let retomar = m
            .get("claudeSession")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let modelo = self
            .cfg
            .get("HADES_MODEL_CHAT")
            .filter(|s| !s.is_empty())
            .map_or(MODELO_PADRAO, String::as_str);
        let esforco = self
            .cfg
            .get("HADES_EFFORT_CHAT")
            .filter(|s| !s.is_empty())
            .map_or(ESFORCO_PADRAO, String::as_str);
        let argv = argv_claude(&bin.to_string_lossy(), modelo, esforco, retomar.as_deref());
        let (out, inp) = (self.saida(&id), self.entrada(&id));
        // a mensagem entra pelo stdin: no argv, um texto começando com "-" viraria opção do claude
        let grava_in = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&inp)
            .and_then(|mut f| f.write_all(enviado.as_bytes()));
        grava_in.map_err(|e| ErroChat::pedido(e.to_string()))?;
        let _ = fs::set_permissions(&inp, fs::Permissions::from_mode(0o600));
        self.acrescentar(
            &id,
            &json!({"type": "hds_user", "text": enviado, "remote": false, "ts": agora}),
        );
        let _ = fs::set_permissions(&out, fs::Permissions::from_mode(0o600));
        let lanca = argv_lancamento(
            &format!("{}-{id}", self.unidade),
            &clone,
            &inp,
            &out,
            &self.ambiente(),
            &argv,
        );
        let r = self.srv.rodar(&lanca);
        let falha = match r {
            Ok((0, _)) => None,
            Ok((_, err)) => Some(err.trim().chars().take(300).collect::<String>()),
            Err(e) => Some(e),
        };
        if let Some(err) = falha {
            if criada {
                meta.remove(&id);
                let _ = fs::remove_file(&out);
                let _ = fs::remove_file(&inp);
                let _ = self.gravar(&meta);
            } else {
                self.acrescentar(&id, &json!({"type": "hds_end", "rc": 127}));
            }
            return Err(ErroChat::pedido(format!("systemd-run falhou: {err}")));
        }
        self.gravar(&meta).map_err(ErroChat::pedido)?;
        self.anotar(&id, "envio");
        Ok(id)
    }

    /// `POST /api/claude/stop`.
    pub fn parar(&self, sid: &str) -> Result<(), ErroChat> {
        let _g = TRAVA.lock().unwrap_or_else(|e| e.into_inner());
        if !self.carregar().contains_key(sid) {
            return Err(ErroChat::pedido("sessão desconhecida"));
        }
        self.srv.parar(&format!("{}-{sid}", self.unidade));
        let (v, l) = self.ativos();
        self.finalizar(sid, &v, l);
        Ok(())
    }

    /// `POST /api/claude/delete`: só o registro e a nossa saída; o transcript do Claude Code fica.
    pub fn apagar(&self, sid: &str) -> Result<(), ErroChat> {
        let _g = TRAVA.lock().unwrap_or_else(|e| e.into_inner());
        let mut meta = self.carregar();
        if !meta.contains_key(sid) {
            return Err(ErroChat::pedido("sessão desconhecida"));
        }
        if self.ativos().0.contains(sid) {
            return Err(ErroChat::ocupado(
                "pare a resposta antes de apagar a sessão",
            ));
        }
        meta.remove(sid);
        self.gravar(&meta).map_err(ErroChat::pedido)?;
        let _ = fs::remove_file(self.saida(sid));
        let _ = fs::remove_file(self.entrada(sid));
        self.anexos().remover(sid);
        Ok(())
    }

    /// `POST /api/claude/attach`, do disco: `id` é a conversa ou o rascunho; sem id nasce um rascunho.
    pub fn anexar(&self, id: Option<&str>, origem: &Path) -> Result<Value, Recusa> {
        if !self.ligado() {
            return Err(Recusa {
                codigo: anexos::codigos::DESLIGADO,
                mensagem: DESLIGADO.into(),
            });
        }
        let limite = anexos::limite_bytes(self.cfg.get("HADES_CHAT_ATTACH_MB").map(String::as_str));
        let dado = id.filter(|s| !s.is_empty());
        let id = dado.map(str::to_owned).unwrap_or_else(|| id_aleatorio(4));
        let ax = self.anexos();
        if dado.is_some() && !(self.carregar().contains_key(&id) || ax.existe(&id)) {
            return Err(Recusa {
                codigo: anexos::codigos::SESSAO,
                mensagem: "sessão desconhecida".into(),
            });
        }
        let g = ax.guardar(&id, origem, limite, &id_aleatorio(2))?;
        self.anotar(
            &id,
            &format!("anexo nome={} bytes={} tipo={}", g.nome, g.bytes, g.tipo),
        );
        let meta = self.carregar();
        ax.varrer(|d| meta.contains_key(d), SystemTime::now());
        Ok(json!({
            "id": id, "draft": !meta.contains_key(&id), "file": g.arquivo, "name": g.nome,
            "bytes": g.bytes, "kind": g.tipo, "path": g.caminho.to_string_lossy(),
        }))
    }

    /// Offset do último `hds_user` da saída (onde a mensagem em curso começa), ou `None`.
    pub fn ultimo_usuario(&self, sid: &str) -> Option<u64> {
        let dados = fs::read(self.saida(sid)).ok()?;
        let agulha = b"{\"type\":\"hds_user\"";
        dados
            .windows(agulha.len())
            .rposition(|w| w == agulha)
            .map(|i| i as u64)
    }

    /// Eventos novos a partir de `off` e o novo offset; deltas só a partir de `delta_de` (a mensagem em curso).
    pub fn ler_eventos(
        &self,
        sid: &str,
        off: u64,
        delta_de: Option<u64>,
    ) -> (Vec<(u64, Value)>, u64) {
        let Ok(mut f) = fs::File::open(self.saida(sid)) else {
            return (Vec::new(), off);
        };
        let mut dados = Vec::new();
        if f.seek(SeekFrom::Start(off)).is_err()
            || Read::take(&mut f, BLOCO).read_to_end(&mut dados).is_err()
        {
            return (Vec::new(), off);
        }
        let mut evs = Vec::new();
        let mut pos = off;
        let mut de = 0usize;
        while let Some(nl) = dados[de..].iter().position(|b| *b == b'\n') {
            let fim = de + nl + 1;
            let inicio = pos;
            pos += (fim - de) as u64;
            let linha = String::from_utf8_lossy(&dados[de..fim]);
            let deltas = delta_de.is_some_and(|d| inicio >= d);
            for e in eventos::eventos(&linha, deltas) {
                evs.push((pos, e));
            }
            de = fim;
        }
        (evs, pos)
    }

    /// Começo do fluxo da conversa (`stream`): `None` se ela não existe; senão de onde valem os deltas.
    pub fn abrir(&self, sid: &str) -> Option<Option<u64>> {
        if !anexos::id_valido(sid) || !self.sessoes().contains_key(sid) {
            return None;
        }
        Some(
            self.ativos()
                .0
                .contains(sid)
                .then(|| self.ultimo_usuario(sid).unwrap_or(0)),
        )
    }

    /// Uma volta do laço do `stream`: lê o que há; sem nada novo e sem unit viva, fecha o turno e acaba.
    pub fn passo(&self, sid: &str, off: u64, delta_de: Option<u64>) -> Passo {
        let rodando = self.ativos().0.contains(sid);
        let (mut evs, mut off) = self.ler_eventos(sid, off, delta_de);
        if !evs.is_empty() || rodando {
            return Passo {
                eventos: evs,
                offset: off,
                fim: false,
            };
        }
        {
            let _g = TRAVA.lock().unwrap_or_else(|e| e.into_inner());
            let (v, l) = self.ativos();
            self.finalizar(sid, &v, l);
        }
        let (mais, o) = self.ler_eventos(sid, off, delta_de);
        evs.extend(mais);
        off = o;
        let _ = self.sessoes();
        Passo {
            eventos: evs,
            offset: off,
            fim: true,
        }
    }
}

/// A instância como o `panelEnv` do TS: `HADES_ID` do ambiente, senão o do `$D/env.sh`.
pub fn instancia(env: &PanelEnv) -> Instancia {
    let raw = env
        .env()
        .get("HADES_ID")
        .map(str::to_owned)
        .or_else(|| {
            hades_core::config::read_env_sh(env.data())
                .get("HADES_ID")
                .map(str::to_owned)
        })
        .unwrap_or_default();
    Instancia::com_id(&raw)
}

#[cfg(test)]
mod tests;
