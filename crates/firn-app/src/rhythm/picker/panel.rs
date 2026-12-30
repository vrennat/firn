use super::{Choice, GameSession, InputDevice, Picker, Row, UiTheme};
use crate::{
    rhythm::{hud::ICE, playlist::paint_credits},
    ui::{
        prompts::{PromptGlyph, paint_badge},
        theme::{paint_italic_wordmark, pointer_moved},
    },
};
use egui::{Align2, Context, FontId, Rect, TextEdit, vec2};

impl Picker {
    pub(super) fn panel(
        &mut self,
        ctx: &Context,
        theme: &UiTheme,
        game: &GameSession,
        device: InputDevice,
        choices: [Option<&Choice>; 2],
        loading: bool,
    ) -> Option<Row> {
        let screen = ctx.content_rect();
        let s = UiTheme::scale_for(screen, game.settings.ui_size)
            .min(screen.width() / 620.)
            .min(screen.height() / 478.);
        let card = Rect::from_center_size(screen.center(), vec2(566., 432.) * s);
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
        let first = choices
            .iter()
            .flatten()
            .next()
            .map_or(Row::Paste, |c| Row::Track(c.credit.0));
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
                text(
                    25.,
                    76.,
                    17.,
                    theme.text_primary(),
                    "Choose a track to ride a ridge shaped by the music.",
                );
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
                            self.focus = Some(row);
                        }
                        if hit.clicked() {
                            action = Some(row);
                        }
                    }
                    if active {
                        p.rect_stroke(target, 5., (1.5 * s, ICE), egui::StrokeKind::Inside);
                    }
                    let mut left = target.left_center() + vec2(13., 0.) * s;
                    if active || row == Row::Back {
                        let glyph = if row == Row::Back {
                            PromptGlyph::Back
                        } else {
                            PromptGlyph::Confirm
                        };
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
                for (i, choice) in choices.into_iter().enumerate() {
                    let mut row = rect(24., 99. + i as f32 * 45., 518.);
                    if let Some(track) = choice {
                        let (slot, title, artist) = &track.credit;
                        row.min.x = button(Row::Track(*slot), row, "");
                        row.max.x -= 12. * s;
                        paint_credits(&p, theme, row, s, title, artist);
                    } else {
                        text(
                            37.,
                            118. + i as f32 * 45.,
                            15.,
                            theme.text_muted(),
                            if i == 0 {
                                "Track 1 unavailable"
                            } else {
                                "Track 2 unavailable"
                            },
                        );
                    }
                }
                text(
                    25.,
                    208.,
                    15.,
                    ICE,
                    "YouTube link   ·   Uses your local Shedcraft audio",
                );
                button(Row::Paste, rect(407., 226., 135.), "Paste");
                button(Row::Match, rect(24., 272., 518.), "Ride matching track");
                let browse = if self.error == Some(super::link::MISSING) {
                    "Choose matching file…"
                } else {
                    "Choose file…"
                };
                button(Row::Browse, rect(24., 318., 518.), browse);
                text(
                    260.,
                    338.,
                    14.,
                    theme.text_muted(),
                    "Or drop an MP3 or 16-bit WAV",
                );
                button(
                    Row::Back,
                    rect(24., 375., 131.),
                    if loading { "Cancel" } else { "Back" },
                );
                let field = rect(24., 226., 375.);
                p.rect_filled(field, 5., theme.well());
                let response = ui.put(
                    field.shrink2(vec2(9., 6.) * s),
                    TextEdit::singleline(&mut self.text)
                        .id(field_id)
                        .interactive(!loading)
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
                let status = if loading {
                    "Building your ridge…"
                } else if let Some(reason) = self.error {
                    reason
                } else if game.settings.volumes.music_gain() == 0. {
                    "Music is muted in Settings."
                } else {
                    "Up to 10 minutes   ·   128 MiB"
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
                    at(171., 395.) - vec2(0., galley.size().y * 0.5),
                    galley,
                    theme.text_primary(),
                );
            });
        action
    }
}
