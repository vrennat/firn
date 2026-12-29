//! Feedback pictures and the offscreen shell exercise that saves one.
use crate::{
    controls::{InputDevice, MenuActions},
    game::GameSession,
    logbook::Logbook,
    render::{Gpu, Renderer},
};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Instant,
};

pub struct Pictures {
    jobs: Option<mpsc::SyncSender<(u64, PathBuf, Gpu, wgpu::Texture)>>,
    pub failures: mpsc::Receiver<u64>,
    closing: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Pictures {
    pub fn start() -> Self {
        let (jobs, queue) = mpsc::sync_channel::<(u64, PathBuf, Gpu, wgpu::Texture)>(2);
        let (failed, failures) = mpsc::channel();
        let closing = Arc::new(AtomicBool::new(false));
        let stop = closing.clone();
        let thread = std::thread::spawn(move || {
            for (ms, path, gpu, tex) in queue {
                if picture(&path, &gpu, &tex, &stop).is_err() {
                    let _ = failed.send(ms);
                }
            }
        });
        Self {
            jobs: Some(jobs),
            failures,
            closing,
            thread: Some(thread),
        }
    }

    pub fn send(&self, ms: u64, path: PathBuf, gpu: Gpu, texture: wgpu::Texture) -> bool {
        self.jobs
            .as_ref()
            .is_some_and(|tx| tx.try_send((ms, path, gpu, texture)).is_ok())
    }

    pub fn finish(&mut self) -> bool {
        self.closing.store(true, Ordering::Relaxed);
        self.jobs.take();
        self.thread
            .take()
            .is_none_or(|worker| worker.join().is_ok())
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::Relaxed);
    }
}

fn picture(
    path: &Path,
    gpu: &Gpu,
    tex: &wgpu::Texture,
    closing: &AtomicBool,
) -> Result<(), String> {
    let mut rgba =
        crate::capture::try_read_pixels(gpu, tex, tex.size(), || closing.load(Ordering::Relaxed))?;
    if tex.format().remove_srgb_suffix() == wgpu::TextureFormat::Bgra8Unorm {
        for px in rgba.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
    }
    let temp = path.with_extension("part");
    let file = File::create_new(&temp).map_err(|e| e.to_string())?;
    let result = crate::capture::encode_png(file, tex.size(), &rgba, png::Compression::Fast)
        .and_then(|()| fs::rename(&temp, path).map_err(|e| e.to_string()));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

pub struct Scenario {
    book: Logbook,
    runs: crate::runlog::RunLog,
    previous: Instant,
}

impl Scenario {
    pub fn new(
        out: &Path,
        game: &GameSession,
        [w, h]: [u32; 2],
        gpu: &Gpu,
        renderer: &mut Renderer,
    ) -> Self {
        let root = out.join("logbook");
        let header = crate::logbook::graphics(&gpu.adapter)
            + &format!("offscreen=true window={w}x{h} refresh_hz=120");
        renderer.timer = crate::timing::Timer::new(&gpu.device);
        Self {
            book: Logbook::open(root.clone(), game, header),
            runs: crate::runlog::RunLog::new(root.join("runs")),
            previous: Instant::now(),
        }
    }
    pub fn frame(
        &mut self,
        start: Instant,
        gpu: &Gpu,
        target: &wgpu::TextureView,
        size: [u32; 2],
        game: &mut GameSession,
        renderer: &mut Renderer,
    ) {
        let sim = start.elapsed().as_secs_f32() * 1e3;
        let view = game.view();
        renderer.draw(gpu, target, size, &mut game.ride, &game.last_snapshot, view);
        let cpu = start.elapsed().as_secs_f64();
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("scenario frame");
        let frame = self.previous.elapsed().as_secs_f64();
        self.previous = Instant::now();
        let gpu_ms = renderer
            .timer
            .as_ref()
            .and_then(|t| t.span_ms())
            .unwrap_or_default();
        game.pacing = Some(crate::pace::Report {
            goal: crate::pace::Goal {
                refresh: 1. / 120.,
                sync: false,
                limit: crate::settings::FrameRate::Unlimited,
            },
            frame,
            work: [cpu, f64::from(gpu_ms) * 1e-3],
            waited: 0.,
            room: 1. / 120.,
            size: renderer.cfg.scale,
            held_by: None,
        });
        game.fps = frame.recip() as f32;
        self.runs.frame(game, |bone| renderer.part(bone));
        self.book.after_frame(game, false, renderer, sim);
    }
    pub fn feedback(
        mut self,
        out: &Path,
        gpu: &Gpu,
        target: &wgpu::TextureView,
        texture: &wgpu::Texture,
        size: [u32; 2],
        scale: f32,
        game: &mut GameSession,
        renderer: &mut Renderer,
        ui: &mut crate::ui::UiOverlay,
    ) -> Result<(), String> {
        self.runs.flush();
        self.book.begin_note(game, size, None);
        let theme = ui.theme;
        for (i, event) in [
            egui::Event::Text("f".into()),
            // Check the empty placeholder at its settled size before typing.
            egui::Event::PointerGone,
            egui::Event::Text("Snow lip felt catchy — élan".into()),
            // Capture the settled field after input, including the new caret position.
            egui::Event::PointerGone,
            egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            },
        ]
        .into_iter()
        .enumerate()
        {
            if i == 0 {
                // Preserve the clean texture on the queue before drawing the box.
                let clean = crate::render::texture(
                    &gpu.device,
                    "moment",
                    size[0],
                    size[1],
                    1,
                    texture.format(),
                    1,
                    wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
                );
                let mut enc = gpu.device.create_command_encoder(&Default::default());
                enc.copy_texture_to_texture(
                    texture.as_image_copy(),
                    clean.as_image_copy(),
                    texture.size(),
                );
                gpu.queue.submit([enc.finish()]);
                self.book.note.as_mut().unwrap().picture = Some((gpu.clone(), clean));
            }
            let view = game.view();
            renderer.draw(gpu, target, size, &mut game.ride, &game.last_snapshot, view);
            ui.draw_headless_with(
                gpu,
                target,
                size,
                scale,
                game,
                InputDevice::KeyboardMouse,
                vec![event],
                |ctx, g| {
                    self.book.show(
                        ctx,
                        &theme,
                        g,
                        InputDevice::KeyboardMouse,
                        MenuActions::default(),
                        None,
                    );
                },
            );
            if i == 1 || i == 3 {
                let file = if i == 1 {
                    "05a-feedback-hint.png"
                } else {
                    "05a-feedback-box.png"
                };
                let rgba = crate::capture::read_pixels(gpu, texture, texture.size());
                crate::capture::save(&out.join(file), texture.size(), &rgba)?;
            }
        }
        self.book.shutdown();
        if game.note_open {
            return Err("Enter did not close feedback".into());
        }
        Ok(())
    }
}
