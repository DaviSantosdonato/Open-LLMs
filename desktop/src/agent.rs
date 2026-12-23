//! O jeito do agente trabalhar, igual no app e no teste do agente (medir):
//! as instrucoes, a conversa que vai para a IA, os comandos da resposta,
//! cada passo e o relatorio que volta para ela.
use crate::llm::ChatMsg;
use crate::model::{extract_commands, AgentMode, CmdStatus, Command, Message, Role};
use crate::{images, mcp, skills, tools};
use std::path::Path;

/// As instrucoes do modo, as extensoes e onde o agente esta.
pub fn agent_system(base: &str, ext: &str, dir: &Path) -> String {
    format!(
        "{base}{ext}\n\nPasta de trabalho: {}\nSistema: {}\nData de hoje: {}",
        dir.display(),
        if cfg!(windows) {
            "Windows (o terminal é o PowerShell)"
        } else if cfg!(target_os = "macos") {
            "macOS (o terminal é o sh)"
        } else {
            "Linux (o terminal é o sh)"
        },
        chrono::Local::now().format("%Y-%m-%d")
    )
}

/// A conversa no formato da IA, juntando mensagens seguidas do mesmo papel.
pub fn chat_history(messages: &[Message]) -> Vec<ChatMsg> {
    let mut msgs: Vec<ChatMsg> = Vec::new();
    for m in messages {
        if m.error {
            continue;
        }
        let (role, content) = match m.role {
            Role::User => ("user", format!("{}{}", m.content, m.context)),
            Role::Assistant => ("assistant", m.content.clone()),
            Role::Tool => ("user", format!("Resultado dos comandos:\n{}", m.content)),
            Role::Note => continue,
        };
        // a imagem que a IA criou fica so na conversa: o texto ja diz o que e
        let pics: &[String] = if m.role == Role::User { &m.images } else { &[] };
        if content.trim().is_empty() && pics.is_empty() {
            continue;
        }
        match msgs.last_mut() {
            Some(last) if last.role == role => {
                last.text.push_str("\n\n");
                last.text.push_str(&content);
                last.images.extend(pics.iter().cloned());
                // juntas podem passar do limite do motor: ficam as mais novas
                let extra = last.images.len().saturating_sub(images::MAX);
                last.images.drain(..extra);
            }
            _ => msgs.push(ChatMsg {
                images: pics.to_vec(),
                ..ChatMsg::new(role, content)
            }),
        }
    }
    msgs
}

/// Troca as imagens por um aviso em texto, para uma IA que so le texto
/// continuar a conversa. Diz se havia alguma.
pub fn drop_images(msgs: &mut [ChatMsg]) -> bool {
    let mut had = false;
    for m in msgs.iter_mut().filter(|m| !m.images.is_empty()) {
        m.images.clear();
        m.text
            .push_str("\n\n[aqui havia uma imagem que você não consegue ver]");
        had = true;
    }
    had
}

/// Os comandos de uma resposta. Codigo e Depurar rodam comandos; todos os
/// modos podem abrir paginas e pesquisar.
pub fn reply_commands(content: &str, mode: AgentMode) -> Vec<Command> {
    let runs = mode.runs_commands();
    extract_commands(content)
        .into_iter()
        .filter(|(k, _)| runs || (k != "run" && k != "arquivo"))
        .map(|(kind, cmd)| Command {
            cmd,
            status: CmdStatus::Waiting,
            kind,
        })
        .collect()
}

/// Faz um passo (menos abrir pagina, que o app tambem mostra no painel).
/// `read`: skills ja lidas nesta conversa.
pub fn run_step(
    kind: &str,
    cmd: &str,
    dir: &Path,
    reg: &mcp::Registry,
    sk: &[skills::Skill],
    read: &[String],
    stop: &std::sync::atomic::AtomicBool,
) -> String {
    match kind {
        "busca" => tools::web_search(cmd),
        "arquivo" => tools::write_file(dir, cmd),
        "mcp" => mcp::call(reg, cmd),
        "skill" => match sk.iter().find(|s| s.name == cmd.trim()) {
            Some(s) if read.contains(&s.name) => format!(
                "Você já leu a skill {} (as instruções estão mais acima). Não peça de novo: faça agora o pedido do usuário seguindo essas instruções.",
                s.name
            ),
            Some(s) => skills::load(s),
            None => format!(
                "Não achei a skill {}. Disponíveis: {}.",
                cmd.trim(),
                if sk.is_empty() {
                    "nenhuma".to_string()
                } else {
                    sk.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(", ")
                }
            ),
        },
        _ => tools::run_until(cmd, dir, tools::CMD_LIMIT, stop),
    }
}

/// O que volta para a IA depois dos passos.
pub fn tool_report(commands: &[Command]) -> String {
    let mut r = String::new();
    for c in commands {
        match &c.status {
            CmdStatus::Done(out) => {
                let head = match c.kind.as_str() {
                    "web" => format!("[página {}]", c.cmd),
                    "busca" => format!("[busca: {}]", c.cmd),
                    "arquivo" => format!("[arquivo {}]", c.cmd.lines().next().unwrap_or("")),
                    "mcp" => format!("[ferramenta {}]", c.cmd.lines().next().unwrap_or("")),
                    "skill" => format!("[skill {}]", c.cmd),
                    _ => format!("$ {}", c.cmd),
                };
                r.push_str(&format!(
                    "{head}\n{}\n\n",
                    if out.is_empty() { "(sem saída)" } else { out }
                ))
            }
            _ => r.push_str(&format!(
                "$ {}\n(o usuário preferiu não rodar este comando)\n\n",
                c.cmd
            )),
        }
    }
    r.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imagens_na_conversa() {
        let user = |t: &str, i: &[&str]| {
            let mut m = Message::new(Role::User, t);
            m.images = i.iter().map(|s| s.to_string()).collect();
            m
        };
        let mut failed = Message::new(Role::Assistant, "deu erro");
        failed.error = true;
        let many: Vec<String> = (0..images::MAX).map(|i| format!("{i}.png")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        let msgs = [
            user("", &["a.png"]),
            Message::new(Role::Assistant, "um gato"),
            user("e estas?", &["velha.png"]),
            failed,
            user("de novo", &many),
        ];
        let mut h = chat_history(&msgs);
        assert_eq!(h.len(), 3);
        assert_eq!(h[0].images, ["a.png"]);
        assert_eq!(h[2].text, "e estas?\n\nde novo");
        assert_eq!(h[2].images, many); // as mais novas, dentro do limite
        assert!(drop_images(&mut h));
        assert!(h.iter().all(|m| m.images.is_empty()));
        assert!(h[0].text.contains("não consegue ver") && h[1].text == "um gato");
        assert!(!drop_images(&mut h));
    }
}
