//! Render a highlight or an entire replay at a fixed movie clock.
//! The display can wait for the encoder. The file never samples the desktop,
//! the overlay, microphone, or audio mix.
mod file;
#[cfg(any(windows, target_os = "macos"))]
mod foley;
#[cfg(any(windows, target_os = "macos"))]
use foley::Cues;
#[cfg(target_os = "macos")]
mod macos;
pub(crate) mod smoke;
mod worker;
#[cfg(target_os = "macos")]
use macos::Encoder;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows::Encoder;
#[cfg(not(any(windows, target_os = "macos")))]
mod ffmpeg;
#[cfg(not(any(windows, target_os = "macos")))]
use ffmpeg::{Cues, Encoder};

use crate::{
    game::{
        GameSession, Screen,
        movie::Bookmark,
        playback::{ClipState, HIGHLIGHT_SECONDS},
    },
    render::{Export, Gpu, Renderer, texture},
};
use std::path::PathBuf;
use wgpu::{Texture, TextureFormat, TextureUsages, TextureView, util::TextureBlitter};
use worker::Worker;

pub(crate) const FPS: u32 = 60;

fn movie_size([width, height]: [u32; 2]) -> [u32; 2] {
    // Fit within a 1080p frame. Keep the camera's aspect, including portraits.
    let scale = (1920. / f64::from(width.max(1))).min(1080. / f64::from(height.max(1)));
    [width, height].map(|axis| ((f64::from(axis) * scale * 0.5).round() as u32 * 2).max(2))
}

struct Job {
    before: Bookmark,
    folder: PathBuf,
    worker: Worker,
    size: [u32; 2],
    format: TextureFormat,
    blit: TextureBlitter,
    export: Option<Export>,
    image: Option<Texture>,
    count: usize,
    sent: usize,
    pending: Option<Cues>,
}

#[derive(Default)]
pub(crate) struct Clips {
    job: Option<Job>,
    latest: Option<PathBuf>,
}

impl Clips {
    fn start(
        &mut self,
        gpu: &Gpu,
        session: &mut GameSession,
        format: TextureFormat,
        size: [u32; 2],
        folder: PathBuf,
        seconds: u32,
    ) -> Result<(), String> {
        if !matches!(
            format.remove_srgb_suffix(),
            TextureFormat::Bgra8Unorm | TextureFormat::Rgba8Unorm
        ) {
            return Err("Clips need a standard color display".into());
        }
        let (start, count) = session
            .replay_player
            .as_ref()
            .and_then(|player| {
                if session.playback.clip == ClipState::RequestedFull {
                    player.full_movie_range(FPS)
                } else {
                    player.movie_range(FPS, seconds)
                }
            })
            .ok_or("Record a little more of this run first")?;
        let worker = Worker::new(gpu, size, count, folder.clone())?;
        let before = Bookmark::start(session, start).ok_or("Replay ended")?;
        self.job = Some(Job {
            before,
            folder,
            worker,
            size,
            format,
            blit: TextureBlitter::new(&gpu.device, format),
            export: None,
            image: None,
            count,
            sent: 0,
            pending: Some(Cues::at(session)),
        });
        session.playback.clip = ClipState::Saving(0.);
        Ok(())
    }

    fn finish(&mut self, session: &mut GameSession, result: ClipState) {
        if let Some(job) = self.job.take() {
            job.before.restore(session);
        }
        session.playback.clip = result;
        session.playback.wake();
    }

    pub fn advance(
        &mut self,
        gpu: &Gpu,
        session: &mut GameSession,
        format: TextureFormat,
        window: [u32; 2],
    ) {
        if session.screen != Screen::Replay {
            self.job = None;
            session.playback.clip = ClipState::Idle;
            session.playback.show_clip = false;
            return;
        }
        if std::mem::take(&mut session.playback.show_clip)
            && let Some(path) = &self.latest
            && matches!(session.playback.clip, ClipState::Saved(_))
            && file::reveal(path).is_err()
        {
            session.playback.clip =
                ClipState::Failed("Saved in Pictures/Firn. Couldn’t show the file.".into());
        }
        match session.playback.clip {
            ClipState::Cancel => self.finish(session, ClipState::Idle),
            ClipState::Requested | ClipState::RequestedFull => {
                let started = file::gallery().and_then(|folder| {
                    self.start(
                        gpu,
                        session,
                        format,
                        movie_size(window),
                        folder,
                        HIGHLIGHT_SECONDS,
                    )
                });
                if let Err(message) = started {
                    self.finish(session, ClipState::Failed(message));
                }
            }
            ClipState::Saving(_) => {
                let Some(job) = &mut self.job else {
                    return self.finish(session, ClipState::Failed("Clip interrupted".into()));
                };
                if format != job.format {
                    return self
                        .finish(session, ClipState::Failed("Display format changed".into()));
                }
                if let Some(result) = job.worker.poll(job.sent, job.count) {
                    let result = match result.and_then(file::Movie::publish) {
                        Ok(name) => {
                            self.latest = Some(job.folder.join(&name));
                            ClipState::Saved(format!("Saved to Pictures/Firn/{name}"))
                        }
                        Err(message) => ClipState::Failed(message),
                    };
                    self.finish(session, result);
                    return;
                }
                session.playback.clip =
                    ClipState::Saving((job.sent as f32 / job.count as f32).min(0.99));
                if job.pending.is_none() && job.sent < job.count && job.worker.ready(job.sent) {
                    session.step_movie(1. / f64::from(FPS));
                    job.pending = Some(Cues::at(session));
                }
            }
            _ => {}
        }
    }

    /// Draw once per movie tick. Encoding can overlap the next exposure.
    pub fn draw(
        &mut self,
        gpu: &Gpu,
        renderer: &mut Renderer,
        target: &TextureView,
        window: [u32; 2],
        scene: impl FnOnce(&mut Renderer, &TextureView, [u32; 2]),
    ) {
        let Some(job) = &mut self.job else {
            return scene(renderer, target, window);
        };
        if let Some(cues) = job.pending.take() {
            let image = texture(
                &gpu.device,
                "Replay clip",
                job.size[0],
                job.size[1],
                1,
                job.format,
                1,
                TextureUsages::RENDER_ATTACHMENT
                    | TextureUsages::COPY_SRC
                    | TextureUsages::TEXTURE_BINDING,
            );
            let view = image.create_view(&Default::default());
            let export = job.export.get_or_insert_with(|| {
                // The first movie frame is a cut, even if it happens to
                // fall within one tick of the paused replay.
                renderer.camera_cut();
                Export::movie(gpu, renderer, job.format, job.size, window)
            });
            export.render(gpu, renderer, &view, scene);
            // A disconnected writer reports its specific error through poll.
            if job.worker.push(image.clone(), cues).is_ok() {
                job.sent += 1;
            }
            job.image = Some(image);
        }
        if let Some(image) = &job.image {
            let mut cmd = gpu.device.create_command_encoder(&Default::default());
            job.blit.copy(
                &gpu.device,
                &mut cmd,
                &image.create_view(&Default::default()),
                target,
            );
            gpu.queue.submit([cmd.finish()]);
        }
    }
}

#[cfg(test)]
mod tests;
