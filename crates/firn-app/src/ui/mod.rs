//! Unified egui overlay renderer supporting both interactive `winit` windows
//! and headless offscreen PNG captures (`cargo xtask scenario shell`).

pub mod prompts;
pub mod relief;
pub mod screens;
pub mod theme;

use crate::{
    controls::InputDevice,
    game::{GameSession, UiCommand},
    render::{Gpu, attachment},
};
use theme::UiTheme;
use wgpu::{LoadOp, TextureFormat, TextureView};
use winit::window::Window;

pub struct UiOverlay {
    pub theme: UiTheme,
    #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
    pub(crate) replace_hud: bool,
    ctx: egui::Context,
    paint: egui_wgpu::Renderer,
    winit_state: Option<egui_winit::State>,
    last_command: UiCommand,
    #[cfg(not(target_arch = "wasm32"))]
    headless_time: f64,
    #[cfg(not(target_arch = "wasm32"))]
    paste_modifier: bool,
}

fn captures_keyboard(ctx: &egui::Context) -> bool {
    ctx.text_edit_focused()
}

impl UiOverlay {
    fn replaces_hud(&self) -> bool {
        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        {
            self.replace_hud
        }
        #[cfg(not(all(feature = "rhythm", not(target_arch = "wasm32"))))]
        {
            false
        }
    }

    /// Creates a windowed UI overlay bound to `window`.
    pub fn new_windowed(gpu: &Gpu, window: &Window, format: TextureFormat) -> Self {
        let ctx = egui::Context::default();
        let winit_state = egui_winit::State::new(
            ctx.clone(),
            egui::ViewportId::ROOT,
            window,
            Some(window.scale_factor() as f32),
            None,
            None,
        );
        let paint = egui_wgpu::Renderer::new(&gpu.device, format, Default::default());
        Self {
            theme: UiTheme::load_embedded(),
            #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
            replace_hud: false,
            ctx,
            paint,
            winit_state: Some(winit_state),
            last_command: UiCommand::None,
            #[cfg(not(target_arch = "wasm32"))]
            headless_time: 1.0,
            #[cfg(not(target_arch = "wasm32"))]
            paste_modifier: false,
        }
    }

    /// Creates a headless UI overlay for offscreen captures (no OS window needed).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new_headless(gpu: &Gpu, format: TextureFormat) -> Self {
        let ctx = egui::Context::default();
        let paint = egui_wgpu::Renderer::new(&gpu.device, format, Default::default());
        Self {
            theme: UiTheme::load_embedded(),
            #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
            replace_hud: false,
            ctx,
            paint,
            winit_state: None,
            last_command: UiCommand::None,
            headless_time: 1.0,
            #[cfg(not(target_arch = "wasm32"))]
            paste_modifier: false,
        }
    }

    /// Forwards a winit event to egui. Returns `true` if egui consumed it.
    pub fn on_window_event(
        &mut self,
        window: &Window,
        event: &winit::event::WindowEvent,
        paste_target: bool,
    ) -> bool {
        #[cfg(target_arch = "wasm32")]
        let _ = paste_target;
        #[cfg(not(target_arch = "wasm32"))]
        match event {
            winit::event::WindowEvent::ModifiersChanged(m) => {
                self.paste_modifier = if cfg!(target_os = "macos") {
                    m.state().super_key()
                } else {
                    m.state().control_key()
                }
            }
            winit::event::WindowEvent::Focused(false) => self.paste_modifier = false,
            _ => {}
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.paste_modifier
            && (paste_target || self.wants_keyboard_input())
            && let winit::event::WindowEvent::KeyboardInput { event: kev, .. } = event
            && kev.state.is_pressed()
            && matches!(
                kev.physical_key,
                winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::KeyV)
            )
            && let Some(state) = &mut self.winit_state
        {
            // egui-winit uses an in-memory clipboard here. Don't reuse an
            // old address or note when the system clipboard has no text.
            let Some(clip) = crate::clipboard::paste() else {
                return true;
            };
            state.set_clipboard_text(clip);
        }
        self.winit_state
            .as_mut()
            .is_some_and(|s| s.on_window_event(window, event).consumed)
    }

    // Quit can arrive between a keystroke and the next redraw. Let the
    // existing editor consume its last events without touching the surface.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn finish_feedback(&mut self, book: &mut crate::logbook::Logbook, game: &mut GameSession) {
        if game.note_open
            && let Some(state) = &mut self.winit_state
        {
            let raw = state.egui_input_mut().take();
            let mut output = self.ctx.run_pass(raw, |ctx| {
                book.show(
                    ctx,
                    &self.theme,
                    game,
                    InputDevice::KeyboardMouse,
                    Default::default(),
                    None,
                );
            });
            // Nothing is drawn any more, and egui asserts that textures are not lost.
            output.textures_delta.clear();
        }
    }

    pub fn wants_keyboard_input(&self) -> bool {
        captures_keyboard(&self.ctx)
    }

    /// Renders the game UI (plus optional extra overlay like the native tuning
    /// panel) into `target` for a live window and returns any clicked [`UiCommand`].
    pub fn draw_windowed(
        &mut self,
        gpu: &Gpu,
        window: &Window,
        target: &TextureView,
        session: &mut GameSession,
        device: InputDevice,
        modal_text_open: bool,
        extra: impl FnMut(&egui::Context, &mut GameSession),
    ) -> UiCommand {
        let mut raw = self
            .winit_state
            .as_mut()
            .expect("windowed overlay")
            .take_egui_input(window);
        // The shell already handled navigation. Do not also activate or edit
        // the last clicked egui button or slider with the same keystroke.
        if !self.wants_keyboard_input() && !modal_text_open {
            raw.events.retain(|event| {
                !matches!(
                    event,
                    egui::Event::Key {
                        key: egui::Key::ArrowLeft
                            | egui::Key::ArrowRight
                            | egui::Key::ArrowDown
                            | egui::Key::ArrowUp
                            | egui::Key::Enter
                            | egui::Key::Space
                            | egui::Key::Tab,
                        ..
                    }
                )
            });
        }
        let platform_output = self.run_and_paint(gpu, target, raw, session, device, extra);
        if let Some(state) = &mut self.winit_state {
            state.handle_platform_output(window, platform_output);
        }
        std::mem::replace(&mut self.last_command, UiCommand::None)
    }

    /// Registers a native `TextureView` temporarily for one-frame full-screen presentation.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn register_texture(&mut self, gpu: &Gpu, view: &TextureView) -> egui::TextureId {
        self.paint
            .register_native_texture(&gpu.device, view, wgpu::FilterMode::Nearest)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn free_texture(&mut self, id: egui::TextureId) {
        self.paint.free_texture(&id);
    }

    /// Renders the game UI onto an offscreen texture in headless capture mode.
    /// Runs one layout warm-up pass before painting so newly shown `egui::Area`s
    /// know their exact size on the first frame.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn draw_headless(
        &mut self,
        gpu: &Gpu,
        target: &TextureView,
        size: [u32; 2],
        pixels_per_point: f32,
        session: &mut GameSession,
        device: InputDevice,
    ) {
        self.draw_headless_with(
            gpu,
            target,
            size,
            pixels_per_point,
            session,
            device,
            Vec::new(),
            |_, _| {},
        );
    }

    /// Headless UI pass with injected `egui::Event`s and an optional modal overlay callback.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn draw_headless_with(
        &mut self,
        gpu: &Gpu,
        target: &TextureView,
        size: [u32; 2],
        pixels_per_point: f32,
        session: &mut GameSession,
        device: InputDevice,
        events: Vec<egui::Event>,
        mut extra: impl FnMut(&egui::Context, &mut GameSession),
    ) {
        let logical_w = size[0] as f32 / pixels_per_point;
        let logical_h = size[1] as f32 / pixels_per_point;
        let make_raw = |time: f64, evs: Vec<egui::Event>| {
            let mut raw = egui::RawInput {
                time: Some(time),
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(logical_w, logical_h),
                )),
                events: evs,
                ..Default::default()
            };
            raw.viewports.insert(
                egui::ViewportId::ROOT,
                egui::ViewportInfo {
                    native_pixels_per_point: Some(pixels_per_point),
                    ..Default::default()
                },
            );
            raw
        };
        let theme = self.theme;
        self.headless_time += 0.25;
        let mut warmup = self
            .ctx
            .run_pass(make_raw(self.headless_time, Vec::new()), |ctx| {
                let scale = UiTheme::scale_for(ctx.content_rect(), session.settings.ui_size);
                theme.apply_to_ctx(ctx, scale);
                if !self.replaces_hud() {
                    let _ = screens::draw_screen(ctx, &theme, session, device, scale);
                }
            });
        for (id, image) in &warmup.textures_delta.set {
            for delta in image {
                self.paint
                    .update_texture(&gpu.device, &gpu.queue, *id, delta);
            }
        }
        for id in &warmup.textures_delta.free {
            self.paint.free_texture(id);
        }
        warmup.textures_delta.clear();
        self.headless_time += 0.25;
        let _ = self.run_and_paint(
            gpu,
            target,
            make_raw(self.headless_time, events),
            session,
            device,
            &mut extra,
        );
        self.last_command = UiCommand::None;
    }

    fn run_and_paint(
        &mut self,
        gpu: &Gpu,
        target: &TextureView,
        mut raw: egui::RawInput,
        session: &mut GameSession,
        device: InputDevice,
        mut extra: impl FnMut(&egui::Context, &mut GameSession),
    ) -> egui::PlatformOutput {
        // Switching to fullscreen can resize the window after this surface
        // image was acquired. Layout and scissoring must both fit this image.
        let size = target.texture().size();
        let size_in_pixels = [size.width, size.height];
        let scale = raw.viewport().native_pixels_per_point.unwrap_or(1.) * self.ctx.zoom_factor();
        raw.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(size.width as f32, size.height as f32) / scale,
        ));
        let mut cmd = UiCommand::None;
        let theme = self.theme;
        let mut output = self.ctx.run_pass(raw, |ctx| {
            let scale = UiTheme::scale_for(ctx.content_rect(), session.settings.ui_size);
            theme.apply_to_ctx(ctx, scale);
            if self.replaces_hud() {
                screens::paint_version(ctx, &theme, session, scale);
            } else {
                cmd = screens::draw_screen(ctx, &theme, session, device, scale);
            }
            extra(ctx, session);
        });
        self.last_command = cmd;

        let desc = egui_wgpu::ScreenDescriptor {
            size_in_pixels,
            pixels_per_point: output.pixels_per_point,
        };
        let jobs = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        for (id, image) in &output.textures_delta.set {
            for delta in image {
                self.paint
                    .update_texture(&gpu.device, &gpu.queue, *id, delta);
            }
        }
        let buffers = self
            .paint
            .update_buffers(&gpu.device, &gpu.queue, &mut enc, &jobs, &desc);
        {
            let pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[attachment(target, None, LoadOp::Load)],
                ..Default::default()
            });
            self.paint.render(&mut pass.forget_lifetime(), &jobs, &desc);
        }
        gpu.queue.submit(buffers.into_iter().chain([enc.finish()]));
        for id in &output.textures_delta.free {
            self.paint.free_texture(id);
        }
        output.textures_delta.clear();
        output.platform_output
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires a WebGPU adapter"]
fn a_fullscreen_resize_cannot_clip_outside_the_acquired_frame() {
    let gpu = pollster::block_on(Gpu::new(&wgpu::Instance::default(), None));
    let format = TextureFormat::Rgba8UnormSrgb;
    let mut ui = UiOverlay::new_headless(&gpu, format);
    let mut session = GameSession::new_sync(Default::default(), false).unwrap();
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("resize"),
        size: wgpu::Extent3d {
            width: 960,
            height: 540,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let target = texture.create_view(&Default::default());
    for (window, scale) in [([1920, 1080], 1.), ([640, 360], 1.5)] {
        let scope = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut painted = egui::Vec2::ZERO;
        ui.draw_headless_with(
            &gpu,
            &target,
            window,
            scale,
            &mut session,
            InputDevice::KeyboardMouse,
            vec![],
            |ctx, _| {
                let rect = ctx.content_rect();
                painted = rect.size() * ctx.pixels_per_point();
                ctx.debug_painter()
                    .rect_filled(rect, 0., egui::Color32::WHITE);
            },
        );
        if let Some(error) = pollster::block_on(scope.pop()) {
            panic!("{error}");
        }
        assert_eq!(painted, egui::vec2(960., 540.));
    }
}

#[test]
fn non_text_widget_focus_does_not_swallow_game_controls() {
    let ctx = egui::Context::default();
    let mut output = ctx.run_pass(egui::RawInput::default(), |ctx| {
        egui::Area::new(egui::Id::unique("focus")).show(ctx, |ui| {
            ui.button("Resume").request_focus();
            assert!(!captures_keyboard(ctx));
            ui.text_edit_singleline(&mut String::new()).request_focus();
            assert!(captures_keyboard(ctx));
        });
    });
    output.textures_delta.clear();
}
