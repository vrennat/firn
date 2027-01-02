//! Let the skier fill the stage. A short section bar opens the parts in that
//! group. Only the page of edits can scroll, leaving navigation in reach.
mod navigation;
mod sculpt;

use super::*;
use crate::{
    character::look::{Body, DYES, FACES, Look, Part, SKIN_TONES, presets},
    game::wardrobe::{Dress, PALETTE_COLUMNS, Row, SkiChoice, Tab, Wardrobe, same_outfit},
    settings::Units,
    ui::prompts::{PadStyle, paint_badge},
};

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
    let skis = session.wardrobe_skis();
    let poles = room.tab == Tab::POLES;
    let face = room.on_face();
    let screen = ctx.content_rect();
    // Leave room for the whole colour grid and the skier, even at large UI.
    let scale = scale.min(screen.height() / 590.).min(screen.width() / 985.);
    let slide = theme.slide_offset(session.transition_t, scale);
    let width = (470. * scale).min(screen.width() * 0.49);
    let panel = Rect::from_min_size(
        screen.min + vec2(24. * scale - slide, 20. * scale),
        vec2(width, screen.height() - 103. * scale),
    );
    let (_, bg) = paint_left_scrim(ctx, "wardrobe_bg", width + 24. * scale);
    let title = panel.min + vec2(18., 14.) * scale;
    let inner = panel.width() - 36. * scale;
    bg.text(
        title,
        Align2::LEFT_TOP,
        if poles { "Poles" } else { "Skier" },
        FontId::proportional(27. * scale),
        theme.text_primary(),
    );

    // The free part of the window belongs to the skier.
    let stage = Rect::from_min_max(
        pos2(panel.right(), screen.top()),
        pos2(screen.right(), screen.bottom() - 76.0 * scale),
    );
    room.stage = [
        (stage.center().x + slide - screen.center().x) / (screen.width() * 0.5),
        screen.width() / screen.height().max(1.0),
    ];
    let look = session.settings.look;
    let skier = if session.note_open {
        ""
    } else {
        session.settings.run.skier_name.as_str()
    };
    let name_button = if skier.is_empty() { "Set name" } else { skier };
    let (at, count) = session.settings.outfits.position(look);
    if !poles && !face && count > 0 {
        let w = (inner - 102. * scale).min(255. * scale);
        let area = Rect::from_min_size(
            pos2(title.x + inner - w, title.y - 2. * scale),
            vec2(w, 30. * scale),
        );
        picked = history(
            ctx,
            theme,
            area,
            (device, session.pad_style()),
            (at, count),
            scale,
        );
    }
    turn_by_hand(ctx, &mut room, stage);
    if let Some(worn) = room.named(&look) {
        let small = if room.gave_up {
            "The outfit you chose could not be made".into()
        } else {
            height_text(worn.body, session.settings.ui.units)
        };
        let name = presets()
            .iter()
            .find(|p| same_outfit(p.look, worn))
            .map_or("Custom", |p| p.name.as_str());
        let note = if room.gave_up {
            small
        } else if poles {
            format!("{}   /   {small}", session.settings.ski.name())
        } else {
            format!("{name}   /   {small}")
        };
        let ink = if room.gave_up {
            theme.accent_alert()
        } else {
            theme.text_muted()
        };
        bg.text(
            title + vec2(1., 46.) * scale,
            Align2::LEFT_CENTER,
            note,
            FontId::proportional(14. * scale),
            ink,
        );
    }

    if !poles && room.tab != Tab::Body && !room.gave_up && !session.note_open {
        let area = Rect::from_min_size(
            title + vec2(inner - 222. * scale, 31. * scale),
            vec2(222., 30.) * scale,
        );
        egui::Area::new(egui::Id::unique("wardrobe_name"))
            .fade_in(false)
            .fixed_pos(area.min)
            .show(ctx, |ui| {
                let (_, button) = ui.allocate_exact_size(area.size(), egui::Sense::click());
                let font = FontId::proportional(14. * scale);
                let ink = if button.hovered() {
                    theme.text_primary()
                } else {
                    theme.accent()
                };
                ui.painter().text(
                    area.right_center(),
                    Align2::RIGHT_CENTER,
                    name_button,
                    font,
                    ink,
                );
                if button
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    picked = Some(Dress::Name);
                }
            });
    }
    let bar = Rect::from_min_size(title + vec2(0., 66.) * scale, vec2(inner, 32. * scale));
    let (nav, top) = navigation::draw(ctx, theme, &room, bar, scale, device, session.pad_style());
    picked = nav.or(picked);
    let rows = Rect::from_min_max(
        pos2(title.x, top),
        pos2(title.x + inner, panel.bottom() - 6. * scale),
    );
    let scroll = std::mem::take(&mut session.menus.scroll_to_focus);
    let units = session.settings.ui.units;
    egui::Area::new(egui::Id::unique("wardrobe_rows"))
        .fade_in(false)
        .fixed_pos(rows.min)
        .default_size(rows.size())
        .show(ctx, |ui| {
            ui.set_width(rows.width());
            egui::ScrollArea::vertical()
                .id_salt(room.tab.label())
                .auto_shrink(false)
                .animated(false)
                .min_scrolled_height(rows.height())
                .max_height(rows.height())
                .show(ui, |ui| {
                    let compact = rows.height() < 387. * scale
                        && !matches!(room.tab, Tab::Looks | Tab::Share);
                    let gap = if compact { 3. } else { 6. };
                    ui.spacing_mut().item_spacing = (vec2(6.0, gap) * scale).round_ui();
                    let page = Page {
                        compact,
                        name_button,
                        theme,
                        progress: session.settings.progress,
                        skis,
                        rounded: look.has_detail() && seen_online(session),
                        ski: session.fitting_ski(),
                        look: &look,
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

    let mut actions = Vec::new();
    let row = room.tab.rows_for(&look)[room.row];
    if !poles {
        actions.push((PromptGlyph::Tabs, "Section", UiCommand::None));
    }
    if room.tab.columns() == 1 && !room.in_palette && !poles {
        actions.push((PromptGlyph::Vertical, "Row", UiCommand::None));
        if row != Row::Name && (row != Row::SkiType || skis == SkiChoice::Pick) {
            actions.push((
                PromptGlyph::Horizontal,
                match row {
                    Row::Piece if face => "Page",
                    Row::Piece => "Part",
                    Row::Dye(_) => "Colour",
                    _ => "Adjust",
                },
                UiCommand::None,
            ));
        }
    } else {
        actions.push((PromptGlyph::Navigate, "Choose", UiCommand::None));
    }
    let confirm = match (row, room.tab) {
        (Row::Dye(_), _) if room.in_palette => Some("Done"),
        (Row::Dye(_), _) => Some("Colours"),
        (Row::Piece, _) => Some("Edit"),
        (Row::Name, _) => Some("Edit"),
        (Row::SkiType, _) => match skis {
            SkiChoice::Pick => Some("Next"),
            SkiChoice::RunSetup => Some("Run setup"),
            SkiChoice::Fixed => None,
        },
        (Row::Sculpt(_), _) => Some(if room.side_on() { "Front" } else { "Profile" }),
        (Row::Share, _) => Some("Open"),
        (Row::Preset(_), _) => Some("Wear"),
        (Row::Copy | Row::Paste, _) => Some("Select"),
        (Row::Style, tab) => {
            let chosen = row.value(tab, &look);
            (0..row.count(tab))
                .any(|i| i != chosen && tab.style_choice(i, session.settings.progress).is_some())
                .then_some("Next")
        }
        _ if row.is_slider() => {
            (row.value(room.tab, &look) + 1 < row.count(room.tab)).then_some("Increase")
        }
        _ => Some("Next"),
    };
    if let Some(label) = confirm {
        actions.push((PromptGlyph::Confirm, label, UiCommand::ConfirmWardrobe));
    }
    if matches!(row, Row::Sculpt(_)) {
        if row.value(room.tab, &look) != 0 {
            actions.push((
                PromptGlyph::ActionX,
                "Reset",
                UiCommand::Dress(Dress::ResetFeature),
            ));
        }
    } else if !poles {
        actions.push((
            PromptGlyph::ActionX,
            if face { "Random face" } else { "Random outfit" },
            UiCommand::Dress(Dress::Random),
        ));
    }
    if let Some((label, roll)) = room.tab.extra_roll() {
        actions.push((PromptGlyph::ActionG, label, UiCommand::Dress(roll)));
    }
    actions.extend([
        (PromptGlyph::ActionY, "Undo", UiCommand::Dress(Dress::Undo)),
        (
            PromptGlyph::Back,
            if room.in_palette {
                "Rows"
            } else if room.tab == Tab::Share {
                "Back"
            } else {
                "Done"
            },
            UiCommand::Back,
        ),
    ]);
    let action = action_bar(ctx, theme, device, session.pad_style(), &actions, scale);
    session.wardrobe = Some(room);
    picked.map_or(action, UiCommand::Dress)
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

/// Whether others are there to see the skier. A shared mountain that is out of reach has
/// nobody.
fn seen_online(session: &GameSession) -> bool {
    session.company.is_some() && (!session.lobby.shared || session.lobby.public_skiers.is_some())
}

fn history(
    ctx: &egui::Context,
    theme: &UiTheme,
    area: Rect,
    (device, style): (InputDevice, PadStyle),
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
                format!("Edit / {count}")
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
            for (x, glyph, label, enabled, dress) in [
                (
                    strip.left(),
                    PromptGlyph::PrevOutfit,
                    "Prev",
                    at > 0,
                    Dress::Previous,
                ),
                (
                    strip.right() - step,
                    PromptGlyph::NextOutfit,
                    "Next",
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
                    (theme.panel_hi(), theme.text_primary())
                } else {
                    (theme.well(), theme.accent())
                };
                ui.painter().rect_filled(rect, 4., fill);
                let s = scale * 0.86;
                let direction = if glyph == PromptGlyph::PrevOutfit {
                    1.
                } else {
                    -1.
                };
                let mut key = ui.painter().clone();
                if !enabled {
                    key.set_opacity(0.55);
                }
                let slot = rect.center()
                    - vec2(
                        18. * scale * direction + glyph.width(device, style, s) * 0.5,
                        0.,
                    );
                paint_badge(&key, theme, slot, glyph, device, style, s);
                ui.painter().text(
                    rect.center() + vec2(13. * scale * direction, 0.),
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

/// The rows of the open tab.
struct Page<'a> {
    compact: bool,
    /// Others are online and get a look in coarser steps.
    rounded: bool,
    skis: SkiChoice,
    ski: SkiPreset,
    name_button: &'a str,
    progress: crate::progression::Progress,
    theme: &'a UiTheme,
    look: &'a Look,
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
        let rows = self.room.tab.rows_for(self.look);
        let mut picked = None;
        if matches!(self.room.tab, Tab::Looks | Tab::Share) {
            return self.presets(ui, &rows);
        }
        if self.room.row == 0 && self.scroll {
            ui.scroll_to_cursor(Some(egui::Align::Min));
        }
        for (i, &row) in rows.iter().enumerate() {
            let focused = self.room.row == i;
            let top = ui.cursor().top();
            let chosen = match row {
                Row::Piece => continue,
                Row::Name => self
                    .heading(ui, row, focused, Some(self.name_button))
                    .clicked()
                    .then_some(Dress::Name),
                Row::SkiType if self.skis == SkiChoice::RunSetup => self
                    .heading(
                        ui,
                        row,
                        focused,
                        Some(&format!("{}   /   Run setup", self.ski.name())),
                    )
                    .clicked()
                    .then_some(Dress::RunSetup),
                Row::SkiType if self.skis == SkiChoice::Fixed => self
                    .heading(ui, row, focused, Some(self.ski.name()))
                    .clicked()
                    .then_some(Dress::Focus(i)),
                Row::Style | Row::Pattern | Row::SkiType => self.chips(ui, row, i, focused),
                Row::Face => self.base_faces(ui, i, focused),
                Row::Sculpt(feature) => self.sculpt(ui, feature, i, focused),
                Row::Skin => {
                    let heading = self.heading(ui, row, focused, None);
                    let tones = SKIN_TONES
                        .iter()
                        .map(|t| [t >> 16, t >> 8, *t].map(|v| v as u8));
                    self.swatches(ui, row, tones, SKIN_TONES.len(), 34.0)
                        .or_else(|| heading.clicked().then_some(Dress::Focus(i)))
                }
                Row::Dye(_) => self.dye(ui, row, i, focused),
                _ => self.slider(ui, row, i, focused),
            };
            if chosen.is_some() {
                picked = chosen;
            }
            if focused && self.scroll && !self.room.in_palette {
                let area = Rect::from_min_max(
                    pos2(ui.min_rect().left(), top),
                    pos2(ui.min_rect().right(), ui.cursor().top()),
                );
                ui.scroll_to_rect(area, None);
            }
        }
        if let Tab::Part(part) = self.room.tab {
            // The selected colour belongs to this exact row. Don't show
            // an unrelated grid of dyes while choosing a cut or a pattern.
            if let Some(&row @ Row::Dye(_)) = rows.get(self.room.row) {
                if !self.compact {
                    ui.add_space(4.0 * self.scale);
                }
                let dyes = DYES
                    .iter()
                    .map(|d| [d.1 >> 16, d.1 >> 8, d.1].map(|v| v as u8));
                if self.room.in_palette && !self.compact {
                    self.note(ui, "Choose a colour");
                }
                if let Some(dress) = self.swatches(ui, row, dyes, PALETTE_COLUMNS, 26.0) {
                    picked = Some(dress);
                }
            }
            if part == Part::Hair {
                self.note(ui, "Headwear is hidden in this preview.");
            } else if part == Part::Face && Row::Style.value(Tab::FacialHair, self.look) != 0 {
                self.note(ui, "Choosing a face cover removes your facial hair.");
            }
        } else if self.room.tab == Tab::FacialHair {
            if Row::Style.value(Tab::Part(Part::Face), self.look) != 0 {
                self.note(ui, "Choosing facial hair removes your face cover.");
            }
            self.note(ui, "Facial hair matches your hair colour.");
        }
        let person = |row: &Row| row.is_slider() || matches!(row, Row::Sculpt(_));
        if self.rounded && rows.iter().any(person) {
            self.note(ui, "Friends see a close match.");
        }
        picked
    }

    fn note(&self, ui: &mut Ui, text: &str) {
        let size = 13.5 * self.scale;
        ui.label(
            RichText::new(text)
                .size(size)
                .color(self.theme.text_muted()),
        );
    }

    /// Name of a row and what is chosen, lit while it has the focus.
    fn heading(&self, ui: &mut Ui, row: Row, focused: bool, value: Option<&str>) -> egui::Response {
        let (theme, scale) = (self.theme, self.scale);
        let height = if self.compact { 24. } else { 28. };
        let size = vec2(self.width, height * scale);
        let response = choice_row(ui, theme, size, focused, scale)
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let rect = response.rect;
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
    fn chips(&self, ui: &mut Ui, row: Row, i: usize, focused: bool) -> Option<Dress> {
        let (theme, scale) = (self.theme, self.scale);
        let heading = self.heading(ui, row, focused, None);
        let tab = self.room.tab;
        let (chosen, count) = if row == Row::SkiType {
            let skis = SkiPreset::ALL;
            (
                skis.iter().position(|&s| s == self.ski).unwrap(),
                skis.len(),
            )
        } else {
            (row.value(tab, self.look), row.count(tab))
        };
        let mut picked = heading.clicked().then_some(Dress::Focus(i));
        let line_w = self.width - 10.0 * scale;
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(line_w);
            for i in 0..count {
                let name = match (row, tab) {
                    (Row::SkiType, _) => {
                        let ski = SkiPreset::ALL[i];
                        self.progress.ski(ski).then(|| ski.name())
                    }
                    (Row::Style, _) => tab.style_choice(i, self.progress),
                    (Row::Pattern, Tab::Part(part)) => Some(part.patterns()[i].label()),
                    _ => unreachable!("only style and pattern rows use chips"),
                };
                let Some(name) = name else { continue };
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
                let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                let fill = if on {
                    theme.accent()
                } else if response.hovered() {
                    theme.panel_hi()
                } else {
                    theme.well()
                };
                ui.painter().rect_filled(rect, 4., fill);
                let at = rect.center() - text.size() * 0.5;
                ui.painter().galley(at, text, color);
                if response.clicked() {
                    picked = Some(if row == Row::SkiType {
                        Dress::Skis(SkiPreset::ALL[i])
                    } else {
                        Dress::Set(row, i)
                    });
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
        ui.painter()
            .rect(chip, 3., color, edge, egui::StrokeKind::Inside);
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
            ui.painter().rect_filled(place(i), 3., paint(*colour));
        }
        if self.room.in_palette && self.scroll {
            response.scroll_to_me(None);
        }
        let frame = |i: usize, colour: Color32, wide: f32| {
            let rect = place(i).expand(1.5 * scale);
            let edge = Stroke::new(wide * scale, colour);
            ui.painter()
                .rect_stroke(rect, 4., edge, egui::StrokeKind::Middle);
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

    fn slider(&self, ui: &mut Ui, row: Row, i: usize, focused: bool) -> Option<Dress> {
        let scale = self.scale;
        let tab = self.room.tab;
        let last = (row.count(tab) - 1) as f32;
        let now = row.value(tab, self.look);
        let text = if row == Row::Height {
            height_text(self.look.body, self.units)
        } else {
            format!("{} / {}", now + 1, row.count(tab))
        };
        let heading = self.heading(ui, row, focused, Some(&text));
        let height = if self.compact { 21. } else { 30. };
        let size = vec2(self.width, height * scale);
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let track =
            Rect::from_center_size(rect.center(), vec2(self.width - 48.0 * scale, 8.0 * scale));
        let id = ui.scope_id().with(row.label(tab));
        let at = now as f32 / last;
        if let Some(to) = slider_track(ui, self.theme, id, track, at, focused, scale) {
            let to = (to * last).round() as usize;
            return (to != now).then_some(Dress::Set(row, to));
        }
        heading.clicked().then_some(Dress::Focus(i))
    }

    /// The same two-column layout serves the looks and the code actions.
    fn presets(&self, ui: &mut Ui, rows: &[Row]) -> Option<Dress> {
        let (theme, scale) = (self.theme, self.scale);
        let columns = self.room.tab.columns();
        let mut picked = None;
        let gap = 8.0 * scale;
        let width = (self.width - gap * (columns - 1) as f32) / columns as f32;
        if self.room.tab == Tab::Share {
            ui.add_space(8. * scale);
            ui.label(
                RichText::new("Share outfit")
                    .size(21. * scale)
                    .color(theme.text_primary()),
            );
            self.note(
                ui,
                "Send this code to a friend, or paste theirs to try it on.",
            );
            ui.add_space(6. * scale);
            let code = RichText::new(self.look.code());
            let font = (self.width / 57.0 / 0.62).min(12.0 * scale);
            ui.label(code.monospace().size(font).color(theme.accent()));
            ui.add_space(9. * scale);
        }
        for (line, cells) in rows.chunks(columns).enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (column, &row) in cells.iter().enumerate() {
                    let at = line * columns + column;
                    let focused = self.room.row == at;
                    let preset = match row {
                        Row::Preset(i) => Some(&presets()[i]),
                        _ => None,
                    };
                    let height = if self.room.tab == Tab::Looks {
                        48.
                    } else {
                        34.
                    };
                    let size = vec2(width, height * scale);
                    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
                    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                    let worn = preset.is_some_and(|p| same_outfit(p.look, *self.look));
                    let fill = if focused || response.hovered() {
                        theme.panel_hi()
                    } else {
                        theme.well()
                    };
                    ui.painter().rect_filled(rect, 5., fill);
                    if focused {
                        ui.painter().rect_stroke(
                            rect,
                            5.,
                            Stroke::new(1.6 * scale, theme.accent()),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if worn {
                        let at = rect.right_top() + vec2(-18., 15.) * scale;
                        ui.painter().add(Shape::line(
                            vec![
                                at + vec2(-5., 0.) * scale,
                                at + vec2(-1., 4.) * scale,
                                at + vec2(6., -4.) * scale,
                            ],
                            Stroke::new(1.7 * scale, theme.text_primary()),
                        ));
                    }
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
                    } else if row == Row::Share {
                        let at = rect.right_center() - vec2(18. * scale, 0.);
                        ui.painter().add(Shape::line(
                            vec![at - vec2(4., 5.) * scale, at, at + vec2(-4., 5.) * scale],
                            Stroke::new(1.6 * scale, theme.accent()),
                        ));
                    }
                    if focused && self.scroll && !self.room.in_palette {
                        response.scroll_to_me(None);
                    }
                    if response.clicked() {
                        picked = Some(match row {
                            Row::Share => Dress::Tab(Tab::Share),
                            Row::Copy => Dress::Copy,
                            Row::Paste => Dress::Paste,
                            _ => Dress::Set(row, 0),
                        });
                    }
                }
            });
        }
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
            ui.painter().rect_filled(chip, 2., colour);
        }
    }
}

#[test]
fn nobody_sees_the_skier_while_the_shared_mountain_is_out_of_reach() {
    let mut game = GameSession::new_sync(Default::default(), false).unwrap();
    assert!(!seen_online(&game));
    game.company = Some(crate::net::Company {
        line: String::new(),
        at: None,
    });
    assert!(seen_online(&game));
    game.lobby.shared = true;
    assert!(!seen_online(&game));
    game.lobby.public_skiers = Some(1);
    assert!(seen_online(&game));
}
