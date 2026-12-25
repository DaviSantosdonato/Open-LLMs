//! A janela dos planos e o resumo da conta.
use super::*;
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{Align2, FontId, Sense, Stroke, StrokeKind, Vec2};
use theme::{mono, strong};

/// As cores do desenho.
struct Look {
    card: Color32,
    best: Color32,
    line: Color32,
    line_best: Color32,
    text: Color32,
    soft: Color32,
    faint: Color32,
    blue: Color32,
    blue_back: Color32,
    ok: Color32,
    ok_back: Color32,
}

/// Um plano, ja com os textos prontos.
struct Card {
    name: String,
    /// "R$ 39,90": o sinal fica pequeno, ao lado do numero.
    price: String,
    per: String,
    /// O selo, e se e o do plano da pessoa.
    tag: Option<(String, bool)>,
    points: Vec<String>,
    /// Uma linha acima do botao.
    note: String,
    best: bool,
    buy: Buy,
}

enum Buy {
    Offer(String),
    /// Espera a pessoa confirmar.
    Sure(String, String),
    /// Falta credito.
    Short(String),
}

#[derive(PartialEq)]
enum Pressed {
    Main,
    Cancel,
}

const CARD: Vec2 = vec2(236.0, 330.0);
const GAP: f32 = 14.0;

fn put(ui: &egui::Ui, at: egui::Pos2, text: &str, font: FontId, color: Color32) -> Rect {
    ui.painter().text(at, Align2::LEFT_TOP, text, font, color)
}

/// Letra de codigo, em maiusculas espacadas.
fn caps(ui: &egui::Ui, at: egui::Pos2, text: &str, size: f32, color: Color32) -> Rect {
    let mut job = LayoutJob::default();
    let format = TextFormat {
        font_id: mono(size),
        color,
        extra_letter_spacing: 0.8,
        ..Default::default()
    };
    job.append(&text.to_uppercase(), 0.0, format);
    let g = ui.painter().layout_job(job);
    let r = Rect::from_min_size(at, g.size());
    ui.painter().galley(at, g, color);
    r
}

fn card(ui: &mut egui::Ui, look: &Look, r: Rect, c: &Card, id: i64, idle: bool) -> Option<Pressed> {
    let p = ui.painter().clone();
    let (fill, line) = if c.best {
        (look.best, look.line_best)
    } else {
        (look.card, look.line)
    };
    p.rect(
        r,
        CornerRadius::same(12),
        fill,
        Stroke::new(1.0_f32, line),
        StrokeKind::Inside,
    );
    let q = r.shrink2(vec2(20.0, 22.0));
    caps(
        ui,
        q.min,
        &c.name,
        12.5,
        if c.best { look.text } else { look.soft },
    );
    if let Some((tag, mine)) = &c.tag {
        let (ink, back) = if *mine {
            (look.ok, look.ok_back)
        } else {
            (look.blue, look.blue_back)
        };
        let g = p.layout_no_wrap(tag.clone(), strong(11.0), ink);
        let b = Rect::from_min_size(
            pos2(q.right() - g.size().x - 14.0, q.top() - 3.0),
            g.size() + vec2(14.0, 7.0),
        );
        p.rect_filled(b, CornerRadius::same(6), back);
        p.galley(b.center() - g.size() / 2.0, g, ink);
    }

    // o preco e o que mais aparece
    let (sign, number) = c.price.split_once(' ').unwrap_or(("", &c.price));
    let top = q.top() + 34.0;
    let x = if sign.is_empty() {
        q.left()
    } else {
        put(ui, pos2(q.left(), top + 6.0), sign, mono(15.0), look.soft).right() + 7.0
    };
    let mut size = 40.0;
    while size > 22.0
        && x + p
            .layout_no_wrap(number.into(), mono(size), look.text)
            .size()
            .x
            > q.right()
    {
        size -= 2.0;
    }
    let n = put(ui, pos2(x, top), number, mono(size), look.text);
    let per = put(
        ui,
        pos2(q.left(), n.bottom() + 2.0),
        &c.per,
        mono(12.0),
        look.faint,
    );

    let mut y = per.bottom() + 20.0;
    for t in &c.points {
        let g = p.layout(
            t.clone(),
            FontId::proportional(13.5),
            look.soft,
            q.width() - 18.0,
        );
        let m = pos2(q.left() + 4.0, y + 9.0);
        if c.best {
            let s = Stroke::new(1.3_f32, look.blue);
            p.line_segment([m - vec2(4.0, 0.0), m + vec2(4.0, 0.0)], s);
            p.line_segment([m - vec2(0.0, 4.0), m + vec2(0.0, 4.0)], s);
        } else {
            p.rect_filled(
                Rect::from_center_size(m, vec2(5.0, 5.0)),
                CornerRadius::ZERO,
                look.blue,
            );
        }
        let h = g.size().y;
        p.galley(pos2(q.left() + 18.0, y), g, look.soft);
        y += h + 9.0;
    }

    let b = Rect::from_min_max(pos2(q.left(), q.bottom() - 40.0), q.max);
    if !c.note.is_empty() {
        p.text(
            pos2(q.center().x, b.top() - 8.0),
            Align2::CENTER_BOTTOM,
            &c.note,
            FontId::proportional(12.0),
            look.soft,
        );
    }
    match &c.buy {
        Buy::Offer(t) => big(ui, look, b, (id, 0), t, c.best, idle)
            .clicked()
            .then_some(Pressed::Main),
        Buy::Short(t) => {
            big(ui, look, b, (id, 0), t, false, false);
            None
        }
        Buy::Sure(yes, no) => {
            let cut = b.left() + b.width() * 0.6;
            let (l, r) = (
                Rect::from_min_max(b.min, pos2(cut - 4.0, b.max.y)),
                Rect::from_min_max(pos2(cut + 4.0, b.min.y), b.max),
            );
            let yes = big(ui, look, l, (id, 1), yes, true, idle).clicked();
            let no = big(ui, look, r, (id, 2), no, false, idle).clicked();
            yes.then_some(Pressed::Main)
                .or(no.then_some(Pressed::Cancel))
        }
    }
}

/// O botao de ponta a ponta; o principal e cheio.
fn big(
    ui: &mut egui::Ui,
    look: &Look,
    r: Rect,
    id: (i64, u8),
    text: &str,
    main: bool,
    on: bool,
) -> egui::Response {
    let sense = if on { Sense::click() } else { Sense::hover() };
    let resp = ui.interact(r, ui.id().with(("plan", id)), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, on, text));
    let hot = ui.ctx().animate_bool_with_time(
        resp.id.with("hot"),
        on && (resp.hovered() || resp.has_focus()),
        0.15,
    );
    let p = ui.painter();
    let round = CornerRadius::same(6);
    let ink = if main {
        p.rect_filled(r, round, look.text.gamma_multiply(1.0 - 0.14 * hot));
        look.card
    } else {
        p.rect_filled(r, round, look.text.gamma_multiply(0.08 * hot));
        p.rect_stroke(
            r,
            round,
            Stroke::new(1.0_f32, look.line_best),
            StrokeKind::Inside,
        );
        if on {
            look.text
        } else {
            look.faint
        }
    };
    let mut size = 13.0;
    while size > 9.0 && p.layout_no_wrap(text.into(), mono(size), ink).size().x > r.width() - 10.0 {
        size -= 0.5;
    }
    p.text(
        r.center() + vec2(0.0, 1.5),
        Align2::CENTER_CENTER,
        text,
        mono(size),
        ink,
    );
    if on {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Os planos lado a lado, ou um embaixo do outro se nao couber.
fn cards(
    ui: &mut egui::Ui,
    look: &Look,
    list: &[(i64, Card)],
    idle: bool,
) -> Option<(i64, Pressed)> {
    let w = ui.available_width();
    let cols = (((w + GAP) / (CARD.x + GAP)) as usize).clamp(1, list.len().max(1));
    let each = ((w - GAP * (cols - 1) as f32) / cols as f32).min(360.0);
    let mut hit = None;
    for row in list.chunks(cols) {
        let (r, _) = ui.allocate_exact_size(vec2(w, CARD.y), Sense::hover());
        let used = each * row.len() as f32 + GAP * (row.len() - 1) as f32;
        for (i, (id, c)) in row.iter().enumerate() {
            let at = pos2(
                r.left() + (w - used) / 2.0 + i as f32 * (each + GAP),
                r.top(),
            );
            if let Some(k) = card(
                ui,
                look,
                Rect::from_min_size(at, vec2(each, CARD.y)),
                c,
                *id,
                idle,
            ) {
                hit = Some((*id, k));
            }
        }
        ui.add_space(GAP);
    }
    hit
}

/// As garantias, numa linha so quando cabe.
fn checks(ui: &mut egui::Ui, look: &Look, texts: &[&str]) {
    let font = FontId::proportional(13.0);
    let p = ui.painter().clone();
    let all: Vec<_> = texts
        .iter()
        .map(|t| p.layout_no_wrap(t.to_string(), font.clone(), look.soft))
        .collect();
    let (mark, gap) = (18.0, 22.0);
    let one_line: f32 =
        all.iter().map(|g| g.size().x + mark).sum::<f32>() + gap * (all.len() - 1) as f32;
    let w = ui.available_width();
    let rows = if one_line <= w {
        vec![all]
    } else {
        all.into_iter().map(|g| vec![g]).collect()
    };
    for row in rows {
        let (r, _) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
        let used: f32 =
            row.iter().map(|g| g.size().x + mark).sum::<f32>() + gap * (row.len() - 1) as f32;
        let mut x = r.center().x - used / 2.0;
        for g in row {
            let (y, s) = (r.center().y, Stroke::new(1.4_f32, look.blue));
            p.line_segment([pos2(x, y), pos2(x + 3.5, y + 3.5)], s);
            p.line_segment([pos2(x + 3.5, y + 3.5), pos2(x + 10.0, y - 4.0)], s);
            let gw = g.size().x;
            p.galley(pos2(x + mark, y - g.size().y / 2.0), g, look.soft);
            x += mark + gw + gap;
        }
    }
}

struct Tile<'a> {
    label: &'a str,
    value: String,
    /// Pequeno, a direita do valor.
    side: String,
    /// Quanto resta, de 0 a 1.
    bar: Option<f32>,
    line: String,
}

/// O plano e o credito, lado a lado.
fn tiles(ui: &mut egui::Ui, look: &Look, list: [Tile; 2]) {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(w, 108.0), Sense::hover());
    let each = (w - 12.0) / 2.0;
    for (i, tile) in list.into_iter().enumerate() {
        let t = Rect::from_min_size(
            pos2(r.left() + i as f32 * (each + 12.0), r.top()),
            vec2(each, r.height()),
        );
        // o leitor de tela le o quadro inteiro
        let resp = ui.interact(t, ui.id().with(("tile", i)), Sense::hover());
        let said = [
            format!("{}: {}", tile.label, tile.value),
            tile.line.clone(),
            tile.side.clone(),
        ];
        let said = said
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(". ");
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &said));
        ui.painter().rect(
            t,
            CornerRadius::same(10),
            look.card,
            Stroke::new(1.0_f32, look.line),
            StrokeKind::Inside,
        );
        let q = t.shrink2(vec2(16.0, 14.0));
        let p = ui.painter().with_clip_rect(q);
        caps(ui, q.min, tile.label, 11.0, look.faint);
        let side = p.text(
            pos2(q.right(), q.top() + 43.0),
            Align2::RIGHT_BOTTOM,
            &tile.side,
            FontId::proportional(12.5),
            look.soft,
        );
        p.with_clip_rect(Rect::from_min_max(
            q.min,
            pos2(side.left() - 6.0, q.bottom()),
        ))
        .text(
            pos2(q.left(), q.top() + 20.0),
            Align2::LEFT_TOP,
            &tile.value,
            mono(23.0),
            look.text,
        );
        let mut size = 12.5;
        while size > 9.5
            && p.layout_no_wrap(tile.line.clone(), FontId::proportional(size), look.soft)
                .size()
                .x
                > q.width()
        {
            size -= 0.5;
        }
        p.text(
            q.left_bottom(),
            Align2::LEFT_BOTTOM,
            &tile.line,
            FontId::proportional(size),
            look.soft,
        );
        if let Some(left) = tile.bar {
            let b = Rect::from_min_size(pos2(q.left(), q.bottom() - 24.0), vec2(q.width(), 4.0));
            p.rect_filled(b, 2.0, look.line_best);
            p.rect_filled(
                Rect::from_min_size(b.min, vec2(b.width() * left.clamp(0.0, 1.0), 4.0)),
                2.0,
                look.blue,
            );
        }
    }
}

/// Quantos por cento o uso passa do preco.
fn more(price: i64, amount: i64) -> Option<i64> {
    let n = (amount.checked_mul(100)? / price.max(1)) - 100;
    (amount > 0 && price > 0 && n > 0).then_some(n)
}

fn look(p: &Palette) -> Look {
    let (card, best) = if p.dark {
        (p.window, p.active)
    } else {
        (p.panel, p.window)
    };
    Look {
        card,
        best: theme::lerp(card, best, if p.dark { 0.5 } else { 1.0 }),
        line: p.panel_border,
        line_best: p.border_strong,
        text: p.text_strong,
        soft: p.muted,
        faint: p.text3,
        blue: p.primary_ink,
        blue_back: p.primary_subtle,
        ok: p.ok_ink,
        ok_back: p.ok_subtle,
    }
}

impl Form {
    /// Uma conta com planos, para as fotos.
    pub fn example() -> Form {
        let coin = Coin {
            per_dollar: 500_000.0,
            reais: Some(5.5),
        };
        let units = |reais: f64| (reais / 5.5 * 500_000.0) as i64;
        let plan = |(id, name, line, price, amount): (i64, &str, &str, f64, f64)| Plan {
            id,
            name: name.into(),
            line: line.into(),
            price: units(price),
            amount: units(amount),
            lasts: "1 mês".into(),
        };
        Form {
            plans: true,
            on_sale: true,
            sale: [
                (1, "Básico", "Para usar de vez em quando", 19.9, 22.0),
                (2, "Plus", "Para usar quase todo dia", 39.9, 46.0),
                (3, "Pro", "Para trabalhar o dia todo", 79.9, 96.0),
            ]
            .map(plan)
            .into(),
            credit: Some(Credit {
                left: units(50.0),
                used: units(11.0),
                coin,
            }),
            session: Some(Session {
                token: String::new(),
                since: Instant::now(),
            }),
            asked: Some(Instant::now()),

            ..Default::default()
        }
    }
}

impl App {
    /// Abre os planos. Eles pedem a entrada da conta, que dura pouco: se venceu, entra antes.
    pub fn plans_open(&mut self) {
        if self.account.session.as_ref().is_some_and(|s| s.alive()) {
            self.account.clean();
            self.account.plans = true;
        } else {
            self.account_open(false);
            self.account.then_plans = true;
        }
    }

    pub(super) fn account_tiles(&self, ui: &mut egui::Ui, p: &Palette, c: &Cloud) {
        let Some(cr) = self.account.credit else {
            return;
        };
        let mut on = c.subs.iter().filter(|s| s.days() > 0);
        let plan = match on.next() {
            None if !self.account.on_sale => Tile {
                label: "Assinaturas",
                value: "Em breve".into(),
                side: String::new(),
                bar: None,
                line: "O crédito já funciona.".into(),
            },
            None => Tile {
                label: "Seu plano",
                value: "Nenhum".into(),
                side: String::new(),
                bar: None,
                line: "Escolha um ou use só o crédito.".into(),
            },
            Some(s) => {
                let left = (s.amount - s.used).max(0);
                let more = on.count();
                let name = if s.name.is_empty() { "Ativo" } else { &s.name };
                Tile {
                    // sem a entrada da conta, e o que ela mostrou da ultima vez
                    label: if self.account.session.is_some() {
                        "Seu plano"
                    } else {
                        "Seu plano, na última entrada"
                    },
                    value: if more > 0 {
                        format!("{name} +{more}")
                    } else {
                        name.to_string()
                    },
                    side: match s.days() {
                        1 => "último dia".into(),
                        n => format!("mais {n} dias"),
                    },
                    bar: (s.amount > 0).then(|| left as f32 / s.amount as f32),
                    line: if s.amount > 0 {
                        format!("Restam {} de {}", cr.money(left), cr.money(s.amount))
                    } else {
                        "Uso sem limite".into()
                    },
                }
            }
        };
        let credit = Tile {
            label: "Crédito",
            value: cr.money(cr.left),
            side: String::new(),
            bar: None,
            line: format!("Já usado: {}", cr.money(cr.used)),
        };
        tiles(ui, &look(p), [plan, credit]);
    }

    pub fn plans_modal(&mut self, ctx: &egui::Context, p: &Palette) {
        if !self.account.plans {
            return;
        }
        let live = self.account.session.as_ref().is_some_and(|s| s.alive());
        if !live && !self.account.busy {
            self.account.plans = false;
            return self.plans_open();
        }
        let modal = egui::Modal::new(egui::Id::new("planos-open-world"))
            .backdrop_color(Color32::from_black_alpha(if p.dark { 190 } else { 110 }))
            .frame(
                egui::Frame::new()
                    .fill(if p.dark { p.window } else { p.panel })
                    .stroke(Stroke::new(1.0_f32, p.panel_border))
                    .corner_radius(CornerRadius::same(18))
                    .shadow(theme::popover_shadow(p))
                    .inner_margin(Margin {
                        left: 32,
                        right: 32,
                        top: 16,
                        bottom: 24,
                    }),
            )
            .show(ctx, |ui| {
                let screen = ctx.screen_rect().size();
                ui.set_width((screen.x - 120.0).min(860.0));
                let room = screen.y - 80.0;
                egui::ScrollArea::vertical()
                    .max_height(room)
                    .min_scrolled_height(room)
                    .show(ui, |ui| self.plans_window(ui, p))
                    .inner
            });
        if modal.inner || modal.should_close() {
            self.account.plans = false;
            self.account.confirm = None;
            self.account.clean();
        }
    }

    /// Diz se e para fechar.
    fn plans_window(&mut self, ui: &mut egui::Ui, p: &Palette) -> bool {
        let look = look(p);
        let mut close = false;
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            close = icon_button(ui, ic::CLOSE, 28.0, 11.0, p.muted, p.hover)
                .on_hover_text("Fechar (Esc)")
                .clicked();
        });
        let on_sale = self.account.on_sale;
        let (title, sub) = if on_sale {
            (
                "IAs grandes na nuvem,\npor um preço fixo",
                "Escolha um plano e pague com o crédito da sua conta.",
            )
        } else {
            (
                "Assinaturas em breve",
                "Por enquanto, use o crédito da sua conta.",
            )
        };
        ui.vertical_centered(|ui| {
            ui.label(RichText::new(title).font(mono(33.0)).color(look.text));
            ui.add_space(8.0);
            ui.label(RichText::new(sub).size(14.5).color(look.soft));
        });
        ui.add_space(14.0);
        if on_sale {
            checks(
                ui,
                &look,
                &[
                    "Vale no Open-LLMs e no Open RustIDE",
                    "Não renova sozinho",
                    "As IAs deste PC continuam grátis",
                ],
            );
        }
        ui.add_space(22.0);

        let f = &self.account;
        if !f.error.is_empty() {
            message(ui, &f.error, p.danger_ink, p.danger_subtle);
            ui.add_space(14.0);
        }
        if !f.good.is_empty() {
            message(ui, &f.good, p.ok_ink, p.ok_subtle);
            ui.add_space(14.0);
        }
        let Some(cr) = f.credit else {
            return close;
        };
        let subs = self
            .st
            .cloud
            .as_ref()
            .map(|c| c.subs.as_slice())
            .unwrap_or_default();
        let active: Vec<_> = subs.iter().filter(|s| s.days() > 0).collect();
        let (n, asking, idle) = (f.sale.len(), f.confirm, !f.busy);
        let list: Vec<(i64, Card)> = f
            .sale
            .iter()
            .filter(|_| on_sale)
            .enumerate()
            .map(|(i, plan)| {
                let price = cr.money(plan.price);
                let mine = active.iter().any(|s| s.name == plan.name);
                let sure = asking == Some(plan.id);
                let amount = if plan.amount > 0 {
                    format!("{} de uso", cr.money(plan.amount))
                } else {
                    "Uso sem limite".into()
                };
                let c = Card {
                    name: plan.name.clone(),
                    per: match plan.lasts.as_str() {
                        "" => String::new(),
                        "1 mês" => "por mês".into(),
                        t => format!("por {t}"),
                    },
                    tag: if mine {
                        Some(("Seu plano".into(), true))
                    } else {
                        more(plan.price, plan.amount).map(|m| (format!("+{m}% de uso"), false))
                    },
                    points: [plan.line.clone(), amount, "Em todas as IAs da nuvem".into()]
                        .into_iter()
                        .filter(|t| !t.is_empty())
                        .collect(),
                    note: match (sure, active.is_empty()) {
                        (false, _) => String::new(),
                        (_, true) => "Sai do seu crédito agora.".into(),
                        _ => "Começa agora, junto com o que já tem.".into(),
                    },
                    best: n > 1 && i == n / 2,
                    buy: if plan.price > cr.left {
                        Buy::Short(format!("Faltam {}", cr.money(plan.price - cr.left)))
                    } else if sure {
                        Buy::Sure(format!("Pagar {price}"), "Cancelar".into())
                    } else {
                        Buy::Offer(format!("Assinar o {}", plan.name))
                    },
                    price,
                };
                (plan.id, c)
            })
            .collect();
        if on_sale && list.is_empty() {
            ui.vertical_centered(|ui| {
                let t = "Ainda não há planos à venda. O crédito funciona normalmente.";
                ui.label(RichText::new(t).color(look.soft));
            });
            ui.add_space(14.0);
        }
        match cards(ui, &look, &list, idle) {
            Some((id, Pressed::Main)) if asking == Some(id) => {
                if let Some(plan) = self.account.sale.iter().find(|x| x.id == id).cloned() {
                    self.account_subscribe(plan);
                }
            }
            Some((id, Pressed::Main)) => self.account.confirm = Some(id),
            Some((_, Pressed::Cancel)) => self.account.confirm = None,
            None => {}
        }

        ui.add_space(4.0);
        ui.separator();
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Seu crédito").color(look.soft));
            ui.label(
                RichText::new(cr.money(cr.left))
                    .font(mono(16.0))
                    .color(look.text),
            );
            if !idle {
                ui.spinner();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let go = theme::ghost_button(ui, p, "Resgatar", idle).clicked();
                let edit = egui::TextEdit::singleline(&mut self.account.code)
                    .hint_text("Tem um código? Cole aqui")
                    .margin(theme::FIELD)
                    .desired_width(230.0);
                let r = ui.add(edit);
                if go || entered(ui, &r) {
                    self.account_redeem();
                }
            });
        });
        close
    }
}

#[cfg(test)]
mod tests {
    use super::more;

    #[test]
    fn o_selo_so_promete_o_que_o_plano_da() {
        assert_eq!(more(3_990, 4_600), Some(15));
        assert_eq!(more(100, 100), None);
        assert_eq!(more(100, 90), None);
        assert_eq!((more(0, 100), more(100, 0)), (None, None));
    }
}
