use crate::{
    camera::Camera,
    controls::Controls,
    render::{Gpu, Renderer},
    ride::Ride,
};
use firn_sim::test_hill::Lane;
use std::{cell::RefCell, rc::Rc, sync::Arc};
use wgpu::CurrentSurfaceTexture as Frame;
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};

pub fn now() -> f64 {
    #[cfg(not(target_arch = "wasm32"))]
    {
        static BASE: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        BASE.get_or_init(std::time::Instant::now)
            .elapsed()
            .as_secs_f64()
    }
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window().unwrap().performance().unwrap().now() * 0.001
    }
}

#[derive(Default)]
struct Budget {
    late: u8,
    steady: u16,
}
impl Budget {
    fn adapt(&mut self, dt: f64, c: &mut crate::settings::Settings) {
        if !c.dynamic || c.era {
            return;
        }
        if dt > 0.0185 {
            self.steady = 0;
            self.late += 1;
            if self.late >= 4 {
                c.scale = (c.scale * 0.85).max(c.scale.min(0.5625));
                c.particles = (c.particles * 0.68).max(0.25);
                self.late = 0;
            }
        } else {
            self.late = self.late.saturating_sub(1);
            self.steady += 1;
            if self.steady >= 150 {
                c.scale = (c.scale + 0.03125).min(1.);
                c.particles = (c.particles + 0.0625).min(1.);
                self.steady = 0;
            }
        }
    }
}
struct Game {
    audio: Option<crate::audio::AudioEngine>,
    #[cfg(not(target_arch = "wasm32"))]
    panel: Option<crate::panel::Panel>,
    #[cfg(not(target_arch = "wasm32"))]
    tuning: bool,
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    cfg: wgpu::SurfaceConfiguration,
    gpu: Gpu,
    renderer: Renderer,
    ride: Ride,
    camera: Camera,
    input: Controls,
    previous: f64,
    start: f64,
    reload: [crate::settings::Reload; 2],
    check: f64,
    budget: Budget,
}
impl Game {
    async fn new(window: Arc<Window>, drop: Option<usize>) -> Self {
        let instance = wgpu::Instance::default();
        let surface = instance.create_surface(window.clone()).unwrap();
        let gpu = Gpu::new(&instance, Some(&surface)).await;
        let size = window.inner_size();
        let mut cfg = surface
            .get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1))
            .unwrap();
        if let Some(fmt) = surface
            .get_capabilities(&gpu.adapter)
            .formats
            .into_iter()
            .find(|f| f.is_srgb())
        {
            cfg.format = fmt;
        }
        surface.configure(&gpu.device, &cfg);
        let renderer = Renderer::new(&gpu, cfg.format);
        let ride = match drop {
            Some(i) => Ride::mountain(i, None).expect("embedded mountain"),
            None => Ride::new(Lane::Groomed),
        };
        window.request_redraw();
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            panel: None,
            #[cfg(not(target_arch = "wasm32"))]
            tuning: false,
            window,
            surface,
            cfg,
            gpu,
            renderer,
            ride,
            audio: None,
            camera: Camera::default(),
            input: Controls::new(),
            previous: now(),
            start: now(),
            reload: Default::default(),
            check: 0.,
            budget: Budget::default(),
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn toggle_panel(&mut self) {
        self.tuning = !self.tuning;
        if self.tuning {
            self.renderer.timer = crate::timing::Timer::new(&self.gpu.device);
            self.panel.get_or_insert_with(|| {
                crate::panel::Panel::new(&self.gpu, &self.window, self.cfg.format)
            });
        } else {
            self.renderer.timer = None;
        }
    }
    fn unlock(&mut self) {
        if self.audio.is_none() {
            let mut engine = crate::audio::AudioEngine::new(
                crate::audio::AudioConfig::from_ron(crate::audio::config::DEFAULT_AUDIO_RON)
                    .unwrap_or_default(),
            );
            engine.unlock();
            self.audio = Some(engine);
        }
    }
    fn resize(&mut self) {
        let size = self.window.inner_size();
        self.cfg.width = size.width.max(1);
        self.cfg.height = size.height.max(1);
        self.surface.configure(&self.gpu.device, &self.cfg);
    }
    fn draw(&mut self) {
        self.window.request_redraw();
        let frame = match self.surface.get_current_texture() {
            Frame::Success(f) | Frame::Suboptimal(f) => f,
            Frame::Lost | Frame::Outdated => {
                self.resize();
                return;
            }
            _ => return,
        };
        let time = now();
        if time >= self.check {
            self.check = time + 1.;
            self.reload[0].update("render.ron", &mut self.renderer.cfg);
            self.reload[1].update("camera.ron", &mut self.camera.cfg);
        }
        let dt = time - self.previous;
        self.budget.adapt(dt, &mut self.renderer.cfg);
        self.previous = time;
        let (input, look) = self.input.sample();
        if input != Default::default() || look != glam::DVec2::ZERO {
            self.unlock();
        }
        let dt = if self.audio.as_ref().is_some_and(|a| a.is_paused()) {
            0.
        } else {
            dt
        };
        let s = self.ride.advance(
            dt,
            if self.camera.mode == crate::camera::Mode::Scout {
                Default::default()
            } else {
                input
            },
        );
        let view = self.camera.update(&s, &*self.ride.hill, dt, input, look);
        if let Some(engine) = &mut self.audio {
            let mut trees = 0;
            self.ride.hill.obstacles(s.com.x, s.com.z, 18., &mut |o| {
                trees += i32::from(o.kind == firn_sim::terrain::ObstacleKind::Tree)
            });
            let env = crate::audio::Ambience {
                wind_speed: self.renderer.cfg.wind,
                murk: self.renderer.cfg.storm,
                altitude: ((s.com.y as f32 - 1640.) / 1280.).clamp(0., 1.),
                trees_nearby: (trees as f32 / 24.).min(1.),
            };
            let forward = s.upper.forward();
            let yaw = (forward.x * view.direction.z - forward.z * view.direction.x)
                .atan2(forward.x * view.direction.x + forward.z * view.direction.z);
            engine.update(&s, env, yaw as f32);
        }
        let target = frame.texture.create_view(&Default::default());
        self.renderer.draw(
            &self.gpu,
            &target,
            [self.cfg.width, self.cfg.height],
            &mut self.ride,
            &s,
            view,
        );
        #[cfg(not(target_arch = "wasm32"))]
        if self.tuning
            && let Some(panel) = &mut self.panel
        {
            panel.draw(
                &self.gpu,
                &self.window,
                &target,
                &mut self.renderer,
                &mut self.camera.cfg,
                &s,
                view,
                dt,
            );
        }
        self.window.pre_present_notify();
        self.gpu.queue.present(frame);
    }
}
struct App {
    drop: Option<usize>,
    game: Rc<RefCell<Option<Game>>>,
    smoke: Option<f64>,
    started: bool,
}
impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.started {
            return;
        }
        self.started = true;
        let attrs = Window::default_attributes()
            .with_title("Firn")
            .with_inner_size(winit::dpi::LogicalSize::new(1100, 700));
        #[cfg(target_arch = "wasm32")]
        let attrs = {
            use wasm_bindgen::JsCast;
            use winit::platform::web::WindowAttributesExtWebSys;
            let canvas = web_sys::window()
                .unwrap()
                .document()
                .unwrap()
                .query_selector("canvas")
                .unwrap()
                .map(|e| e.dyn_into().unwrap());
            attrs.with_append(canvas.is_none()).with_canvas(canvas)
        };
        let window = Arc::new(el.create_window(attrs).unwrap());
        let slot = self.game.clone();
        #[cfg(not(target_arch = "wasm32"))]
        let smoke = self.smoke.is_some();
        let drop = self.drop;
        let init = async move {
            let game = Game::new(window, drop).await;
            #[cfg(not(target_arch = "wasm32"))]
            let game = {
                let mut game = game;
                if smoke {
                    game.toggle_panel();
                }
                game
            };
            *slot.borrow_mut() = Some(game);
        };
        #[cfg(not(target_arch = "wasm32"))]
        pollster::block_on(init);
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(init);
    }
    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        if matches!(event, WindowEvent::CloseRequested) {
            el.exit();
            return;
        }
        let mut guard = self.game.borrow_mut();
        let Some(g) = guard.as_mut() else { return };
        if matches!(
            &event,
            WindowEvent::MouseInput {
                state: winit::event::ElementState::Pressed,
                ..
            } | WindowEvent::Touch(_)
        ) || matches!(&event, WindowEvent::KeyboardInput{event,..} if event.state.is_pressed())
        {
            g.unlock();
        }
        #[cfg(not(target_arch = "wasm32"))]
        if let WindowEvent::KeyboardInput { event, .. } = &event
            && event.physical_key == PhysicalKey::Code(KeyCode::F1)
            && event.state.is_pressed()
            && !event.repeat
        {
            g.toggle_panel();
            return;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if g.tuning
            && let Some(panel) = &mut g.panel
            && panel.event(&g.window, &event)
            && matches!(&event,WindowEvent::KeyboardInput{event,..} if event.state.is_pressed())
        {
            return;
        }
        match event {
            WindowEvent::RedrawRequested => {
                g.draw();
                if self.smoke.is_some_and(|s| now() - g.start >= s) {
                    el.exit();
                }
            }
            WindowEvent::Resized(_) => g.resize(),
            WindowEvent::Focused(false) => g.input.keys.clear(),
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(key) = event.physical_key {
                    if event.state.is_pressed() {
                        if g.input.keys.insert(key) {
                            match key {
                                KeyCode::KeyP => {
                                    let a = g.audio.as_mut().unwrap();
                                    a.set_paused(!a.is_paused());
                                }
                                KeyCode::Minus | KeyCode::Equal => {
                                    let a = g.audio.as_mut().unwrap();
                                    a.set_master_volume(
                                        (a.volumes().master
                                            + if key == KeyCode::Minus { -0.1 } else { 0.1 })
                                        .clamp(0., 1.),
                                    );
                                }
                                KeyCode::Escape => el.exit(),
                                KeyCode::KeyC => g.camera.cycle(),
                                _ => {}
                            }
                        }
                    } else {
                        g.input.keys.remove(&key);
                    }
                }
            }
            _ => {}
        }
    }
}
pub fn run(smoke: Option<f64>, drop: Option<usize>) -> Result<(), String> {
    let el = EventLoop::new().map_err(|e| e.to_string())?;
    let app = App {
        drop,
        game: Default::default(),
        smoke,
        started: false,
    };
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut app = app;
        el.run_app(&mut app).map_err(|e| e.to_string())
    }
    #[cfg(target_arch = "wasm32")]
    {
        use winit::platform::web::EventLoopExtWebSys;
        el.spawn_app(app);
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quality_is_quick_to_shed_and_slow_to_return() {
        let mut c = crate::settings::Settings::default();
        let mut b = Budget::default();
        for _ in 0..4 {
            b.adapt(0.023, &mut c);
        }
        assert!(c.scale < 0.9 && c.particles < 0.8);
        let low = c;
        for _ in 0..149 {
            b.adapt(0.016, &mut c);
        }
        assert_eq!(c.particles, low.particles);
        assert_eq!(c.scale, low.scale);
        b.adapt(0.016, &mut c);
        assert!(
            c.particles > low.particles && c.particles < 1. && c.scale > low.scale && c.scale < 1.
        );
    }
}
