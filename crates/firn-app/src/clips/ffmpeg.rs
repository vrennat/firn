//! Native Unix builds without a platform video encoder. Feed only our own
//! raw frames to the system FFmpeg, never a player-supplied media file.
use std::{
    io::Write,
    path::Path,
    process::{Child, Command, Stdio},
};

// This fallback accepts only video on stdin.
pub(super) struct Cues;
impl Cues {
    pub fn at(_: &crate::game::GameSession) -> Self {
        Self
    }
}

pub(super) struct Encoder {
    child: Child,
    bytes: usize,
}

impl Encoder {
    pub(super) fn new(path: &Path, width: u32, height: u32, fps: u32) -> Result<Self, String> {
        let encoder = ["/usr/bin/ffmpeg", "/usr/local/bin/ffmpeg"]
            .into_iter()
            .find(|p| Path::new(p).is_file())
            .ok_or("Saving clips requires FFmpeg with H.264 support")?;
        let child = Command::new(encoder)
            .args([
                "-nostdin",
                "-v",
                "error",
                "-n",
                "-f",
                "rawvideo",
                "-pixel_format",
                "rgba",
                "-video_size",
                &format!("{width}x{height}"),
                "-framerate",
                &fps.to_string(),
                "-i",
                "pipe:0",
                "-an",
                "-map_metadata",
                "-1",
                "-c:v",
                "libx264",
                "-threads",
                "3",
                "-preset",
                "medium",
                "-pix_fmt",
                "yuv420p",
                "-crf",
                "16",
                "-maxrate",
                "32M",
                "-bufsize",
                "48M",
                "-movflags",
                "+faststart",
                "-f",
                "mp4",
            ])
            .arg(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "Couldn’t start FFmpeg")?;
        Ok(Self {
            child,
            bytes: width as usize * height as usize * 4,
        })
    }

    pub(super) fn push(&mut self, rgba: &[u8]) -> Result<(), String> {
        if rgba.len() != self.bytes {
            return Err("Incorrect clip size".into());
        }
        self.child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(rgba)
            .map_err(|_| "Couldn’t encode H.264 with FFmpeg".into())
    }

    pub(super) fn finish(mut self) -> Result<(), String> {
        drop(self.child.stdin.take());
        if self.child.wait().is_ok_and(|s| s.success()) {
            Ok(())
        } else {
            Err("Couldn’t finish the MP4 with FFmpeg".into())
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
