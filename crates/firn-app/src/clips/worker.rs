//! The renderer only queues a couple of GPU images. A slow disk or encoder
//! stops the replay clock rather than skipping a frame or growing the queue.
use super::{Cues, Encoder, FPS, file::Movie};
use crate::render::Gpu;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, SyncSender},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use wgpu::Texture;

#[derive(Default)]
struct Progress {
    stop: AtomicBool,
    read: AtomicUsize,
    encoded: AtomicUsize,
}

pub(super) struct Worker {
    progress: Arc<Progress>,
    tx: SyncSender<(Texture, Cues)>,
    writer: Option<JoinHandle<Result<Movie, String>>>,
    last: (usize, Instant),
}

impl Worker {
    pub fn new(gpu: &Gpu, size: [u32; 2], count: usize, folder: PathBuf) -> Result<Self, String> {
        let gpu = gpu.clone();
        let progress = Arc::new(Progress::default());
        let state = progress.clone();
        let (tx, rx) = mpsc::sync_channel::<(Texture, Cues)>(1);
        let writer = std::thread::Builder::new()
            .name("clip".into())
            .spawn(move || {
                let movie = Movie::new(&folder)?;
                let mut video = Encoder::new(&movie.path, size[0], size[1], FPS)?;
                #[cfg(any(windows, target_os = "macos"))]
                let mut synth =
                    crate::audio::Synth::new(crate::audio::DEFAULT_SAMPLE_RATE, Default::default());
                let stop = || state.stop.load(Ordering::Relaxed);
                for i in 0..count {
                    let (image, _cues) = rx.recv().map_err(|_| "Clip cancelled")?;
                    if stop() {
                        return Err("Clip cancelled".into());
                    }
                    let mut pixels =
                        crate::capture::try_read_pixels(&gpu, &image, image.size(), stop)?;
                    // A supersampled frame can still be in flight at Cancel.
                    if stop() {
                        return Err("Clip cancelled".into());
                    }
                    state.read.store(i + 1, Ordering::Relaxed);
                    crate::photos::rgba(&image, &mut pixels);
                    #[cfg(any(windows, target_os = "macos"))]
                    video.push(&pixels, &_cues.render(&mut synth, i, count))?;
                    #[cfg(not(any(windows, target_os = "macos")))]
                    video.push(&pixels)?;
                    state.encoded.store(i + 1, Ordering::Relaxed);
                }
                if stop() {
                    return Err("Clip cancelled".into());
                }
                video.finish()?;
                Ok(movie)
            })
            .map_err(|_| "Couldn’t start the clip writer")?;
        Ok(Self {
            progress,
            tx,
            writer: Some(writer),
            last: (0, Instant::now()),
        })
    }

    pub fn ready(&self, sent: usize) -> bool {
        // Overlap rendering with encoding, but keep at most one expensive
        // GPU frame ahead of the controls on a slow card.
        self.progress.read.load(Ordering::Relaxed) == sent
    }

    pub fn push(&self, image: Texture, cues: Cues) -> Result<(), String> {
        self.tx
            .try_send((image, cues))
            .map_err(|_| "Couldn’t send a frame to the encoder".into())
    }

    pub fn poll(&mut self, sent: usize, total: usize) -> Option<Result<Movie, String>> {
        if self.writer.as_ref()?.is_finished() {
            return Some(
                self.writer
                    .take()?
                    .join()
                    .unwrap_or_else(|_| Err("Video encoder stopped".into())),
            );
        }
        let n = self.progress.encoded.load(Ordering::Relaxed);
        if n != self.last.0 || (n == sent && sent < total) {
            self.last = (n, Instant::now());
        } else if self.last.1.elapsed() > Duration::from_secs(20) {
            return Some(Err("Video encoder timed out".into()));
        }
        None
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        // Closing the sender unblocks recv. The worker only returns a staged
        // file, so even a late completion after Cancel cannot publish a clip.
        self.progress.stop.store(true, Ordering::Relaxed);
    }
}
