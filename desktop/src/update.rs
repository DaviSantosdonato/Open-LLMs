//! O app se atualiza sozinho: confere a ultima versao publicada no GitLab
//! e no GitHub (na conta do projeto e na de quem o mantem), fica com a mais
//! nova, baixa o app deste sistema, confere o SHA256 e troca o arquivo. A versao nova vale quando o app abre de novo.
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

/// Um lugar que publica versoes.
struct Source {
    name: &'static str,
    /// Redireciona para a pagina da ultima versao.
    latest: String,
    /// O que vem logo antes da tag nesse endereco.
    marker: &'static str,
    /// Os arquivos de uma versao: `before` + tag + `after` + nome.
    before: String,
    after: &'static str,
}

fn gitlab(base: &str) -> Source {
    let r = format!("{base}/openworld-lab-group/Open-LLMs/-/releases/");
    Source {
        name: "GitLab",
        latest: format!("{r}permalink/latest"),
        marker: "/-/releases/",
        before: r,
        after: "/downloads/",
    }
}

fn github(base: &str, owner: &str) -> Source {
    let r = format!("{base}/{owner}/Open-LLMs/releases/");
    Source {
        name: "GitHub",
        latest: format!("{r}latest"),
        marker: "/releases/tag/",
        before: format!("{r}download/"),
        after: "/",
    }
}

/// Onde procurar, na ordem de preferencia. Nos testes, OPEN_LLMS_UPDATE_BASE
/// troca o endereco do GitLab e deixa o GitHub de fora.
fn sources() -> Vec<Source> {
    match std::env::var("OPEN_LLMS_UPDATE_BASE") {
        Ok(b) if !b.is_empty() => vec![gitlab(b.trim_end_matches('/'))],
        _ => vec![
            gitlab("https://gitlab.com"),
            github("https://github.com", "OpenWorld-lab"),
            github("https://github.com", "DaviSantosdonato"),
        ],
    }
}

/// A versao deste app (vazia quando foi compilado a mao).
pub fn current() -> &'static str {
    option_env!("OPEN_LLMS_VERSION").unwrap_or("")
}

/// Atualizar faz sentido? Nao em copias compiladas a mao nem com OPEN_LLMS_NO_UPDATE.
pub fn possible() -> bool {
    parse(current()).is_some() && std::env::var_os("OPEN_LLMS_NO_UPDATE").is_none()
}

pub fn parse(v: &str) -> Option<[u64; 3]> {
    let f: Vec<&str> = v.trim().trim_start_matches('v').split('.').collect();
    if f.len() != 3 {
        return None;
    }
    let mut p = [0u64; 3];
    for (i, s) in f.iter().enumerate() {
        p[i] = s.parse().ok()?;
    }
    Some(p)
}

/// a e mais nova que b?
pub fn newer(a: &str, b: &str) -> bool {
    match (parse(a), parse(b)) {
        (Some(x), Some(y)) => x > y,
        _ => false,
    }
}

/// O nome do app deste sistema no release.
pub fn asset() -> String {
    let os = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "darwin"
    } else {
        "linux"
    };
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "amd64"
    };
    format!(
        "open-llms-app-{os}-{arch}{}",
        if cfg!(windows) { ".exe" } else { "" }
    )
}

fn agent() -> ureq::Agent {
    crate::net::web()
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(60))
        .redirects(5)
        .user_agent("open-llms-app")
        .build()
}

/// A versao mais nova entre os lugares, e em qual ela esta. Se um nao
/// responde, vale o outro; so da erro quando nenhum responde.
fn newest(list: &[Source]) -> Result<(String, &Source), String> {
    let mut best: Option<(String, &Source)> = None;
    let mut errors = Vec::new();
    let answers = std::thread::scope(|s| {
        let asked: Vec<_> = list.iter().map(|x| s.spawn(|| last(x))).collect();
        asked
            .into_iter()
            .map(|h| h.join().unwrap_or_else(|_| Err("a consulta falhou".into())))
            .collect::<Vec<_>>()
    });
    for (s, answer) in list.iter().zip(answers) {
        match answer {
            Ok(tag) if best.as_ref().is_none_or(|(b, _)| newer(&tag, b)) => best = Some((tag, s)),
            Ok(_) => {}
            Err(e) => errors.push(e),
        }
    }
    best.ok_or_else(|| errors.join("; "))
}

/// A tag da ultima versao de um lugar, lendo o redirecionamento.
fn last(s: &Source) -> Result<String, String> {
    let a = crate::net::web()
        .timeout(Duration::from_secs(15))
        .redirects(0)
        .user_agent("open-llms-app")
        .build();
    let r = match a.head(&s.latest).call() {
        Ok(r) => r,
        Err(ureq::Error::Status(_, r)) => r,
        Err(e) => return Err(format!("sem conexão com o {}: {e}", s.name)),
    };
    let loc = r.header("Location").unwrap_or("");
    tag_from(loc, s.marker)
        .ok_or_else(|| format!("resposta inesperada do {} ({})", s.name, r.status()))
}

/// A tag no fim do endereco de uma versao; None se for outra pagina.
fn tag_from(location: &str, marker: &str) -> Option<String> {
    let (_, tag) = location.rsplit_once(marker)?;
    parse(tag).map(|_| tag.to_string())
}

fn exe() -> Result<PathBuf, String> {
    let e = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(std::fs::canonicalize(&e).unwrap_or(e))
}

/// Apaga a copia antiga que fica depois de uma troca no Windows.
pub fn cleanup() {
    if let Ok(e) = exe() {
        let _ = std::fs::remove_file(old_path(&e));
    }
}

fn old_path(e: &std::path::Path) -> PathBuf {
    let mut s = e.as_os_str().to_owned();
    s.push(".old");
    PathBuf::from(s)
}

/// Confere e, se tiver versao nova, instala. Devolve a versao instalada,
/// ou None se ja esta em dia (ou se a versao nova ainda nao tem o app deste sistema).
pub fn check_and_install() -> Result<Option<String>, String> {
    let cur = current();
    if parse(cur).is_none() {
        return Ok(None);
    }
    let list = sources();
    let (tag, from) = newest(&list)?;
    if !newer(&tag, cur) {
        return Ok(None);
    }
    let name = asset();
    let Some(body) = fetch(from, &tag, &name)? else {
        return Ok(None); // o app deste sistema ainda nao saiu nesta versao
    };
    swap(&body)?;
    crate::install::note_version(&tag);
    Ok(Some(tag))
}

/// Baixa o motor (o `open-llms` do terminal) para a pasta de instalacao: quem
/// baixou so o app ainda nao tem.
pub fn install_engine() -> Result<(), String> {
    let list = sources();
    let (tag, from) = newest(&list)?;
    let name = asset().replace("open-llms-app-", "open-llms-");
    let body =
        fetch(from, &tag, &name)?.ok_or("a última versão ainda não tem o motor deste sistema")?;
    let dir = crate::install::dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = dir.join(crate::engine::exe_name());
    let new = dest.with_extension("new");
    std::fs::write(&new, &body).map_err(|e| format!("não consegui gravar: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755));
    }
    std::fs::rename(&new, &dest).map_err(|e| format!("não consegui gravar: {e}"))
}

/// Baixa um arquivo da versao e confere o SHA256. None se ela nao tem o arquivo.
fn fetch(from: &Source, tag: &str, name: &str) -> Result<Option<Vec<u8>>, String> {
    let dl = format!("{}{tag}{}", from.before, from.after);
    let a = agent();
    let sums = a
        .get(&format!("{dl}SHA256SUMS.txt"))
        .call()
        .map_err(|e| format!("não consegui ler a lista de conferência: {e}"))?
        .into_string()
        .map_err(|e| e.to_string())?;
    let Some(want) = sums.lines().find_map(|l| {
        let mut it = l.split_whitespace();
        let h = it.next()?;
        let n = it.next()?.trim_start_matches('*');
        (n == name).then(|| h.to_lowercase())
    }) else {
        return Ok(None);
    };
    let mut body = Vec::new();
    a.get(&format!("{dl}{name}"))
        .call()
        .map_err(|e| format!("não consegui baixar: {e}"))?
        .into_reader()
        .take(500 * 1024 * 1024)
        .read_to_end(&mut body)
        .map_err(|e| format!("o download parou: {e}"))?;
    let got = format!("{:x}", Sha256::digest(&body));
    if got != want {
        return Err("o arquivo baixado não confere (SHA256 diferente); nada foi trocado".into());
    }
    Ok(Some(body))
}

/// Poe o app novo no lugar deste.
fn swap(body: &[u8]) -> Result<(), String> {
    let e = exe()?;
    let mut new = e.as_os_str().to_owned();
    new.push(".new");
    let new = PathBuf::from(new);
    std::fs::write(&new, body).map_err(|err| format!("não consegui gravar: {err}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755));
    }
    // no Windows o app aberto nao pode ser apagado, mas pode mudar de nome
    let old = old_path(&e);
    let _ = std::fs::remove_file(&old);
    if cfg!(windows) {
        std::fs::rename(&e, &old).map_err(|err| {
            let _ = std::fs::remove_file(&new);
            format!("não consegui trocar o app: {err}")
        })?;
    }
    if let Err(err) = std::fs::rename(&new, &e) {
        if cfg!(windows) {
            let _ = std::fs::rename(&old, &e);
        }
        let _ = std::fs::remove_file(&new);
        return Err(format!("não consegui trocar o app: {err}"));
    }
    Ok(())
}

/// Pede ao open-llms (o motor) que se atualize tambem, sem janela.
pub fn update_engine(engine: Option<PathBuf>) {
    let Some(e) = engine else {
        return;
    };
    let mut c = std::process::Command::new(e);
    c.arg("atualizar")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    let _ = c.status();
}

/// Abre o app de novo (a versao nova) com os mesmos argumentos.
/// Marca a copia que acabou de ser reaberta pela atualizacao (nao reabre de novo).
pub const RESTARTED: &str = "OPEN_LLMS_REABERTO";

pub fn restart() -> Result<(), String> {
    let e = exe()?;
    std::process::Command::new(e)
        .args(std::env::args().skip(1))
        .env(RESTARTED, "1")
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_a_tag_do_endereco() {
        let lab = |s: &str| tag_from(s, "/-/releases/");
        assert_eq!(
            lab("https://gitlab.com/g/p/-/releases/v1.0.7"),
            Some("v1.0.7".into())
        );
        assert_eq!(lab("https://gitlab.com/users/sign_in"), None);
        assert_eq!(lab("https://gitlab.com/g/p/-/releases/"), None);
        assert_eq!(lab("https://gitlab.com/g/p/-/releases/../x"), None);
        assert_eq!(lab(""), None);
        assert_eq!(
            tag_from(
                "https://github.com/g/p/releases/tag/v1.0.8",
                "/releases/tag/"
            ),
            Some("v1.0.8".into())
        );
    }

    /// Um servidor que manda sempre para o mesmo endereco.
    fn redirects(to: &'static str) -> String {
        use std::io::Write;
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut c in l.incoming().flatten() {
                let _ = c.read(&mut [0u8; 2048]);
                let _ = write!(
                    c,
                    "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
            }
        });
        base
    }

    #[test]
    fn vale_a_mais_nova_dos_dois_lugares() {
        let find = |lab: &'static str, hub: &'static str| {
            let list = [gitlab(&redirects(lab)), github(&redirects(hub), "g")];
            newest(&list).map(|(t, s)| (t, s.name))
        };
        let out = "https://x/login";
        let lab = "https://x/g/p/-/releases/v1.0.9";
        assert_eq!(
            find(lab, "https://x/g/p/releases/tag/v1.0.8"),
            Ok(("v1.0.9".into(), "GitLab"))
        );
        assert_eq!(
            find(lab, "https://x/g/p/releases/tag/v1.0.10"),
            Ok(("v1.0.10".into(), "GitHub"))
        );
        assert_eq!(
            find(lab, "https://x/g/p/releases/tag/v1.0.9"),
            Ok(("v1.0.9".into(), "GitLab"))
        );
        assert_eq!(find(lab, out), Ok(("v1.0.9".into(), "GitLab")));
        assert_eq!(
            find(out, "https://x/g/p/releases/tag/v1.0.8"),
            Ok(("v1.0.8".into(), "GitHub"))
        );
        assert!(find(out, out).is_err());
    }

    /// Com os outros lugares fora do ar, a versao vem da outra conta do GitHub.
    /// Usa a internet: `cargo test -- --ignored outra_conta`.
    #[test]
    #[ignore]
    fn baixa_da_outra_conta_do_github() {
        let list = [
            gitlab("http://127.0.0.1:9"),
            github("https://github.com", "DaviSantosdonato"),
        ];
        let (tag, from) = newest(&list).unwrap();
        assert!(from.before.contains("/DaviSantosdonato/"));
        let body = fetch(from, &tag, &asset()).unwrap().unwrap();
        assert!(body.len() > 1_000_000);
    }

    #[test]
    fn compara_versoes() {
        assert!(newer("v0.6.21", "v0.6.20"));
        assert!(newer("v0.10.0", "v0.9.99"));
        assert!(!newer("v0.6.20", "v0.6.20"));
        assert!(!newer("dev", "v0.1.0"));
        assert!(!newer("v1.0.0", ""));
        assert!(asset().starts_with("open-llms-app-"));
    }
}
