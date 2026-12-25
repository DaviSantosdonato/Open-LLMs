//! O modo "Criar imagem": o pedido vai para o motor, que passa ele para o
//! ingles com a IA da conversa e desenha.
use crate::app::{now_ts, App, Bg};
use crate::model::{AgentMode, Message, Motor, Role};
use crate::{engine, images};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub enum DrawEv {
    Step(String, u64, u64),
    /// A imagem guardada e o pedido em ingles que a IA recebeu.
    Done(Result<(String, String), String>),
}

const HEAD: &str = "Pedido em inglês: ";

/// O pedido da pessoa e, se a conversa ja tem uma imagem criada, o dela.
fn request(msgs: &[Message]) -> Option<(String, String)> {
    let i = msgs.iter().rposition(|m| m.role == Role::User)?;
    let ask = msgs[i].content.trim().to_string();
    let before = msgs[..i]
        .iter()
        .rev()
        .find(|m| m.role == Role::Assistant && !m.images.is_empty())
        .and_then(|m| m.content.strip_prefix(HEAD))
        .unwrap_or("");
    (!ask.is_empty()).then(|| (ask, before.to_string()))
}

impl App {
    pub fn start_draw(&mut self, sid: u64) {
        let Some((ask, before)) = self.st.session(sid).and_then(|s| request(&s.messages)) else {
            return;
        };
        let mut body = serde_json::json!({ "prompt": ask, "open_llms": { "anterior": before } });
        if self.st.model_provider == engine::PROVIDER && !self.st.model.is_empty() {
            // a IA treinada ("base+nome") traduz com a base
            let base = self.st.model.split('+').next().unwrap_or_default();
            body["open_llms"]["ia"] = base.into();
        }
        if self.st.motor == Motor::LlamaCpp {
            body["open_llms"]["motor"] = "llama.cpp".into();
        }
        if let Some(s) = self.st.session_mut(sid) {
            let mut m = Message::new(Role::Assistant, "");
            m.model = "DreamShaper 8 LCM".into();
            m.mode = AgentMode::Draw;
            s.messages.push(m);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.streams.insert(sid, cancel.clone());
        self.live.insert(sid, ("Preparando".into(), 0, 0));
        let (base, tx, ctx) = (self.engine.url(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let send = |ev| {
                let _ = tx.send(Bg::Draw(sid, ev));
                ctx.request_repaint();
            };
            let r = engine::draw(&base, &body, |label, done, total| {
                send(DrawEv::Step(label, done, total));
                !cancel.load(Ordering::Relaxed)
            })
            .and_then(|(png, prompt)| Ok((images::store_bytes(&png)?, prompt)));
            send(DrawEv::Done(r));
        });
    }

    pub fn draw_event(&mut self, sid: u64, ev: DrawEv) {
        let r = match ev {
            DrawEv::Step(label, done, total) => {
                if self.streams.contains_key(&sid) {
                    self.live.insert(sid, (label, done, total));
                }
                return;
            }
            DrawEv::Done(r) => r,
        };
        self.live.remove(&sid);
        self.streams.remove(&sid);
        let Some(s) = self.st.session_mut(sid) else {
            // a sessao foi apagada enquanto desenhava
            if let Ok((name, _)) = r {
                images::remove(&name);
            }
            return;
        };
        s.updated = now_ts();
        if let Some(m) = s.messages.last_mut() {
            match r {
                Ok((name, prompt)) => {
                    m.images = vec![name];
                    m.content = format!("{HEAD}{prompt}");
                }
                Err(e) => {
                    m.content = e;
                    m.error = true;
                }
            }
        }
        self.next_queued(sid);
    }

    /// Guarda uma copia da imagem onde a pessoa escolher.
    pub fn save_image(&mut self, name: &str) {
        let Some(to) = rfd::FileDialog::new()
            .set_file_name("imagem.png")
            .add_filter("Imagem PNG", &["png"])
            .save_file()
        else {
            return;
        };
        match images::copy_to(name, &to) {
            Ok(()) => self.notify("Imagem salva"),
            Err(e) => self.notify(format!("Não consegui salvar: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pedido_novo_leva_o_da_imagem_anterior() {
        let mut s = Vec::new();
        assert!(request(&s).is_none());
        s.push(Message::new(Role::User, "um gato"));
        assert_eq!(request(&s), Some(("um gato".into(), "".into())));
        let mut m = Message::new(Role::Assistant, format!("{HEAD}a cat"));
        m.images = vec!["x.png".into()];
        s.push(m);
        s.push(Message::new(Role::User, "agora de noite"));
        assert_eq!(request(&s), Some(("agora de noite".into(), "a cat".into())));
    }
}
