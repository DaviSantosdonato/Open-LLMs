//! A biblioteca de documentos: o que a IA consulta para responder.
use crate::app::{App, Bg};
use crate::engine;
use crate::theme::{self, Palette};
use eframe::egui::{self, RichText};
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Clone, Debug)]
pub struct Doc {
    pub id: String,
    pub nome: String,
    #[serde(default)]
    pub caminho: String,
    #[serde(default)]
    pub trechos: u64,
    #[serde(default)]
    pub mudou: bool,
    #[serde(default)]
    pub sumiu: bool,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Reading {
    pub nome: String,
    #[serde(default)]
    pub fase: String,
    #[serde(default)]
    pub feito: u64,
    #[serde(default)]
    pub total: u64,
    #[serde(default)]
    pub faltam: u64,
}

#[derive(Deserialize, Clone, Debug)]
pub struct Failed {
    pub nome: String,
    pub erro: String,
}

#[derive(Deserialize, Clone, Debug, Default)]
pub struct Library {
    #[serde(default)]
    pub data: Vec<Doc>,
    #[serde(default)]
    pub erros: Vec<Failed>,
    pub lendo: Option<Reading>,
}

/// Um trecho que a IA consultou para dar uma resposta.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Source {
    pub nome: String,
    #[serde(default)]
    pub onde: String,
    #[serde(default)]
    pub texto: String,
}

impl Source {
    pub fn label(&self) -> String {
        if self.onde.is_empty() {
            self.nome.clone()
        } else {
            format!("{}, {}", self.nome, self.onde)
        }
    }
}

#[derive(Default)]
pub struct Docs {
    pub lib: Library,
    pub error: String,
    asked: bool,
}

impl App {
    /// Busca a lista; enquanto algo esta sendo lido, busca de novo sozinho.
    pub fn load_docs(&mut self) {
        if !self.engine.ready || self.docs.asked {
            return;
        }
        self.docs.asked = true;
        let (base, tx, ctx) = (self.engine.url(), self.tx.clone(), self.ctx.clone());
        let wait = self.docs.lib.lendo.is_some();
        std::thread::spawn(move || {
            if wait {
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
            let r = engine::get(&format!("{base}/documentos"), &[]);
            let _ = tx.send(Bg::Docs(r));
            ctx.request_repaint();
        });
    }

    pub fn docs_event(&mut self, r: Result<Library, String>) {
        self.docs.asked = false;
        match r {
            Ok(l) => {
                let done = self.docs.lib.lendo.is_some() && l.lendo.is_none();
                self.docs.lib = l;
                if self.docs.lib.lendo.is_some() {
                    self.load_docs();
                } else if done && !self.docs.lib.data.is_empty() {
                    self.st.use_docs = true;
                    self.notify("Documentos prontos para consulta");
                }
            }
            Err(e) => self.docs.error = e,
        }
    }

    fn docs_do(&mut self, job: impl FnOnce(String) -> Result<(), String> + Send + 'static) {
        if !self.engine.ready {
            self.docs.error =
                "O motor do Open-LLMs ainda está ligando. Tente de novo em alguns segundos.".into();
            return;
        }
        self.docs.error.clear();
        self.docs.asked = true;
        let (base, tx, ctx) = (self.engine.url(), self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            let r = job(base.clone()).and_then(|_| engine::get(&format!("{base}/documentos"), &[]));
            let _ = tx.send(Bg::Docs(r));
            ctx.request_repaint();
        });
    }

    pub fn add_docs(&mut self, paths: Vec<std::path::PathBuf>) {
        self.docs_do(move |base| {
            for p in paths {
                engine::post(
                    &format!("{base}/documentos"),
                    serde_json::json!({"caminho": p.display().to_string()}),
                )?;
            }
            Ok(())
        });
    }

    pub fn s_docs(&mut self, ui: &mut egui::Ui, p: &Palette) {
        Self::head(
            ui,
            p,
            "Documentos",
            "A IA consulta os seus arquivos para responder e mostra de onde tirou. Tudo fica neste PC.",
        );
        let (mut files, mut folder) = (false, false);
        let mut remove = None;
        let mut again = None;
        crate::pages::card(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("PDF, Word, Excel, PowerPoint, LibreOffice, EPUB, páginas salvas, texto e código. Na primeira vez baixa uma IA pequena (0,33 GB) que entende os textos.").color(p.muted).size(13.5));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                files = theme::primary_button(ui, p, "Adicionar arquivos", true).clicked();
                folder = theme::ghost_button(ui, p, "Adicionar uma pasta", true).clicked();
            });
            ui.add_space(8.0);
            theme::switch_label(ui, p, &mut self.st.use_docs, "Consultar os documentos nas conversas");
            if let Some(r) = &self.docs.lib.lendo {
                ui.add_space(10.0);
                let more = if r.faltam > 0 { format!(" · faltam {}", r.faltam) } else { String::new() };
                ui.add(egui::Label::new(RichText::new(format!("{}: {}{more}", r.fase, r.nome)).color(p.text).size(13.0)).truncate());
                ui.add_space(4.0);
                if r.total > 0 {
                    theme::progress(ui, p, r.feito as f32 / r.total as f32, 6.0);
                } else {
                    crate::theme::spinner(ui);
                }
            }
            if !self.docs.error.is_empty() {
                ui.add_space(8.0);
                ui.add(egui::Label::new(RichText::new(&self.docs.error).color(p.danger_ink).size(13.0)).wrap());
            }
            for f in &self.docs.lib.erros {
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(format!("{}: {}", f.nome, f.erro)).color(p.danger_ink).size(13.0)).wrap());
            }
        });
        if !self.docs.lib.data.is_empty() {
            ui.add_space(16.0);
            crate::pages::card(p).show(ui, |ui| {
                ui.set_width(ui.available_width());
                Self::card_title(ui, p, "Na biblioteca");
                for d in &self.docs.lib.data {
                    ui.horizontal(|ui| {
                        ui.set_min_height(34.0);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if theme::small_button(ui, p, "Tirar")
                                .on_hover_text("O arquivo continua no seu PC")
                                .clicked()
                            {
                                remove = Some(d.id.clone());
                            }
                            if d.mudou && theme::small_button(ui, p, "Ler de novo").clicked() {
                                again = Some(d.caminho.clone());
                            }
                            let note = if d.sumiu {
                                "o arquivo sumiu do PC".to_string()
                            } else if d.mudou {
                                "mudou depois de lido".to_string()
                            } else if d.trechos == 1 {
                                "1 trecho".to_string()
                            } else {
                                format!("{} trechos", d.trechos)
                            };
                            ui.label(
                                RichText::new(note)
                                    .color(if d.sumiu || d.mudou {
                                        p.warn_ink
                                    } else {
                                        p.text3
                                    })
                                    .size(12.5),
                            );
                            ui.with_layout(
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(RichText::new(&d.nome).color(p.text))
                                            .truncate(),
                                    )
                                    .on_hover_text(&d.caminho);
                                },
                            );
                        });
                    });
                }
            });
        }
        if files {
            if let Some(f) = rfd::FileDialog::new()
                .add_filter(
                    "Documentos",
                    &[
                        "pdf", "docx", "xlsx", "pptx", "odt", "ods", "odp", "epub", "html", "htm",
                        "txt", "md", "csv",
                    ],
                )
                .add_filter("Todos", &["*"])
                .pick_files()
            {
                self.add_docs(f);
            }
        }
        if folder {
            if let Some(d) = rfd::FileDialog::new().pick_folder() {
                self.add_docs(vec![d]);
            }
        }
        if let Some(c) = again {
            self.add_docs(vec![c.into()]);
        }
        if let Some(id) = remove {
            self.docs_do(move |base| engine::delete(&format!("{base}/documentos/{id}")));
        }
    }

    /// Se as conversas consultam os documentos agora.
    pub fn docs_on(&self) -> bool {
        self.st.use_docs
            && self.st.model_provider == engine::PROVIDER
            && !self.docs.lib.data.is_empty()
    }
}

/// As fontes embaixo da resposta, fechadas.
pub fn sources(ui: &mut egui::Ui, p: &Palette, list: &[Source], salt: impl std::hash::Hash) {
    let mut names: Vec<String> = Vec::new();
    for s in list {
        let l = s.label();
        if !names.contains(&l) {
            names.push(l);
        }
    }
    egui::CollapsingHeader::new(
        RichText::new(format!("Consultou: {}", names.join(" · ")))
            .color(p.muted)
            .size(13.0),
    )
    .id_salt(salt)
    .show(ui, |ui| {
        for s in list {
            ui.label(
                RichText::new(s.label())
                    .font(theme::strong(13.0))
                    .color(p.text_strong),
            );
            ui.add(
                egui::Label::new(RichText::new(&s.texto).color(p.text).size(13.0))
                    .wrap()
                    .selectable(true),
            );
            ui.add_space(8.0);
        }
    });
}
