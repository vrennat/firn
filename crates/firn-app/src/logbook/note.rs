//! Quick feedback note (`F` on keyboard, `View`/`Create` on gamepad): freezes the
//! game just like Pause, captures the exact moment `F` was pressed (offscreen
//! picture without the box, run, tick, place, skier state, camera, weather, frame
//! rate, picture size, and slow frames of the preceding 10 s), and opens one
//! focused text box where `Enter` saves and `Esc` cancels.

use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

use egui::{Align2, Color32, FontId, Key, Rect, Stroke, pos2, vec2};
use firn_sim::snapshot::SkierMode;

use super::Logbook;
use super::format::{format_utc_ms, push_kv, screen_name};
use crate::controls::{Controls, InputDevice, MenuActions};
use crate::game::{GameSession, Screen};
use crate::render::Gpu;
use crate::ui::theme::{UiTheme, paint_slant_rect};

pub const MAX_NOTE_CHARS: usize = 500;

pub struct CapturedPicture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Exact game moment captured when `F` (or controller `select`) was pressed.
#[derive(Clone)]
pub struct CapturedMoment {
    pub session_ms: u64,
    pub unix_ms: u64,
    pub session_file: String,
    pub picture_name: String,
    pub active_run_tick: Option<u64>,
    tail: String,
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
        let skier = if game.slide.is_some_and(|sl| sl.exit.is_none()) {
            String::from("rail_grind")
        } else {
            match s.mode {
                SkierMode::Skiing if game.ride.sim().is_some_and(|sim| sim.skier.tricks.in_switch()) => {
                    String::from("skiing_switch")
                }
                SkierMode::Skiing => String::from("skiing"),
                SkierMode::Airborne => {
                    let [spin, flip] = s.trick.turned.map(|r| r.to_degrees().round() as i32);
                    match s.trick.grab {
                        Some(g) => format!("air(spin={spin},flip={flip},grab={})", g.name()),
                        None if spin != 0 || flip != 0 => format!("air(spin={spin},flip={flip})"),
                        None => String::from("air"),
                    }
                }
                SkierMode::Crashed => {
                    String::from(if s.rise > 0.0 { "getting_up" } else { "crashed" })
                }
            }
        };

        let mut tail = format!(
            "screen={} drop={} pos={:.1},{:.1},{:.1} speed_mps={:.2} fps={:.1} limit={:?} picture_size={}x{}/{}x{}@{scale:.3}",
            screen_name(game.screen),
            game.settings.drop_index,
            s.com.x,
            s.com.y,
            s.com.z,
            s.velocity.length(),
            game.fps,
            game.settings.frame_rate,
            render_px[0],
            render_px[1],
            window_px[0],
            window_px[1],
        );
        if refresh_s > 0.0 {
            let _ = write!(tail, " refresh_hz={:.1}", 1.0 / refresh_s);
        }
        push_kv(&mut tail, "place", game.ride.place());
        push_kv(&mut tail, "skier", &skier);
        push_kv(&mut tail, "camera", &camera);
        push_kv(&mut tail, "weather", &game.active_weather().name);
        push_kv(&mut tail, "sun", game.settings.time_of_day.label());
        push_kv(&mut tail, "before_10s", &slow_10s);

        Self {
            session_ms,
            unix_ms,
            session_file: session_file.to_owned(),
            picture_name: format!("mark-{unix_ms}-{session_ms}.png"),
            active_run_tick,
            tail,
        }
    }

    pub fn format_log_line(&self, run_file: Option<&str>, text: &str, include_session: bool) -> String {
        let mut line = String::with_capacity(320);
        if include_session {
            let _ = write!(
                line,
                "{} note unix_ms={} session={} session_ms={}",
                format_utc_ms(self.unix_ms),
                self.unix_ms,
                self.session_file,
                self.session_ms
            );
        } else {
            let _ = write!(line, "{} note", self.session_ms);
        }
        push_kv(&mut line, "text", text);
        let pic = if self.picture_name == "none" {
            String::from("none")
        } else {
            format!("marks/{}", self.picture_name)
        };
        push_kv(&mut line, "picture", &pic);
        push_kv(&mut line, "run", self.active_run_tick.and(run_file).unwrap_or("none"));
        match self.active_run_tick {
            Some(t) => push_kv(&mut line, "tick", &t.to_string()),
            None => push_kv(&mut line, "tick", "none"),
        }
        let _ = writeln!(line, " {}", self.tail);
        line
    }
}

pub enum NoteOutcome {
    StillOpen,
    Saved {
        moment: Box<CapturedMoment>,
        text: String,
    },
    Cancelled,
}

/// Modal feedback note overlay and non-blocking GPU frame readback.
#[derive(Default)]
pub struct NoteBox {
    open: Option<OpenNote>,
    needs_capture: bool,
    pending_maps: usize,
    captured_pic: Arc<Mutex<Option<CapturedPicture>>>,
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

    pub fn open(&mut self, moment: CapturedMoment) {
        self.needs_capture = true;
        if let Ok(mut g) = self.captured_pic.lock() {
            *g = None;
        }
        self.open = Some(OpenNote {
            moment: Box::new(moment),
            text: String::new(),
            just_opened: true,
        });
    }

    pub fn take_picture(&mut self, gpu: Option<&Gpu>) -> Option<CapturedPicture> {
        if self.pending_maps > 0
            && let Some(g) = gpu
        {
            let _ = g.device.poll(wgpu::PollType::wait_indefinitely());
            self.pending_maps = 0;
        }
        self.captured_pic.lock().ok()?.take()
    }

    /// Reusable offscreen target (`RENDER_ATTACHMENT | COPY_SRC | TEXTURE_BINDING`)
    /// so capturing a moment never clears `CAMetalLayer.framebufferOnly` on the swapchain.
    pub fn prepare_capture_target(
        &mut self,
        gpu: &Gpu,
        size: [u32; 2],
        format: wgpu::TextureFormat,
    ) -> &wgpu::TextureView {
        let [w, h] = [size[0].max(1), size[1].max(1)];
        if self
            .capture_tex
            .as_ref()
            .is_none_or(|(_, _, s, f)| *s != [w, h] || *f != format)
        {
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

    pub fn schedule_async_readback(&mut self, gpu: &Gpu) {
        let Some((tex, _, size, format)) = self.capture_tex.as_ref() else {
            self.needs_capture = false;
            return;
        };
        let (tex, size, format) = (tex.clone(), *size, *format);
        self.schedule_readback_from(gpu, &tex, size, format);
    }

    pub fn schedule_readback_from(
        &mut self,
        gpu: &Gpu,
        tex: &wgpu::Texture,
        [width, height]: [u32; 2],
        format: wgpu::TextureFormat,
    ) {
        self.needs_capture = false;
        if self.open.is_none() {
            return;
        }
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
        let slot = Arc::clone(&self.captured_pic);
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

    pub fn poll_readback(&mut self, gpu: &Gpu) {
        if self.pending_maps > 0 {
            let _ = gpu.device.poll(wgpu::PollType::Poll);
            if self.captured_pic.lock().is_ok_and(|g| g.is_some()) {
                self.pending_maps = self.pending_maps.saturating_sub(1);
            }
        }
    }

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
            ctx.layer_painter(egui::LayerId::new(
                egui::Order::Background,
                egui::Id::unique("feedback_captured_backdrop"),
            ))
            .image(
                tex_id,
                screen,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }

        let Some(open) = self.open.as_mut() else {
            return NoteOutcome::StillOpen;
        };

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

        let (mut enter_pressed, mut esc_pressed) = (false, false);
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
        if let Some((byte_idx, _)) = open.text.char_indices().nth(MAX_NOTE_CHARS) {
            open.text.truncate(byte_idx);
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

pub fn handle_note_input(
    logbook: &mut Logbook,
    session: &mut GameSession,
    controls: &mut Controls,
    actions: &mut MenuActions,
    window_px: [u32; 2],
    refresh_s: f64,
) -> Option<MenuActions> {
    if logbook.note.is_open() {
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

pub fn verify_note_in_scenario(
    out: &std::path::Path,
    gpu: &Gpu,
    target: &wgpu::TextureView,
    texture: &wgpu::Texture,
    size: [u32; 2],
    scale: f32,
    session: &mut GameSession,
    renderer: &mut crate::render::Renderer,
    ui: &mut crate::ui::UiOverlay,
) -> Result<(), String> {
    let root = out.join("logbook");
    let mut book = Logbook::open_in(root.clone(), session, size, None, 0., scale.into(), false, wgpu::PresentMode::Immediate, "offscreen");
    let mut runs = crate::runlog::RunLog::new(root.join("runs"));
    runs.frame(session, |bone| renderer.part(bone));
    runs.flush();
    book.begin_note(session, size, 0.);
    session.note_open = true;
    book.note.schedule_readback_from(gpu, texture, size, texture.format());
    let theme = ui.theme;
    for (i,event) in [
        egui::Event::Text("f".into()),
        egui::Event::Text("Snow lip felt catchy — élan".into()),
        egui::Event::Key {key: Key::Enter, physical_key: None, pressed: true, repeat:false, modifiers:Default::default()},
    ].into_iter().enumerate() {
        let snap = session.last_snapshot.clone();
        let view = session.view();
        renderer.draw(gpu, target, size, &mut session.ride, &snap, view);
        ui.draw_headless_with(gpu,target,size,scale,session,InputDevice::KeyboardMouse,vec![event],|ctx,s| {
            book.show_note_overlay(ctx,&theme,Some(gpu),s,None,None);
        });
        if i == 1 {
            let rgba = crate::shell::read_pixels(gpu, texture, texture.size());
            let [width,height] = size;
            if !super::writer::write_png(&out.join("05a-feedback-box.png"), &CapturedPicture{width,height,rgba}) {
                return Err("writing feedback picture failed".into());
            }
        }
    }
    book.shutdown();
    if session.note_open { return Err("feedback stayed open".into()); }
    Ok(())
}
