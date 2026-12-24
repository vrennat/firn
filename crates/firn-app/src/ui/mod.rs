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
    ctx: egui::Context,
    paint: egui_wgpu::Renderer,
    winit_state: Option<egui_winit::State>,
    last_command: UiCommand,
    #[cfg(not(target_arch = "wasm32"))]
    headless_time: f64,
}

fn captures_keyboard(ctx: &egui::Context) -> bool {
    ctx.text_edit_focused()
}

impl UiOverlay {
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
            ctx,
            paint,
            winit_state: Some(winit_state),
            last_command: UiCommand::None,
            #[cfg(not(target_arch = "wasm32"))]
            headless_time: 1.0,
        }
    }

    /// Creates a headless UI overlay for offscreen captures (no OS window needed).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new_headless(gpu: &Gpu, format: TextureFormat) -> Self {
        let ctx = egui::Context::default();
        let paint = egui_wgpu::Renderer::new(&gpu.device, format, Default::default());
        Self {
            theme: UiTheme::load_embedded(),
            ctx,
            paint,
            winit_state: None,
            last_command: UiCommand::None,
            headless_time: 1.0,
        }
    }

    /// Forwards a winit event to egui. Returns `true` if egui consumed it.
    pub fn on_window_event(&mut self, window: &Window, event: &winit::event::WindowEvent) -> bool {
        self.winit_state
            .as_mut()
            .is_some_and(|s| s.on_window_event(window, event).consumed)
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
        extra: impl FnMut(&egui::Context, &mut GameSession),
    ) -> UiCommand {
        let mut raw = self
            .winit_state
            .as_mut()
            .expect("windowed overlay")
            .take_egui_input(window);
        // The shell already handled navigation. Do not also activate or edit
        // the last clicked egui button or slider with the same keystroke.
        if !self.wants_keyboard_input() {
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
        let size = window.inner_size();
        let platform_output = self.run_and_paint(
            gpu,
            target,
            [size.width.max(1), size.height.max(1)],
            raw,
            session,
            device,
            extra,
        );
        if let Some(state) = &mut self.winit_state {
            state.handle_platform_output(window, platform_output);
        }
        std::mem::replace(&mut self.last_command, UiCommand::None)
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
        let logical_w = size[0] as f32 / pixels_per_point;
        let logical_h = size[1] as f32 / pixels_per_point;
        let make_raw = |time: f64| {
            let mut raw = egui::RawInput {
                time: Some(time),
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(logical_w, logical_h),
                )),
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
        // Layout warm-up pass so newly opened Areas / ScrollAreas compute exact bounds.
        // Always flush `textures_delta` so the font atlas stays synchronized with `self.paint`.
        self.headless_time += 0.25;
        let mut warmup = self.ctx.run_pass(make_raw(self.headless_time), |ctx| {
            let scale = UiTheme::scale_for(ctx.content_rect(), session.settings.ui_size);
            theme.apply_to_ctx(ctx, scale);
            let _ = screens::draw_screen(ctx, &theme, session, device, scale);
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
            size,
            make_raw(self.headless_time),
            session,
            device,
            |_, _| {},
        );
        self.last_command = UiCommand::None;
    }

    fn run_and_paint(
        &mut self,
        gpu: &Gpu,
        target: &TextureView,
        size_in_pixels: [u32; 2],
        raw: egui::RawInput,
        session: &mut GameSession,
        device: InputDevice,
        mut extra: impl FnMut(&egui::Context, &mut GameSession),
    ) -> egui::PlatformOutput {
        let mut cmd = UiCommand::None;
        let theme = self.theme;
        let mut output = self.ctx.run_pass(raw, |ctx| {
            let scale = UiTheme::scale_for(ctx.content_rect(), session.settings.ui_size);
            theme.apply_to_ctx(ctx, scale);
            cmd = screens::draw_screen(ctx, &theme, session, device, scale);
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
