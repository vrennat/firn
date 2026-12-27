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
    ui::theme::{UiTheme, paint_slant_rect},
};
use egui::{Align2, Color32, FontId, Key, Rect, Stroke, pos2, vec2};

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
    pub fn line(&self, session: &str, run: &str, before: &str) -> String {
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
            "{} note unix_ms={} session={session} session_ms={} picture={file} run={run} tick={tick} {} before_10s={before} text=\"{text}\"\n",
            self.ms, self.unix, self.ms, self.facts
        )
    }
}

impl Logbook {
    pub fn begin_note(&mut self, game: &mut GameSession, [w, h]: [u32; 2]) {
        let ms = self.sink.ms();
        let s = &game.last_snapshot;
        let tick = matches!(
            game.screen,
            Screen::Skiing | Screen::Pause | Screen::Replay | Screen::LookBack
        )
        .then_some(s.tick);
        let scale = game.render_cfg.scale;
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
            Screen::LookBack => "LookBack",
            _ => game.camera.mode.label(),
        };
        let camera = camera.replace(' ', "_");
        let [spin, flip] = s.trick.turned.map(|r| r.to_degrees().round() as i32);
        let facts = format!(
            "screen={} place={} drop={} pos={:.1},{:.1},{:.1} speed_mps={:.2} skier={:?} spin={spin} flip={flip} grab={:?} camera={camera} weather={:?} sun={:?} fps={:.1} picture_size={}x{}",
            screen_name(game.screen),
            game.ride.place(),
            game.settings.drop_index,
            s.com.x,
            s.com.y,
            s.com.z,
            s.velocity.length(),
            s.mode,
            s.trick.grab,
            game.active_weather().name,
            game.settings.time_of_day,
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
    ) -> MenuActions {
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
                    "Save failed. Enter to retry"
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
            self.begin_note(game, size);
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
        let height = |h: f32| (h + 50.0 * scale).max(116.0 * scale);
        let previous = ctx
            .read_response(edit_id)
            .filter(|_| !first)
            .map_or(0., |r| r.rect.height());
        let max_edit = (screen.height() - 120. * scale).max(66. * scale);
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
                Rect::from_min_size(card.min + vec2(pad_x, 14. * scale), vec2(inner_w, max_edit));
            ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                ui.set_width(inner_w);
                let edit = egui::TextEdit::multiline(&mut note.text)
                    .id(edit_id)
                    .desired_width(inner_w)
                    .char_limit(500)
                    .desired_rows(3)
                    .font(FontId::proportional(15.0 * scale))
                    .text_color(theme.text_primary())
                    .background_color(Color32::from_rgba_unmultiplied(6, 12, 26, 248));
                let response = egui::ScrollArea::vertical()
                    .max_height(max_edit)
                    .show(ui, |ui| ui.add(edit));
                // Fit a paste on this pass. The next pass centres the larger card.
                card.max.y = card.top() + height(response.inner.rect.height().min(max_edit));
            });
        });
        let scrim = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("feedback_note_bg"),
        ));
        scrim.rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(4, 10, 24, 118));
        paint_slant_rect(
            &scrim,
            card,
            theme.slant * 0.55 * scale,
            theme.panel_solid(),
            Stroke::new(1.8 * scale, theme.accent()),
        );

        if note.text.contains(['\r', '\n']) {
            note.text = note.text.replace("\r\n", " ").replace(['\r', '\n'], " ");
        }
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::unique("feedback_note_hint"),
        ))
        .text(
            pos2(card.left() + pad_x, card.bottom() - 16.0 * scale),
            Align2::LEFT_CENTER,
            "Enter saves, Esc cancels",
            FontId::proportional(12.0 * scale),
            theme.text_muted(),
        );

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
