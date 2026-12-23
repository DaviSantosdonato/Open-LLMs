//! Os anexos da mensagem. Texto o app le sozinho; documentos (PDF, Word...) e
//! audios quem le e o motor, assim que a pessoa anexa.
use crate::app::{App, Bg};
use crate::{engine, images};
use std::path::{Path, PathBuf};

/// Quanto de um anexo vai junto com a mensagem, em letras.
pub const CLIP: usize = 50_000;
const MAX_TEXT: u64 = 20 << 20;

pub enum Read {
    /// Lendo: o que esta acontecendo agora.
    Now(String),
    Doc(String),
    Audio(String),
    Failed(String),
}

pub enum ReadEv {
    Step(String),
    Done(Result<(String, bool), String>),
}

pub fn name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

fn plain_text(p: &Path) -> Option<String> {
    // um HTML ou RTF tambem e texto, mas o motor tira as marcas
    let ext = p.extension()?.to_string_lossy().to_lowercase();
    if ["html", "htm", "pdf"].contains(&ext.as_str()) || std::fs::metadata(p).ok()?.len() > MAX_TEXT
    {
        return None;
    }
    std::fs::read_to_string(p)
        .ok()
        .filter(|t| !t.contains('\0'))
}

impl App {
    /// Comeca a ler os anexos que ainda nao foram lidos.
    pub fn read_attachments(&mut self) {
        let list = &self.attachments;
        self.reads.retain(|p, _| list.contains(p));
        let todo: Vec<PathBuf> = list
            .iter()
            .filter(|a| !images::is_image(a) && !self.reads.contains_key(*a))
            .cloned()
            .collect();
        for path in todo {
            if let Some(t) = plain_text(&path) {
                self.reads.insert(path, Read::Doc(t));
                continue;
            }
            if !self.engine.ready {
                continue; // tenta de novo quando ele ligar
            }
            self.reads.insert(path.clone(), Read::Now("Lendo".into()));
            let (base, tx, ctx) = (self.engine.url(), self.tx.clone(), self.ctx.clone());
            std::thread::spawn(move || {
                let send = |ev| {
                    let _ = tx.send(Bg::Read(path.clone(), ev));
                    ctx.request_repaint();
                };
                let r = engine::read_file(&base, &path, |s| send(ReadEv::Step(s)));
                send(ReadEv::Done(r));
            });
        }
    }

    pub fn read_event(&mut self, path: PathBuf, ev: ReadEv) {
        if !self.attachments.contains(&path) {
            return; // a pessoa tirou o anexo
        }
        let r = match ev {
            ReadEv::Step(s) => Read::Now(s),
            ReadEv::Done(Ok((t, true))) => Read::Audio(t),
            ReadEv::Done(Ok((t, false))) => {
                if t.chars().count() > CLIP {
                    self.notify(format!("{} é grande: só o começo vai junto. Para consultar inteiro, adicione em Configurações → Documentos.", name(&path)));
                }
                Read::Doc(t)
            }
            ReadEv::Done(Err(e)) => Read::Failed(e),
        };
        self.reads.insert(path, r);
    }

    /// O que ainda esta sendo lido, para mostrar em cima da caixa.
    pub fn reading(&self) -> Option<String> {
        self.attachments.iter().find_map(|a| {
            if images::is_image(a) {
                return None;
            }
            match self.reads.get(a) {
                None => Some(format!("{}: esperando o motor ligar…", name(a))),
                Some(Read::Now(s)) => Some(format!("{}: {s}…", name(a))),
                _ => None,
            }
        })
    }

    /// O primeiro anexo que nao deu para ler.
    pub fn unreadable(&self) -> Option<String> {
        self.attachments
            .iter()
            .find_map(|a| match self.reads.get(a) {
                Some(Read::Failed(e)) => Some(format!("{}: {e}", name(a))),
                _ => None,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn so_texto_de_verdade_fica_com_o_app() {
        let d = std::env::temp_dir().join(format!("olm-anexo-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = |n: &str, b: &[u8]| {
            let p = d.join(n);
            std::fs::write(&p, b).unwrap();
            p
        };
        assert_eq!(plain_text(&f("a.py", b"x = 1")).as_deref(), Some("x = 1"));
        assert!(plain_text(&f("a.html", b"<p>oi</p>")).is_none());
        assert!(plain_text(&f("a.docx", b"PK\x03\x04\xff\xfe")).is_none());
        assert!(plain_text(&f("a.ogg", b"OggS\0\0")).is_none());
        let _ = std::fs::remove_dir_all(d);
    }
}
