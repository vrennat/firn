//! Freeze the facts and keep the clean texture until the player saves or cancels.
use super::{
    Logbook,
    format::{private_text, screen_name},
    writer::Msg,
};
use crate::{
    controls::{Controls, InputDevice, MenuActions},
    game::{GameSession, Screen},
    render::Gpu,
    ui::{
        prompts::{PromptGlyph, paint_badge},
        theme::UiTheme,
    },
};
use egui::{Align2, Color32, FontId, Key, Rect, pos2, vec2};

// Only an ordinary mountain snapshot can be replayed from the run CSV.
type Ridge<'a> = Option<(&'a firn_sim::snapshot::Snapshot, f64)>;

#[derive(Clone)]
pub struct Note {
    pub ms: u64,
    unix: u64,
    pub tick: Option<u64>,
    pub context: std::sync::Arc<std::sync::OnceLock<(String, String)>>,
    facts: String,
    text: String,
    first: bool,
    opening_f: bool,
    pub picture: Option<(Gpu, wgpu::Texture)>,
}

impl Note {
    pub fn path(&self) -> String {
        format!("marks/mark-{}-{}.png", self.unix, self.ms)
    }
    pub fn line(&self, session: &str, commit: &str, run: &str, before: &str) -> String {
        let file = if self.picture.is_some() {
            self.path()
        } else {
            "none".into()
        };
        let tick = self.tick.map_or_else(|| "none".into(), |t| t.to_string());
        let run = self.tick.map_or("none", |_| run);
        // Debug formatting escapes the joiner inside a single emoji.
        let text = private_text(self.text.trim())
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        format!(
            "{} note unix_ms={} session={session} session_ms={} picture={file} run={run} tick={tick} version={} commit={commit} {} before_10s={before} text=\"{text}\"\n",
            self.ms,
            self.unix,
            self.ms,
            crate::version::release(),
            self.facts
        )
    }
}

impl Logbook {
    pub fn begin_note(&mut self, game: &mut GameSession, [w, h]: [u32; 2], ridge: Ridge<'_>) {
        let ms = self.sink.ms();
        let s = ridge.map_or(&game.last_snapshot, |(snap, _)| snap);
        let tick = (ridge.is_none()
            && !game.ride.began_with_playback()
            && matches!(
                game.screen,
                Screen::Skiing | Screen::Pause | Screen::Replay | Screen::MountainMap
            ))
        .then_some(s.tick);
        let scale = game.render_cfg.scale;
        let (place, scene) = if let Some((_, time)) = ridge {
            // The visible ridge is independent of the suspended drop. Keep
            // the timing and skier without the track's path or metadata.
            (
                format!(
                    "afterglow drop=none ridge_tick={} music_s={time:.3}",
                    s.tick
                ),
                format!(
                    "camera=Afterglow steer={:.3} grind={}",
                    s.control.stick, s.grind.on
                ),
            )
        } else {
            let camera = match game.screen {
                Screen::Replay
                    if game
                        .last_replay_frame
                        .as_ref()
                        .is_some_and(|f| f.free_orbit) =>
                {
                    "FreeOrbit"
                }
                Screen::Replay => game
                    .replay_camera
                    .as_ref()
                    .map_or("Director", |c| c.mode.label()),
                Screen::MountainMap => "MountainMap",
                _ => game.camera.mode.label(),
            };
            let camera = camera.replace(' ', "_");
            (
                format!("{} drop={}", game.ride.place(), game.settings.drop_index),
                format!(
                    "camera={camera} weather={:?} sun={:?}",
                    game.active_weather().name,
                    game.settings.time_of_day
                ),
            )
        };
        let [spin, flip] = s.trick.turned.map(|r| r.to_degrees().round() as i32);
        let facts = format!(
            "ski_controls={:?} screen={} place={place} pos={:.1},{:.1},{:.1} speed_mps={:.2} skier={:?} spin={spin} flip={flip} grab={:?} {scene} fps={:.1} picture_size={}x{}",
            game.settings.ski_controls,
            screen_name(game.screen),
            s.com.x,
            s.com.y,
            s.com.z,
            s.velocity.length(),
            s.mode,
            s.trick.grab,
            game.fps,
            (w as f32 * scale) as u32,
            (h as f32 * scale) as u32
        );
        let context = std::sync::Arc::default();
        self.sink
            .send(Msg::Mark(ms, std::sync::Arc::clone(&context)));
        self.note = Some(Box::new(Note {
            ms,
            unix: self.sink.unix + ms,
            tick,
            context,
            facts,
            text: String::new(),
            first: true,
            opening_f: false,
            picture: None,
        }));
        game.note_open = true;
    }

    pub fn input(
        &mut self,
        game: &mut GameSession,
        controls: &Controls,
        actions: &mut MenuActions,
        size: [u32; 2],
        ridge: Ridge<'_>,
    ) -> MenuActions {
        // The lobby keypads consume egui text without holding TextEdit
        // focus. F is a hex digit there. Defer failed saves as well, so
        // the next characters cannot end up in a reopened draft.
        if self.note.is_none() && game.screen == Screen::Together && game.lobby.entering {
            actions.feedback = false;
            return MenuActions::default();
        }
        // Only acknowledge notes that have reached notes.log, even if a picture takes longer.
        if self.note.is_none()
            && let Some((_, rx)) = self.saved.front()
        {
            use std::sync::mpsc::TryRecvError;
            let status = rx.try_recv();
            if status != Err(TryRecvError::Empty) {
                let (mut note, _) = self.saved.pop_front().unwrap();
                let text = if status == Ok(true) {
                    "Noted"
                } else {
                    note.first = true;
                    self.note = Some(note);
                    game.note_open = true;
                    "Save failed. Try again."
                };
                game.status_banner = Some((text.into(), 1.2));
            }
        }
        if let Some(note) = &mut self.note {
            note.opening_f &= controls.feedback_held();
            let keys = std::mem::take(actions);
            if controls.last_device() == InputDevice::Gamepad {
                return keys;
            }
        } else if actions.feedback {
            self.begin_note(game, size, ridge);
            self.note.as_mut().unwrap().opening_f = controls.feedback_held();
            *actions = MenuActions::default();
        }
        MenuActions::default()
    }

    pub fn target(
        &mut self,
        gpu: &Gpu,
        cfg: &wgpu::SurfaceConfiguration,
    ) -> Option<wgpu::TextureView> {
        use wgpu::TextureUsages as U;
        let note = self.note.as_mut()?;
        if note.picture.is_some() {
            return None;
        }
        let texture = crate::render::texture(
            &gpu.device,
            "feedback",
            cfg.width,
            cfg.height,
            1,
            cfg.format,
            1,
            U::RENDER_ATTACHMENT | U::COPY_SRC | U::TEXTURE_BINDING,
        );
        let view = texture.create_view(&Default::default());
        note.picture = Some((gpu.clone(), texture));
        Some(view)
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        theme: &UiTheme,
        game: &mut GameSession,
        device: InputDevice,
        pad: MenuActions,
        backdrop: Option<egui::TextureId>,
    ) -> bool {
        let Some(note) = self.note.as_mut() else {
            return false;
        };
        if let Some(id) = backdrop {
            ctx.layer_painter(egui::LayerId::background()).image(
                id,
                ctx.content_rect(),
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
        }
        let first = std::mem::take(&mut note.first);
        let mut save = pad.feedback || pad.confirm;
        let mut cancel = pad.back;
        ctx.input_mut(|i| {
            i.events.retain(|ev| match ev {
                egui::Event::Text(text)
                    if first || (note.opening_f && text.eq_ignore_ascii_case("f")) =>
                {
                    false
                }
                egui::Event::Key {
                    key: Key::Enter,
                    pressed: true,
                    ..
                } => {
                    save = true;
                    false
                }
                egui::Event::Key {
                    key: Key::Escape,
                    pressed: true,
                    ..
                } => {
                    cancel = true;
                    false
                }
                _ => true,
            })
        });
        let scale = UiTheme::scale_for(ctx.content_rect(), game.settings.ui_size);
        let screen = ctx.content_rect();
        let box_w = (500.0 * scale)
            .min(screen.width() - 48.0 * scale)
            .max(260.0);
        let pad_x = 18.0 * scale;
        let inner_w = box_w - pad_x * 2.0;
        let edit_id = egui::Id::unique("feedback_note_input");
        let height = |h: f32| (h + 124. * scale).max(192. * scale);
        let previous = ctx
            .read_response(edit_id)
            .filter(|_| !first)
            .map_or(0., |r| r.rect.height());
        let max_edit = (screen.height() - 196. * scale).max(66. * scale);
        let mut card = Rect::from_center_size(
            screen.center() - vec2(0., 24. * scale),
            vec2(box_w, height(previous.min(max_edit))),
        );
        let area = egui::Area::new(egui::Id::unique("feedback_note_area"))
            .order(egui::Order::Tooltip)
            .fade_in(false)
            .fixed_pos(screen.min);
        ctx.memory_mut(|m| {
            m.set_modal_layer(area.layer());
            m.request_focus(edit_id);
        });
        area.show(ctx, |ui| {
            ui.allocate_rect(screen, egui::Sense::click_and_drag());
            let inner =
                Rect::from_min_size(card.min + vec2(pad_x, 54. * scale), vec2(inner_w, max_edit));
            ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                ui.set_width(inner_w);
                // The placeholder uses egui's label style unless it has an explicit font.
                let body = FontId::proportional(17.0 * scale);
                let edit = egui::TextEdit::multiline(&mut note.text)
                    .id(edit_id)
                    .desired_width(inner_w)
                    .char_limit(500)
                    .desired_rows(3)
                    .font(body.clone())
                    .text_color(theme.text_primary())
                    .hint_text(egui::RichText::new("What happened here?").font(body))
                    .background_color(theme.well());
                let response = egui::ScrollArea::vertical()
                    .max_height(max_edit)
                    .show(ui, |ui| ui.add(edit));
                // Fit a paste on this pass. The next pass centres the larger card.
                card.max.y = card.top() + height(response.inner.rect.height().min(max_edit));
            });
            ui.painter().text(
                card.min + vec2(pad_x, 27. * scale),
                Align2::LEFT_CENTER,
                "Feedback",
                FontId::proportional(23. * scale),
                theme.text_primary(),
            );
            ui.painter().text(
                card.right_top() + vec2(-pad_x, 27. * scale),
                Align2::RIGHT_CENTER,
                format!("{} / 500", note.text.chars().count()),
                FontId::proportional(13. * scale),
                theme.text_muted(),
            );
            let buttons = Rect::from_min_size(
                card.left_bottom() + vec2(pad_x, -52. * scale),
                vec2(inner_w, 36. * scale),
            );
            let mut row = ui.new_child(egui::UiBuilder::new().max_rect(buttons));
            row.horizontal(|ui| {
                let button = |ui: &mut egui::Ui, glyph: PromptGlyph, label: &str, primary: bool| {
                    let (r, hit) =
                        ui.allocate_exact_size(vec2(132., 36.) * scale, egui::Sense::click());
                    let (fill, ink) = if hit.hovered() {
                        (theme.panel_hi(), theme.text_primary())
                    } else if primary {
                        (theme.accent(), theme.text_dark())
                    } else {
                        (theme.well(), theme.text_primary())
                    };
                    let p = ui.painter();
                    p.rect_filled(r, 5., fill);
                    let style = game.pad_style();
                    let w = glyph.width(device, style, scale);
                    let text =
                        p.layout_no_wrap(label.to_owned(), FontId::proportional(17. * scale), ink);
                    let at = r.center() - vec2((w + 8. * scale + text.size().x) * 0.5, 0.);
                    paint_badge(p, theme, at, glyph, device, style, scale);
                    p.galley(at + vec2(w + 8. * scale, -0.5 * text.size().y), text, ink);
                    hit.on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                };
                save |= button(ui, PromptGlyph::Confirm, "Save", true);
                cancel |= button(ui, PromptGlyph::Back, "Cancel", false);
            });
        });
        let scrim = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("feedback_note_bg"),
        ));
        scrim.rect_filled(screen, 0., theme.scrim());
        scrim.rect_filled(card, 10., theme.panel_solid());

        if note.text.contains(['\r', '\n']) {
            note.text = note.text.replace("\r\n", " ").replace(['\r', '\n'], " ");
        }
        if first || !(save || cancel) {
            return false;
        }
        ctx.memory_mut(|m| m.surrender_focus(edit_id));
        game.note_open = false;
        if cancel {
            self.note = None;
        } else {
            self.save_note(false);
        }
        true
    }

    pub(super) fn save_note(&mut self, closing: bool) {
        if let Some(note) = self.note.take()
            && (!closing || !note.text.trim().is_empty())
        {
            let ack = (!closing).then(|| {
                let (tx, rx) = std::sync::mpsc::sync_channel(1);
                self.saved.push_back((note.clone(), rx));
                tx
            });
            self.sink.send(Msg::Save(note, ack));
        }
    }
}
