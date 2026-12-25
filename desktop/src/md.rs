//! O texto das respostas: negrito, italico, codigo, links, listas, citacoes e
//! tabelas em Markdown.
use crate::theme::{mono, strong, Palette};
use eframe::egui::{
    self, pos2,
    text::{LayoutJob, TextFormat, TextWrapping},
    vec2, Align, Color32, CornerRadius, FontId, Sense, Stroke, Ui,
};

#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Style {
    bold: bool,
    italic: bool,
    strike: bool,
    code: bool,
}

/// Um pedaco do texto com o mesmo estilo (e o endereco, se for um link).
#[derive(Clone, PartialEq, Debug)]
struct Span {
    text: String,
    style: Style,
    url: Option<String>,
}

fn parse(text: &str) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    let c: Vec<char> = text.chars().collect();
    walk(&c, Style::default(), &mut out);
    out
}

fn push(out: &mut Vec<Span>, ch: char, style: Style) {
    match out.last_mut() {
        Some(s) if s.style == style && s.url.is_none() => s.text.push(ch),
        _ => out.push(Span {
            text: ch.into(),
            style,
            url: None,
        }),
    }
}

/// Onde "what" aparece de novo a partir de "from".
fn find(c: &[char], from: usize, what: &str) -> Option<usize> {
    let w: Vec<char> = what.chars().collect();
    (from..c.len()).find(|&i| c[i..].starts_with(&w))
}

fn walk(c: &[char], st: Style, out: &mut Vec<Span>) {
    let mut i = 0;
    while i < c.len() {
        let rest = &c[i..];
        let next = c.get(i + 1).copied().unwrap_or(' ');
        let before = if i > 0 { c[i - 1] } else { ' ' };
        let two = |a: char| rest[0] == a && next == a;
        match rest[0] {
            '\\' if "*_`[]|#".contains(next) => {
                push(out, next, st);
                i += 2;
                continue;
            }
            '`' => {
                let n = rest.iter().take_while(|x| **x == '`').count();
                if let Some(e) = find(c, i + n, &"`".repeat(n)) {
                    let code = Style { code: true, ..st };
                    for ch in &c[i + n..e] {
                        push(out, *ch, code);
                    }
                    i = e + n;
                    continue;
                }
            }
            '*' | '_' if two(rest[0]) => {
                let after = c.get(i + 2).copied().unwrap_or(' ');
                let word = rest[0] == '_' && before.is_alphanumeric();
                if !after.is_whitespace() && after != rest[0] && !word {
                    // sem o par (a resposta ainda esta chegando) vai ate o fim
                    let mark: String = [rest[0], rest[0]].iter().collect();
                    // em "***" o primeiro fecha o italico de dentro
                    let e = find(c, i + 2, &mark)
                        .map(|e| e + usize::from(c.get(e + 2) == Some(&rest[0])));
                    walk(
                        &c[i + 2..e.unwrap_or(c.len())],
                        Style { bold: true, ..st },
                        out,
                    );
                    i = e.map(|e| e + 2).unwrap_or(c.len());
                    continue;
                }
                push(out, rest[0], st);
                push(out, rest[0], st);
                i += 2;
                continue;
            }
            '~' if two('~') => {
                if let Some(e) = find(c, i + 2, "~~") {
                    walk(&c[i + 2..e], Style { strike: true, ..st }, out);
                    i = e + 2;
                    continue;
                }
            }
            '*' | '_' if !next.is_whitespace() && !before.is_alphanumeric() => {
                let m = rest[0];
                let end = (i + 2..c.len()).find(|&j| {
                    c[j] == m
                        && !c[j - 1].is_whitespace()
                        && c[j - 1] != m
                        && c.get(j + 1)
                            .map(|n| !n.is_alphanumeric() && *n != m)
                            .unwrap_or(true)
                });
                if let Some(e) = end.filter(|e| !c[i..*e].contains(&'\n')) {
                    walk(&c[i + 1..e], Style { italic: true, ..st }, out);
                    i = e + 1;
                    continue;
                }
            }
            '!' if next == '[' && link(c, i + 1).is_some() => {
                i += 1; // imagem: fica o link com a descricao
                continue;
            }
            '[' => {
                if let Some((label, url, end)) = link(c, i) {
                    let text: String = parse(&label).into_iter().map(|s| s.text).collect();
                    out.push(Span {
                        text: if text.is_empty() { url.clone() } else { text },
                        style: st,
                        url: Some(url),
                    });
                    i = end;
                    continue;
                }
            }
            'h' if !before.is_alphanumeric() => {
                let t: String = rest.iter().take_while(|x| !x.is_whitespace()).collect();
                if t.starts_with("https://") || t.starts_with("http://") {
                    let cut = t.find(['<', '>', '"', '`', '|']).unwrap_or(t.len());
                    let mut url = &t[..cut];
                    loop {
                        let open = url.matches('(').count() >= url.matches(')').count();
                        let u = url.trim_end_matches(['.', ',', ';', ':', '!', '?', '*', '_', ']']);
                        let u = if u.ends_with(')') && !open {
                            &u[..u.len() - 1]
                        } else {
                            u
                        };
                        if u == url {
                            break;
                        }
                        url = u;
                    }
                    if url.len() > 8 {
                        out.push(Span {
                            text: url.into(),
                            style: st,
                            url: Some(url.into()),
                        });
                        i += url.chars().count();
                        continue;
                    }
                }
            }
            _ => {}
        }
        push(out, rest[0], st);
        i += 1;
    }
}

/// [texto](endereco) a partir de i. So enderecos de site e de e-mail.
fn link(c: &[char], i: usize) -> Option<(String, String, usize)> {
    let close = find(c, i, "](")?;
    let label = &c[i + 1..close];
    if label.contains(&'\n') || label.contains(&'[') {
        return None;
    }
    let mut depth = 0;
    let end = (close + 2..c.len()).find(|&j| match c[j] {
        '(' => {
            depth += 1;
            false
        }
        ')' if depth == 0 => true,
        ')' => {
            depth -= 1;
            false
        }
        _ => false,
    })?;
    let url: String = c[close + 2..end].iter().collect();
    let url = url.split_whitespace().next()?.to_string();
    let ok = ["https://", "http://", "mailto:"]
        .iter()
        .any(|s| url.starts_with(s));
    ok.then(|| (label.iter().collect(), url, end + 1))
}

fn job(spans: &[Span], p: &Palette, font: FontId, color: Color32) -> LayoutJob {
    let mut j = LayoutJob::default();
    for s in spans {
        let mut f = TextFormat::simple(font.clone(), color);
        if s.style.bold {
            f.font_id = strong(font.size);
            f.color = p.text_strong;
        }
        if s.style.code {
            f.font_id = mono(font.size - 1.5);
            f.background = p.chip;
            f.color = p.text_strong;
        }
        f.italics = s.style.italic;
        if s.style.strike {
            f.strikethrough = Stroke::new(1.0_f32, f.color);
        }
        if s.url.is_some() {
            f.color = p.primary_ink;
            f.underline = Stroke::new(1.0_f32, p.primary_ink.gamma_multiply(0.5));
        }
        j.append(&s.text, 0.0, f);
    }
    j
}

/// Um paragrafo que da para selecionar, com os links clicaveis.
pub fn text(ui: &mut Ui, p: &Palette, text: &str, font: FontId, color: Color32) {
    let spans = parse(text);
    let label = egui::Label::new(job(&spans, p, font, color))
        .wrap()
        .selectable(true)
        .sense(Sense::click_and_drag());
    let (pos, galley, resp) = label.layout_in_ui(ui);
    let over = resp.hover_pos().and_then(|at| {
        // so conta em cima da letra, nao no vazio depois do fim da linha
        let local = at - pos;
        let row = galley
            .rows
            .iter()
            .find(|r| r.rect.y_range().contains(local.y))?;
        if !row.rect.x_range().contains(local.x) {
            return None;
        }
        let at = galley.cursor_from_pos(local).ccursor.index;
        let mut n = 0;
        spans
            .iter()
            .find(|s| {
                n += s.text.chars().count();
                at < n
            })?
            .url
            .clone()
    });
    if ui.is_rect_visible(resp.rect) {
        egui::text_selection::LabelSelectionState::label_text_selection(
            ui,
            &resp,
            pos,
            galley,
            color,
            Stroke::NONE,
        );
    }
    if let Some(url) = over {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        if resp.clicked() {
            crate::tools::open_external(&url);
        }
        resp.on_hover_text_at_pointer(url);
    }
}

/// O marcador de um item de lista ("•" ou "3."), o recuo e o texto dele.
pub fn item(line: &str) -> Option<(usize, String, &str)> {
    let t = line.trim_start();
    let indent = line[..line.len() - t.len()]
        .chars()
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum::<usize>();
    for b in ["- ", "* ", "+ "] {
        if let Some(r) = t.strip_prefix(b) {
            let (mark, r) = if let Some(r) = r.strip_prefix("[ ] ") {
                ("☐", r)
            } else if let Some(r) = r.strip_prefix("[x] ").or_else(|| r.strip_prefix("[X] ")) {
                ("☑", r)
            } else {
                ("•", r)
            };
            return Some((indent, mark.into(), r));
        }
    }
    let n = t.chars().take_while(|c| c.is_ascii_digit()).count();
    if (1..=3).contains(&n) {
        let r = t[n..]
            .strip_prefix(". ")
            .or_else(|| t[n..].strip_prefix(") "))?;
        return Some((indent, format!("{}.", &t[..n]), r));
    }
    None
}

pub fn list_item(ui: &mut Ui, p: &Palette, indent: usize, mark: &str, body: &str, font: FontId) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space(4.0 + indent.min(12) as f32 * 7.0);
        let g = ui
            .painter()
            .layout_no_wrap(mark.into(), font.clone(), p.muted);
        let w = g.size().x.max(10.0) + 8.0;
        let (r, _) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
        ui.painter().galley(r.left_top(), g, p.muted);
        text(ui, p, body, font, p.text);
    });
}

pub fn quote(ui: &mut Ui, p: &Palette, body: &str, font: FontId) {
    let r = egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 14,
            right: 0,
            top: 2,
            bottom: 2,
        })
        .show(ui, |ui| text(ui, p, body, font, p.muted))
        .response
        .rect;
    ui.painter().rect_filled(
        egui::Rect::from_min_max(r.min, pos2(r.left() + 3.0, r.bottom())),
        CornerRadius::same(2),
        p.border_strong,
    );
}

fn cells(line: &str) -> Vec<String> {
    let t = line.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let mut out = vec![String::new()];
    let mut esc = false;
    for c in t.chars() {
        if c == '|' && !esc {
            out.push(String::new());
        } else {
            out.last_mut().unwrap().push(c);
        }
        esc = c == '\\' && !esc;
    }
    if out.len() > 1 && out.last().map(|s| s.trim().is_empty()).unwrap_or(false) {
        out.pop();
    }
    out.into_iter().map(|s| s.trim().to_string()).collect()
}

/// O alinhamento de cada coluna, se a linha for a que separa o cabecalho.
fn aligns(line: &str) -> Option<Vec<Align>> {
    let cs = cells(line);
    let ok = line.contains('|')
        && cs.iter().all(|c| {
            let m = c.trim_matches(':');
            !m.is_empty() && m.chars().all(|x| x == '-')
        });
    ok.then(|| {
        cs.iter()
            .map(|c| match (c.starts_with(':'), c.ends_with(':')) {
                (true, true) => Align::Center,
                (false, true) => Align::Max,
                _ => Align::Min,
            })
            .collect()
    })
}

pub struct Table {
    aligns: Vec<Align>,
    rows: Vec<Vec<String>>, // a primeira e o cabecalho
}

/// Le uma tabela que comeca em "head"; "next" devolve as linhas seguintes.
pub fn table<'a>(
    head: &str,
    lines: &mut std::iter::Peekable<impl Iterator<Item = &'a str>>,
) -> Option<Table> {
    if !head.contains('|') {
        return None;
    }
    let al = aligns(lines.peek()?)?;
    let first = cells(head);
    if first.len() != al.len() {
        return None;
    }
    lines.next();
    let mut rows = vec![first];
    while let Some(l) = lines.peek() {
        if !l.contains('|') || l.trim().is_empty() {
            break;
        }
        let mut r = cells(l);
        r.resize(al.len(), String::new());
        rows.push(r);
        lines.next();
    }
    Some(Table { aligns: al, rows })
}

/// Divide a largura: quem cabe no seu quinhao fica do tamanho certo, e o que
/// sobra vai para as colunas compridas.
fn widths(want: &[f32], total: f32) -> Vec<f32> {
    if want.iter().sum::<f32>() <= total {
        return want.to_vec();
    }
    let mut out = vec![0.0; want.len()];
    let (mut left, mut open) = (total, want.len());
    loop {
        let share = left / open.max(1) as f32;
        let fits: Vec<usize> = (0..want.len())
            .filter(|&i| out[i] == 0.0 && want[i] <= share)
            .collect();
        if fits.is_empty() {
            for w in out.iter_mut().filter(|w| **w == 0.0) {
                *w = share;
            }
            return out;
        }
        for i in fits {
            out[i] = want[i].max(1.0);
            left -= want[i];
            open -= 1;
        }
    }
}

pub fn show_table(ui: &mut Ui, p: &Palette, t: &Table, size: f32) {
    const PAD: egui::Vec2 = vec2(12.0, 8.0);
    const MIN: f32 = 90.0;
    let n = t.aligns.len();
    let jobs: Vec<Vec<LayoutJob>> = t
        .rows
        .iter()
        .enumerate()
        .map(|(i, r)| {
            r.iter()
                .map(|c| {
                    let c = c.replace("<br>", "\n").replace("<br/>", "\n");
                    let (f, col) = if i == 0 {
                        (strong(size), p.text_strong)
                    } else {
                        (crate::theme::body(size), p.text)
                    };
                    job(&parse(&c), p, f, col)
                })
                .collect()
        })
        .collect();
    let mut want = vec![0.0_f32; n];
    for r in &jobs {
        for (k, j) in r.iter().enumerate() {
            let mut j = j.clone();
            j.wrap = TextWrapping::no_max_width();
            let w = ui.fonts(|f| f.layout_job(j)).size().x + 2.0 * PAD.x + 1.0;
            want[k] = want[k].max(w);
        }
    }
    let full = ui.available_width();
    // com muitas colunas, a tabela rola para o lado em vez de espremer
    let least: f32 = want.iter().map(|w| w.min(MIN)).sum();
    let ws = widths(&want, full.max(least));
    let total: f32 = ws.iter().sum();
    egui::ScrollArea::horizontal()
        .id_salt(("tabela", ui.next_auto_id()))
        .auto_shrink([true, true])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let top = ui.cursor().min;
            for (i, r) in jobs.into_iter().enumerate() {
                let gs: Vec<_> = r
                    .into_iter()
                    .enumerate()
                    .map(|(k, mut j)| {
                        j.wrap.max_width = (ws[k] - 2.0 * PAD.x).max(10.0);
                        ui.fonts(|f| f.layout_job(j))
                    })
                    .collect();
                let h = gs.iter().map(|g| g.size().y).fold(0.0, f32::max) + 2.0 * PAD.y;
                let (rect, _) = ui.allocate_exact_size(vec2(total, h), Sense::hover());
                if i == 0 {
                    ui.painter().rect_filled(
                        rect,
                        CornerRadius {
                            nw: 10,
                            ne: 10,
                            sw: 0,
                            se: 0,
                        },
                        p.chip,
                    );
                } else {
                    ui.painter().hline(
                        rect.x_range(),
                        rect.top(),
                        Stroke::new(1.0_f32, p.panel_border),
                    );
                }
                let mut x = rect.left();
                for (k, g) in gs.into_iter().enumerate() {
                    let free = ws[k] - 2.0 * PAD.x - g.size().x;
                    let dx = match t.aligns[k] {
                        Align::Min => 0.0,
                        Align::Center => free / 2.0,
                        Align::Max => free,
                    };
                    ui.painter().galley(
                        pos2(x + PAD.x + dx.max(0.0), rect.top() + PAD.y),
                        g,
                        p.text,
                    );
                    x += ws[k];
                }
            }
            let all = egui::Rect::from_min_max(top, pos2(top.x + total, ui.cursor().min.y));
            ui.painter().rect_stroke(
                all,
                CornerRadius::same(10),
                Stroke::new(1.0_f32, p.panel_border),
                egui::StrokeKind::Inside,
            );
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(t: &str) -> String {
        parse(t)
            .into_iter()
            .map(|s| {
                let mut k = String::new();
                for (on, c) in [
                    (s.style.bold, 'n'),
                    (s.style.italic, 'i'),
                    (s.style.strike, 'r'),
                    (s.style.code, 'c'),
                    (s.url.is_some(), 'l'),
                ] {
                    if on {
                        k.push(c);
                    }
                }
                format!("{k}<{}>", s.text)
            })
            .collect()
    }

    #[test]
    fn estilos() {
        assert_eq!(flat("a **b *c*** `d*e*`"), "<a >n<b >ni<c>< >c<d*e*>");
        assert_eq!(flat("**ainda chegando"), "n<ainda chegando>");
        assert_eq!(
            flat("2*3*4 e 2 ** 3 e a_b_c __init__.py"),
            "<2*3*4 e 2 ** 3 e a_b_c >n<init><.py>"
        );
        assert_eq!(flat("~~x~~ \\*y\\*"), "r<x>< *y*>");
        assert_eq!(flat("* sobra"), "<* sobra>");
    }

    #[test]
    fn links_so_de_sites() {
        assert_eq!(
            flat("veja [a doc](https://x.org/a_(b)) já"),
            "<veja >l<a doc>< já>"
        );
        assert_eq!(flat("[x](file:///etc)"), "<[x](file:///etc)>");
        assert_eq!(flat("(https://x.org/a)."), "<(>l<https://x.org/a><).>");
        assert_eq!(flat("v[0](1)"), "<v[0](1)>");
    }

    #[test]
    fn itens() {
        assert_eq!(item("  - oi"), Some((2, "•".into(), "oi")));
        assert_eq!(item("12. oi"), Some((0, "12.".into(), "oi")));
        assert_eq!(item("- [x] ok"), Some((0, "☑".into(), "ok")));
        assert_eq!(item("2026. foi"), None);
        assert_eq!(item("-5 graus"), None);
    }

    #[test]
    fn tabelas() {
        let mut l = "|--|:-:|--:|\n| 1 | a\\|b |\nfim".lines().peekable();
        let t = table("| A | B | C |", &mut l).unwrap();
        assert_eq!(t.aligns, [Align::Min, Align::Center, Align::Max]);
        assert_eq!(t.rows[1], ["1", "a\\|b", ""]);
        assert_eq!(l.next(), Some("fim"));
        assert!(table("a | b", &mut "texto".lines().peekable()).is_none());
        assert_eq!(widths(&[50.0, 400.0, 60.0], 300.0), [50.0, 190.0, 60.0]);
    }
}
