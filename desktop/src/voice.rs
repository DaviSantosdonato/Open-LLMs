//! Ler as respostas em voz alta. O motor faz a fala, frase por frase, e aqui
//! ela toca assim que cada uma chega.
use crate::app::{App, Bg};
use crate::engine;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

/// A resposta que esta sendo lida agora.
pub struct Speaking {
    id: u64,
    pub sid: u64,
    pub msg: usize,
    /// O que falta para comecar; None quando ja esta falando.
    pub wait: Option<String>,
    stop: Arc<AtomicBool>,
}

impl Drop for Speaking {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub enum VoiceEv {
    Step(String),
    Playing,
    End(Result<(), String>),
}

impl App {
    /// Comeca a ler a resposta, ou para se ja era ela.
    pub fn toggle_voice(&mut self, sid: u64, msg: usize, text: String) {
        let same = self
            .speaking
            .take()
            .is_some_and(|s| s.sid == sid && s.msg == msg);
        if same {
            return;
        }
        if !self.engine.ready {
            self.notify("O motor ainda está ligando");
            return;
        }
        self.voice_id += 1;
        let id = self.voice_id;
        let stop = Arc::new(AtomicBool::new(false));
        self.speaking = Some(Speaking {
            id,
            sid,
            msg,
            wait: Some("Preparando a voz".into()),
            stop: stop.clone(),
        });
        let voice = if self.st.voice_low {
            "masculina"
        } else {
            "feminina"
        };
        let (base, tx, ctx) = (self.engine.url(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let send = |ev| {
                let _ = tx.send(Bg::Voice(id, ev));
                ctx.request_repaint();
            };
            let r = speak(&base, &text, voice, &stop, &send);
            send(VoiceEv::End(r));
        });
    }

    pub fn voice_event(&mut self, id: u64, ev: VoiceEv) {
        let Some(s) = self.speaking.as_mut().filter(|s| s.id == id) else {
            return; // a pessoa ja parou esta
        };
        match ev {
            VoiceEv::Step(t) => s.wait = Some(t),
            VoiceEv::Playing => s.wait = None,
            VoiceEv::End(r) => {
                self.speaking = None;
                if let Err(e) = r {
                    self.notify(format!("Não consegui ler em voz alta: {e}"));
                }
            }
        }
    }
}

fn speak(
    base: &str,
    text: &str,
    voice: &str,
    stop: &AtomicBool,
    send: &(impl Fn(VoiceEv) + Sync),
) -> Result<(), String> {
    // a proxima frase e feita enquanto esta toca
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    std::thread::scope(|s| {
        let player = s.spawn(move || {
            let mut first = true;
            for wav in rx {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                if std::mem::take(&mut first) {
                    send(VoiceEv::Playing);
                }
                if let Err(e) = play(&wav, stop) {
                    stop.store(true, Ordering::Relaxed);
                    return Err(e);
                }
            }
            Ok(())
        });
        let made = engine::speak(base, text, voice, |ev| {
            match ev {
                engine::Spoken::Step(t) => send(VoiceEv::Step(t)),
                engine::Spoken::Wav(w) => drop(tx.send(w)),
            }
            !stop.load(Ordering::Relaxed)
        });
        drop(tx);
        let played = player.join().unwrap_or(Err("o som parou".into()));
        played.and(made)
    })
}

/// Quanto dura um WAV dos que o motor faz: 24 mil amostras por segundo, 16 bits.
fn length(wav: &[u8]) -> Duration {
    Duration::from_secs_f64(wav.len().saturating_sub(44) as f64 / 48_000.0)
}

#[cfg(windows)]
fn play(wav: &[u8], stop: &AtomicBool) -> Result<(), String> {
    // o tocador que ja vem no Windows
    #[link(name = "winmm")]
    extern "system" {
        fn PlaySoundW(sound: *const u8, module: *const u8, flags: u32) -> i32;
    }
    const ASYNC: u32 = 0x1;
    const NO_DEFAULT: u32 = 0x2;
    const MEMORY: u32 = 0x4;
    // SAFETY: com ASYNC o Windows le `wav` enquanto toca; a chamada com nulo,
    // logo abaixo, para o som antes de `wav` sair da memoria.
    let ok = unsafe { PlaySoundW(wav.as_ptr(), std::ptr::null(), ASYNC | NO_DEFAULT | MEMORY) };
    if ok == 0 {
        return Err("o Windows não achou uma saída de som".into());
    }
    let end = std::time::Instant::now() + length(wav);
    while std::time::Instant::now() < end && !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(20));
    }
    unsafe { PlaySoundW(std::ptr::null(), std::ptr::null(), 0) };
    Ok(())
}

#[cfg(not(windows))]
fn play(wav: &[u8], stop: &AtomicBool) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let players: &[&[&str]] = &[&["afplay"]];
    #[cfg(not(target_os = "macos"))]
    let players: &[&[&str]] = &[
        &["paplay"],
        &["aplay", "-q"],
        &["ffplay", "-nodisp", "-autoexit", "-loglevel", "quiet"],
    ];
    play_with(players, wav, stop)
}

#[cfg(not(windows))]
fn play_with(players: &[&[&str]], wav: &[u8], stop: &AtomicBool) -> Result<(), String> {
    use std::process::{Command, Stdio};
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let file = std::env::temp_dir().join(format!(
        "open-llms-fala-{}-{}.wav",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&file, wav).map_err(|e| e.to_string())?;
    let mut out = Err("não achei um programa para tocar som neste PC".to_string());
    for p in players {
        let Ok(mut c) = Command::new(p[0])
            .args(&p[1..])
            .arg(&file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            continue; // nao esta instalado
        };
        let end = std::time::Instant::now() + length(wav) + Duration::from_secs(5);
        let done = loop {
            match c.try_wait() {
                Ok(Some(st)) => break st.success(),
                Ok(None) if !stop.load(Ordering::Relaxed) && std::time::Instant::now() < end => {
                    std::thread::sleep(Duration::from_millis(20))
                }
                _ => {
                    let _ = c.kill();
                    let _ = c.wait();
                    break true;
                }
            }
        };
        if done {
            out = Ok(());
            break;
        }
        out = Err("não consegui tocar o som neste PC".into());
    }
    let _ = std::fs::remove_file(&file);
    out
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn toca_para_e_tenta_o_proximo() {
        let wav = vec![0u8; 44 + 48_000];
        let go = AtomicBool::new(false);
        assert_eq!(length(&wav), Duration::from_secs(1));
        assert!(play_with(&[&["nao-existe-isto"]], &wav, &go).is_err());
        assert!(play_with(&[&["false"]], &wav, &go).is_err());
        assert!(play_with(&[&["nao-existe-isto"], &["false"], &["true"]], &wav, &go).is_ok());
        // parar no meio nao espera o fim
        go.store(true, Ordering::Relaxed);
        let t = std::time::Instant::now();
        assert!(play_with(&[&["sh", "-c", "sleep 5"]], &wav, &go).is_ok());
        assert!(t.elapsed() < Duration::from_secs(2));
    }

    /// Precisa do motor ligado: OPEN_LLMS_API=http://127.0.0.1:11435/v1 e um
    /// "paplay" no PATH.
    #[test]
    #[ignore]
    fn fala_de_verdade() {
        let base = std::env::var("OPEN_LLMS_API").unwrap();
        let go = AtomicBool::new(false);
        let text = std::env::var("TEXTO").unwrap();
        speak(&base, &text, "feminina", &go, &|ev| match ev {
            VoiceEv::Step(s) => println!("{s}"),
            VoiceEv::Playing => println!("tocando"),
            VoiceEv::End(_) => {}
        })
        .unwrap();
    }
}
