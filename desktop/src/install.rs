//! O app baixado vira um app do sistema na primeira vez que abre: copia-se
//! para a pasta de programas da pessoa (sem pedir administrador), entra no Menu
//! Iniciar e em Aplicativos instalados (no Linux, no menu de aplicativos) e abre
//! a copia instalada. E a mesma pasta do install.ps1 e do install.sh.
use crate::update;
use std::path::{Path, PathBuf};

#[cfg(windows)]
const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\OpenLLMs";

/// A pasta de instalacao (OPEN_LLMS_INSTALL_DIR troca).
pub fn dir() -> PathBuf {
    if let Some(d) = std::env::var_os("OPEN_LLMS_INSTALL_DIR") {
        return d.into();
    }
    if cfg!(windows) {
        dirs::data_local_dir()
            .unwrap_or_default()
            .join("Programs")
            .join("open-llms")
    } else {
        dirs::home_dir()
            .unwrap_or_default()
            .join(".local")
            .join("bin")
    }
}

fn app() -> PathBuf {
    dir().join(if cfg!(windows) {
        "open-llms-app.exe"
    } else {
        "open-llms-app"
    })
}

fn is_installed() -> bool {
    let real = |p: PathBuf| std::fs::canonicalize(p).ok();
    let me = std::env::current_exe().ok().and_then(real);
    me.is_some() && me == real(app())
}

#[derive(Debug, PartialEq)]
enum First {
    Install,
    OpenInstalled,
}

/// A copia baixada so entra no lugar de uma versao mais antiga.
fn first_step(mine: &str, installed: Option<&str>) -> First {
    match installed {
        Some(v) if update::parse(v).is_some() && !update::newer(mine, v) => First::OpenInstalled,
        _ => First::Install,
    }
}

/// Instala esta copia e abre a instalada. Devolve true quando a instalada
/// assumiu. Com qualquer argumento (--portatil, por exemplo), aberto pelo
/// `open-llms app` ou compilado a mao, o app abre onde esta; se algo falha, tambem.
pub fn first_run() -> bool {
    if cfg!(target_os = "macos")
        || update::parse(update::current()).is_none()
        || std::env::args_os().len() > 1
        || std::env::var_os("OPEN_LLMS_EXE").is_some()
        || is_installed()
    {
        return false;
    }
    let Ok(me) = std::env::current_exe() else {
        return false;
    };
    let app = app();
    // se a copia antiga esta aberta, ela fica: ela se atualiza sozinha
    let copied = first_step(update::current(), installed_version().as_deref()) == First::Install
        && copy_in(&me, &app).is_ok();
    let opened = app.is_file() && std::process::Command::new(&app).spawn().is_ok();
    // o atalho leva alguns segundos: a janela ja esta abrindo enquanto isso
    if copied {
        if let Err(e) = register(&app) {
            eprintln!("{e}");
        }
    }
    opened
}

/// Grava o programa como um instalador faria: so o conteudo, sem o que o
/// navegador anotou sobre o download.
fn copy_in(src: &Path, dest: &Path) -> std::io::Result<()> {
    if let Some(d) = dest.parent() {
        std::fs::create_dir_all(d)?;
    }
    let new = dest.with_extension("new");
    std::io::copy(
        &mut std::fs::File::open(src)?,
        &mut std::fs::File::create(&new)?,
    )?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755))?;
    }
    std::fs::rename(&new, dest).inspect_err(|_| {
        let _ = std::fs::remove_file(&new);
    })
}

/// A atualizacao trocou a copia instalada: anota a versao nova.
pub fn note_version(v: &str) {
    if is_installed() {
        #[cfg(windows)]
        let _ = reg(&["add", KEY, "/v", "DisplayVersion", "/d", v, "/f"]);
        #[cfg(not(windows))]
        let _ = std::fs::write(version_file(), v);
    }
}

fn installed_version() -> Option<String> {
    if !app().is_file() {
        return None;
    }
    #[cfg(windows)]
    {
        version_in(&reg(&["query", KEY, "/v", "DisplayVersion"]).ok()?)
    }
    #[cfg(not(windows))]
    std::fs::read_to_string(version_file())
        .ok()
        .map(|v| v.trim().to_string())
}

/// O valor no que o `reg query` escreve.
#[cfg(windows)]
fn version_in(out: &str) -> Option<String> {
    out.lines()
        .find_map(|l| l.split_once("REG_SZ").map(|(_, v)| v.trim().to_string()))
}

#[cfg(windows)]
fn hidden(program: &str) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let mut c = std::process::Command::new(program);
    c.creation_flags(0x0800_0000); // sem janela de terminal
    c
}

#[cfg(windows)]
fn reg(args: &[&str]) -> Result<String, String> {
    let o = hidden("reg")
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if o.status.success() {
        Ok(String::from_utf8_lossy(&o.stdout).into_owned())
    } else {
        Err("não consegui registrar o Open-LLMs em Aplicativos instalados".into())
    }
}

#[cfg(windows)]
fn start_menu() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_default()
        .join(r"Microsoft\Windows\Start Menu\Programs\Open-LLMs.lnk")
}

#[cfg(windows)]
fn register(app: &Path) -> Result<(), String> {
    // os caminhos vao pelo ambiente: nenhuma aspa quebra o script
    let script = "$s=(New-Object -ComObject WScript.Shell).CreateShortcut($env:OL_LNK);$s.TargetPath=$env:OL_APP;$s.WorkingDirectory=$env:OL_DIR;$s.Description='Open-LLMs';$s.Save()";
    let ok = hidden("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("OL_LNK", start_menu())
        .env("OL_APP", app)
        .env("OL_DIR", dir())
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        return Err("não consegui criar o atalho no Menu Iniciar".into());
    }
    let exe = app.to_string_lossy();
    let folder = dir().to_string_lossy().into_owned();
    let remove = format!("\"{exe}\" --desinstalar");
    for (name, kind, value) in [
        ("DisplayName", "REG_SZ", "Open-LLMs"),
        ("DisplayVersion", "REG_SZ", update::current()),
        ("Publisher", "REG_SZ", "Open World"),
        ("DisplayIcon", "REG_SZ", &exe),
        ("InstallLocation", "REG_SZ", &folder),
        ("UninstallString", "REG_SZ", &remove),
        ("NoModify", "REG_DWORD", "1"),
        ("NoRepair", "REG_DWORD", "1"),
    ] {
        reg(&["add", KEY, "/v", name, "/t", kind, "/d", value, "/f"])?;
    }
    Ok(())
}

#[cfg(not(windows))]
fn data() -> PathBuf {
    dirs::data_dir().unwrap_or_default()
}

#[cfg(not(windows))]
fn version_file() -> PathBuf {
    data().join("open-llms-app.version")
}

#[cfg(not(windows))]
fn icon() -> PathBuf {
    data().join("icons/hicolor/256x256/apps/open-llms.png")
}

#[cfg(not(windows))]
fn register(app: &Path) -> Result<(), String> {
    let write = |f: PathBuf, body: &[u8]| {
        if let Some(d) = f.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(f, body).map_err(|e| e.to_string())
    };
    write(icon(), include_bytes!("../assets/logo.png"))?;
    write(version_file(), update::current().as_bytes())?;
    let text = format!(
        "[Desktop Entry]\nType=Application\nName=Open-LLMs\nComment=IAs rodando no seu computador\nExec=\"{}\"\nIcon=open-llms\nStartupWMClass=open-llms-app\nTerminal=false\nCategories=Development;Utility;\n",
        app.display()
    );
    write(
        data().join("applications/open-llms.desktop"),
        text.as_bytes(),
    )
}

/// --desinstalar: pergunta e tira o app e o motor. As IAs baixadas e as
/// conversas ficam.
pub fn uninstall(quiet: bool) -> Result<(), String> {
    if !quiet
        && rfd::MessageDialog::new()
            .set_title("Open-LLMs")
            .set_description(
                "Remover o Open-LLMs deste computador?\n\nAs IAs baixadas e as suas conversas continuam no PC.",
            )
            .set_buttons(rfd::MessageButtons::YesNo)
            .show()
            != rfd::MessageDialogResult::Yes
    {
        return Ok(());
    }
    let (app, dir) = (app(), dir());
    #[cfg(windows)]
    {
        let _ = std::fs::remove_file(start_menu());
        // o install.ps1 tambem poe um na area de trabalho
        if let Some(d) = dirs::desktop_dir() {
            let _ = std::fs::remove_file(d.join("Open-LLMs.lnk"));
        }
        let _ = reg(&["delete", KEY, "/f"]);
        // o programa aberto nao se apaga: um terminal escondido apaga logo depois.
        // rmdir sem /s so tira a pasta se ela ficou vazia
        use std::os::windows::process::CommandExt;
        let line = format!(
            "/c ping -n 3 127.0.0.1 >nul & del /f /q \"{}\" \"{}\" & rmdir \"{}\"",
            app.display(),
            dir.join("open-llms.exe").display(),
            dir.display()
        );
        hidden("cmd")
            .raw_arg(line)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(not(windows))]
    for f in [
        data().join("applications/open-llms.desktop"),
        icon(),
        version_file(),
        dir.join("open-llms"),
        app,
    ] {
        let _ = std::fs::remove_file(f);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nao_troca_por_uma_versao_igual_ou_mais_antiga() {
        assert_eq!(first_step("v1.0.9", None), First::Install);
        assert_eq!(first_step("v1.0.9", Some("v1.0.8")), First::Install);
        assert_eq!(first_step("v1.0.9", Some("")), First::Install);
        assert_eq!(first_step("v1.0.9", Some("v1.0.9")), First::OpenInstalled);
        assert_eq!(first_step("v1.0.9", Some("v1.0.10")), First::OpenInstalled);
    }

    #[test]
    fn copia_e_troca_a_antiga() {
        let d = std::env::temp_dir().join(format!("open-llms-instala-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let (src, dest) = (d.join("baixado.exe"), d.join("Programs").join("app.exe"));
        for body in ["um", "dois"] {
            std::fs::write(&src, body).unwrap();
            copy_in(&src, &dest).unwrap();
            assert_eq!(std::fs::read_to_string(&dest).unwrap(), body);
        }
        assert!(!dest.with_extension("new").exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(windows)]
    #[test]
    fn le_a_versao_do_registro() {
        let out = "\r\nHKEY_CURRENT_USER\\X\r\n    DisplayVersion    REG_SZ    v1.0.8\r\n";
        assert_eq!(version_in(out).as_deref(), Some("v1.0.8"));
        assert_eq!(version_in(""), None);
    }
}
