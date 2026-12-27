//! The wardrobe: parts on the left, their styles and colours beside them, and
//! the skier turning on a block of snow in the rest of the window. What the
//! rows mean is in [`crate::game::wardrobe`]; this file only draws them.

use super::*;
use crate::{
    character::look::{Body, DYES, Look, Part, SKIN_TONES, presets},
    game::wardrobe::{Dress, PALETTE_COLUMNS, Row, Tab, Wardrobe},
    settings::Units,
};

const TAB_W: f32 = 124.0;
const CHIP_H: f32 = 29.0;

pub(super) fn draw_wardrobe(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &mut GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let Some(mut room) = session.wardrobe.take() else {
        return UiCommand::None;
    };
    let mut picked = None;
    let mut done = false;
    let screen = ctx.content_rect();
    let slide = theme.slide_offset(session.transition_t, scale);
    let bg = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("wardrobe_bg"),
    ));
    let width = (610.0 * scale).min(screen.width() * 0.60);
    let panel = Rect::from_min_size(
        screen.min + vec2(24.0 * scale - slide, 20.0 * scale),
        vec2(width, screen.height() - 78.0 * scale),
    );
    paint_slant_rect(
        &bg,
        panel,
        theme.slant * 0.65 * scale,
        theme.panel_bg(),
        Stroke::new(1.5, theme.outline()),
    );
    let title = panel.min + vec2(18.0, 14.0) * scale;
    let inner = panel.width() - 34.0 * scale;
    paint_italic_wordmark(
        &bg,
        title,
        "SKIER",
        26.0 * scale,
        theme.text_primary(),
        Color32::from_black_alpha(160),
    );
    paint_accent_bar(
        &bg,
        Rect::from_min_size(title + vec2(0.0, 36.0 * scale), vec2(inner, 4.0 * scale)),
        theme.slant * scale,
        theme.accent(),
        theme.accent_warm(),
    );

    // The free part of the window belongs to the skier.
    let stage = Rect::from_min_max(
        pos2(panel.right() + theme.slant * scale, screen.top()),
        pos2(screen.right(), screen.bottom() - 48.0 * scale),
    );
    room.stage = [
        (stage.center().x + slide - screen.center().x) / (screen.width() * 0.5),
        screen.width() / screen.height().max(1.0),
    ];
    // Keep the caption and the selected buttons with the skier on screen.
    // Input and the code to copy still follow the latest choice.
    let look = room.worn.unwrap_or(session.settings.look);
    let (at, count) = session.settings.outfits.position(look);
    if count > 0 {
        let w = (inner - 132. * scale).min(280. * scale);
        let area = Rect::from_min_size(
            pos2(title.x + inner - w, title.y - 2. * scale),
            vec2(w, 30. * scale),
        );
        let keys = match (device, session.pad_style()) {
            (InputDevice::KeyboardMouse, _) => ["[", "]"],
            (_, crate::ui::prompts::PadStyle::PlayStation) => ["L2", "R2"],
            _ => ["LT", "RT"],
        };
        picked = history(ctx, theme, area, keys, (at, count), scale);
    }
    turn_by_hand(ctx, &mut room, stage);
    if let Some(worn) = room.worn {
        paint_name(&bg, theme, &worn, session.settings.units, stage, scale);
    }

    let top = title.y + 52.0 * scale;
    let footer = panel.bottom() - 44.0 * scale;
    let tabs = Rect::from_min_max(
        pos2(title.x, top),
        pos2(title.x + TAB_W * scale, footer - 8.0 * scale),
    );
    if let Some(tab) = draw_tabs(ctx, theme, room.tab, tabs, scale) {
        picked = Some(Dress::Tab(tab));
    }

    let rows = Rect::from_min_max(
        pos2(tabs.right() + 16.0 * scale, top),
        pos2(title.x + inner, footer - 8.0 * scale),
    );
    let scroll = std::mem::take(&mut session.scroll_to_focus);
    let units = session.settings.units;
    egui::Area::new(egui::Id::unique("wardrobe_rows"))
        .fade_in(false)
        .fixed_pos(rows.min)
        .default_size(rows.size())
        .show(ctx, |ui| {
            ui.set_width(rows.width());
            egui::ScrollArea::vertical()
                .id_salt(room.tab.label())
                .auto_shrink(false)
                .min_scrolled_height(rows.height())
                .max_height(rows.height())
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing = (vec2(6.0, 6.0) * scale).round_ui();
                    let page = Page {
                        theme,
                        progress: session.settings.progress,
                        look: &look,
                        requested: &session.settings.look,
                        room: &room,
                        units,
                        width: rows.width() - 12.0 * scale,
                        scroll,
                        scale,
                    };
                    if let Some(dress) = page.draw(ui) {
                        picked = Some(dress);
                    }
                });
        });

    egui::Area::new(egui::Id::unique("wardrobe_actions"))
        .fade_in(false)
        .fixed_pos(pos2(title.x, footer))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = (6.0 * scale).round_ui();
                if slant_tab(ui, theme, "DONE", true, scale).clicked() {
                    done = true;
                }
                for (label, dress) in [("RANDOM", Dress::Random), ("UNDO", Dress::Undo)] {
                    if slant_tab(ui, theme, label, false, scale).clicked() {
                        picked = Some(dress);
                    }
                }
            });
        });

    let confirm = match room.tab.rows().get(room.row) {
        Some(Row::Dye(_)) if room.in_palette => "Done",
        Some(Row::Dye(_)) => "All Colours",
        Some(Row::Preset(_)) => "Put On",
        Some(Row::Copy | Row::Paste) => "Select",
        _ => "Next",
    };
    paint_prompt_bar(
        ctx,
        theme,
        device,
        session.pad_style(),
        &[
            (PromptGlyph::Tabs, "Part"),
            (PromptGlyph::Navigate, "Choose"),
            (PromptGlyph::Confirm, confirm),
            (PromptGlyph::ActionX, "Random"),
            (PromptGlyph::ActionY, "Undo"),
            (
                PromptGlyph::Back,
                if room.in_palette { "Rows" } else { "Done" },
            ),
        ],
        scale,
    );
    session.wardrobe = Some(room);
    match picked {
        _ if done => UiCommand::Back,
        Some(dress) => UiCommand::Dress(dress),
        None => UiCommand::None,
    }
}

/// Dragging turns the skier, the wheel brings the camera closer.
fn turn_by_hand(ctx: &egui::Context, room: &mut Wardrobe, stage: Rect) {
    if stage.width() < 1.0 {
        return;
    }
    egui::Area::new(egui::Id::unique("wardrobe_stage"))
        .fade_in(false)
        .order(egui::Order::Background)
        .fixed_pos(stage.min)
        .show(ctx, |ui| {
            let (_, hand) = ui.allocate_exact_size(stage.size(), egui::Sense::drag());
            if room.waiting() {
                let centre = stage.right_top() + vec2(-36., 36.);
                egui::Spinner::new().paint_at(ui, Rect::from_center_size(centre, vec2(18., 18.)));
            }
            room.turn_by(f64::from(hand.drag_delta().x) * 0.011);
            if hand.contains_pointer() {
                let wheel = ui.input(|i| i.smooth_scroll_delta().y);
                room.zoom_by((-f64::from(wheel) * 0.002).exp());
            }
        });
}

/// Name of the look and height of the skier, under the block of snow.
fn paint_name(
    painter: &egui::Painter,
    theme: &UiTheme,
    look: &Look,
    units: Units,
    stage: Rect,
    scale: f32,
) {
    let name = presets().iter().find(|p| p.look == *look);
    let name = name.map_or("YOUR OWN", |p| &p.name).to_uppercase();
    let title = painter.layout_no_wrap(
        name,
        FontId::proportional(17.0 * scale),
        theme.text_primary(),
    );
    let small = painter.layout_no_wrap(
        height_text(look.body, units),
        FontId::proportional(12.0 * scale),
        theme.text_muted(),
    );
    let size = vec2(
        title.size().x.max(small.size().x) + 44.0 * scale,
        50.0 * scale,
    );
    let card = Rect::from_center_size(pos2(stage.center().x, stage.bottom() - 40.0 * scale), size);
    paint_slant_rect(
        painter,
        card,
        theme.slant * 0.6 * scale,
        theme.panel_bg(),
        Stroke::new(1.2, theme.outline()),
    );
    let at = |galley: &egui::Galley, y: f32| {
        pos2(card.center().x + 3.0 * scale - galley.size().x * 0.5, y)
    };
    painter.galley(at(&title, card.top() + 6.0 * scale), title, Color32::WHITE);
    painter.galley(at(&small, card.top() + 28.0 * scale), small, Color32::WHITE);
}

fn height_text(body: Body, units: Units) -> String {
    let metres = body.metres();
    match units {
        Units::Metric => format!("{metres:.2} m"),
        Units::Imperial => {
            let inches = (metres / 0.0254).round() as i32;
            format!("{} ft {} in", inches / 12, inches % 12)
        }
    }
}

fn history(
    ctx: &egui::Context,
    theme: &UiTheme,
    area: Rect,
    keys: [&str; 2],
    (at, count): (usize, usize),
    scale: f32,
) -> Option<Dress> {
    let mut picked = None;
    egui::Area::new(egui::Id::unique("outfit_history"))
        .fade_in(false)
        .fixed_pos(area.min)
        .default_size(area.size())
        .show(ctx, |ui| {
            let scale = scale.min(area.width() / 248.);
            let step = 77. * scale;
            let text = if at == count {
                format!("EDIT / {count}")
            } else {
                format!("{:02} / {count:02}", at + 1)
            };
            let (strip, _) = ui.allocate_exact_size(area.size(), egui::Sense::hover());
            ui.painter().text(
                strip.center(),
                Align2::CENTER_CENTER,
                text,
                FontId::monospace(13. * scale),
                theme.text_primary(),
            );
            for (x, label, enabled, dress) in [
                (
                    strip.left(),
                    format!("{}  PREV", keys[0]),
                    at > 0,
                    Dress::Previous,
                ),
                (
                    strip.right() - step,
                    format!("NEXT  {}", keys[1]),
                    at + 1 < count,
                    Dress::Next,
                ),
            ] {
                let rect = Rect::from_min_size(pos2(x, strip.top()), vec2(step, strip.height()));
                let id = ui.scope_id().with(x == strip.left());
                let resp = ui.interact(rect, id, egui::Sense::click());
                let (fill, ink) = if !enabled {
                    (theme.well(), theme.text_muted().gamma_multiply(0.55))
                } else if resp.hovered() {
                    (theme.accent(), theme.text_dark())
                } else {
                    (theme.panel_hi(), theme.accent())
                };
                paint_slant_rect(ui.painter(), rect, 5. * scale, fill, Stroke::NONE);
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    label,
                    FontId::proportional(13. * scale),
                    ink,
                );
                if enabled && resp.clicked() {
                    picked = Some(dress);
                }
            }
        });
    picked
}

fn draw_tabs(
    ctx: &egui::Context,
    theme: &UiTheme,
    chosen: Tab,
    area: Rect,
    scale: f32,
) -> Option<Tab> {
    let mut picked = None;
    egui::Area::new(egui::Id::unique("wardrobe_tabs"))
        .fade_in(false)
        .fixed_pos(area.min)
        .show(ctx, |ui| {
            let gap = 3.0 * scale;
            ui.spacing_mut().item_spacing.y = gap;
            let height = (area.height() / Tab::COUNT as f32 - gap).min(34.0 * scale);
            for tab in Tab::all() {
                let size = vec2(area.width(), height);
                let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
                let on = tab == chosen;
                let (fill, text) = if on {
                    (theme.accent(), theme.text_dark())
                } else if response.hovered() {
                    (theme.panel_hi(), theme.text_primary())
                } else {
                    (theme.well(), theme.text_primary())
                };
                let slant = 5.0 * scale;
                paint_slant_rect(ui.painter(), rect, slant, fill, Stroke::NONE);
                ui.painter().text(
                    pos2(rect.left() + 14.0 * scale, rect.center().y),
                    Align2::LEFT_CENTER,
                    tab.label(),
                    FontId::proportional(14.0 * scale),
                    text,
                );
                if response.clicked() {
                    picked = Some(tab);
                }
            }
        });
    picked
}

/// The rows of the open tab.
struct Page<'a> {
    progress: crate::progression::Progress,
    theme: &'a UiTheme,
    look: &'a Look,
    requested: &'a Look,
    room: &'a Wardrobe,
    units: Units,
    width: f32,
    /// Bring the focused row into view.
    scroll: bool,
    scale: f32,
}

fn paint(rgb: [u8; 3]) -> Color32 {
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}

impl Page<'_> {
    fn draw(&self, ui: &mut Ui) -> Option<Dress> {
        let rows = self.room.tab.rows();
        let mut picked = None;
        if self.room.tab == Tab::Looks {
            return self.presets(ui, &rows);
        }
        for (i, &row) in rows.iter().enumerate() {
            let focused = self.room.row == i;
            let top = ui.cursor().top();
            let chosen = match row {
                Row::Style | Row::Pattern => self.chips(ui, row, focused),
                Row::Skin => {
                    self.heading(ui, row, focused, None);
                    let tones = SKIN_TONES
                        .iter()
                        .map(|t| [t >> 16, t >> 8, *t].map(|v| v as u8));
                    self.swatches(ui, row, tones, 6, 34.0)
                }
                Row::Dye(_) => self.dye(ui, row, i, focused),
                _ => self.slider(ui, row, focused),
            };
            if chosen.is_some() {
                picked = chosen;
            }
            if focused && self.scroll {
                let area = Rect::from_min_max(
                    pos2(ui.min_rect().left(), top),
                    pos2(ui.min_rect().right(), ui.cursor().top()),
                );
                ui.scroll_to_rect(area, None);
            }
        }
        if let Tab::Part(part) = self.room.tab {
            // The palette belongs to the colour in focus, or to the first.
            let slot = match rows.get(self.room.row) {
                Some(&Row::Dye(i)) => i,
                _ => 0,
            };
            ui.add_space(4.0 * self.scale);
            let row = Row::Dye(slot);
            let dyes = DYES
                .iter()
                .map(|d| [d.1 >> 16, d.1 >> 8, d.1].map(|v| v as u8));
            if self.room.in_palette {
                self.note(ui, "Arrows move through the colours");
            }
            if let Some(dress) = self.swatches(ui, row, dyes, PALETTE_COLUMNS, 26.0) {
                picked = Some(dress);
            }
            if part == Part::Skis {
                self.note(ui, "Looks only. How they ski is chosen under MOUNTAINS.");
            }
        }
        picked
    }

    fn note(&self, ui: &mut Ui, text: &str) {
        let size = 12.0 * self.scale;
        ui.label(
            RichText::new(text)
                .size(size)
                .color(self.theme.text_muted()),
        );
    }

    /// Name of a row and what is chosen, lit while it has the focus.
    fn heading(&self, ui: &mut Ui, row: Row, focused: bool, value: Option<&str>) -> egui::Response {
        let (theme, scale) = (self.theme, self.scale);
        let size = vec2(self.width, 28.0 * scale);
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        if focused {
            let slant = 6.0 * scale;
            let body = Rect::from_min_max(rect.min, pos2(rect.right() - slant, rect.bottom()));
            paint_slant_rect(ui.painter(), body, slant, theme.panel_hi(), Stroke::NONE);
            let stripe = Rect::from_min_size(rect.min, vec2(5.0 * scale, rect.height()));
            paint_slant_rect(ui.painter(), stripe, slant, theme.accent(), Stroke::NONE);
        }
        let color = if focused {
            theme.text_primary()
        } else {
            theme.text_muted()
        };
        let middle = rect.center().y;
        ui.painter().text(
            pos2(rect.left() + 16.0 * scale, middle),
            Align2::LEFT_CENTER,
            row.label(self.room.tab),
            FontId::proportional(14.0 * scale),
            color,
        );
        if let Some(value) = value {
            ui.painter().text(
                pos2(rect.right() - 52.0 * scale, middle),
                Align2::RIGHT_CENTER,
                value,
                FontId::proportional(13.0 * scale),
                theme.text_primary(),
            );
        }
        response
    }

    /// All values of a row as buttons, on as many lines as they need.
    fn chips(&self, ui: &mut Ui, row: Row, focused: bool) -> Option<Dress> {
        let Tab::Part(part) = self.room.tab else {
            return None;
        };
        let (theme, scale) = (self.theme, self.scale);
        self.heading(ui, row, focused, None);
        let names: Vec<&str> = if row == Row::Style {
            part.styles().iter().map(|s| s.name).collect()
        } else {
            part.patterns().iter().map(|p| p.label()).collect()
        };
        let chosen = row.value(self.room.tab, self.look);
        let mut picked = None;
        let line_w = self.width - 10.0 * scale;
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(line_w);
            for (i, name) in names.into_iter().enumerate() {
                if !row.offered(part, i, self.progress) {
                    continue;
                }
                let on = i == chosen;
                let color = if on {
                    theme.text_dark()
                } else {
                    theme.text_primary()
                };
                let font = FontId::proportional(13.0 * scale);
                let text = ui.painter().layout_no_wrap(name.to_owned(), font, color);
                let size = vec2(text.size().x + 24.0 * scale, CHIP_H * scale);
                let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
                let fill = if on {
                    theme.accent()
                } else if response.hovered() {
                    theme.panel_hi()
                } else {
                    theme.well()
                };
                let slant = 4.0 * scale;
                let edge = Stroke::new(1.0, theme.outline());
                paint_slant_rect(ui.painter(), rect, slant, fill, edge);
                let at = rect.center() - text.size() * 0.5 + vec2(slant * 0.5, 0.0);
                ui.painter().galley(at, text, color);
                if response.clicked() {
                    picked = Some(Dress::Set(row, i));
                }
            }
        });
        picked
    }

    fn dye(&self, ui: &mut Ui, row: Row, at: usize, focused: bool) -> Option<Dress> {
        let scale = self.scale;
        let dye = DYES[row.value(self.room.tab, self.look).min(DYES.len() - 1)];
        let response = self.heading(ui, row, focused, Some(dye.0));
        let chip = Rect::from_center_size(
            response.rect.right_center() - vec2(28.0 * scale, 0.0),
            vec2(32.0, 18.0) * scale,
        );
        let color = paint([dye.1 >> 16, dye.1 >> 8, dye.1].map(|v| v as u8));
        let edge = Stroke::new(1.2 * scale, self.theme.text_primary());
        paint_slant_rect(ui.painter(), chip, 4.0 * scale, color, edge);
        response.clicked().then_some(Dress::Focus(at))
    }

    /// Colours in lines of `across`. The chosen one is framed.
    fn swatches(
        &self,
        ui: &mut Ui,
        row: Row,
        colours: impl Iterator<Item = [u8; 3]>,
        across: usize,
        most: f32,
    ) -> Option<Dress> {
        let scale = self.scale;
        let gap = 3.0 * scale;
        let side = ((self.width - 14.0 * scale) / across as f32 - gap).min(most * scale);
        let colours: Vec<_> = colours.collect();
        let lines = colours.len().div_ceil(across);
        let size = vec2(self.width, lines as f32 * (side + gap) + gap);
        let (area, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        let chosen = row.value(self.room.tab, self.look);
        let place = |i: usize| {
            let (line, column) = ((i / across) as f32, (i % across) as f32);
            let min = area.min
                + vec2(
                    6.0 * scale + column * (side + gap),
                    gap + line * (side + gap),
                );
            Rect::from_min_size(min, vec2(side, side))
        };
        for (i, colour) in colours.iter().enumerate() {
            paint_slant_rect(
                ui.painter(),
                place(i),
                2.0 * scale,
                paint(*colour),
                Stroke::NONE,
            );
        }
        let frame = |i: usize, colour: Color32, wide: f32| {
            let rect = place(i).expand(1.5 * scale);
            let edge = Stroke::new(wide * scale, colour);
            paint_slant_rect(ui.painter(), rect, 2.0 * scale, Color32::TRANSPARENT, edge);
        };
        let under = |p: Pos2| (0..colours.len()).find(|&i| place(i).expand(gap * 0.5).contains(p));
        if let Some(i) = response.hover_pos().and_then(under) {
            frame(i, self.theme.text_muted(), 1.5);
        }
        if chosen < colours.len() {
            frame(chosen, Color32::BLACK, 4.5);
            let lit = if self.room.in_palette {
                self.theme.accent_warm()
            } else {
                Color32::WHITE
            };
            frame(chosen, lit, 2.4);
        }
        let i = under(response.interact_pointer_pos()?)?;
        (i != chosen).then_some(Dress::Set(row, i))
    }

    fn slider(&self, ui: &mut Ui, row: Row, focused: bool) -> Option<Dress> {
        let scale = self.scale;
        let tab = self.room.tab;
        let last = (row.count(tab) - 1) as f32;
        let now = row.value(tab, self.look);
        let text = (row == Row::Height).then(|| height_text(self.look.body, self.units));
        self.heading(ui, row, focused, text.as_deref());
        let size = vec2(self.width, 30.0 * scale);
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let track =
            Rect::from_center_size(rect.center(), vec2(self.width - 48.0 * scale, 8.0 * scale));
        let id = ui.scope_id().with(row.label(tab));
        let at = now as f32 / last;
        let to = slant_slider(ui, self.theme, id, track, at, focused, scale)?;
        let to = (to * last).round() as usize;
        (to != now).then_some(Dress::Set(row, to))
    }

    /// Ready-made skiers in two columns, then the text code.
    fn presets(&self, ui: &mut Ui, rows: &[Row]) -> Option<Dress> {
        let (theme, scale) = (self.theme, self.scale);
        let columns = self.room.tab.columns();
        let mut picked = None;
        let gap = 8.0 * scale;
        let width = (self.width - gap * columns as f32) / columns as f32;
        for (line, cells) in rows.chunks(columns).enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (column, &row) in cells.iter().enumerate() {
                    let at = line * columns + column;
                    let focused = self.room.row == at;
                    let (preset, height) = match row {
                        Row::Preset(i) => (Some(&presets()[i]), 48.0),
                        _ => (None, 34.0),
                    };
                    let size = vec2(width, height * scale);
                    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
                    let worn = preset.is_some_and(|p| p.look == *self.look);
                    let edge = if worn {
                        Stroke::new(2.0 * scale, theme.accent_warm())
                    } else if focused {
                        Stroke::new(2.0 * scale, theme.accent())
                    } else {
                        Stroke::new(1.0, theme.outline())
                    };
                    let fill = if focused || response.hovered() {
                        theme.panel_hi()
                    } else {
                        theme.well()
                    };
                    let slant = 6.0 * scale;
                    let body = Rect::from_min_max(rect.min, rect.max - vec2(slant, 0.0));
                    paint_slant_rect(ui.painter(), body, slant, fill, edge);
                    let middle = preset.map_or(0.5, |_| 0.32);
                    ui.painter().text(
                        rect.min + vec2(14.0 * scale, rect.height() * middle),
                        Align2::LEFT_CENTER,
                        row.label(self.room.tab),
                        FontId::proportional(14.0 * scale),
                        theme.text_primary(),
                    );
                    if let Some(preset) = preset {
                        self.colours_of(ui, &preset.look, rect);
                    }
                    if focused && self.scroll {
                        response.scroll_to_me(None);
                    }
                    if response.clicked() {
                        picked = Some(match row {
                            Row::Copy => Dress::Copy,
                            Row::Paste => Dress::Paste,
                            _ => Dress::Set(row, 0),
                        });
                    }
                }
            });
        }
        ui.add_space(2.0 * scale);
        self.note(ui, "Send this code to a friend, or paste one to wear it:");
        let code = RichText::new(self.requested.code());
        let font = (self.width / 57.0 / 0.62).min(12.0 * scale);
        ui.label(code.monospace().size(font).color(theme.accent()));
        picked
    }

    /// The colours that make a skier known from afar.
    fn colours_of(&self, ui: &Ui, look: &Look, card: Rect) {
        let scale = self.scale;
        let show = [
            (Part::Headwear, 0),
            (Part::Jacket, 0),
            (Part::Jacket, 1),
            (Part::Trousers, 0),
            (Part::Skis, 0),
            (Part::Skis, 1),
        ];
        for (i, (part, dye)) in show.into_iter().enumerate() {
            let min = pos2(
                card.left() + (13.0 + i as f32 * 25.0) * scale,
                card.bottom() - 19.0 * scale,
            );
            let chip = Rect::from_min_size(min, vec2(21.0, 11.0) * scale);
            let colour = paint(look.part(part).dyes[dye].srgb());
            paint_slant_rect(ui.painter(), chip, 3.0 * scale, colour, Stroke::NONE);
        }
    }
}
