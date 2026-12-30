//! Pure Afterglow mechanics. Audio devices, files, rendering and replay live in firn-app.
#![forbid(unsafe_code)]

pub mod assist;
pub mod chart;
mod energy;
mod fork;
pub mod line;
pub mod slope;
mod swell;

pub use slope::Slope;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Seconds from the start of the descent to the first decoded frame.
pub const LEAD: f64 = 1.5;

/// Stereo PCM after decoding. No file handles or metadata cross this boundary.
pub struct Song {
    pub rate: u32,
    pub frames: Vec<[i16; 2]>,
}

/// Cooperative cancellation shared by the reader and the chart analyser.
#[derive(Default, Clone)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn stopped(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    pub fn check(&self) -> Result<(), &'static str> {
        if self.stopped() {
            Err("Music off")
        } else {
            Ok(())
        }
    }
}
