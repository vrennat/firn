use super::{Gpu, Texture, rgba};
use std::{
    fs::{self, File},
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{SystemTime, UNIX_EPOCH},
};

pub(super) struct Job {
    writer: Option<JoinHandle<Result<String, String>>>,
    closing: Arc<AtomicBool>,
}

impl Job {
    pub fn start(gpu: &Gpu, image: Texture) -> Result<Self, String> {
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or("Pictures folder unavailable")?;
        Self::start_in(gpu, image, home.join("Pictures").join("Firn"))
    }

    pub(super) fn start_in(gpu: &Gpu, image: Texture, folder: PathBuf) -> Result<Self, String> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let gpu = gpu.clone();
        let closing = Arc::new(AtomicBool::new(false));
        let stop = closing.clone();
        let writer = std::thread::Builder::new()
            .name("photo".into())
            .spawn(move || {
                // Present services map requests. Poll the device ourselves at shutdown.
                let mut pixels =
                    crate::capture::try_read_pixels(&gpu, &image, image.size(), || {
                        stop.load(Ordering::Relaxed)
                    })?;
                rgba(&image, &mut pixels);
                let name = write(&folder, stamp, image.size(), &pixels)?;
                Ok(format!("Saved to Pictures/Firn/{name}"))
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            writer: Some(writer),
            closing,
        })
    }

    pub fn finished(&mut self) -> Option<Result<String, String>> {
        if !self.writer.as_ref()?.is_finished() {
            return None;
        }
        Some(
            self.writer
                .take()?
                .join()
                .unwrap_or_else(|_| Err("Could not finish writing".into())),
        )
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if let Some(writer) = self.writer.take() {
            self.closing.store(true, Ordering::Relaxed);
            let _ = writer.join();
        }
    }
}

fn write(
    folder: &Path,
    stamp: u128,
    size: wgpu::Extent3d,
    pixels: &[u8],
) -> Result<String, String> {
    fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    // Reserve the final name atomically. Even a second instance taking a
    // picture in the same millisecond must never replace a previous photo.
    for n in 0u32.. {
        let name = if n == 0 {
            format!("Firn-{stamp}.png")
        } else {
            format!("Firn-{stamp}-{n}.png")
        };
        let path = folder.join(&name);
        let file = match File::create_new(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        };
        if let Err(error) = crate::capture::encode_png(file, size, pixels, png::Compression::Fast) {
            let _ = fs::remove_file(path);
            return Err(error);
        }
        return Ok(name);
    }
    Err("No free filename".into())
}

#[test]
fn concurrent_shots_with_the_same_timestamp_preserve_every_file() {
    let dir = std::env::temp_dir().join(format!("firn-photos-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let first = dir.join("Firn-123.png");
    fs::write(&first, b"previous shot").unwrap();
    let size = wgpu::Extent3d {
        width: 1,
        height: 1,
        depth_or_array_layers: 1,
    };
    std::thread::scope(|scope| {
        let jobs = [11, 29].map(|red| {
            let dir = &dir;
            scope.spawn(move || write(dir, 123, size, &[red, 0, 0, 255]).unwrap())
        });
        let [a, b] = jobs.map(|job| job.join().unwrap());
        assert_ne!(a, b);
        for (name, red) in [(a, 11), (b, 29)] {
            let png = std::io::BufReader::new(File::open(dir.join(&name)).unwrap());
            let mut decoder = png::Decoder::new(png).read_info().unwrap();
            let mut pixel = [0; 4];
            decoder.next_frame(&mut pixel).unwrap();
            assert_eq!(pixel, [red, 0, 0, 255]);
        }
    });
    assert_eq!(fs::read(&first).unwrap(), b"previous shot");
    assert!(write(&first, 123, size, &[0; 4]).is_err());
    assert!(write(&dir, 456, size, &[]).is_err());
    assert!(!dir.join("Firn-456.png").exists());
    fs::remove_dir_all(&dir).unwrap();
}
