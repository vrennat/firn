//! Quick feedback note (`F` on keyboard, `View`/`Create` on gamepad): freezes the
//! game just like Pause, captures the exact moment `F` was pressed (offscreen
//! picture without the box, run, tick, place, skier state, camera, weather, frame
//! rate, picture size, and slow frames of the preceding 10 s), and opens one
//! focused text box where `Enter` saves and `Esc` cancels.

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::BufWriter;
use std::sync::{Arc, Mutex};

use egui::{Align2, Color32, FontId, Key, Rect, Stroke, pos2, vec2};
use firn_sim::snapshot::SkierMode;

use super::format::{self, format_utc_ms, push_kv, screen_name};
use super::macos::HostInfo;
use super::{Logbook, StartContext};
use crate::controls::{Controls, InputDevice, MenuActions};
use crate::game::{GameSession, Screen};
use crate::render::Gpu;
use crate::ui::theme::{UiTheme, paint_slant_rect};

pub const MAX_NOTE_CHARS: usize = 500;

/// Decoded RGBA pixels from the frame when `F` was pressed, awaiting Enter or Esc.
pub struct CapturedPicture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Everything captured at the exact moment `F` (or controller `select`) was pressed.
#[derive(Clone)]
pub struct CapturedMoment {
    pub session_ms: u64,
    pub unix_ms: u64,
    pub session_file: String,
    pub picture_name: String,
    pub screen: &'static str,
    pub place: String,
    pub drop_index: usize,
    pub active_run_tick: Option<u64>,
    pub pos: [f64; 3],
    pub speed_mps: f64,
    pub skier_doing: String,
    pub camera: String,
    pub weather: String,
    pub time_of_day: &'static str,
    pub fps: f32,
    pub frame_limit: String,
    pub refresh_hz: f64,
    pub render_px: [u32; 2],
    pub window_px: [u32; 2],
    pub render_scale: f32,
    pub slow_10s: String,
    pub picture: Arc<Mutex<Option<CapturedPicture>>>,
}

impl CapturedMoment {
    pub fn capture(
        session_ms: u64,
        unix_ms: u64,
        session_file: &str,
        game: &GameSession,
        window_px: [u32; 2],
        refresh_s: f64,
        slow_10s: String,
    ) -> Self {
        let s = &game.last_snapshot;
        let scale = game.render_cfg.scale.clamp(0.4, 1.0);
        let render_px = window_px.map(|n| ((n as f32 * scale) as u32).max(1));
        let active_run_tick = (matches!(
            game.screen,
            Screen::Skiing | Screen::Pause | Screen::Replay | Screen::LookBack
        ) && !game.ride.is_playing_back())
        .then_some(s.tick);

        let skier_doing = describe_skier(game);
        let camera = match game.screen {
            Screen::Replay => match &game.last_replay_frame {
                Some(f) if f.free_orbit => "Replay(FreeOrbit)".into(),
                _ => match &game.replay_camera {
                    Some(c) => format!("Replay({})", c.mode.label()),
                    None => "Replay(Director)".into(),
                },
            },
            Screen::LookBack => "LookBack".into(),
            _ => format!("{}({:.0}deg)", game.camera.mode.label(), game.settings.fov),
        };
        let picture_name = format!("mark-{unix_ms}-{session_ms}.png");
        let refresh_hz = if refresh_s > 0.0 {
            1.0 / refresh_s
        } else {
            0.0
        };

        Self {
            session_ms,
            unix_ms,
            session_file: session_file.to_owned(),
            picture_name,
            screen: screen_name(game.screen),
            place: game.ride.place().to_owned(),
            drop_index: game.settings.drop_index,
            active_run_tick,
            pos: [s.com.x, s.com.y, s.com.z],
            speed_mps: s.velocity.length(),
            skier_doing,
            camera,
            weather: game.active_weather().name,
            time_of_day: game.settings.time_of_day.label(),
            fps: game.fps,
            frame_limit: format!("{:?}", game.settings.frame_rate),
            refresh_hz,
            render_px,
            window_px,
            render_scale: scale,
            slow_10s,
            picture: Arc::new(Mutex::new(None)),
        }
    }

    /// Formats one line for `Firn/notes.log` (`include_session == true`) or for the
    /// active session log (`include_session == false`).
    pub fn format_log_line(
        &self,
        run_file: Option<&str>,
        text: &str,
        include_session: bool,
    ) -> String {
        let mut line = String::with_capacity(320);
        if include_session {
            let _ = write!(line, "{} note", format_utc_ms(self.unix_ms));
            push_kv(&mut line, "unix_ms", &self.unix_ms.to_string());
            push_kv(&mut line, "session", &self.session_file);
            push_kv(&mut line, "session_ms", &self.session_ms.to_string());
        } else {
            let _ = write!(line, "{} note", self.session_ms);
        }
        push_kv(&mut line, "text", text);
        let pic_field = if self.picture_name == "none" {
            String::from("none")
        } else {
            format!("marks/{}", self.picture_name)
        };
        push_kv(&mut line, "picture", &pic_field);
        let run = self.active_run_tick.and(run_file).unwrap_or("none");
        push_kv(&mut line, "run", run);
        match self.active_run_tick {
            Some(t) => push_kv(&mut line, "tick", &t.to_string()),
            None => push_kv(&mut line, "tick", "none"),
        }
        push_kv(&mut line, "screen", self.screen);
        push_kv(&mut line, "place", &self.place);
        push_kv(&mut line, "drop", &self.drop_index.to_string());
        push_kv(
            &mut line,
            "pos",
            &format!("{:.1},{:.1},{:.1}", self.pos[0], self.pos[1], self.pos[2]),
        );
        push_kv(&mut line, "speed_mps", &format!("{:.2}", self.speed_mps));
        push_kv(&mut line, "skier", &self.skier_doing);
        push_kv(&mut line, "camera", &self.camera);
        push_kv(&mut line, "weather", &self.weather);
        push_kv(&mut line, "sun", self.time_of_day);
        push_kv(&mut line, "fps", &format!("{:.1}", self.fps));
        push_kv(&mut line, "limit", &self.frame_limit);
        if self.refresh_hz > 0.0 {
            push_kv(&mut line, "refresh_hz", &format!("{:.1}", self.refresh_hz));
        }
        push_kv(
            &mut line,
            "picture_size",
            &format!(
                "{}x{}/{}x{}@{:.3}",
                self.render_px[0],
                self.render_px[1],
                self.window_px[0],
                self.window_px[1],
                self.render_scale
            ),
        );
        push_kv(&mut line, "before_10s", &self.slow_10s);
        line.push('\n');
        line
    }
}

fn describe_skier(game: &GameSession) -> String {
    let s = &game.last_snapshot;
    let switch = game
        .ride
        .sim()
        .is_some_and(|sim| sim.skier.tricks.in_switch())
        && s.mode == SkierMode::Skiing;
    if game.slide.is_some_and(|sl| sl.exit.is_none()) {
        return "rail_grind".into();
    }
    match s.mode {
        SkierMode::Skiing => {
            if switch {
                "skiing_switch".into()
            } else {
                "skiing".into()
            }
        }
        SkierMode::Airborne => {
            let [spin, flip] = s.trick.turned.map(|r| r.to_degrees().round() as i32);
            match s.trick.grab {
                Some(g) => format!("air(spin={spin},flip={flip},grab={})", g.name()),
                None if spin != 0 || flip != 0 => format!("air(spin={spin},flip={flip})"),
                None => "air".into(),
            }
        }
        SkierMode::Crashed => {
            if s.rise > 0.0 {
                "getting_up".into()
            } else {
                "crashed".into()
            }
        }
    }
}

/// Outcome of one UI/input pass while the feedback note box is open.
pub enum NoteOutcome {
    StillOpen,
    Saved {
        moment: Box<CapturedMoment>,
        text: String,
    },
    Cancelled,
}

/// State of the modal feedback note overlay and non-blocking GPU frame readback.
#[derive(Default)]
pub struct NoteBox {
    open: Option<OpenNote>,
    needs_capture: bool,
    pending_maps: usize,
    capture_tex: Option<(
        wgpu::Texture,
        wgpu::TextureView,
        [u32; 2],
        wgpu::TextureFormat,
    )>,
}

struct OpenNote {
    moment: Box<CapturedMoment>,
    text: String,
    just_opened: bool,
}

impl NoteBox {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn needs_capture(&self) -> bool {
        self.needs_capture && self.open.is_some()
    }

    /// Opens the feedback box with `moment`, scheduling an offscreen picture capture on this frame.
    pub fn open(&mut self, moment: CapturedMoment, needs_gpu_capture: bool) {
        self.needs_capture = needs_gpu_capture;
        self.open = Some(OpenNote {
            moment: Box::new(moment),
            text: String::new(),
            just_opened: true,
        });
    }

    #[cfg(test)]
    pub fn draft_text(&self) -> Option<&str> {
        self.open.as_ref().map(|o| o.text.as_str())
    }

    #[cfg(test)]
    pub fn moment_picture_for_test(&self) -> Arc<Mutex<Option<CapturedPicture>>> {
        Arc::clone(&self.open.as_ref().unwrap().moment.picture)
    }

    /// Truncates `s` in place to at most [`MAX_NOTE_CHARS`] Unicode scalar values,
    /// preserving multi-byte accented letters and emoji without splitting UTF-8.
    pub fn clamp_chars(s: &mut String) {
        if let Some((byte_idx, _)) = s.char_indices().nth(MAX_NOTE_CHARS) {
            s.truncate(byte_idx);
        }
    }

    /// Returns a reusable offscreen texture view (`RENDER_ATTACHMENT | COPY_SRC | TEXTURE_BINDING`)
    /// so capturing the game picture never clears `CAMetalLayer.framebufferOnly`.
    pub fn prepare_capture_target(
        &mut self,
        gpu: &Gpu,
        size: [u32; 2],
        format: wgpu::TextureFormat,
    ) -> &wgpu::TextureView {
        let [w, h] = [size[0].max(1), size[1].max(1)];
        let needs_new = self
            .capture_tex
            .as_ref()
            .is_none_or(|(_, _, s, f)| *s != [w, h] || *f != format);
        if needs_new {
            let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("logbook_mark_capture"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = tex.create_view(&Default::default());
            self.capture_tex = Some((tex, view, [w, h], format));
        }
        &self.capture_tex.as_ref().unwrap().1
    }

    pub fn capture_view(&self) -> Option<&wgpu::TextureView> {
        self.capture_tex.as_ref().map(|(_, v, ..)| v)
    }

    /// Schedules an asynchronous GPU copy + `map_buffer_on_submit` from `capture_tex`
    /// into the open note's `moment.picture` slot without stalling the render thread.
    pub fn schedule_async_readback(&mut self, gpu: &Gpu) {
        self.needs_capture = false;
        let Some(open) = self.open.as_ref() else {
            return;
        };
        let Some((tex, _, [width, height], format)) = self.capture_tex.as_ref() else {
            return;
        };
        let (width, height, format) = (*width, *height, *format);
        let stride = (width * 4).next_multiple_of(256);
        let read_buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("logbook_mark_readback"),
            size: u64::from(stride) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            tex.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &read_buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let slot = Arc::clone(&open.moment.picture);
        let buf_clone = read_buf.clone();
        let is_bgra = matches!(
            format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        self.pending_maps += 1;
        enc.map_buffer_on_submit(&read_buf, wgpu::MapMode::Read, .., move |res| {
            if res.is_ok() {
                if let Ok(view) = buf_clone.get_mapped_range(..) {
                    let row_bytes = (width * 4) as usize;
                    let mut rgba = Vec::with_capacity(row_bytes * height as usize);
                    for row in view.chunks_exact(stride as usize) {
                        let slice = &row[..row_bytes];
                        if is_bgra {
                            for px in slice.chunks_exact(4) {
                                rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                            }
                        } else {
                            rgba.extend_from_slice(slice);
                        }
                    }
                    if let Ok(mut guard) = slot.lock() {
                        *guard = Some(CapturedPicture {
                            width,
                            height,
                            rgba,
                        });
                    }
                }
                buf_clone.unmap();
            }
        });
        gpu.queue.submit([enc.finish()]);
    }

    /// Drives pending non-blocking readback callbacks once per frame until mapped.
    pub fn poll_readback(&mut self, gpu: &Gpu) {
        if self.pending_maps > 0 {
            let _ = gpu.device.poll(wgpu::PollType::Poll);
            if self
                .open
                .as_ref()
                .is_none_or(|o| o.moment.picture.lock().is_ok_and(|g| g.is_some()))
            {
                self.pending_maps = self.pending_maps.saturating_sub(1);
            }
        }
    }

    /// Draws the single focused feedback text box over any screen and processes
    /// Enter (save), Esc (cancel), and gamepad confirm/select (save) / back (cancel).
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        theme: &UiTheme,
        scale: f32,
        pad_actions: Option<MenuActions>,
        backdrop: Option<egui::TextureId>,
    ) -> NoteOutcome {
        if let Some(tex_id) = backdrop {
            let screen = ctx.content_rect();
            let bg = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Background,
                egui::Id::unique("feedback_captured_backdrop"),
            ));
            bg.image(
                tex_id,
                screen,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }

        let Some(open) = self.open.as_mut() else {
            return NoteOutcome::StillOpen;
        };

        // On the opening frame, discard buffered `Event::Text` (so the `F` that opened
        // the box never lands in the text) and any stale Enter/Escape keystrokes.
        let was_just_opened = std::mem::replace(&mut open.just_opened, false);
        if was_just_opened {
            ctx.input_mut(|i| {
                i.events.retain(|ev| {
                    !matches!(
                        ev,
                        egui::Event::Text(_)
                            | egui::Event::Key {
                                key: Key::F | Key::Enter | Key::Escape,
                                ..
                            }
                    )
                });
            });
        } else if let Some(pad) = pad_actions {
            if pad.back {
                self.open = None;
                self.needs_capture = false;
                return NoteOutcome::Cancelled;
            }
            if pad.feedback || pad.confirm {
                let taken = self.open.take().unwrap();
                return NoteOutcome::Saved {
                    moment: taken.moment,
                    text: taken.text.trim().to_owned(),
                };
            }
        }

        // Intercept Enter (save) and Escape (cancel) before `TextEdit::multiline` sees them.
        let mut enter_pressed = false;
        let mut esc_pressed = false;
        if !was_just_opened {
            ctx.input_mut(|i| {
                i.events.retain(|ev| match ev {
                    egui::Event::Key {
                        key: Key::Enter,
                        pressed: true,
                        ..
                    } => {
                        enter_pressed = true;
                        false
                    }
                    egui::Event::Key {
                        key: Key::Escape,
                        pressed: true,
                        ..
                    } => {
                        esc_pressed = true;
                        false
                    }
                    _ => true,
                });
            });
        }

        if esc_pressed {
            self.open = None;
            self.needs_capture = false;
            return NoteOutcome::Cancelled;
        }

        let screen = ctx.content_rect();
        let box_w = (500.0 * scale).min(screen.width() - 48.0 * scale).max(260.0);
        let box_h = 116.0 * scale;
        let card = Rect::from_center_size(
            pos2(
                screen.center().x,
                (screen.center().y - 24.0 * scale).max(box_h * 0.6),
            ),
            vec2(box_w, box_h),
        );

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

        let pad_x = 18.0 * scale;
        let inner_w = box_w - pad_x * 2.0;
        let edit_id = egui::Id::unique("feedback_note_input");
        // Focus BEFORE `ui.add` so `TextEdit` receives `Event::Text` / `Event::Paste` immediately.
        ctx.memory_mut(|m| m.request_focus(edit_id));

        egui::Area::new(egui::Id::unique("feedback_note_area"))
            .order(egui::Order::Tooltip)
            .fade_in(false)
            .fixed_pos(pos2(card.left() + pad_x, card.top() + 14.0 * scale))
            .show(ctx, |ui| {
                ui.set_min_width(inner_w);
                ui.set_max_width(inner_w);
                let edit = egui::TextEdit::multiline(&mut open.text)
                    .id(edit_id)
                    .desired_width(inner_w)
                    .desired_rows(3)
                    .font(FontId::proportional(15.0 * scale))
                    .text_color(theme.text_primary())
                    .background_color(Color32::from_rgba_unmultiplied(6, 12, 26, 248));
                ui.add(edit);
            });

        if open.text.contains(['\r', '\n']) {
            open.text = open.text.replace("\r\n", " ").replace(['\r', '\n'], " ");
        }
        Self::clamp_chars(&mut open.text);

        let hint_painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::unique("feedback_note_hint"),
        ));
        hint_painter.text(
            pos2(card.left() + pad_x, card.bottom() - 16.0 * scale),
            Align2::LEFT_CENTER,
            "Enter saves, Esc cancels",
            FontId::proportional(12.0 * scale),
            theme.text_muted(),
        );

        if enter_pressed {
            let taken = self.open.take().unwrap();
            return NoteOutcome::Saved {
                moment: taken.moment,
                text: taken.text.trim().to_owned(),
            };
        }

        NoteOutcome::StillOpen
    }
}

/// Convenience helper for `shell.rs` so the windowed draw hook stays compact.
pub fn handle_note_input(
    logbook: &mut Logbook,
    session: &mut GameSession,
    controls: &mut Controls,
    actions: &mut MenuActions,
    window_px: [u32; 2],
    refresh_s: f64,
) -> Option<MenuActions> {
    if logbook.is_note_open() {
        let pad_actions = (controls.last_device() == InputDevice::Gamepad).then_some(*actions);
        *actions = MenuActions::default();
        session.note_open = true;
        return pad_actions;
    }
    if actions.feedback {
        actions.feedback = false;
        logbook.begin_note(session, window_px, refresh_s);
        session.note_open = true;
        *actions = MenuActions::default();
    }
    None
}

/// Scripted feedback-note check executed inside `--scenario shell`: opens the box,
/// types a sentence with hazardous game letters, accents, and emoji while checking
/// the ride stands still, renders the open box and "Noted" HUD toast to `out`, and
/// verifies `notes.log`, `sessions/session-*.log`, and `marks/mark-*.png`.
pub fn verify_note_in_scenario(
    out: &std::path::Path,
    gpu: &Gpu,
    target: &wgpu::TextureView,
    texture: &wgpu::Texture,
    size: [u32; 2],
    pixels_per_point: f32,
    session: &mut GameSession,
    renderer: &mut crate::render::Renderer,
    ui: &mut crate::ui::UiOverlay,
    read_rgba: impl Fn(&Gpu, &wgpu::Texture, wgpu::Extent3d) -> Vec<u8>,
) -> Result<(), String> {
    use winit::keyboard::KeyCode;
    let [width, height] = size;
    let extent = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let save_png = |path: &std::path::Path, pixels: &[u8]| -> Result<(), String> {
        let file = File::create(path).map_err(|e| e.to_string())?;
        let mut enc = png::Encoder::new(BufWriter::new(file), width, height);
        enc.set_color(png::ColorType::Rgba);
        let mut w = enc.write_header().map_err(|e| e.to_string())?;
        w.write_image_data(pixels).map_err(|e| e.to_string())?;
        w.finish().map_err(|e| e.to_string())
    };

    let log_dir = out.join("logbook");
    let _ = fs::remove_dir_all(&log_dir);
    fs::create_dir_all(&log_dir).map_err(|e| e.to_string())?;

    let ctx = StartContext {
        screen_px: Some(size),
        refresh_hz: 120.0,
        window_px: size,
        scale_factor: f64::from(pixels_per_point),
        fullscreen: false,
        present_mode: wgpu::PresentMode::Immediate,
        gpu_backend: "Metal",
    };
    let mut lb = Logbook::open_in(log_dir.clone(), HostInfo::read(), ctx, session);
    let mut controls = Controls::new();

    let before_tick = session.ride.snapshot().tick;
    let before_com = session.ride.snapshot().com;
    let before_mode = session.last_snapshot.mode;

    // 1. Moment F is pressed: grab the game picture BEFORE the feedback box appears.
    let clean_rgba = read_rgba(gpu, texture, extent);
    controls.key_event(KeyCode::KeyF, true);
    let (_, _, actions) = controls.poll_frame(1.0 / 60.0, Default::default());
    if !actions.feedback {
        return Err("pressing KeyF did not trigger MenuActions::feedback".into());
    }
    lb.begin_note_headless(
        session,
        size,
        1.0 / 120.0,
        Some(CapturedPicture {
            width,
            height,
            rgba: clean_rgba,
        }),
    );
    session.note_open = true;

    // Opening frame strips any buffered 'f' keystroke.
    let theme = ui.theme;
    ui.draw_headless_with(
        gpu,
        target,
        size,
        pixels_per_point,
        session,
        InputDevice::KeyboardMouse,
        vec![egui::Event::Text("f".into())],
        |ectx, s| {
            let _ = lb.show_note_overlay(ectx, &theme, s, None, None);
        },
    );

    // 2. Type sentence containing S, D, R, P, C, V, O, F, Space, Esc-free text, accents & emoji.
    for k in [
        KeyCode::KeyS,
        KeyCode::KeyD,
        KeyCode::KeyR,
        KeyCode::KeyP,
        KeyCode::KeyC,
        KeyCode::KeyV,
        KeyCode::KeyO,
        KeyCode::KeyF,
        KeyCode::Space,
    ] {
        controls.key_event(k, true);
    }
    let sentence = "Snow lip felt catchy on drop 4 — élan (S D R P C V O F)";
    let snap = session.last_snapshot.clone();
    let view = session.view();
    renderer.draw(gpu, target, size, &mut session.ride, &snap, view);
    ui.draw_headless_with(
        gpu,
        target,
        size,
        pixels_per_point,
        session,
        InputDevice::KeyboardMouse,
        vec![egui::Event::Text(sentence.into())],
        |ectx, s| {
            let _ = lb.show_note_overlay(ectx, &theme, s, None, None);
        },
    );
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    let box_pixels = read_rgba(gpu, texture, extent);
    let box_path = out.join("05a-feedback-box.png");
    save_png(&box_path, &box_pixels)?;
    println!("captured {}", box_path.display());

    if !lb.is_note_open() {
        return Err("feedback box closed before Enter".into());
    }
    if session.ride.snapshot().tick != before_tick || session.ride.snapshot().com != before_com {
        return Err("ride moved while feedback box was open".into());
    }

    // 3. Press Enter to save, disarm held keys, and capture "NOTED" toast.
    controls.key_event(KeyCode::Enter, true);
    renderer.draw(gpu, target, size, &mut session.ride, &snap, view);
    let mut closed = false;
    ui.draw_headless_with(
        gpu,
        target,
        size,
        pixels_per_point,
        session,
        InputDevice::KeyboardMouse,
        vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        }],
        |ectx, s| {
            closed = lb.show_note_overlay(ectx, &theme, s, None, None);
        },
    );
    if !closed || lb.is_note_open() || session.note_open {
        return Err("Enter did not save and close feedback box".into());
    }
    controls.disarm_after_modal();
    let (leaked_frame, _, leaked_actions) = controls.poll_frame(1.0 / 60.0, Default::default());
    if leaked_frame != firn_sim::input::InputFrame::default()
        || leaked_actions != MenuActions::default()
    {
        return Err("typed keys leaked into game controls after feedback box closed".into());
    }

    // Draw one frame after saving so the "NOTED" toast paints cleanly without the box.
    renderer.draw(gpu, target, size, &mut session.ride, &snap, view);
    ui.draw_headless(
        gpu,
        target,
        size,
        pixels_per_point,
        session,
        InputDevice::KeyboardMouse,
    );
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    let noted_pixels = read_rgba(gpu, texture, extent);
    let noted_path = out.join("05b-feedback-noted.png");
    save_png(&noted_path, &noted_pixels)?;
    println!("captured {}", noted_path.display());

    lb.flush_sync();
    lb.shutdown();

    if session.ride.snapshot().tick != before_tick
        || session.ride.snapshot().com != before_com
        || session.last_snapshot.mode != before_mode
    {
        return Err("ride state changed across feedback note".into());
    }
    let notes_text = fs::read_to_string(log_dir.join("notes.log"))
        .map_err(|e| format!("missing notes.log: {e}"))?;
    if !notes_text.contains(sentence) {
        return Err(format!("notes.log missing saved text: {notes_text}"));
    }
    let session_text = fs::read_to_string(log_dir.join("sessions").join(lb.session_file()))
        .map_err(|e| format!("missing session log: {e}"))?;
    if !session_text.contains(" note ") || !session_text.contains(sentence) {
        return Err("session log missing saved note event".into());
    }
    let mark_rel = format::extract_kv(&notes_text, "picture")
        .ok_or("notes.log missing picture= field")?;
    let mark_path = log_dir.join(&mark_rel);
    let mark_file = File::open(&mark_path)
        .map_err(|e| format!("missing mark PNG {}: {e}", mark_path.display()))?;
    let info = png::Decoder::new(std::io::BufReader::new(mark_file))
        .read_info()
        .map_err(|e| format!("invalid mark PNG: {e}"))?;
    if info.info().width != width || info.info().height != height {
        return Err("mark PNG dimensions did not match frame".into());
    }

    // Clear the transient "Noted" banner so subsequent scenario steps render their normal UI.
    session.status_banner = None;
    Ok(())
}
