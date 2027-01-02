use super::{Choice, GameSession, InputDevice, Picker, Row, Track, UiTheme};
use crate::{
    rhythm::{best::Bests, hud::ICE, playlist::paint_credits},
    ui::{
        prompts::{PromptGlyph, paint_badge},
        theme::{paint_italic_wordmark, pointer_moved},
    },
};
use egui::{Align2, Context, FontId, Rect, TextEdit, vec2};

#[cfg(any(target_os = "macos", windows))]
pub(super) const DROP_HINT: &str = "Or drop MP3, M4A or 16-bit WAV";
#[cfg(not(any(target_os = "macos", windows)))]
pub(super) const DROP_HINT: &str = "Or drop MP3 or 16-bit WAV";

impl Picker {
    pub(super) fn panel(
        &mut self,
        ctx: &Context,
        theme: &UiTheme,
        game: &GameSession,
        device: InputDevice,
        choices: [Option<&Choice>; 2],
        recent: &[Track],
        queue: &[Track],
        bests: &Bests,
        loading: bool,
    ) -> Option<Row> {
        let screen = ctx.content_rect();
        // File and link actions follow the tracks that can actually play.
        let top = 74. + if queue.is_empty() { 0. } else { 45. };
        let browse_y = top + 45. * choices.iter().flatten().count() as f32;
        let link_y = browse_y + 79.;
        let back_y = if self.recent {
            105. + 45. * recent.len().max(1) as f32
        } else {
            link_y + 56.
        };
        let height = back_y + 57.;
        let s = UiTheme::scale_for(screen, game.settings.ui.ui_size)
            .min(screen.width() / 620.)
            .min(screen.height() / (height + 46.));
        let card = Rect::from_center_size(screen.center(), vec2(566., height) * s);
        let at = |x, y| card.min + vec2(x, y) * s;
        let field_id = egui::Id::unique("afterglow_link");
        if !std::mem::replace(&mut self.editing, true) {
            // A fresh entry must not be able to undo into the previous link.
            ctx.data_mut(|data| data.remove::<egui::text_edit::TextEditState>(field_id));
        }
        let mut action = None;
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            action = Some(Row::Back);
        }
        if !self.recent {
            ctx.input_mut(|i| {
                i.events.retain(|event| {
                    if let egui::Event::Paste(value) = event {
                        if !loading {
                            self.paste(value);
                        }
                        return false;
                    }
                    true
                })
            });
        }
        let first = choices
            .iter()
            .flatten()
            .next()
            .map_or(Row::Browse, |c| Row::Track(c.credit.0));
        let first = if queue.is_empty() {
            first
        } else {
            Row::Playlist
        };
        let selected = if loading {
            Row::Back
        } else {
            self.focus.unwrap_or(first)
        };
        egui::Area::new(egui::Id::unique("afterglow_picker"))
            .fixed_pos(card.min)
            .fade_in(false)
            .default_size(card.size())
            .show(ctx, |ui| {
                ui.set_min_size(card.size());
                let p = ui.painter().clone();
                p.rect_filled(card, 10., theme.panel_solid());
                paint_italic_wordmark(
                    &p,
                    at(26., 24.),
                    "AFTERGLOW",
                    25. * s,
                    ICE,
                    theme.text_dark(),
                );
                let text = |x, y, size, color, label: &str| {
                    p.text(
                        at(x, y),
                        Align2::LEFT_CENTER,
                        label,
                        FontId::proportional(size * s),
                        color,
                    );
                };
                let rect = |x, y, w| Rect::from_min_size(at(x, y), vec2(w, 39.) * s);
                let mut button = |row, target: Rect, label: &str| {
                    let active = selected == row;
                    let enabled = !loading || row == Row::Back;
                    p.rect_filled(
                        target,
                        5.,
                        if active {
                            theme.panel_hi()
                        } else {
                            theme.bar_bg()
                        },
                    );
                    if enabled {
                        let hit = ui
                            .interact(target, ui.scope_id().with(row), egui::Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if hit.hovered() && pointer_moved(ui) && !ctx.text_edit_focused() {
                            self.focus = Some(row.song());
                        }
                        if hit.clicked() {
                            action = Some(row);
                        }
                    }
                    if active {
                        p.rect_stroke(target, 5., (1.5 * s, ICE), egui::StrokeKind::Inside);
                    }
                    let mut left = target.left_center() + vec2(13., 0.) * s;
                    let glyph = match row {
                        Row::Back => Some(PromptGlyph::Back),
                        row if row != row.song() => Some(PromptGlyph::ActionY),
                        _ => active.then_some(PromptGlyph::Confirm),
                    };
                    if let Some(glyph) = glyph {
                        left.x += paint_badge(&p, theme, left, glyph, device, game.pad_style(), s)
                            + 9. * s;
                    }
                    if !label.is_empty() {
                        p.text(
                            left,
                            Align2::LEFT_CENTER,
                            label,
                            FontId::proportional(16. * s),
                            if enabled {
                                theme.text_primary()
                            } else {
                                theme.text_muted()
                            },
                        );
                    }
                    left.x
                };
                // The playlist button on the chosen row, and where it begins.
                let list_button = |button: &mut dyn FnMut(Row, Rect, &str) -> f32,
                                   row: Row,
                                   area: Rect,
                                   label: &str| {
                    let end = area.right() - 12. * s;
                    let Some(list) = row.list().filter(|_| selected == row && !loading) else {
                        return end;
                    };
                    let right = egui::pos2(end, area.center().y);
                    let target = Align2::RIGHT_CENTER.anchor_size(right, vec2(154., 31.) * s);
                    button(list, target, label);
                    target.left() - 10. * s
                };
                // The best score of a song and its place in the playlist go to the
                // right of it.
                // Returns where the title has to end.
                let listed = |button: &mut dyn FnMut(Row, Rect, &str) -> f32,
                              row: Row,
                              mut area: Rect,
                              track: &Track| {
                    let place = queue.iter().position(|t| t.same(track));
                    if let Some(i) = place {
                        p.text(
                            area.right_center() - vec2(12., 0.) * s,
                            Align2::RIGHT_CENTER,
                            i + 1,
                            FontId::proportional(17. * s),
                            ICE,
                        );
                        area.max.x -= 24. * s;
                    }
                    let label = if place.is_some() {
                        "Remove"
                    } else {
                        "Add to playlist"
                    };
                    let end = list_button(button, row, area, label);
                    let Some(best) = bests.listed(track) else {
                        return end;
                    };
                    let best = p.text(
                        egui::pos2(end, area.center().y),
                        Align2::RIGHT_CENTER,
                        format!("Best {best}"),
                        FontId::proportional(14. * s),
                        theme.text_muted(),
                    );
                    best.left() - 10. * s
                };
                if self.recent {
                    text(
                        25.,
                        76.,
                        17.,
                        theme.text_primary(),
                        "Track history on this device",
                    );
                    if recent.is_empty() {
                        text(
                            25.,
                            119.,
                            16.,
                            theme.text_muted(),
                            "Your last six tracks will appear here.",
                        );
                    } else if !loading {
                        button(Row::Clear, rect(363., 19., 179.), "Clear history");
                    }
                    for (i, track) in recent.iter().enumerate() {
                        let mut r = rect(24., 99. + i as f32 * 45., 518.);
                        let row = Row::Recent(i);
                        r.min.x = button(row, r, "");
                        r.max.x = listed(&mut button, row, r, track);
                        let (title, artist) = track.label();
                        paint_credits(&p, theme, r, s, title, artist);
                    }
                } else {
                    button(Row::History, rect(363., 19., 179.), "Track history");
                    if !queue.is_empty() {
                        let row = rect(24., 74., 518.);
                        button(Row::Playlist, row, "Play playlist");
                        let count = match queue.len() {
                            1 => "1 song".to_owned(),
                            n => format!("{n} songs"),
                        };
                        text(264., 94., 14., theme.text_muted(), &count);
                        list_button(&mut button, Row::Playlist, row, "Clear");
                    }
                    for (i, track) in choices.into_iter().flatten().enumerate() {
                        let (slot, title, artist) = &track.credit;
                        let mut row = rect(24., top + i as f32 * 45., 518.);
                        row.min.x = button(Row::Track(*slot), row, "");
                        row.max.x = listed(&mut button, Row::Track(*slot), row, &track.into());
                        paint_credits(&p, theme, row, s, title, artist);
                    }
                    let browse = if self.error == Some(super::link::MISSING) {
                        "Choose matching file…"
                    } else {
                        "Choose file…"
                    };
                    let row = rect(24., browse_y, 518.);
                    button(Row::Browse, row, browse);
                    if selected == Row::Browse {
                        list_button(&mut button, Row::Browse, row, "Add to playlist");
                    } else {
                        text(264., browse_y + 20., 14., theme.text_muted(), DROP_HINT);
                    }
                    text(
                        25.,
                        link_y - 16.,
                        15.,
                        ICE,
                        "Match a YouTube link to a local file",
                    );
                    button(Row::Paste, rect(303., link_y, 115.), "Paste");
                    button(Row::Match, rect(426., link_y, 116.), "Match");
                }
                button(
                    Row::Back,
                    rect(24., back_y, 131.),
                    if loading { "Cancel" } else { "Back" },
                );
                if !self.recent {
                    let field = rect(24., link_y, 271.);
                    p.rect_filled(field, 5., theme.well());
                    let response = ui.put(
                        field.shrink2(vec2(9., 6.) * s),
                        TextEdit::singleline(&mut self.text)
                            .id(field_id)
                            .interactive(!loading)
                            .align(Align2::LEFT_CENTER)
                            .frame(egui::Frame::NONE)
                            .char_limit(2049)
                            .font(FontId::proportional(16. * s))
                            .hint_text("https://youtu.be/…"),
                    );
                    if response.changed() || response.gained_focus() {
                        self.error = None;
                        self.focus = Some(Row::Match);
                    }
                    if response.lost_focus() && ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                        action = Some(Row::Match);
                    }
                    if loading || action.is_some() || device == InputDevice::Gamepad {
                        response.surrender_focus();
                    }
                }
                let status = if loading {
                    "Building your ridge…"
                } else if let Some(reason) = self.error {
                    reason
                } else if game.settings.volumes.music_gain() == 0. {
                    "Music is muted in Settings."
                } else if self.recent && recent.is_empty() {
                    ""
                } else if self.recent {
                    "Clear history keeps your music files."
                } else {
                    "Up to 30 minutes"
                };
                let mut job = egui::text::LayoutJob::simple(
                    status.to_string(),
                    FontId::proportional(14. * s),
                    if !loading && self.error.is_some() {
                        theme.accent_warm()
                    } else {
                        theme.text_muted()
                    },
                    365. * s,
                );
                job.wrap.max_rows = 2;
                let galley = p.layout_job(job);
                p.galley(
                    at(171., back_y + 20.) - vec2(0., galley.size().y * 0.5),
                    galley,
                    theme.text_primary(),
                );
            });
        action
    }
}
