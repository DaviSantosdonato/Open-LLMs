//! Comandos, o Python do caderno e a leitura de paginas.
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(windows)]
use std::os::windows::process::CommandExt;
#[cfg(windows)]
const NO_WINDOW: u32 = 0x0800_0000;

#[cfg(not(windows))]
fn shell(cmd: &str) -> (Command, Option<std::path::PathBuf>) {
    let mut c = Command::new("sh");
    c.arg("-c").arg(cmd);
    (c, None)
}

/// O terminal do app: no Windows e o PowerShell (o que as IAs costumam escrever),
/// com a saida em UTF-8. O comando vai num .ps1 temporario (apagado depois), entao
/// aspas e simbolos nao se perdem e os erros saem como texto.
#[cfg(windows)]
fn shell(cmd: &str) -> (Command, Option<std::path::PathBuf>) {
    use std::sync::atomic::AtomicU64;
    static N: AtomicU64 = AtomicU64::new(0);
    let script = format!(
        "$ProgressPreference='SilentlyContinue'
[Console]::OutputEncoding=[Text.Encoding]::UTF8
$OutputEncoding=[Text.Encoding]::UTF8
# arquivos lidos e gravados em UTF-8 (o PowerShell do Windows usa a pagina antiga)
$PSDefaultParameterValues['*:Encoding']='utf8'
$global:LASTEXITCODE=$null
{cmd}
if (-not $?) {{ if ($LASTEXITCODE) {{ exit $LASTEXITCODE }} else {{ exit 1 }} }}
if ($LASTEXITCODE) {{ exit $LASTEXITCODE }}
"
    );
    let path = std::env::temp_dir().join(format!(
        "open-llms-cmd-{}-{}.ps1",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let mut bytes = vec![0xEF, 0xBB, 0xBF]; // com BOM: o PowerShell 5 le como UTF-8
    bytes.extend_from_slice(script.as_bytes());
    let _ = std::fs::write(&path, bytes);
    let mut c = Command::new("powershell");
    c.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-File",
    ])
    .arg(&path);
    c.creation_flags(NO_WINDOW);
    (c, Some(path))
}

pub const MAX_OUTPUT: usize = 20_000;

pub fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let head: String = s.chars().take(max).collect();
    format!("{head}\n… (saída cortada em {max} caracteres)")
}

/// Quanto um comando pode demorar. Passou disso, para com o que ja escreveu.
pub const CMD_LIMIT: Duration = Duration::from_secs(600);

/// Roda um comando na pasta e devolve tudo o que ele escreveu e o codigo de saida.
pub fn run_command(cmd: &str, cwd: &Path) -> String {
    run_until(cmd, cwd, CMD_LIMIT, &AtomicBool::new(false))
}

/// Encerra o programa e tudo o que ele abriu.
fn kill_tree(child: &mut Child) {
    #[cfg(windows)]
    let _ = Command::new("taskkill")
        .args(["/T", "/F", "/PID", &child.id().to_string()])
        .creation_flags(NO_WINDOW)
        .output();
    #[cfg(not(windows))]
    let _ = Command::new("kill")
        .args(["-KILL", "--", &format!("-{}", child.id())])
        .stderr(Stdio::null())
        .status();
    let _ = child.kill();
    let _ = child.wait();
}

/// Guarda o que chega de uma saida do programa, ate o fim dela. So o comeco
/// fica na memoria: um programa em circulo pode escrever sem parar.
fn collect(mut from: impl Read + Send + 'static) -> (Arc<Mutex<Vec<u8>>>, Arc<AtomicBool>) {
    let buf = Arc::new(Mutex::new(Vec::new()));
    let end = Arc::new(AtomicBool::new(false));
    let (b, e) = (buf.clone(), end.clone());
    std::thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        while let Ok(n) = from.read(&mut chunk) {
            if n == 0 {
                break;
            }
            let mut v = b.lock().unwrap();
            if v.len() < MAX_OUTPUT * 4 {
                v.extend_from_slice(&chunk[..n]);
            }
        }
        e.store(true, Ordering::Relaxed);
    });
    (buf, end)
}

/// Como o run_command, mas para em `limit` ou quando `stop` virar verdadeiro.
pub fn run_until(cmd: &str, cwd: &Path, limit: Duration, stop: &AtomicBool) -> String {
    let (mut c, tmp) = shell(cmd);
    // programas em Python escrevem com acento certo na saida
    c.env("PYTHONIOENCODING", "utf-8").env("PYTHONUTF8", "1");
    #[cfg(not(windows))]
    {
        use std::os::unix::process::CommandExt;
        c.process_group(0); // para encerrar junto o que o comando abrir
    }
    let spawned = c
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match spawned {
        Ok(c) => c,
        Err(e) => {
            if let Some(t) = tmp {
                let _ = std::fs::remove_file(t);
            }
            return format!("Não consegui rodar o comando: {e}");
        }
    };
    let (out, out_end) = collect(child.stdout.take().expect("saida ligada acima"));
    let (err, err_end) = collect(child.stderr.take().expect("saida ligada acima"));
    let start = Instant::now();
    let (mut code, mut why) = (-1, "");
    loop {
        match child.try_wait() {
            Ok(Some(st)) => {
                code = st.code().unwrap_or(-1);
                break;
            }
            Ok(None) if stop.load(Ordering::Relaxed) => why = "parado por você",
            Ok(None) if start.elapsed() >= limit => why = "parado: passou do tempo limite",
            Ok(None) => {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            }
            Err(_) => {}
        }
        kill_tree(&mut child);
        break;
    }
    // um programa deixado em segundo plano segura a saida aberta: nao espera por ele
    let end = Instant::now();
    while !(out_end.load(Ordering::Relaxed) && err_end.load(Ordering::Relaxed))
        && end.elapsed() < Duration::from_millis(500)
    {
        std::thread::sleep(Duration::from_millis(5));
    }
    if let Some(t) = tmp {
        let _ = std::fs::remove_file(t);
    }
    let mut s = String::from_utf8_lossy(&out.lock().unwrap()).to_string();
    let err = String::from_utf8_lossy(&err.lock().unwrap()).to_string();
    if !err.trim().is_empty() {
        if !s.is_empty() && !s.ends_with('\n') {
            s.push('\n');
        }
        s.push_str(&err);
    }
    let s = clip(s.trim_end(), MAX_OUTPUT);
    if !why.is_empty() {
        format!("{s}\n[{why}]")
    } else if code != 0 {
        format!("{s}\n[código de saída {code}]")
    } else {
        s
    }
}

const KERNEL: &str = r#"
import sys, json, io, ast, contextlib, traceback
g = {"__name__": "__main__"}
for line in sys.stdin:
    try:
        req = json.loads(line)
    except Exception:
        continue
    out = io.StringIO()
    try:
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(out):
            tree = ast.parse(req["code"], mode="exec")
            last = None
            if tree.body and isinstance(tree.body[-1], ast.Expr):
                last = ast.Expression(tree.body.pop().value)
            exec(compile(tree, "<cell>", "exec"), g)
            if last is not None:
                v = eval(compile(last, "<cell>", "eval"), g)
                if v is not None:
                    print(repr(v))
    except SyntaxError as e:
        out.write("".join(traceback.format_exception_only(type(e), e)))
    except BaseException as e:
        # so os passos do codigo da celula, sem a parte do proprio caderno
        tb = e.__traceback__
        while tb is not None and tb.tb_frame.f_code.co_filename != "<cell>":
            tb = tb.tb_next
        out.write("".join(traceback.format_exception(type(e), e, tb)))
    sys.__stdout__.write(json.dumps({"id": req.get("id"), "out": out.getvalue()}) + "\n")
    sys.__stdout__.flush()
"#;

/// A running Python process that keeps a notebook's variables between cells.
pub struct Kernel {
    child: Child,
    stdin: ChildStdin,
}

impl Kernel {
    pub fn start(
        cwd: &Path,
        mut on_result: impl FnMut(u64, String) + Send + 'static,
    ) -> Result<Kernel, String> {
        let mut last_err = String::new();
        for exe in ["python", "py", "python3"] {
            let mut c = Command::new(exe);
            c.arg("-u").arg("-c").arg(KERNEL).current_dir(cwd);
            c.stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            // acentos certos na saida, em qualquer Windows
            c.env("PYTHONIOENCODING", "utf-8").env("PYTHONUTF8", "1");
            #[cfg(windows)]
            c.creation_flags(NO_WINDOW);
            match c.spawn() {
                Ok(mut child) => {
                    // o "python" da loja do Windows abre e fecha na hora quando o Python nao
                    // esta instalado: nesse caso tenta o proximo
                    std::thread::sleep(std::time::Duration::from_millis(400));
                    if let Ok(Some(st)) = child.try_wait() {
                        last_err = format!("{exe} fechou na hora ({st})");
                        continue;
                    }
                    let stdin = child.stdin.take().ok_or("no input")?;
                    let stdout = child.stdout.take().ok_or("no output")?;
                    std::thread::spawn(move || {
                        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) {
                                let id = v.get("id").and_then(|i| i.as_u64()).unwrap_or(0);
                                let out = v
                                    .get("out")
                                    .and_then(|o| o.as_str())
                                    .unwrap_or("")
                                    .to_string();
                                on_result(id, out);
                            }
                        }
                    });
                    return Ok(Kernel { child, stdin });
                }
                Err(e) => last_err = e.to_string(),
            }
        }
        Err(format!("Não achei o Python neste PC ({last_err}). Instale o Python para rodar as células do caderno."))
    }

    pub fn run(&mut self, id: u64, code: &str) -> Result<(), String> {
        let line = serde_json::json!({"id": id, "code": code}).to_string();
        writeln!(self.stdin, "{line}").map_err(|e| e.to_string())?;
        self.stdin.flush().map_err(|e| e.to_string())
    }

    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for Kernel {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

/// O caminho a partir da pasta de trabalho, quando a IA escreve o caminho
/// completo de um arquivo que fica dentro dela.
fn inside(dir: &Path, path: &str) -> Option<String> {
    let base = dir.display().to_string().replace('\\', "/");
    let base = base.trim_start_matches("//?/").trim_end_matches('/');
    let head = path.get(..base.len())?;
    let same = if cfg!(windows) {
        head.to_lowercase() == base.to_lowercase()
    } else {
        head == base
    };
    let rest = path[base.len()..].strip_prefix('/')?;
    same.then(|| rest.to_string())
}

/// Separa "caminho\nconteudo". Caminho que saia da pasta de trabalho e recusado.
fn target<'a>(dir: &Path, spec: &'a str) -> Result<(String, std::path::PathBuf, &'a str), String> {
    let (rel, content) = spec.split_once('\n').unwrap_or((spec, ""));
    let rel = rel.trim().replace('\\', "/");
    let rel = inside(dir, &rel).unwrap_or(rel);
    let p = Path::new(&rel);
    let escapes = p.is_absolute()
        || rel.contains(':')
        || rel.starts_with('/')
        || p.components().any(|c| {
            !matches!(
                c,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        });
    if rel.is_empty() || escapes {
        return Err(format!("Não gravei {rel}: o arquivo precisa ficar dentro da pasta de trabalho (caminho relativo, sem ..)."));
    }
    let path = dir.join(&rel);
    Ok((rel, path, content))
}

/// Acrescenta no fim de um arquivo, sem mexer no que ja tem.
pub fn append_file(dir: &Path, spec: &str) -> String {
    let (rel, path, content) = match target(dir, spec) {
        Ok(x) => x,
        Err(e) => return e,
    };
    if !path.exists() {
        return write_file(dir, spec);
    }
    let old = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) => return format!("Não consegui ler {rel}: {e}"),
    };
    // segue o fim de linha do arquivo (o Bloco de Notas usa CRLF)
    let nl = if old.windows(2).any(|w| w == b"\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut add = String::new();
    if !old.is_empty() && !old.ends_with(b"\n") {
        add.push_str(nl);
    }
    // um titulo de Markdown precisa de uma linha em branco antes
    let gap = old.ends_with(b"\n\n") || old.ends_with(b"\r\n\r\n") || old.is_empty();
    if content.starts_with('#') && rel.to_lowercase().ends_with(".md") && !gap {
        add.push_str(nl);
    }
    for l in content.lines() {
        add.push_str(l);
        add.push_str(nl);
    }
    let r = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .and_then(|mut f| std::io::Write::write_all(&mut f, add.as_bytes()));
    match r {
        Ok(()) => format!("Acrescentei no fim de {rel}. O resto não mudou."),
        Err(e) => format!("Não consegui gravar {rel}: {e}"),
    }
}

/// Grava um arquivo do agente ("caminho\nconteudo") dentro da pasta de trabalho.
pub fn write_file(dir: &Path, spec: &str) -> String {
    let (rel, path, content) = match target(dir, spec) {
        Ok(x) => x,
        Err(e) => return e,
    };
    if let Some(parent) = path.parent() {
        if let Err(e) = std::fs::create_dir_all(parent) {
            return format!("Não consegui criar a pasta de {rel}: {e}");
        }
    }
    let existed = path.exists();
    let mut body = content.to_string();
    if !body.is_empty() && !body.ends_with('\n') {
        body.push('\n');
    }
    match std::fs::write(&path, &body) {
        Ok(_) => {
            let n = body.lines().count();
            format!(
                "{} {rel} ({n} {}).",
                if existed { "Reescrevi" } else { "Criei" },
                if n == 1 { "linha" } else { "linhas" }
            )
        }
        Err(e) => format!("Não consegui gravar {rel}: {e}"),
    }
}

/// A marca de um arquivo recusado, para reconhecer se ele vier igual.
pub fn refused_mark(spec: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    spec.trim_end().hash(&mut h);
    format!("recusado {:x}\n", h.finish())
}

/// O texto novo mantem pelo menos metade das linhas do antigo: e uma mudanca
/// no arquivo de verdade, e nao um conteudo inventado.
fn keeps(old: &[u8], new: &str) -> bool {
    let old = String::from_utf8_lossy(old);
    // chaves e colchetes sozinhos aparecem em qualquer arquivo
    let real = |l: &&str| l.chars().any(char::is_alphanumeric);
    let new: std::collections::HashSet<&str> = new.lines().map(str::trim).collect();
    let lines: Vec<&str> = old.lines().map(str::trim).filter(real).collect();
    let kept = lines.iter().filter(|l| new.contains(*l)).count();
    !lines.is_empty() && kept * 2 >= lines.len()
}

/// Protege os arquivos da pessoa: a IA so reescreve um que ja viu nesta
/// conversa (`seen`). Senao, recebe o conteudo em vez de gravar por cima.
pub fn unread(dir: &Path, spec: &str, seen: &str) -> Option<String> {
    let rel = spec.lines().next().unwrap_or("").trim().replace('\\', "/");
    let rel = inside(dir, &rel).unwrap_or(rel);
    let path = dir.join(&rel);
    let name = path.file_name()?.to_str()?;
    let old = std::fs::read(&path).ok()?;
    // na terceira vez passa: a IA viu o conteudo duas vezes e insiste
    let refused = seen.matches(&refused_mark(spec)).count();
    let again = refused == 1;
    let body = spec.split_once('\n').map_or("", |x| x.1);
    if old.is_empty() || refused > 1 || (seen.contains(name) && !again) || keeps(&old, body) {
        return None;
    }
    let why = if again {
        "o que você mandou é igual ao que já foi recusado e não parte do conteúdo de verdade"
    } else {
        "ele já existe e você ainda não tinha lido"
    };
    let old = String::from_utf8_lossy(&old);
    Some(format!(
        "Não mudei {rel}: {why}. Nada foi gravado. O conteúdo dele é:\n\n{}\n\nSó mude este arquivo se o pedido do usuário mandar. O bloco `arquivo` troca o arquivo inteiro: se for reescrever, mande tudo o que deve continuar nele. Para só acrescentar no fim, use o bloco `acrescentar {rel}`.",
        clip(old.trim_end(), 8_000)
    ))
}

/// Uma pesquisa que cita um arquivo da pasta que a IA ainda nao leu: a
/// resposta esta no arquivo, e o assunto dele nao precisa ir para a internet.
pub fn local_search(dir: &Path, query: &str, seen: &str) -> Option<String> {
    let f = query
        .split(|c: char| c.is_whitespace() || "\"'`,;()".contains(c))
        .map(|w| w.trim_end_matches(['.', '?', '!', ':']))
        .find(|w| w.contains('.') && !seen.contains(w) && dir.join(w).is_file())?;
    Some(format!("Não pesquisei: {f} é um arquivo desta pasta, não da internet. Leia ele antes:\n```run\ncat \"{f}\"\n```"))
}

/// Acrescentar nao apaga nada: basta a IA confirmar depois de ver o arquivo.
pub fn unread_append(dir: &Path, spec: &str, seen: &str) -> Option<String> {
    let rel = spec.lines().next().unwrap_or("").trim().replace('\\', "/");
    let rel = inside(dir, &rel).unwrap_or(rel);
    let path = dir.join(&rel);
    let name = path.file_name()?.to_str()?;
    let old = std::fs::read(&path).ok()?;
    if old.is_empty() || seen.contains(name) {
        return None;
    }
    let old = String::from_utf8_lossy(&old);
    Some(format!(
        "Ainda não acrescentei em {rel}, porque você não tinha lido o arquivo. O conteúdo dele é:\n\n{}\n\nSe o usuário pediu para mudar este arquivo, mande o mesmo bloco de novo. Se não pediu, deixe o arquivo como está e siga com o pedido.",
        clip(old.trim_end(), 8_000)
    ))
}

/// Se a IA pediu um arquivo do PC como se fosse uma pagina, diz como ler.
pub fn not_a_page(dir: &Path, url: &str) -> Option<String> {
    let u = url.trim().lines().next().unwrap_or("").trim();
    let u = u.strip_prefix("/file ").unwrap_or(u);
    let u = u.strip_prefix("file://").unwrap_or(u).trim();
    let local = u.starts_with(['/', '.', '~', '\\'])
        || u.get(1..3).is_some_and(|x| x == ":\\" || x == ":/")
        || (!u.is_empty() && !u.contains("://") && dir.join(u).exists());
    // caminho errado de um arquivo que esta na pasta: mostra o nome certo
    let name = u.rsplit(['/', '\\']).next().unwrap_or(u);
    let u = if !dir.join(u).exists() && dir.join(name).is_file() {
        name
    } else {
        u
    };
    local.then(|| {
        format!("Isto é um arquivo deste PC, não uma página da internet. Para ler, escreva:\n```run\ncat \"{u}\"\n```\nNa pasta de trabalho tem: {}", listing(dir))
    })
}

/// A saida diz que um arquivo nao existe (sh, Python, Node e PowerShell).
pub fn missing_file(out: &str) -> bool {
    [
        "No such file",
        "Cannot find module",
        "PathNotFound",
        "FileNotFoundError",
        "cannot access",
    ]
    .iter()
    .any(|s| out.contains(s))
}

/// Os nomes da pasta, para a IA nao precisar adivinhar.
pub fn listing(dir: &Path) -> String {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            let d = e.file_type().is_ok_and(|t| t.is_dir());
            if d {
                n + "/"
            } else {
                n
            }
        })
        .filter(|n| !n.starts_with('.'))
        .collect();
    names.sort();
    let more = names.len().saturating_sub(40);
    names.truncate(40);
    if names.is_empty() {
        return "nada (está vazia)".into();
    }
    let mut s = names.join(", ");
    if more > 0 {
        s.push_str(&format!(" e mais {more}"));
    }
    s
}

/// Downloads a page and turns it into readable text: (title, text).
pub fn read_page(url: &str) -> Result<(String, String), String> {
    let resp = crate::net::web()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .get(url)
        .set("User-Agent", "Mozilla/5.0 Open-LLMs reader")
        .call()
        .map_err(|e| e.to_string())?;
    let html = resp.into_string().map_err(|e| e.to_string())?;
    Ok(html_to_text(&html))
}

pub fn html_to_text(html: &str) -> (String, String) {
    let lower = html.to_ascii_lowercase(); // mesmo tamanho em bytes que o html
    let title = lower
        .find("<title")
        .and_then(|i| lower[i..].find('>').map(|j| i + j + 1))
        .and_then(|s| {
            lower[s..]
                .find("</title>")
                .map(|e| html[s..s + e].trim().to_string())
        })
        .unwrap_or_default();
    let mut out = String::new();
    let mut i = 0;
    let bytes = html.as_bytes();
    let mut skip_until: Option<&str> = None;
    while i < html.len() {
        if let Some(end) = skip_until {
            if let Some(j) = lower[i..].find(end) {
                i += j + end.len();
            } else {
                break;
            }
            skip_until = None;
            continue;
        }
        if bytes[i] == b'<' {
            let rest = &lower[i..];
            if rest.starts_with("<script") {
                skip_until = Some("</script>");
                continue;
            }
            if rest.starts_with("<style") {
                skip_until = Some("</style>");
                continue;
            }
            let block = [
                "<p", "<br", "<div", "<li", "<h1", "<h2", "<h3", "<h4", "<tr", "</p", "</div",
                "</h",
            ]
            .iter()
            .any(|t| rest.starts_with(t));
            if block && !out.ends_with('\n') {
                out.push('\n');
            }
            if rest.starts_with("<li") {
                out.push_str("• ");
            }
            match rest.find('>') {
                Some(j) => i += j + 1,
                None => break,
            }
        } else {
            let next = lower[i..].find('<').map(|j| i + j).unwrap_or(html.len());
            out.push_str(&html[i..next]);
            i = next;
        }
    }
    let text = out
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'");
    let mut cleaned = String::new();
    let mut blank = 0;
    for l in text.lines() {
        let t = l.split_whitespace().collect::<Vec<_>>().join(" ");
        if t.is_empty() {
            blank += 1;
            if blank == 1 && !cleaned.is_empty() {
                cleaned.push('\n');
            }
        } else {
            blank = 0;
            cleaned.push_str(&t);
            cleaned.push('\n');
        }
    }
    (title, clip(cleaned.trim(), 200_000))
}

/// Abre um endereco ou arquivo no programa padrao do sistema. No Windows vai
/// pelo explorer (e nao pelo cmd), para um "&" no endereco nunca virar comando.
pub fn open_external(target: &str) {
    #[cfg(windows)]
    {
        // enderecos da web vao pelo abridor de links do Windows: o explorer
        // ignora sem avisar enderecos com ? e & (como os de login)
        if target.starts_with("http://") || target.starts_with("https://") {
            let _ = Command::new("rundll32")
                .args(["url.dll,FileProtocolHandler", target])
                .spawn();
        } else {
            let _ = Command::new("explorer").arg(target).spawn();
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(target).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = Command::new("xdg-open").arg(target).spawn();
    }
}

/// Poe https:// num endereco sem esquema ("example.com" vira "https://example.com").
pub fn normalize_url(u: &str) -> String {
    let u = u.trim().lines().next().unwrap_or("").trim();
    if u.starts_with("http://") || u.starts_with("https://") {
        u.to_string()
    } else {
        format!("https://{u}")
    }
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in s.chars() {
        match c {
            '<' => inside = true,
            '>' => inside = false,
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    out.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#x27;", "'")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .trim()
        .to_string()
}

/// Le a pagina de resultados do buscador (versao HTML simples): titulo, endereco e trecho.
pub fn parse_search(html: &str) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for part in html.split("class=\"result__a\"").skip(1) {
        let href = part
            .split("href=\"")
            .nth(1)
            .and_then(|h| h.split('"').next())
            .unwrap_or("");
        let url = match href.find("uddg=") {
            Some(i) => url_decode(href[i + 5..].split('&').next().unwrap_or("")),
            None => href.replace("&amp;", "&"),
        };
        let title = part
            .split_once('>')
            .map(|x| x.1)
            .and_then(|t| t.split("</a>").next())
            .map(strip_tags)
            .unwrap_or_default();
        let snippet = part
            .split("class=\"result__snippet\"")
            .nth(1)
            .and_then(|s| s.split_once('>'))
            .and_then(|(_, t)| t.split("</a>").next())
            .map(strip_tags)
            .unwrap_or_default();
        if !url.is_empty() && !title.is_empty() && !url.contains("duckduckgo.com/y.js") {
            out.push((title, url, snippet));
        }
        if out.len() >= 8 {
            break;
        }
    }
    out
}

/// Pesquisa na web e devolve os primeiros resultados em texto, para o agente ler.
pub fn web_search(query: &str) -> String {
    let q = query.trim().lines().next().unwrap_or("").trim();
    let url = format!("https://html.duckduckgo.com/html/?q={}", url_encode(q));
    let html = match crate::net::web()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .get(&url)
        .set("User-Agent", "Mozilla/5.0 Open-LLMs")
        .call()
        .and_then(|r| r.into_string().map_err(|e| ureq::Error::from(e)))
    {
        Ok(h) => h,
        Err(e) => return format!("Não consegui pesquisar \"{q}\": {e}"),
    };
    let res = parse_search(&html);
    if res.is_empty() {
        return format!("Nenhum resultado para \"{q}\".");
    }
    let mut s = String::new();
    for (i, (t, u, sn)) in res.iter().enumerate() {
        s.push_str(&format!("{}. {t}\n   {u}\n   {sn}\n", i + 1));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pesquisa e abre uma pagina de verdade: OPEN_LLMS_BUSCA="o que procurar"
    #[test]
    #[ignore]
    fn busca_de_verdade() {
        if let Ok(q) = std::env::var("OPEN_LLMS_BUSCA") {
            eprintln!("{}", web_search(&q));
        }
        if let Ok(u) = std::env::var("OPEN_LLMS_PAGINA") {
            match read_page(&u) {
                Ok((t, x)) => eprintln!("{t}\n{}", clip(&x, 600)),
                Err(e) => eprintln!("erro: {e}"),
            }
        }
    }

    #[test]
    fn nao_reescreve_um_arquivo_que_a_ia_nao_leu() {
        let d = std::env::temp_dir().join(format!("open-llms-visto-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("nomes.txt"), "Zeca\nAna\n").unwrap();
        let spec = "nomes.txt\ninventado";
        assert!(unread(&d, spec, "").unwrap().contains("Zeca\nAna"));
        let full = format!("{}\ninventado", d.join("nomes.txt").display());
        assert!(unread(&d, &full, "").is_some());
        assert!(unread(&d, spec, "$ cat nomes.txt\n").is_none());
        assert!(unread(&d, "novo.txt\nx", "").is_none());
        assert!(
            unread(&d, "nomes.txt\nZeca\nBia", "").is_none(),
            "partiu do conteúdo real"
        );
        assert!(unread_append(&d, spec, "").unwrap().contains("Zeca"));
        assert!(unread_append(&d, spec, "[arquivo nomes.txt]\n").is_none());

        assert!(local_search(&d, "ordem dos nomes.txt?", "")
            .unwrap()
            .contains("cat \"nomes.txt\""));
        assert!(local_search(&d, "nomes.txt", "$ cat nomes.txt").is_none());
        assert!(local_search(&d, "preço do dólar. hoje", "").is_none());

        assert!(append_file(&d, "nomes.txt\nBia").contains("Acrescentei"));
        let now = std::fs::read_to_string(d.join("nomes.txt")).unwrap();
        assert_eq!(now, "Zeca\nAna\nBia\n");
        std::fs::write(d.join("a.md"), "x\r\ny").unwrap();
        append_file(&d, "a.md\n## Fim\nz");
        let now = std::fs::read_to_string(d.join("a.md")).unwrap();
        assert_eq!(now, "x\r\ny\r\n\r\n## Fim\r\nz\r\n");
        assert!(append_file(&d, "../fora.txt\nx").contains("Não gravei"));

        assert!(not_a_page(&d, "nomes.txt")
            .unwrap()
            .contains("cat \"nomes.txt\""));
        assert!(not_a_page(&d, "/file /tmp/x.py")
            .unwrap()
            .contains("cat \"/tmp/x.py\""));
        assert!(not_a_page(&d, "/errado/nomes.txt")
            .unwrap()
            .contains("cat \"nomes.txt\""));
        assert!(not_a_page(&d, "C:\\a\\b.txt").is_some());
        assert!(not_a_page(&d, "exemplo.com/a").is_none());
        assert!(not_a_page(&d, "https://exemplo.com").is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn le_resultados_da_busca() {
        let html = r#"<a rel="nofollow" class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fgithub.com%2Fggml%2Dorg%2Fllama.cpp&amp;rut=x">llama.cpp no <b>GitHub</b></a>
        <a class="result__snippet" href="x">Inferência de <b>LLM</b> em C/C++</a>
        <a rel="nofollow" class="result__a" href="https://example.com/a?b=1&amp;c=2">Exemplo &amp; cia</a>"#;
        let r = parse_search(html);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].0, "llama.cpp no GitHub");
        assert_eq!(r[0].1, "https://github.com/ggml-org/llama.cpp");
        assert_eq!(r[0].2, "Inferência de LLM em C/C++");
        assert_eq!(r[1].0, "Exemplo & cia");
        assert_eq!(r[1].1, "https://example.com/a?b=1&c=2");
        assert!(parse_search("<html>nada</html>").is_empty());
    }

    #[test]
    fn caderno_guarda_as_variaveis() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut k = match Kernel::start(&std::env::temp_dir(), move |id, out| {
            let _ = tx.send((id, out));
        }) {
            Ok(k) => k,
            Err(e) => {
                eprintln!("sem Python neste PC, pulando: {e}");
                return;
            }
        };
        let wait = |rx: &std::sync::mpsc::Receiver<(u64, String)>| {
            rx.recv_timeout(std::time::Duration::from_secs(20))
                .expect("o Python nao respondeu")
        };
        k.run(1, "x = 20").unwrap();
        wait(&rx);
        k.run(2, "print('olá', x + 1)").unwrap();
        let (id, out) = wait(&rx);
        assert_eq!(id, 2);
        assert!(out.contains("olá 21"), "{out}");
        k.run(3, "x + 2").unwrap();
        assert!(wait(&rx).1.contains("22"));
        k.run(4, "1/0").unwrap();
        let err = wait(&rx).1;
        assert!(err.contains("ZeroDivisionError"), "{err}");
        assert!(!err.contains("<string>"), "{err}");
        k.run(5, "def (").unwrap();
        assert!(wait(&rx).1.contains("SyntaxError"));
        k.run(6, "x").unwrap();
        assert!(
            wait(&rx).1.contains("20"),
            "o caderno deveria seguir vivo depois dos erros"
        );
        assert!(k.alive());
    }

    #[cfg(not(windows))]
    #[test]
    fn comando_tem_hora_para_acabar() {
        let dir = std::env::temp_dir();
        let (no, yes) = (AtomicBool::new(false), AtomicBool::new(true));
        let t = Instant::now();
        // o sleep e filho do sh: tem que morrer junto
        let r = run_until(
            "echo antes; sleep 47.31; echo depois",
            &dir,
            Duration::from_millis(300),
            &no,
        );
        assert!(r.contains("antes") && r.contains("tempo limite"), "{r}");
        assert!(!r.contains("depois"), "{r}");
        let left = run_command("pgrep -f '[s]leep 47.31'", &dir);
        assert!(left.contains("código de saída 1"), "ficou rodando: {left}");
        let r = run_until("sleep 30", &dir, CMD_LIMIT, &yes);
        assert!(r.contains("parado por você"), "{r}");
        // um servidor deixado em segundo plano nao prende o agente
        let r = run_until("sleep 5 & echo pronto", &dir, CMD_LIMIT, &no);
        assert_eq!(r, "pronto");
        // sem quebra de memoria nem travar com muita saida
        let r = run_until("yes | head -c 3000000; exit 3", &dir, CMD_LIMIT, &no);
        assert!(r.contains("saída cortada") && r.contains("saída 3"));
        assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
    }

    #[cfg(windows)]
    #[test]
    fn roda_no_powershell() {
        let dir = std::env::temp_dir();
        let out = run_command(
            "Write-Output \"olá 'aspas' & coisas\"; (1..3 | Measure-Object).Count",
            &dir,
        );
        assert!(out.contains("olá 'aspas' & coisas"), "{out}");
        assert!(out.contains('3'), "{out}");
        let bad = run_command("Get-Item C:\\nao-existe-mesmo-xyz", &dir);
        assert!(bad.contains("código de saída 1"), "{bad}");
        assert!(!bad.contains("CLIXML"), "{bad}");
        // arquivo UTF-8 sem BOM, como os que os editores gravam
        let f = dir.join(format!("open-llms-acento-{}.txt", std::process::id()));
        std::fs::write(
            &f,
            "acentuação ção
",
        )
        .unwrap();
        let read = run_command(&format!("Get-Content '{}'", f.display()), &dir);
        let _ = std::fs::remove_file(&f);
        assert!(read.contains("acentuação ção"), "{read}");
        if std::process::Command::new("python")
            .arg("--version")
            .output()
            .is_ok()
        {
            let py = run_command("python -c \"print('olá')\"", &dir);
            assert!(py.contains("olá"), "{py}");
        }
        let native = run_command("cmd /c exit 7", &dir);
        assert!(native.contains("código de saída 7"), "{native}");
    }

    #[test]
    fn grava_arquivos_so_dentro_da_pasta() {
        let dir = std::env::temp_dir().join(format!("open-llms-arq-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let r = write_file(&dir, "sub/ola.py\nprint(\"olá\")");
        assert!(r.starts_with("Criei"), "{r}");
        assert_eq!(
            std::fs::read_to_string(dir.join("sub/ola.py")).unwrap(),
            "print(\"olá\")\n"
        );
        assert!(write_file(&dir, "sub/ola.py\nx = 1").starts_with("Reescrevi"));
        // o caminho completo tambem vale, se for dentro da pasta
        let full = format!("{}/sub/b.txt", dir.display());
        assert_eq!(
            write_file(&dir, &format!("{full}\nx")),
            "Criei sub/b.txt (1 linha)."
        );
        assert!(dir.join("sub/b.txt").is_file());
        for bad in ["/../fora.txt", "-outra/fora.txt", ""] {
            let r = write_file(&dir, &format!("{}{bad}\nx", dir.display()));
            assert!(r.starts_with("Não gravei"), "{bad}: {r}");
        }
        assert!(write_file(&dir, "../fora.txt\nx").starts_with("Não gravei"));
        assert!(write_file(&dir, "C:/fora.txt\nx").starts_with("Não gravei"));
        assert!(write_file(&dir, "/etc/fora\nx").starts_with("Não gravei"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pagina_com_letras_que_mudam_de_tamanho() {
        // "İ" vira 3 bytes em minuscula: os indices nao podem se perder
        let html = "<html><head><title>İstanbul ÇİĞ</title></head><body><p>İİİ texto <b>certo</b></p><script>alerta(9)</script></body></html>";
        let (t, body) = html_to_text(html);
        assert_eq!(t, "İstanbul ÇİĞ");
        assert!(body.contains("texto"), "{body}");
        assert!(!body.contains("alerta"), "{body}");
    }

    #[test]
    fn endereco_e_codificacao() {
        assert_eq!(normalize_url(" example.com \n"), "https://example.com");
        assert_eq!(normalize_url("http://a.b"), "http://a.b");
        assert_eq!(url_encode("rust egui"), "rust+egui");
        assert_eq!(url_decode("a%2Fb%"), "a/b%");
    }
}
