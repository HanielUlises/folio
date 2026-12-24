//! Ctrl+K: one box to reach anything by name, documents, topics, the
//! Lab's tools and Folio's own pages, from the keyboard. And `?` (or F1):
//! the keyboard shortcuts, on one sheet.

use super::*;

/// The palette while it is open.
#[derive(Default)]
pub(super) struct Palette {
    query: String,
    /// The row picked with the arrow keys.
    sel: usize,
    /// The field takes the keyboard when it first shows.
    focused: bool,
    /// Keys taken at the start of the frame, before anything behind the
    /// palette can act on them: up, down, enter, escape.
    keys: [bool; 4],
}

#[derive(Clone)]
enum Entry {
    Doc(String),
    Topic(String),
    Tool(lab::Tool),
    Act(Act),
}

#[derive(Clone, Copy)]
enum Act {
    Library,
    Lab,
    Settings,
    Open,
    Add,
    Organize,
    Shortcuts,
}

impl Act {
    const ALL: [Act; 7] = [Act::Library, Act::Lab, Act::Settings, Act::Open, Act::Add, Act::Organize, Act::Shortcuts];

    fn label(self) -> &'static str {
        tr(match self {
            Act::Library => "Library",
            Act::Lab => "PDF Lab",
            Act::Settings => "Settings",
            Act::Open => "Open a document",
            Act::Add => "Add documents",
            Act::Organize => "Organize by topic…",
            Act::Shortcuts => "Keyboard shortcuts",
        })
    }

    fn icon(self) -> Icon {
        match self {
            Act::Library => Icon::Library,
            Act::Lab => Icon::Lab,
            Act::Settings => Icon::Settings,
            Act::Open => Icon::Open,
            Act::Add => Icon::Plus,
            Act::Organize => Icon::Organize,
            Act::Shortcuts => Icon::Info,
        }
    }

    fn keys(self) -> Option<&'static str> {
        match self {
            Act::Settings => Some("Ctrl+,"),
            Act::Open => Some("Ctrl+O"),
            Act::Shortcuts => Some("?"),
            _ => None,
        }
    }
}

/// Most rows the palette lists.
const ROWS: usize = 9;

/// Every word of `query` is somewhere in `text` (case and accents aside).
fn matches(text: &str, words: &[String]) -> bool {
    let t = fold(text);
    words.iter().all(|w| t.contains(w.as_str()))
}

/// Lower case, without accents: "Gödel" finds "godel".
fn fold(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

impl Folio {
    /// Ctrl+K opens (or closes) the palette; `?` or F1 shows the shortcuts.
    pub(super) fn palette_keys(&mut self, ctx: &egui::Context) {
        if self.mobile {
            return;
        }
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::K))) {
            self.palette = if self.palette.is_some() { None } else { Some(Palette::default()) };
            self.show_shortcuts = false;
        }
        if let Some(p) = self.palette.as_mut() {
            p.keys = ctx.input_mut(|i| {
                [egui::Key::ArrowUp, egui::Key::ArrowDown, egui::Key::Enter, egui::Key::Escape].map(|k| i.consume_key(egui::Modifiers::NONE, k))
            });
            return;
        }
        if self.show_shortcuts && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.show_shortcuts = false;
            return;
        }
        let typing = ctx.wants_keyboard_input();
        let help = ctx.input(|i| i.key_pressed(egui::Key::F1) || (!typing && i.events.iter().any(|e| matches!(e, egui::Event::Text(t) if t == "?"))));
        if help && self.palette.is_none() {
            self.show_shortcuts = !self.show_shortcuts;
        }
    }

    /// What the palette lists for its query, best first.
    fn palette_entries(&self, query: &str) -> Vec<(Entry, String, Icon, Color32, Option<String>)> {
        let pal = self.pal;
        let words: Vec<String> = fold(query).split_whitespace().map(str::to_string).collect();
        let mut out = Vec::new();
        if words.is_empty() {
            // Nothing typed: what was read last, then where to go.
            let mut recent: Vec<&PdfEntry> = self.data.pdfs.iter().filter(|p| p.exists && self.last_read(&p.id) > 0).collect();
            recent.sort_by_key(|p| std::cmp::Reverse(self.last_read(&p.id)));
            for p in recent.into_iter().take(4) {
                out.push((Entry::Doc(p.id.clone()), self.shown_name(p), Icon::Recent, pal.txt_dim, None));
            }
            for a in Act::ALL {
                out.push((Entry::Act(a), a.label().to_string(), a.icon(), pal.txt_dim, a.keys().map(str::to_string)));
            }
            return out;
        }
        for a in Act::ALL {
            if matches(a.label(), &words) {
                out.push((Entry::Act(a), a.label().to_string(), a.icon(), pal.txt_dim, a.keys().map(str::to_string)));
            }
        }
        for t in &self.data.topics {
            if matches(&t.name, &words) {
                out.push((Entry::Topic(t.id.clone()), self.data.topic_path(&t.id), Icon::Folder, parse_hex(&t.color), Some(tr("Topic").to_string())));
            }
        }
        for (_, tools) in lab::groups() {
            for &t in tools {
                if matches(t.name(), &words) || matches(t.blurb(), &words) {
                    out.push((Entry::Tool(t), t.name().to_string(), t.icon(), pal.txt_dim, Some(tr("PDF Lab").to_string())));
                }
            }
        }
        let mut docs: Vec<(&PdfEntry, String)> = self
            .data
            .pdfs
            .iter()
            .map(|p| (p, self.shown_name(p)))
            .filter(|(p, name)| matches(name, &words) || matches(&p.name, &words))
            .collect();
        // Read lately first.
        docs.sort_by_key(|(p, _)| std::cmp::Reverse(self.last_read(&p.id)));
        for (p, name) in docs.into_iter().take(ROWS) {
            out.push((Entry::Doc(p.id.clone()), name, Icon::File, pal.txt_dim, None));
        }
        out
    }

    pub(super) fn ui_palette(&mut self, ctx: &egui::Context) {
        let Some(mut state) = self.palette.take() else { return };
        let pal = self.pal;
        let entries = self.palette_entries(&state.query);
        let shown = entries.len().min(ROWS * 2);
        let [up, down, enter, esc] = std::mem::take(&mut state.keys);
        if shown > 0 {
            if down {
                state.sel = (state.sel + 1) % shown;
            }
            if up {
                state.sel = (state.sel + shown - 1) % shown;
            }
        }
        state.sel = state.sel.min(shown.saturating_sub(1));
        let mut pick: Option<Entry> = if enter { entries.get(state.sel).map(|e| e.0.clone()) } else { None };
        let mut close = esc || backdrop(ctx, "palette-backdrop");

        let screen = ctx.screen_rect();
        let w = (screen.width() - 40.0).clamp(280.0, 600.0);
        egui::Area::new(egui::Id::new("palette"))
            .order(egui::Order::Foreground)
            .fixed_pos(Pos2::new(screen.center().x - w / 2.0, screen.top() + (screen.height() * 0.14).max(40.0)))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(pal.panel)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(egui::Margin::same(10))
                    .shadow(egui::Shadow { offset: [0, 8], blur: 28, spread: 0, color: Color32::from_black_alpha(80) })
                    .show(ui, |ui| {
                        ui.set_width(w - 20.0);
                        ui.horizontal(|ui| {
                            ui.add_space(4.0);
                            let (r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                            icon::draw(ui.painter(), Icon::Search, r, pal.txt_dim);
                            let before = state.query.clone();
                            let field = ui.add(
                                egui::TextEdit::singleline(&mut state.query)
                                    .frame(false)
                                    .desired_width(ui.available_width())
                                    .font(egui::FontId::proportional(16.0))
                                    .hint_text(egui::RichText::new(tr("Documents, topics, tools…")).color(pal.txt_dim.gamma_multiply(0.6))),
                            );
                            if !state.focused {
                                field.request_focus();
                                state.focused = true;
                            }
                            if state.query != before {
                                state.sel = 0;
                            }
                        });
                        ui.add_space(6.0);
                        ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top(), Stroke::new(1.0_f32, pal.border));
                        ui.add_space(6.0);
                        if entries.is_empty() {
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.add_space(8.0);
                                ui.label(egui::RichText::new(tr("No matches")).color(pal.txt_dim).size(13.0));
                            });
                            ui.add_space(6.0);
                            return;
                        }
                        egui::ScrollArea::vertical().max_height((screen.height() * 0.55).max(160.0)).auto_shrink([false, true]).show(ui, |ui| {
                            for (i, (entry, label, ic, tint, side)) in entries.iter().take(shown).enumerate() {
                                let row_w = ui.available_width();
                                let (rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, 34.0), Sense::click());
                                if resp.hovered() && ui.input(|i| i.pointer.delta() != Vec2::ZERO) {
                                    state.sel = i;
                                }
                                let on = i == state.sel;
                                if on && (up || down) {
                                    ui.scroll_to_rect(rect, None);
                                }
                                let p = ui.painter();
                                if on {
                                    p.rect_filled(rect, CornerRadius::same(6), pal.card_hov);
                                }
                                icon::draw(p, *ic, Rect::from_center_size(Pos2::new(rect.left() + 18.0, rect.center().y), Vec2::splat(16.0)), if on { pal.accent } else { *tint });
                                let side_font = egui::FontId::proportional(11.5);
                                let side_w = side.as_ref().map_or(0.0, |s| p.layout_no_wrap(s.clone(), side_font.clone(), pal.txt_dim).size().x + 16.0);
                                if let Some(s) = side {
                                    p.text(Pos2::new(rect.right() - 10.0, rect.center().y), egui::Align2::RIGHT_CENTER, s, side_font, pal.txt_dim);
                                }
                                let font = egui::FontId::proportional(13.5);
                                let text = fit_text(p, label, &font, (rect.width() - 40.0 - side_w).max(40.0));
                                let elided = text != one_line(label);
                                p.text(Pos2::new(rect.left() + 36.0, rect.center().y), egui::Align2::LEFT_CENTER, text, font, pal.txt);
                                let resp = if elided { resp.on_hover_text(one_line(label)) } else { resp };
                                if resp.clicked() {
                                    pick = Some(entry.clone());
                                }
                            }
                        });
                    });
            });

        if let Some(entry) = pick {
            close = true;
            self.palette_go(ctx, entry);
        }
        if !close {
            self.palette = Some(state);
        }
    }

    fn palette_go(&mut self, ctx: &egui::Context, entry: Entry) {
        match entry {
            Entry::Doc(id) => {
                if let Some(p) = self.data.pdfs.iter().find(|p| p.id == id).cloned() {
                    self.open_reader(&p);
                }
            }
            Entry::Topic(id) => {
                self.close_reader_view();
                self.view = View::Library;
                self.filter = Filter::Topic(id);
            }
            Entry::Tool(t) => {
                self.close_reader_view();
                self.view = View::Lab;
                self.lab.open_tool(t);
            }
            Entry::Act(a) => match a {
                Act::Library => {
                    self.close_reader_view();
                    self.view = View::Library;
                }
                Act::Lab => {
                    self.close_reader_view();
                    self.view = View::Lab;
                }
                Act::Settings => self.settings_open = true,
                Act::Open => self.open_dialog(ctx),
                Act::Add => self.add_dialog(ctx),
                Act::Organize => self.start_organize(),
                Act::Shortcuts => self.show_shortcuts = true,
            },
        }
    }

    /// The keyboard shortcuts, by where they work.
    pub(super) fn ui_shortcuts(&mut self, ctx: &egui::Context) {
        if !self.show_shortcuts || self.mobile {
            return;
        }
        let pal = self.pal;
        let mut close = backdrop(ctx, "shortcuts-backdrop");
        let mac = cfg!(target_os = "macos");
        let keys = |k: &str| if mac { k.replace("Ctrl", "Cmd") } else { k.to_string() };
        let groups: [(&str, &[(&str, &str)]); 3] = [
            (
                tr("Everywhere"),
                &[
                    ("Ctrl+K", "Find anything"),
                    ("Ctrl+O", "Open a document"),
                    ("Ctrl+,", "Settings"),
                    ("Ctrl+Tab", "Next tab"),
                    ("Ctrl+1…9", "Go to a tab"),
                    ("Ctrl+W", "Close tab"),
                    ("? / F1", "Keyboard shortcuts"),
                ],
            ),
            (
                tr("Library"),
                &[("Alt+Left / Alt+Right", "Back / Forward"), ("F5", "Refresh"), ("Ctrl+wheel", "Cover size"), ("Ctrl+click", "Choose several"), ("Esc", "Clear selection")],
            ),
            (
                tr("Reading"),
                &[
                    ("Ctrl+F", "Find"),
                    ("Ctrl+S", "Save into the PDF"),
                    ("Ctrl+Z / Ctrl+Shift+Z", "Undo / Redo"),
                    ("Ctrl++ / Ctrl+-", "Zoom in / Zoom out"),
                    ("Ctrl+0", "Fit width"),
                    ("1 2 3 4 5", "Move, Select, Highlight, Note, Text box"),
                    ("Left / Right", "Turn the page"),
                    ("Home / End", "First page / Last page"),
                    ("R / Shift+R", "Rotate right / Rotate left"),
                    ("F11", "Full screen"),
                ],
            ),
        ];
        dialog(ctx, &pal, "shortcuts", |ui| {
            dialog_header(ui, &pal, Icon::Info, pal.accent, tr("Keyboard shortcuts"), None);
            egui::ScrollArea::vertical().max_height((ctx.screen_rect().height() * 0.6).max(200.0)).show(ui, |ui| {
                for (title, rows) in groups {
                    ui.add_space(6.0);
                    menu_heading(ui, &pal, title);
                    for &(k, what) in rows {
                        ui.horizontal(|ui| {
                            let w = ui.available_width();
                            let key_w = (w * 0.42).min(180.0);
                            let font = egui::FontId::proportional(12.5);
                            let (r, _) = ui.allocate_exact_size(Vec2::new(key_w, 24.0), Sense::hover());
                            ui.painter().text(r.left_center() + Vec2::new(6.0, 0.0), egui::Align2::LEFT_CENTER, fit_text(ui.painter(), &keys(k), &font, key_w - 10.0), font.clone(), pal.accent);
                            let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::hover());
                            ui.painter().text(r.left_center(), egui::Align2::LEFT_CENTER, fit_text(ui.painter(), tr(what), &font, r.width()), font, pal.txt);
                        });
                    }
                }
            });
            ui.add_space(10.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if settings::button(ui, &pal, Icon::Close, tr("Close"), 32.0).clicked() {
                    close = true;
                }
            });
        });
        if close {
            self.show_shortcuts = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_counts_and_accents_dont() {
        let w = |q: &str| fold(q).split_whitespace().map(str::to_string).collect::<Vec<_>>();
        assert!(matches("Gödel's Incompleteness Theorems", &w("godel theorems")));
        assert!(!matches("Gödel's Incompleteness Theorems", &w("godel algebra")));
        assert!(matches("Álgebra lineal", &w("ALGEBRA")));
    }
}
