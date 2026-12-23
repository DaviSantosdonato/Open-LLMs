//! Trazer uma IA que nao esta no catalogo: um arquivo GGUF deste PC ou um
//! repositorio do Hugging Face.
use crate::app::{App, Bg};
use crate::engine;
use crate::theme::{self, Palette};
use eframe::egui::{self, RichText};
use serde::Deserialize;

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Repo {
    pub repo: String,
    #[serde(default)]
    pub downloads: u64,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct File {
    pub arquivo: String,
    #[serde(default)]
    pub gb: f64,
    #[serde(default)]
    pub ram_min_gb: u32,
    /// 0 cabe, 1 apertado, 2 nao cabe
    #[serde(default)]
    pub cabe: u8,
}

#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Files {
    pub data: Vec<File>,
    #[serde(default)]
    pub visao: String,
}

pub enum BringEv {
    Repos(Result<Vec<Repo>, String>),
    Files(String, Result<Files, String>),
    Added(Result<(String, String), String>),
    Removed(Result<(), String>),
}

#[derive(Default)]
pub struct Bring {
    pub q: String,
    pub repos: Option<Vec<Repo>>,
    pub open: Option<(String, Files)>,
    pub busy: String,
    pub error: String,
}

/// O nome do repositorio num texto: "dono/nome" ou o endereco da pagina.
pub fn repo_of(text: &str) -> Option<String> {
    let t = text.trim();
    let (t, link) = match t.split_once("huggingface.co/") {
        Some((_, r)) => (r, true),
        None => (t, false),
    };
    let mut it = t.split(['/', '?', '#']).filter(|s| !s.is_empty());
    let (a, b) = (it.next()?, it.next()?);
    let ok = |s: &str| {
        s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    ((link || it.next().is_none()) && ok(a) && ok(b)).then(|| format!("{a}/{b}"))
}

fn thousands(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1000..=999_999 => format!("{} mil", n / 1000),
        _ => format!("{} mi", n / 1_000_000),
    }
}

impl App {
    fn bring_run(&mut self, busy: &str, job: impl FnOnce(String) -> BringEv + Send + 'static) {
        if !self.engine.ready {
            self.bring.error =
                "O motor do Open-LLMs ainda está ligando. Tente de novo em alguns segundos.".into();
            return;
        }
        self.bring.busy = busy.into();
        self.bring.error.clear();
        let (base, tx, ctx) = (self.engine.url(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(Bg::Bring(job(base)));
            ctx.request_repaint();
        });
    }

    pub fn bring_event(&mut self, ev: BringEv) {
        self.bring.busy.clear();
        let mut fail = |e: String| self.bring.error = e;
        match ev {
            BringEv::Repos(Ok(r)) => self.bring.repos = Some(r),
            BringEv::Files(repo, Ok(f)) => self.bring.open = Some((repo, f)),
            BringEv::Added(Ok((id, nome))) => {
                self.st.model_provider = engine::PROVIDER.into();
                self.st.model = id;
                self.bring = Bring::default();
                self.notify(format!("{nome} entrou na lista e já está escolhida"));
                self.load_catalog();
            }
            BringEv::Removed(Ok(())) => {
                self.notify("IA tirada da lista");
                self.load_catalog();
            }
            BringEv::Repos(Err(e))
            | BringEv::Files(_, Err(e))
            | BringEv::Added(Err(e))
            | BringEv::Removed(Err(e)) => fail(e),
        }
    }

    fn bring_add(&mut self, body: serde_json::Value) {
        self.bring_run("Conferindo o arquivo", move |base| {
            BringEv::Added(engine::post(&format!("{base}/ias"), body).map(|v| {
                let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
                (s("id"), s("nome"))
            }))
        });
    }

    pub fn bring_open(&mut self, repo: String) {
        self.bring_run("Vendo os arquivos", move |base| {
            let r = engine::get(&format!("{base}/buscar/arquivos"), &[("repo", &repo)]);
            BringEv::Files(repo, r)
        });
    }

    pub fn bring_search(&mut self) {
        let q = self.bring.q.trim().to_string();
        if q.is_empty() {
            return;
        }
        self.bring.open = None;
        if let Some(r) = repo_of(&q) {
            return self.bring_open(r);
        }
        self.bring_run("Procurando no Hugging Face", move |base| {
            #[derive(Deserialize)]
            struct List {
                data: Vec<Repo>,
            }
            BringEv::Repos(
                engine::get::<List>(&format!("{base}/buscar"), &[("q", &q)]).map(|l| l.data),
            )
        });
    }

    pub fn bring_card(&mut self, ui: &mut egui::Ui, p: &Palette) {
        let mut pick = false;
        let mut search = false;
        let mut open = None;
        let mut back = false;
        let mut add = None;
        let mut remove = None;
        crate::pages::card(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            Self::card_title(ui, p, "Trazer outra IA");
            ui.label(RichText::new("Qualquer IA em formato GGUF: um arquivo que já está neste PC (ele fica onde está) ou uma do Hugging Face.").color(p.muted).size(13.0));
            ui.add_space(10.0);
            if theme::ghost_button(ui, p, "Escolher um arquivo deste PC", self.bring.busy.is_empty()).clicked() {
                pick = true;
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut self.bring.q).margin(theme::FIELD).hint_text("Nome da IA, ou o endereço no Hugging Face").desired_width(ui.available_width() - 110.0));
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let ready = !self.bring.q.trim().is_empty() && self.bring.busy.is_empty();
                search = theme::primary_button(ui, p, "Procurar", ready).clicked() || (enter && ready);
            });
            if !self.bring.busy.is_empty() {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    crate::theme::spinner(ui);
                    ui.label(RichText::new(&self.bring.busy).color(p.muted).size(13.0));
                });
            }
            if !self.bring.error.is_empty() {
                ui.add_space(8.0);
                ui.add(egui::Label::new(RichText::new(&self.bring.error).color(p.danger_ink).size(13.0)).wrap());
            }
            if let Some((repo, files)) = &self.bring.open {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if self.bring.repos.is_some() && theme::small_button(ui, p, "Voltar").clicked() {
                        back = true;
                    }
                    ui.label(RichText::new(repo).font(theme::strong(14.0)).color(p.text_strong));
                    if !files.visao.is_empty() {
                        ui.label(RichText::new("vê imagens").color(p.text3).size(12.5));
                    }
                });
                if files.data.is_empty() {
                    ui.label(RichText::new("Não achei um GGUF inteiro aqui. Se a IA não estiver em GGUF, use a página Converter.").color(p.muted).size(13.0));
                } else {
                    ui.label(RichText::new("O mesmo modelo em tamanhos diferentes: quanto maior, mais fiel e mais lento. Q4_K_M costuma ser a melhor escolha.").color(p.muted).size(13.0));
                }
                for f in &files.data {
                    ui.horizontal(|ui| {
                        ui.set_min_height(30.0);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if theme::small_button(ui, p, "Usar esta").clicked() && self.bring.busy.is_empty() {
                                add = Some(serde_json::json!({"repo": repo, "arquivo": f.arquivo}));
                            }
                            let (t, c) = match f.cabe {
                                0 => ("cabe", p.ok_ink),
                                1 => ("apertado", p.warn_ink),
                                _ => ("não cabe", p.danger_ink),
                            };
                            ui.label(RichText::new(t).color(c).size(12.5));
                            ui.label(RichText::new(format!("{:.1} GB", f.gb).replace('.', ",")).color(p.text3).size(12.5));
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.add(egui::Label::new(RichText::new(&f.arquivo).color(p.text).size(13.0)).truncate());
                            });
                        });
                    });
                }
            } else if let Some(repos) = &self.bring.repos {
                ui.add_space(10.0);
                if repos.is_empty() {
                    ui.label(RichText::new("Não achei nenhuma IA em GGUF com esse nome.").color(p.muted).size(13.0));
                }
                for r in repos {
                    ui.horizontal(|ui| {
                        ui.set_min_height(30.0);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if theme::small_button(ui, p, "Ver arquivos").clicked() && self.bring.busy.is_empty() {
                                open = Some(r.repo.clone());
                            }
                            ui.label(RichText::new(format!("{} downloads", thousands(r.downloads))).color(p.text3).size(12.5));
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.add(egui::Label::new(RichText::new(&r.repo).color(p.text).size(13.0)).truncate());
                            });
                        });
                    });
                }
            }
            let mine: Vec<_> = self.catalog.iter().filter(|m| m.minha).collect();
            if !mine.is_empty() {
                ui.add_space(12.0);
                ui.label(RichText::new("As que você trouxe").font(theme::strong(13.5)).color(p.text_strong));
                for m in mine {
                    ui.horizontal(|ui| {
                        ui.set_min_height(30.0);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let tip = if m.arquivo.is_empty() {
                                "Apaga também o que foi baixado"
                            } else {
                                "O arquivo continua no seu PC"
                            };
                            if theme::small_button(ui, p, "Tirar da lista").on_hover_text(tip).clicked() && self.bring.busy.is_empty() {
                                remove = Some(m.id.clone());
                            }
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                ui.add(egui::Label::new(RichText::new(&m.nome).color(p.text).size(13.0)).truncate());
                            });
                        });
                    });
                }
            }
        });
        if back {
            self.bring.open = None;
        }
        if search {
            self.bring_search();
        }
        if let Some(r) = open {
            self.bring_open(r);
        }
        if let Some(b) = add {
            self.bring_add(b);
        }
        if let Some(id) = remove {
            self.bring_run("Tirando da lista", move |base| {
                BringEv::Removed(engine::delete(&format!("{base}/ias/{id}")))
            });
        }
        if pick {
            if let Some(f) = rfd::FileDialog::new()
                .add_filter("IA em GGUF", &["gguf"])
                .pick_file()
            {
                self.bring_add(serde_json::json!({"caminho": f.display().to_string()}));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acha_o_repositorio() {
        let ok = Some("Qwen/Qwen3-4B-GGUF".to_string());
        assert_eq!(repo_of(" Qwen/Qwen3-4B-GGUF "), ok);
        assert_eq!(
            repo_of("https://huggingface.co/Qwen/Qwen3-4B-GGUF/tree/main?x=1"),
            ok
        );
        assert_eq!(repo_of("qwen 4b"), None);
        assert_eq!(repo_of("isto/e/aquilo"), None);
        assert_eq!(repo_of("gemma 3/4 bits"), None);
        assert_eq!(thousands(83_481), "83 mil");
    }
}
