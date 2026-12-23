//! Plugins: um pacote (uma pasta) que junta skills e servidores MCP.
//! A pasta tem um plugin.json:
//! {"name": "...", "version": "1.0", "description": "...",
//!  "skills": "skills",                      (pasta das skills, opcional)
//!  "mcpServers": {"nome": {"command": "node", "args": ["${PLUGIN_DIR}/srv.js"], "env": {}}
//!                 "outro": {"url": "https://...", "headers": {}}}}
//! Os servidores tambem podem vir num .mcp.json ao lado, no mesmo formato.
//! O formato do Claude Code, com o plugin.json dentro de .claude-plugin e
//! ${CLAUDE_PLUGIN_ROOT}, tambem serve (so as skills e os servidores dele).
use crate::mcp::ServerCfg;
use crate::skills::{copy_dir, slug};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Plugin {
    /// O nome da pasta (unico).
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub dir: PathBuf,
    pub skills_dir: PathBuf,
    pub servers: Vec<ServerCfg>,
    pub enabled: bool,
    pub error: String,
}

pub fn dir() -> PathBuf {
    crate::model::data_dir().join("plugins")
}

fn str_of(v: &Value, k: &str) -> String {
    v.get(k)
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string()
}

fn servers_from(map: &Value, plugin: &str, root: &Path, out: &mut Vec<ServerCfg>) {
    let Some(m) = map.as_object() else {
        return;
    };
    let fill = |s: &str| {
        let dir = root.display().to_string();
        s.replace("${PLUGIN_DIR}", &dir)
            .replace("${CLAUDE_PLUGIN_ROOT}", &dir)
    };
    for (name, v) in m {
        let mut cfg = ServerCfg::new(name, "");
        cfg.plugin = plugin.to_string();
        cfg.cwd = Some(root.to_path_buf());
        if let Some(url) = v.get("url").and_then(Value::as_str) {
            cfg.command = fill(url);
            if let Some(h) = v.get("headers").and_then(Value::as_object) {
                cfg.env = h
                    .iter()
                    .map(|(k, v)| format!("{k}: {}", fill(v.as_str().unwrap_or(""))))
                    .collect::<Vec<_>>()
                    .join("\n");
            }
        } else {
            cfg.command = fill(&str_of(v, "command"));
            cfg.args = Some(
                v.get("args")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_str).map(fill).collect())
                    .unwrap_or_default(),
            );
            if let Some(e) = v.get("env").and_then(Value::as_object) {
                cfg.env = e
                    .iter()
                    .map(|(k, v)| format!("{k}={}", fill(v.as_str().unwrap_or(""))))
                    .collect::<Vec<_>>()
                    .join("\n");
            }
        }
        if !cfg.command.is_empty() && !out.iter().any(|o| o.name == cfg.name) {
            out.push(cfg);
        }
    }
}

/// Le um plugin da pasta (mesmo com erro, para a pessoa ver o que houve).
pub fn read(root: &Path, off: &[String]) -> Plugin {
    let id = root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let mut p = Plugin {
        id: id.clone(),
        name: id.clone(),
        version: String::new(),
        description: String::new(),
        dir: root.to_path_buf(),
        skills_dir: root.join("skills"),
        servers: Vec::new(),
        enabled: !off.contains(&id),
        error: String::new(),
    };
    let mut manifest = root.join("plugin.json");
    if !manifest.is_file() {
        manifest = root.join(".claude-plugin").join("plugin.json");
    }
    let mut files = vec![".mcp.json".to_string(), "mcp.json".to_string()];
    if manifest.is_file() {
        match std::fs::read_to_string(&manifest)
            .map_err(|e| e.to_string())
            .and_then(|t| {
                serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}'))
                    .map_err(|e| e.to_string())
            }) {
            Ok(v) => {
                let n = str_of(&v, "name");
                if !n.is_empty() {
                    p.name = n;
                }
                p.version = str_of(&v, "version");
                p.description = str_of(&v, "description");
                let sd = str_of(&v, "skills");
                if !sd.is_empty() && !sd.contains("..") {
                    p.skills_dir = root.join(sd);
                }
                match v.get("mcpServers") {
                    // o nome de um arquivo da pasta com os servidores
                    Some(Value::String(f)) if !f.contains("..") => {
                        files.push(f.trim_start_matches("./").to_string())
                    }
                    Some(m) => servers_from(m, &id, root, &mut p.servers),
                    None => {}
                }
            }
            Err(e) => p.error = format!("O plugin.json tem um erro: {e}"),
        }
    }
    for f in files {
        if let Ok(t) = std::fs::read_to_string(root.join(&f)) {
            match serde_json::from_str::<Value>(t.trim_start_matches('\u{feff}')) {
                Ok(v) => servers_from(v.get("mcpServers").unwrap_or(&v), &id, root, &mut p.servers),
                Err(e) => p.error = format!("O {f} tem um erro: {e}"),
            }
        }
    }
    if p.error.is_empty() && !manifest.is_file() && p.servers.is_empty() && !p.skills_dir.is_dir() {
        let shop = root
            .join(".claude-plugin")
            .join("marketplace.json")
            .is_file();
        p.error = if shop {
            "Isto é uma coleção de plugins, e não um só. Baixe ela e use Instalar de uma pasta, escolhendo a pasta do plugin que você quer.".into()
        } else {
            "Esta pasta não tem plugin.json, skills nem servidores MCP.".into()
        };
    }
    p
}

/// Os plugins instalados.
pub fn list(off: &[String]) -> Vec<Plugin> {
    let mut out: Vec<Plugin> = std::fs::read_dir(dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir() && !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| read(&e.path(), off))
        .collect();
    out.sort_by_key(|p| p.name.to_lowercase());
    out
}

fn check(root: &Path) -> Result<Plugin, String> {
    let p = read(root, &[]);
    if !p.error.is_empty() {
        return Err(p.error);
    }
    Ok(p)
}

/// Instala copiando uma pasta. Devolve o nome do plugin.
pub fn install_folder(src: &Path) -> Result<String, String> {
    let p = check(src)?;
    let dst = dir().join(slug(&p.name));
    if dst.exists() {
        return Err(format!("O plugin {} já está instalado.", p.name));
    }
    copy_dir(src, &dst).map_err(|e| format!("Não consegui copiar: {e}"))?;
    Ok(p.name)
}

/// Instala baixando um repositorio git (precisa do Git no PC).
pub fn install_git(url: &str) -> Result<String, String> {
    let url = url.trim();
    if !(url.starts_with("https://") || url.starts_with("git@")) {
        return Err("O endereço precisa começar com https:// (ou git@).".into());
    }
    let last = url
        .trim_end_matches('/')
        .rsplit(['/', ':'])
        .next()
        .unwrap_or("plugin")
        .trim_end_matches(".git");
    let tmp = dir().join(format!(".baixando-{}-{}", slug(last), std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
    let mut c = std::process::Command::new("git");
    c.args(["clone", "--depth", "1", "--", url])
        .arg(&tmp)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    let out = c.output().map_err(|_| {
        "Precisa do Git instalado para baixar plugins (git-scm.com). Ou baixe a pasta e use Instalar de uma pasta.".to_string()
    })?;
    if !out.status.success() {
        let _ = std::fs::remove_dir_all(&tmp);
        let err = String::from_utf8_lossy(&out.stderr);
        let line = err
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("");
        return Err(format!("Não consegui baixar: {}", line.trim()));
    }
    let r = (|| {
        let mut p = check(&tmp)?;
        // sem nome no plugin.json, vale o do repositorio, e nao o da pasta do download
        if p.name == p.id {
            p.name = last.to_string();
        }
        let dst = dir().join(slug(&p.name));
        if dst.exists() {
            return Err(format!("O plugin {} já está instalado.", p.name));
        }
        std::fs::rename(&tmp, &dst).map_err(|e| e.to_string())?;
        Ok(p.name)
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    r
}

/// Tira um plugin (apaga a copia dele na pasta de dados do app).
pub fn remove(id: &str) -> Result<(), String> {
    if id.is_empty() || id.contains(['/', '\\']) || id.starts_with('.') {
        return Err("Nome de plugin inválido.".into());
    }
    let d = dir().join(id);
    if !d.starts_with(dir()) || !d.is_dir() {
        return Err("Esse plugin não está instalado.".into());
    }
    std::fs::remove_dir_all(&d).map_err(|e| format!("Não consegui apagar: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Le uma pasta de plugin de verdade: OPEN_LLMS_PLUGIN=/pasta
    #[test]
    #[ignore]
    fn le_plugin_de_verdade() {
        let root = PathBuf::from(std::env::var("OPEN_LLMS_PLUGIN").unwrap());
        let p = read(&root, &[]);
        eprintln!(
            "{} {} | {} | erro: {:?}",
            p.name, p.version, p.description, p.error
        );
        let mut skills = Vec::new();
        crate::skills::scan(&p.skills_dir, "", &mut skills);
        for s in skills {
            eprintln!("  skill {}: {}", s.name, s.description);
        }
        for s in &p.servers {
            eprintln!("  servidor {}: {} {:?}", s.name, s.command, s.args);
        }
    }

    #[test]
    fn plugin_do_claude_code() {
        let root = std::env::temp_dir().join(format!("open-llms-plugin-cc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join(".claude-plugin")).unwrap();
        std::fs::write(root.join(".claude-plugin/marketplace.json"), "{}").unwrap();
        assert!(read(&root, &[]).error.contains("coleção"));
        std::fs::write(
            root.join(".claude-plugin/plugin.json"),
            r#"{"name": "notas", "version": "2.0", "skills": "./skills/", "mcpServers": "./srv.json"}"#,
        )
        .unwrap();
        std::fs::write(
            root.join("srv.json"),
            r#"{"mcpServers": {"n": {"command": "node", "args": ["${CLAUDE_PLUGIN_ROOT}/s.js"]}}}"#,
        )
        .unwrap();
        let p = read(&root, &[]);
        assert_eq!(
            (p.name.as_str(), p.version.as_str(), p.error.as_str()),
            ("notas", "2.0", "")
        );
        let arg = &p.servers[0].args.as_ref().unwrap()[0];
        assert_eq!(*arg, format!("{}/s.js", root.display()));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn le_o_plugin_com_skills_e_servidores() {
        let root = std::env::temp_dir()
            .join(format!("open-llms-plugin-{}", std::process::id()))
            .join("notas");
        std::fs::create_dir_all(root.join("habilidades").join("resumir")).unwrap();
        std::fs::write(
            root.join("plugin.json"),
            r#"{"name":"Notas","version":"1.2","description":"Suas notas","skills":"habilidades",
               "mcpServers":{"notas":{"command":"node","args":["${PLUGIN_DIR}/srv.js","--x"],"env":{"K":"v"}},
                             "web":{"url":"https://exemplo.com/mcp","headers":{"Authorization":"Bearer t"}}}}"#,
        )
        .unwrap();
        std::fs::write(
            root.join(".mcp.json"),
            r#"{"mcpServers":{"extra":{"command":"python","args":["a.py"]}}}"#,
        )
        .unwrap();
        std::fs::write(
            root.join("habilidades").join("resumir").join("SKILL.md"),
            "---\nname: resumir\ndescription: resume notas\n---\nx",
        )
        .unwrap();
        let p = read(&root, &[]);
        assert!(p.error.is_empty(), "{}", p.error);
        assert_eq!((p.name.as_str(), p.version.as_str()), ("Notas", "1.2"));
        assert_eq!(p.servers.len(), 3);
        let n = p.servers.iter().find(|s| s.name == "notas").unwrap();
        assert_eq!(n.command, "node");
        assert_eq!(
            n.args.as_ref().unwrap()[0],
            format!("{}/srv.js", root.display())
        );
        assert_eq!(n.env, "K=v");
        let w = p.servers.iter().find(|s| s.name == "web").unwrap();
        assert!(w.is_http());
        assert_eq!(w.env, "Authorization: Bearer t");
        let mut sk = Vec::new();
        crate::skills::scan(&p.skills_dir, "plugin", &mut sk);
        assert_eq!(sk[0].name, "resumir");
        assert!(!read(&root, &["notas".into()]).enabled);
        let _ = std::fs::remove_dir_all(root.parent().unwrap());
    }

    #[test]
    fn instala_e_remove_de_uma_pasta() {
        let base = std::env::temp_dir().join(format!("open-llms-inst-{}", std::process::id()));
        // so este teste usa a pasta de dados do app
        std::env::set_var("OPEN_LLMS_APP_DATA", base.join("dados"));
        let src = base.join("origem").join("meu plugin");
        std::fs::create_dir_all(src.join("skills").join("oi")).unwrap();
        std::fs::create_dir_all(src.join(".git")).unwrap();
        std::fs::write(src.join(".git").join("HEAD"), "x").unwrap();
        std::fs::write(
            src.join("plugin.json"),
            r#"{"name":"Meu Plugin","version":"2.0"}"#,
        )
        .unwrap();
        std::fs::write(
            src.join("skills").join("oi").join("SKILL.md"),
            "---\nname: oi\n---\nDiga oi.",
        )
        .unwrap();
        assert_eq!(install_folder(&src).unwrap(), "Meu Plugin");
        assert!(install_folder(&src)
            .unwrap_err()
            .contains("já está instalado"));
        let l = list(&[]);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].id, "meu-plugin");
        assert!(
            !l[0].dir.join(".git").exists(),
            "a pasta .git não vem junto"
        );
        assert!(remove("../fora").is_err());
        remove("meu-plugin").unwrap();
        assert!(list(&[]).is_empty());
        let vazio = base.join("vazio");
        std::fs::create_dir_all(&vazio).unwrap();
        assert!(install_folder(&vazio)
            .unwrap_err()
            .contains("não tem plugin.json"));
        assert!(install_git("ftp://x").unwrap_err().contains("https://"));
        std::env::remove_var("OPEN_LLMS_APP_DATA");
        let _ = std::fs::remove_dir_all(&base);
    }
}
