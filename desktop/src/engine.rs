//! O motor do Open-LLMs neste PC: o app liga o `open-llms api` sozinho, numa
//! porta livre, e ele desliga junto quando o app fecha (a entrada padrao dele
//! acaba). Daqui saem as IAs do catalogo, o estado do PC e a memoria.
use serde::Deserialize;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

/// Id do provedor embutido.
pub const PROVIDER: &str = "open-llms";

/// Uma IA do catalogo, como o /v1/models conta.
#[derive(Deserialize, Clone, Debug, Default)]
#[allow(dead_code)] // campos que o servidor manda e o app ainda nao mostra
pub struct CatModel {
    #[serde(default)]
    pub id: String,
    pub nome: String,
    #[serde(default)]
    pub familia: String,
    #[serde(default)]
    pub forte: String,
    #[serde(default)]
    pub tamanho_gb: f64,
    #[serde(default)]
    pub ram_min_gb: f64,
    /// 0 cabe, 1 apertado, 2 nao cabe
    #[serde(default)]
    pub cabe: u8,
    #[serde(default)]
    pub baixada: bool,
    #[serde(default)]
    pub motor_proprio: bool,
    #[serde(default)]
    pub convertida: bool,
    #[serde(default)]
    pub carregada: bool,
    /// Entende imagens.
    #[serde(default)]
    pub visao: bool,
    /// Trazida pela pessoa, e o arquivo dela neste PC (se nao foi baixada).
    #[serde(default)]
    pub minha: bool,
    #[serde(default)]
    pub arquivo: String,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct Pc {
    #[serde(default)]
    pub cpu: String,
    #[serde(default)]
    pub threads: u32,
    #[serde(default)]
    pub ram_gb: f64,
}

/// O que o /v1/status conta.
#[derive(Deserialize, Clone, Debug, Default)]
#[allow(dead_code)]
pub struct Status {
    #[serde(default)]
    pub versao: String,
    #[serde(default)]
    pub ativa: String,
    #[serde(default)]
    pub fazendo: String,
    #[serde(default)]
    pub pasta: String,
    #[serde(default)]
    pub pc: Pc,
    #[serde(default)]
    pub contexto_max: u32,
}

pub enum EngineEvent {
    Ready,
    Stopped(String),
    /// O motor que faltava foi baixado (ou nao deu).
    Fetched(Result<(), String>),
}

pub struct Engine {
    child: Option<Child>,
    _stdin: Option<ChildStdin>,
    pub port: u16,
    pub exe: Option<PathBuf>,
    pub ready: bool,
    /// Por que nao esta rodando ("" se esta).
    pub error: String,
    /// Baixando o motor que faltava.
    pub fetching: bool,
}

impl Engine {
    pub fn new() -> Engine {
        Engine {
            child: None,
            _stdin: None,
            port: 0,
            exe: find_exe(),
            ready: false,
            error: String::new(),
            fetching: false,
        }
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.port)
    }

    /// Liga o servidor. `event` recebe quando ele fica pronto ou para.
    pub fn start(&mut self, event: impl Fn(EngineEvent) + Send + Clone + 'static) {
        self.stop();
        self.ready = false;
        self.exe = find_exe();
        let Some(exe) = self.exe.clone() else {
            self.error = "Não achei o Open-LLMs neste PC. Instale pelo README (um comando) e abra o app de novo.".into();
            return;
        };
        let port = match std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()) {
            Ok(a) => a.port(),
            Err(e) => {
                self.error = format!("Não consegui reservar uma porta: {e}");
                return;
            }
        };
        let mut cmd = Command::new(&exe);
        cmd.args(["api", "--porta", &port.to_string(), "--com-o-app"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // sem janela de terminal
        }
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                self.error = format!("Não consegui abrir {}: {e}", exe.display());
                return;
            }
        };
        let out = child.stdout.take();
        let mut err = child.stderr.take();
        let ev = event.clone();
        std::thread::spawn(move || {
            if let Some(out) = out {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    if line.contains("Open-LLMs API em") {
                        ev(EngineEvent::Ready);
                    }
                }
            }
            let mut msg = String::new();
            if let Some(e) = err.as_mut() {
                let _ = e.read_to_string(&mut msg);
            }
            let msg = msg
                .lines()
                .filter(|l| !l.trim().is_empty())
                .last()
                .unwrap_or("")
                .trim()
                .to_string();
            event(EngineEvent::Stopped(msg));
        });
        self._stdin = child.stdin.take();
        self.child = Some(child);
        self.port = port;
        self.error.clear();
    }

    pub fn stop(&mut self) {
        self._stdin = None; // fecha a entrada: o servidor desliga sozinho
        if let Some(mut c) = self.child.take() {
            let t = std::time::Instant::now();
            while t.elapsed() < std::time::Duration::from_millis(1500) {
                if matches!(c.try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            let _ = c.kill();
            let _ = c.wait();
        }
        self.ready = false;
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn exe_name() -> &'static str {
    if cfg!(windows) {
        "open-llms.exe"
    } else {
        "open-llms"
    }
}

fn is_file(p: &Path) -> bool {
    p.is_file()
}

/// Acha o open-llms: quem abriu o app avisa (OPEN_LLMS_EXE); senao ao lado
/// do app, no PATH ou onde o instalador poe.
pub fn find_exe() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("OPEN_LLMS_EXE") {
        let p = PathBuf::from(p);
        if is_file(&p) {
            return Some(p);
        }
    }
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
    {
        let p = dir.join(exe_name());
        if is_file(&p) {
            return Some(p);
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&path) {
            let p = d.join(exe_name());
            if is_file(&p) {
                return Some(p);
            }
        }
    }
    let mut extra = Vec::new();
    if let Some(d) = dirs::data_local_dir() {
        extra.push(d.join("Programs").join("open-llms").join(exe_name()));
    }
    if let Some(h) = dirs::home_dir() {
        extra.push(h.join(".local").join("bin").join(exe_name()));
    }
    extra.push(PathBuf::from("/usr/local/bin").join(exe_name()));
    extra.into_iter().find(|p| is_file(p))
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(10))
        .build()
}

/// A resposta do motor, ou o motivo que ele deu para recusar.
fn answer(r: Result<ureq::Response, ureq::Error>) -> Result<ureq::Response, String> {
    match r {
        Ok(r) => Ok(r),
        Err(ureq::Error::Status(code, r)) => {
            let body = r.into_string().unwrap_or_default();
            Err(serde_json::from_str::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v.pointer("/error/message")?.as_str().map(String::from))
                .unwrap_or_else(|| format!("o motor respondeu {code}")))
        }
        Err(e) => Err(format!("não consegui falar com o motor: {e}")),
    }
}

/// Pedidos que podem esperar a IA terminar uma resposta, ou a internet.
fn patient() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(600))
        .build()
}

pub enum Spoken {
    Step(String),
    Wav(Vec<u8>),
}

fn step(v: &serde_json::Value) -> Option<String> {
    let s = v["status"].as_str()?;
    let (n, all) = (
        v["feito"].as_f64().unwrap_or(0.0),
        v["total"].as_f64().unwrap_or(0.0),
    );
    Some(if all > 0.0 {
        format!("{s} {:.0}%", 100.0 * n / all)
    } else {
        s.into()
    })
}

/// Pede ao motor para ler um texto em voz alta. on recebe o andamento e cada
/// frase, em WAV; se devolver false, para.
pub fn speak(
    base: &str,
    text: &str,
    voice: &str,
    mut on: impl FnMut(Spoken) -> bool,
) -> Result<(), String> {
    use base64::Engine as _;
    use std::io::BufRead;
    let r = ureq::AgentBuilder::new()
        .timeout_read(std::time::Duration::from_secs(300))
        .build()
        .post(&format!("{base}/falar"))
        .send_json(serde_json::json!({"input": text, "voice": voice}));
    for line in std::io::BufReader::new(answer(r)?.into_reader()).lines() {
        let line = line.map_err(|e| format!("o motor parou no meio: {e}"))?;
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        if let Some(e) = v["erro"].as_str() {
            return Err(e.into());
        }
        if v["fim"] == true {
            return Ok(());
        }
        let ev = if let Some(w) = v["wav"].as_str() {
            Spoken::Wav(
                base64::engine::general_purpose::STANDARD
                    .decode(w)
                    .map_err(|e| e.to_string())?,
            )
        } else if let Some(s) = step(&v) {
            Spoken::Step(s)
        } else {
            continue;
        };
        if !on(ev) {
            return Ok(());
        }
    }
    Err("o motor parou no meio".into())
}

/// Pede ao motor para criar uma imagem. Devolve o PNG e o pedido em ingles;
/// on recebe o andamento e, se devolver false, para.
pub fn draw(
    base: &str,
    body: &serde_json::Value,
    mut on: impl FnMut(String, u64, u64) -> bool,
) -> Result<(Vec<u8>, String), String> {
    use base64::Engine as _;
    use std::io::BufRead;
    let r = ureq::AgentBuilder::new()
        .timeout_read(std::time::Duration::from_secs(900))
        .build()
        .post(&format!("{base}/desenhar"))
        .send_json(body);
    for line in std::io::BufReader::new(answer(r)?.into_reader()).lines() {
        let line = line.map_err(|e| format!("o motor parou no meio: {e}"))?;
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        if let Some(e) = v["erro"].as_str() {
            return Err(e.into());
        }
        if let Some(b) = v["imagem"].as_str() {
            let png = base64::engine::general_purpose::STANDARD
                .decode(b)
                .map_err(|e| e.to_string())?;
            return Ok((png, v["pedido"].as_str().unwrap_or_default().into()));
        }
        let (n, all) = (&v["feito"], &v["total"]);
        if !on(
            v["status"].as_str().unwrap_or("Desenhando").into(),
            n.as_u64().unwrap_or(0),
            all.as_u64().unwrap_or(0),
        ) {
            return Err("Você parou a criação da imagem.".into());
        }
    }
    Err("o motor parou no meio".into())
}

/// Pede ao motor para ler um documento ou um audio deste PC. Devolve o texto e
/// se era audio; on recebe o andamento.
pub fn read_file(
    base: &str,
    path: &std::path::Path,
    mut on: impl FnMut(String),
) -> Result<(String, bool), String> {
    use std::io::BufRead;
    // sem limite no total: um audio de uma hora demora
    let r = ureq::AgentBuilder::new()
        .timeout_read(std::time::Duration::from_secs(900))
        .build()
        .post(&format!("{base}/ler"))
        .send_json(serde_json::json!({"caminho": path.display().to_string()}));
    for line in std::io::BufReader::new(answer(r)?.into_reader()).lines() {
        let line = line.map_err(|e| format!("o motor parou no meio: {e}"))?;
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        if let Some(e) = v["erro"].as_str() {
            return Err(e.into());
        }
        if let Some(t) = v["texto"].as_str() {
            return Ok((t.into(), v["tipo"] == "audio"));
        }
        if let Some(s) = step(&v) {
            on(s);
        }
    }
    Err("o motor parou no meio".into())
}

pub fn get<T: serde::de::DeserializeOwned>(url: &str, q: &[(&str, &str)]) -> Result<T, String> {
    let mut r = patient().get(url);
    for (k, v) in q {
        r = r.query(k, v);
    }
    answer(r.call())?.into_json().map_err(|e| e.to_string())
}

pub fn post(url: &str, body: serde_json::Value) -> Result<serde_json::Value, String> {
    answer(patient().post(url).send_json(body))?
        .into_json()
        .map_err(|e| e.to_string())
}

pub fn delete(url: &str) -> Result<(), String> {
    answer(patient().delete(url).call()).map(|_| ())
}

pub fn models(base: &str) -> Result<Vec<CatModel>, String> {
    #[derive(Deserialize)]
    struct Item {
        id: String,
        open_llms: CatModel,
    }
    #[derive(Deserialize)]
    struct List {
        data: Vec<Item>,
    }
    let l: List = agent()
        .get(&format!("{base}/models"))
        .call()
        .map_err(|e| e.to_string())?
        .into_json()
        .map_err(|e| e.to_string())?;
    Ok(l.data
        .into_iter()
        .map(|i| {
            let mut m = i.open_llms;
            m.id = i.id;
            m
        })
        .collect())
}

pub fn status(base: &str) -> Result<Status, String> {
    agent()
        .get(&format!("{base}/status"))
        .call()
        .map_err(|e| e.to_string())?
        .into_json()
        .map_err(|e| e.to_string())
}

// ---------- memoria (o mesmo arquivo que o open-llms usa) ----------

pub fn memory_path(home: &str) -> PathBuf {
    Path::new(home).join("memoria.txt")
}

pub fn memory_load(home: &str) -> Vec<String> {
    std::fs::read_to_string(memory_path(home))
        .map(|t| {
            t.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

pub fn memory_save(home: &str, facts: &[String]) -> Result<(), String> {
    std::fs::create_dir_all(home).map_err(|e| e.to_string())?;
    let mut text = String::new();
    for f in facts {
        let f = f.split_whitespace().collect::<Vec<_>>().join(" ");
        if !f.is_empty() {
            text.push_str(&f);
            text.push('\n');
        }
    }
    let path = memory_path(home);
    let tmp = path.with_extension("txt.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

/// Guarda um fato novo (com a primeira letra maiuscula, como o open-llms faz).
pub fn memory_add(home: &str, fact: &str) -> Result<bool, String> {
    let fact = fact.split_whitespace().collect::<Vec<_>>().join(" ");
    let fact = fact.trim_end_matches(['.', ' ']).to_string();
    if fact.is_empty() {
        return Ok(false);
    }
    let mut c = fact.chars();
    let fact: String = c
        .next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default();
    let mut facts = memory_load(home);
    if facts
        .iter()
        .any(|f| f.to_lowercase() == fact.to_lowercase())
    {
        return Ok(false);
    }
    facts.push(fact);
    memory_save(home, &facts).map(|_| true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memoria() {
        let dir = std::env::temp_dir().join(format!("olm-mem-{}", std::process::id()));
        let home = dir.display().to_string();
        assert!(memory_add(&home, "  moro   em Recife. ").unwrap());
        assert!(!memory_add(&home, "Moro em recife").unwrap());
        assert!(memory_add(&home, "gosto de Go").unwrap());
        assert_eq!(memory_load(&home), vec!["Moro em Recife", "Gosto de Go"]);
        let mut f = memory_load(&home);
        f.remove(0);
        memory_save(&home, &f).unwrap();
        assert_eq!(memory_load(&home), vec!["Gosto de Go"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn le_os_modelos() {
        let j = r#"{"object":"list","data":[{"id":"qwen3-4b","object":"model","open_llms":{"nome":"Qwen3 4B","familia":"Qwen3","tamanho_gb":2.5,"ram_min_gb":6,"cabe":0,"baixada":true,"motor_proprio":true,"convertida":false,"carregada":false,"forte":"x"}}]}"#;
        #[derive(Deserialize)]
        struct Item {
            id: String,
            open_llms: CatModel,
        }
        #[derive(Deserialize)]
        struct List {
            data: Vec<Item>,
        }
        let l: List = serde_json::from_str(j).unwrap();
        assert_eq!(l.data[0].id, "qwen3-4b");
        assert!(l.data[0].open_llms.baixada);
        assert_eq!(l.data[0].open_llms.ram_min_gb, 6.0);
    }
}
