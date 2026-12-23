//! O jeito do agente trabalhar, igual no app e no teste do agente (medir):
//! as instrucoes, a conversa que vai para a IA, os comandos da resposta,
//! cada passo e o relatorio que volta para ela.
use crate::llm::ChatMsg;
use crate::model::{extract_commands, AgentMode, CmdStatus, Command, Message, Role, Think};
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
        .filter(|(k, _)| runs || !matches!(k.as_str(), "run" | "arquivo" | "acrescentar"))
        .map(|(kind, cmd)| Command {
            cmd,
            status: CmdStatus::Waiting,
            kind,
        })
        .collect()
}

/// Faz um passo (menos abrir pagina, que o app tambem mostra no painel).
/// `read`: skills ja lidas nesta conversa; `seen`: o que diz `seen_files`.
pub fn run_step(
    kind: &str,
    cmd: &str,
    dir: &Path,
    reg: &mcp::Registry,
    sk: &[skills::Skill],
    read: &[String],
    seen: &str,
    stop: &std::sync::atomic::AtomicBool,
) -> String {
    match kind {
        "busca" => match tools::local_search(dir, cmd, seen) {
            Some(why) => why,
            None => tools::web_search(cmd),
        },
        "acrescentar" => match tools::unread_append(dir, cmd, seen) {
            Some(why) => why,
            None => tools::append_file(dir, cmd),
        },
        "arquivo" => match tools::unread(dir, cmd, seen) {
            Some(why) => why,
            None => tools::write_file(dir, cmd),
        },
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
        _ => {
            let mut out = tools::run_until(cmd, dir, tools::CMD_LIMIT, stop);
            if tools::missing_file(&out) {
                out.push_str(&format!(
                    "\nNa pasta de trabalho tem: {}",
                    tools::listing(dir)
                ));
            }
            out
        }
    }
}

/// O que mostra quais arquivos a IA ja viu nesta conversa: os comandos feitos
/// e os anexos da pessoa.
pub fn seen_files(messages: &[Message]) -> String {
    let mut out = String::new();
    let mut asked: Vec<(String, String)> = Vec::new();
    for m in messages {
        match m.role {
            Role::User => out.push_str(&m.context),
            Role::Assistant => asked = extract_commands(&m.content),
            Role::Tool => {
                // cada passo e um trecho do relatorio; o que falhou nao conta
                for part in m.content.split("\n\n") {
                    let head = part.lines().next().unwrap_or("");
                    let step = head.starts_with("$ ") || head.starts_with("[arquivo ");
                    if step && !tools::missing_file(part) {
                        out.push_str(head);
                        out.push('\n');
                    }
                    // o que foi recusado nao passa se vier igual de novo
                    if part.contains("\nNão mudei ") {
                        for (_, spec) in &asked {
                            let path = spec.lines().next().unwrap_or("");
                            if head == format!("[arquivo {path}]") {
                                out.push_str(&tools::refused_mark(spec));
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        out.push('\n');
    }
    out
}

const NOT_RUN: &str = "[aviso] O bloco `bash` não foi rodado: é só texto. Para rodar um comando, escreva ele num bloco cuja linguagem é `run`.";

/// A resposta tem um comando no bloco errado, que o app nao roda.
fn shell_block(text: &str) -> bool {
    text.lines().any(|l| {
        let l = l.trim().to_lowercase();
        l.strip_prefix("```").is_some_and(|x| {
            matches!(
                x,
                "bash" | "sh" | "shell" | "powershell" | "cmd" | "console"
            )
        })
    })
}

const REPEATED: &str = "[repetido]";

/// O resultado dos passos como mensagem. Se for igual a um que a IA ja
/// recebeu depois do ultimo pedido da pessoa, avisa: as pequenas ficam
/// tentando a mesma coisa sem parar.
pub fn tool_message(commands: &[Command], messages: &[Message]) -> Message {
    let mut r = tool_report(commands);
    let last = messages.last().map_or("", |m| m.content.as_str());
    if shell_block(last) {
        r.push_str(NOT_RUN);
        r.push_str("\n\n");
    }
    let again = messages
        .iter()
        .rev()
        .take_while(|m| m.role != Role::User)
        .any(|m| {
            m.role == Role::Tool
                && m.content.split(REPEATED).next().map(str::trim_end) == Some(r.trim_end())
        });
    if again {
        r.push_str("\n\n");
        r.push_str(REPEATED);
        r.push_str(" Você já fez exatamente isso e o resultado foi o mesmo. Não repita: descubra por que não deu certo e tente de outro jeito, ou responda com o que já sabe.");
    }
    Message::new(Role::Tool, r)
}

/// A IA disse que ia fazer algo e parou sem escrever o bloco: devolve o aviso.
/// So uma vez por pedido da pessoa.
pub fn unfinished(mode: AgentMode, messages: &[Message]) -> Option<Message> {
    let last = messages.last()?;
    if !mode.runs_commands() || last.role != Role::Assistant || last.error {
        return None;
    }
    let end = last.content.trim().lines().last()?.to_lowercase();
    let verbs = [
        "rodar",
        "executar",
        "verificar",
        "ler ",
        "criar",
        "listar",
        "abrir",
        "corrigir",
        "fazer isso",
        "tentar",
        "adicionar",
        "acrescentar",
        "alterar",
        "mudar ",
        "reescrever",
    ];
    let promised = ["vou ", "vamos "].iter().any(|v| {
        end.match_indices(v).any(|(i, _)| {
            let next = end[i + v.len()..].trim_start_matches("agora ");
            verbs.iter().any(|x| next.starts_with(x))
        })
    });
    let mut tools = messages
        .iter()
        .rev()
        .take_while(|m| m.role != Role::User)
        .filter(|m| m.role == Role::Tool)
        .peekable();
    // so mostrou o comando, sem ter feito nada ainda
    if tools.peek().is_none() && shell_block(&last.content) {
        return Some(Message::new(Role::Tool, NOT_RUN));
    }
    // o ultimo comando falhou e a IA so mostrou como consertaria
    let failed = tools
        .peek()
        .is_some_and(|m| m.content.contains("[código de saída"));
    let nudged = tools.any(|m| m.content.starts_with(NUDGE) || m.content.starts_with(ONLY_SHOWN));
    if failed && !nudged && last.content.contains("```") {
        return Some(Message::new(Role::Tool, ONLY_SHOWN));
    }
    (promised && !nudged).then(|| {
        Message::new(Role::Tool, format!("{NUDGE} nada foi feito, porque faltou o bloco da ferramenta. Escreva o bloco agora ou responda ao pedido."))
    })
}

const ONLY_SHOWN: &str = "[aviso] O último comando deu erro, e você só mostrou a mudança: nenhum arquivo foi alterado. Se o pedido é consertar, leia o arquivo com `run`, grave a correção com o bloco `arquivo` e rode de novo.";

const NUDGE: &str = "[aviso] Você disse que ia fazer, mas";

/// Quanto a IA varia ao trabalhar em arquivos: pouco. O padrao do llama.cpp
/// (0.8) serve para conversar, mas atrapalha ao escrever codigo e comandos.
pub const TEMPERATURE: f64 = 0.3;

/// Pensar para sair de um erro: o bastante para rever o passo, sem demorar
/// minutos num PC comum.
const STUCK_THINK: i64 = 256;

/// Quanto a IA pensa antes do proximo passo do agente. Com "um pouco", ela
/// age direto, que e bem mais rapido, e so para para pensar quando um passo
/// deu errado ou se repetiu.
pub fn think_tokens(think: Think, mode: AgentMode, messages: &[Message]) -> i64 {
    if think != Think::Short || !mode.runs_commands() {
        return think.tokens();
    }
    let stuck = messages.last().is_some_and(|m| {
        m.role == Role::Tool
            && (m.content.contains(REPEATED)
                || m.content.contains("[código de saída")
                || m.content.contains("\nNão consegui")
                || m.content.contains("\nNão gravei")
                || m.content.contains("\nNão mudei"))
    });
    if stuck {
        STUCK_THINK
    } else {
        0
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
                    "arquivo" | "acrescentar" => {
                        format!("[arquivo {}]", c.cmd.lines().next().unwrap_or(""))
                    }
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
    fn so_conta_como_lido_o_que_abriu() {
        let run = |cmd: &str, out: &str| Command {
            kind: "run".into(),
            cmd: cmd.into(),
            status: CmdStatus::Done(out.into()),
        };
        let r = tool_report(&[
            run("cat a.py", "x = 1"),
            run("cat /x/b.py", "cat: /x/b.py: No such file or directory"),
        ]);
        let seen = seen_files(&[Message::new(Role::Tool, r)]);
        assert!(seen.contains("a.py") && !seen.contains("b.py"), "{seen}");
    }

    #[test]
    fn cobra_o_que_prometeu_uma_vez_so() {
        let mut msgs = vec![
            Message::new(Role::User, "qual o maior?"),
            Message::new(
                Role::Assistant,
                "Posso usar `ls -l`. Vamos executar esse comando.",
            ),
        ];
        assert!(unfinished(AgentMode::Ask, &msgs).is_none());
        let n = unfinished(AgentMode::Code, &msgs).unwrap();
        msgs.push(n);
        msgs.push(Message::new(Role::Assistant, "Vou tentar novamente."));
        assert!(unfinished(AgentMode::Code, &msgs).is_none());
        let m = [
            Message::new(Role::User, "x"),
            Message::new(Role::Assistant, "Rode:\n```bash\nls\n```"),
        ];
        assert!(unfinished(AgentMode::Code, &m)
            .unwrap()
            .content
            .contains("`run`"));
        assert!(tool_message(&[], &m).content.contains("não foi rodado"));
        let mut m = vec![
            Message::new(Role::User, "conserte"),
            Message::new(Role::Tool, "$ python a.py\nKeyError\n[código de saída 1]"),
            Message::new(Role::Assistant, "Adicione:\n```python\nx = 1\n```"),
        ];
        let w = unfinished(AgentMode::Code, &m).unwrap();
        assert!(w.content.contains("nenhum arquivo foi alterado"));
        m.extend([w, Message::new(Role::Assistant, "```python\nx = 1\n```")]);
        assert!(
            unfinished(AgentMode::Code, &m).is_none(),
            "avisa uma vez só"
        );
        for done in ["Pronto, criei o arquivo.", "Se quiser, vou além.", ""] {
            let m = [
                Message::new(Role::User, "x"),
                Message::new(Role::Assistant, done),
            ];
            assert!(unfinished(AgentMode::Code, &m).is_none(), "{done}");
        }
    }

    #[test]
    fn nao_grava_de_novo_o_que_foi_recusado() {
        let d = std::env::temp_dir().join(format!("open-llms-recusa-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("p.json"), "[1]\n").unwrap();
        let mut msgs = vec![Message::new(Role::User, "mude")];
        let mut step = |body: &str| {
            let r = format!("```arquivo p.json\n{body}\n```");
            msgs.push(Message::new(Role::Assistant, &r));
            let mut c = reply_commands(&r, AgentMode::Code);
            let seen = seen_files(&msgs);
            let stop = Default::default();
            let out = run_step(
                "arquivo",
                &c[0].cmd,
                &d,
                &Default::default(),
                &[],
                &[],
                &seen,
                &stop,
            );
            c[0].status = CmdStatus::Done(out.clone());
            let m = tool_message(&c, &msgs);
            msgs.push(m);
            out
        };
        assert!(step("[9]").contains("Não mudei"));
        assert!(step("[9]").contains("Não mudei"), "igual ao recusado");
        assert!(step("[9]").contains("Reescrevi"), "insistiu depois de ver");
        assert!(step("[2]").contains("Reescrevi"));
        assert_eq!(std::fs::read_to_string(d.join("p.json")).unwrap(), "[2]\n");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn avisa_a_repeticao_e_so_entao_pensa() {
        let cmd = |out: &str| Command {
            kind: "run".into(),
            cmd: "conta".into(),
            status: CmdStatus::Done(out.into()),
        };
        let think = |m: &[Message]| think_tokens(Think::Short, AgentMode::Code, m);
        let mut msgs = vec![Message::new(Role::User, "some")];
        assert_eq!(think(&msgs), 0);
        assert_eq!(think_tokens(Think::Short, AgentMode::Ask, &msgs), 512);
        assert_eq!(think_tokens(Think::Free, AgentMode::Code, &msgs), -1);
        for again in [false, true, true] {
            msgs.push(Message::new(Role::Assistant, "vou contar"));
            let m = tool_message(&[cmd("0")], &msgs);
            assert_eq!(m.content.contains("Não repita"), again);
            msgs.push(m);
            assert_eq!(think(&msgs), if again { STUCK_THINK } else { 0 });
        }
        // um pedido novo comeca do zero
        msgs.push(Message::new(Role::User, "de novo"));
        assert!(!tool_message(&[cmd("0")], &msgs)
            .content
            .contains("Não repita"));
        msgs.push(tool_message(&[cmd("x\n[código de saída 2]")], &msgs));
        assert_eq!(think(&msgs), STUCK_THINK);
    }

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
