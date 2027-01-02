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
    /// The same in numbers, for a report: screen, camera, place, drop, tick
    /// and the clocks of a replay and of Afterglow in ms.
    mark: [i32; 7],
    /// Whether the player was sharing when the note was opened, and whether
    /// nobody else could be in the picture.
    shares: [bool; 2],
    text: String,
    first: bool,
    opening_f: bool,
    pub picture: Option<(Gpu, wgpu::Texture)>,
}

impl Note {
    pub fn path(&self) -> String {
        format!("marks/mark-{}-{}.png", self.unix, self.ms)
    }
    /// What a report takes from a note, once it is saved here.
    pub(super) fn shared(&self) -> crate::reports::Noted {
        let run = self.tick.and(self.context.get());
        let stamp = |run: &str| run.strip_prefix("run-")?.strip_suffix(".csv")?.parse().ok();
        crate::reports::Noted {
            // Without account paths, addresses and invites, as in the log.
            text: private_text(self.text.trim()),
            mark: self.mark,
            shared: self.shares[0],
            alone: self.shares[1],
            run: run.and_then(|(run, _)| stamp(run)),
            picture: self.picture.as_ref().map(|_| self.path()),
        }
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
        let camera = match game.screen {
            Screen::Replay if game.replay.frame.as_ref().is_some_and(|f| f.free_orbit) => {
                "FreeOrbit"
            }
            Screen::Replay if game.friend_picture().is_some() => "Friend",
            Screen::Replay => game
                .replay
                .camera
                .as_ref()
                .map_or("Director", |c| c.mode.label()),
            Screen::MountainMap => "MountainMap",
            _ if ridge.is_some() => "Afterglow",
            _ => game.camera.mode.label(),
        };
        let camera = camera.replace(' ', "_");
        let (place, mut scene) = if let Some((_, time)) = ridge {
            // The visible ridge is independent of the suspended drop. Keep
            // the timing and skier without the track's path or metadata.
            (
                format!(
                    "afterglow drop=none ridge_tick={} music_s={time:.3}",
                    s.tick
                ),
                format!(
                    "camera={camera} steer={:.3} grind={}",
                    s.control.stick, s.grind.on
                ),
            )
        } else {
            (
                format!(
                    "{} drop={}",
                    game.ride.place(),
                    game.settings.run.drop_index
                ),
                format!(
                    "camera={camera} weather={:?} sun={:?}",
                    game.active_weather().name,
                    game.settings.run.time_of_day
                ),
            )
        };
        if game.screen == Screen::Replay
            && let Some(frame) = &game.replay.frame
            && let Some(player) = &game.replay.player
        {
            use std::fmt::Write;
            let view = game.view();
            let [x, y, z] = view.eye.to_array();
            let [dx, dy, dz] = view.direction.to_array();
            let target = if game.friend_picture().is_some() {
                "friend"
            } else {
                "local"
            };
            // A retry can repeat the simulated tick. Keep both the visible
            // clock and the record time, including when the clip is trimmed.
            let elapsed = (frame.replay_time - player.clip().start_time()).max(0.);
            let _ = write!(
                scene,
                " replay_s={elapsed:.3} record_s={:.6} rate={:.3} director_shot={:?} target={target} eye={x:.3},{y:.3},{z:.3} aim={dx:.6},{dy:.6},{dz:.6} roll={:.6} fov={:.6}",
                frame.replay_time, frame.playback_speed, frame.shot_kind, view.roll, view.fov
            );
        }
        let [spin, flip] = s.trick.turned.map(|r| r.to_degrees().round() as i32);
        let facts = format!(
            "ski_controls={:?} screen={} place={place} pos={:.1},{:.1},{:.1} speed_mps={:.2} skier={:?} spin={spin} flip={flip} grab={:?} {scene} fps={:.1} picture_size={}x{}",
            game.settings.controls.ski_controls,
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
        let mark = {
            let clock = |s: f64| (s * 1e3).round() as i32;
            let replay = (game.screen == Screen::Replay)
                .then_some(game.replay.frame.as_ref().zip(game.replay.player.as_ref()))
                .flatten()
                .map_or(-1, |(f, p)| {
                    clock((f.replay_time - p.clip().start_time()).max(0.))
                });
            [
                super::format::screen_number(game.screen),
                match camera.as_str() {
                    "FreeOrbit" => 1,
                    "Friend" => 2,
                    "Director" => 3,
                    "MountainMap" => 4,
                    "Afterglow" => 5,
                    _ => 10 + game.camera.mode as i32,
                },
                ridge.map_or_else(|| crate::reports::place(game.ride.place()), |_| -3),
                game.settings.run.drop_index as i32,
                i32::try_from(s.tick).unwrap_or(i32::MAX),
                replay,
                ridge.map_or(-1, |(_, time)| clock(time)),
            ]
        };
        let context = std::sync::Arc::default();
        self.sink
            .send(Msg::Mark(ms, std::sync::Arc::clone(&context)));
        self.note = Some(Box::new(Note {
            ms,
            unix: self.sink.unix + ms,
            tick,
            context,
            facts,
            mark,
            shares: [
                self.sends,
                game.company.is_none() && !game.lobby.shared && !game.replays_friend(),
            ],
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
                    self.noted.push(note.shared());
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
        let scale = UiTheme::scale_for(ctx.content_rect(), game.settings.ui.ui_size);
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
            // In the layer of the words, so that it covers a question asked before. The
            // card gets its height from the text.
            let ground = [(); 2].map(|()| ui.painter().add(egui::Shape::Noop));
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
            if self.sends {
                ui.painter().text(
                    card.right_bottom() + vec2(-pad_x, -34. * scale),
                    Align2::RIGHT_CENTER,
                    "Saving also sends it",
                    FontId::proportional(13. * scale),
                    theme.text_muted(),
                );
            }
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
            let fills = [
                (screen, 0., theme.scrim()),
                (card, 10., theme.panel_solid()),
            ];
            for (at, (rect, round, fill)) in ground.into_iter().zip(fills) {
                ui.painter()
                    .set(at, egui::Shape::rect_filled(rect, round, fill));
            }
        });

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
