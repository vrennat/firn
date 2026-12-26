//! What the graphics chip worked on every pass, and on a frame as a whole. Never
//! stalls the render thread for a readback.
//!
//! The chip begins the triangles of a pass while it still fills the pixels of the one
//! before, and those of a frame while it still draws the last frame. From its first to
//! its last clock a pass, or a frame, takes much longer than the work it adds. What is
//! told here is the time from the end of the work before.
use crate::render::Gpu;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};
use wgpu::*;
const N: usize = 20;
#[cfg(not(target_arch = "wasm32"))]
pub const NAMES: [&str; N] = [
    "near shadow",
    "mid shadow",
    "prepass",
    "forward",
    "grooves",
    "ambient + shafts",
    "spawn",
    "bake grade",
    "bright",
    "down 1",
    "down 2",
    "down 3",
    "down 4",
    "up 4",
    "up 3",
    "up 2",
    "up 1",
    "grade",
    "far shadow",
    "spray",
];
/// Clocks at the start and end of the passes of two frames in a row.
type Clocks = [[u64; 2 * N]; 2];

pub struct Timer {
    queries: QuerySet,
    resolve: Buffer,
    read: Buffer,
    /// Passes with a clock in the frame being recorded.
    active: std::cell::Cell<u32>,
    /// Frames recorded for the next readback, or [`READING`].
    frame: u32,
    /// The passes of either frame, once the chip is done with it.
    done: [Arc<AtomicU32>; 2],
    told: Arc<Mutex<Told>>,
}

/// In place of a number of recorded frames, while a readback is on its way.
const READING: u32 = 3;

/// What the last readback said, ms.
#[derive(Default)]
struct Told {
    frame: Option<f32>,
    /// Nobody has asked for it yet.
    fresh: bool,
    passes: Option<[f32; N]>,
    reading: bool,
}

/// What the later of two frames and each of its passes added to the work of the chip, in
/// ticks of its clock. None if a clock is missing.
fn work(clocks: &Clocks, active: [u32; 2]) -> Option<(u64, [u64; N])> {
    let pairs = |frame: usize| {
        let on = (0..N).filter(move |i| active[frame] & (1 << i) != 0);
        on.map(move |i| (i, clocks[frame][2 * i], clocks[frame][2 * i + 1]))
    };
    let last = usize::from(active[1] != 0);
    let mut passes: Vec<_> = pairs(last).collect();
    if passes.is_empty() || passes.iter().any(|&(_, from, to)| from == 0 || to < from) {
        return None;
    }
    passes.sort_unstable_by_key(|p| p.2);
    let before = if last == 1 {
        pairs(0).map(|p| p.2).max().unwrap_or(0)
    } else {
        0
    };
    let first = passes.iter().map(|p| p.1).min()?;
    let mut at = before.max(first);
    let end = passes.last()?.2;
    let whole = end.saturating_sub(at);
    let mut own = [0; N];
    for (i, from, to) in passes {
        own[i] = to.saturating_sub(at.max(from));
        at = at.max(to);
    }
    Some((whole, own))
}

impl Timer {
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new(d: &Device) -> Option<Self> {
        if !d.features().contains(Features::TIMESTAMP_QUERY) {
            return None;
        }
        let queries = d.create_query_set(&QuerySetDescriptor {
            label: Some("pass durations"),
            ty: QueryType::Timestamp,
            count: N as u32 * 4,
        });
        let make = |usage| {
            d.create_buffer(&BufferDescriptor {
                label: None,
                size: size_of::<Clocks>() as u64,
                usage,
                mapped_at_creation: false,
            })
        };
        Some(Self {
            queries,
            resolve: make(BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC),
            read: make(BufferUsages::MAP_READ | BufferUsages::COPY_DST),
            active: Default::default(),
            frame: 0,
            done: Default::default(),
            told: Default::default(),
        })
    }
    pub fn writes(&self, slot: u32) -> Option<RenderPassTimestampWrites<'_>> {
        if self.frame > 1 {
            return None;
        }
        self.active.set(self.active.get() | (1 << slot));
        let first = self.frame * 2 * N as u32 + slot * 2;
        Some(RenderPassTimestampWrites {
            query_set: &self.queries,
            beginning_of_pass_write_index: Some(first),
            end_of_pass_write_index: Some(first + 1),
        })
    }
    pub fn compute(&self, slot: u32) -> Option<ComputePassTimestampWrites<'_>> {
        let w = self.writes(slot)?;
        Some(ComputePassTimestampWrites {
            query_set: w.query_set,
            beginning_of_pass_write_index: w.beginning_of_pass_write_index,
            end_of_pass_write_index: w.end_of_pass_write_index,
        })
    }
    /// Call after a frame was handed to the chip.
    pub fn finish(&mut self, g: &Gpu) {
        if self.frame < 2 {
            let active = self.active.take();
            let done = self.done[self.frame as usize].clone();
            // Metal can return a zero endpoint for the final pass when
            // resolving in the same submission. Wait for completion via
            // callback so that this never blocks the render thread.
            g.queue
                .on_submitted_work_done(move || done.store(active, Ordering::Release));
            self.frame += 1;
        }
        let _ = g.device.poll(PollType::Poll);
        if self.frame == READING {
            if !self.told.lock().unwrap().reading {
                self.frame = 0;
            }
        } else if self.done[1].load(Ordering::Acquire) != 0 {
            self.resolve_ready(g);
        }
    }
    /// Reads back what the chip is done with, be it only one frame.
    pub fn resolve_ready(&mut self, g: &Gpu) {
        let active = [0, 1].map(|i| self.done[i].swap(0, Ordering::Acquire));
        if active[0] == 0 {
            return;
        }
        let mut enc = g.device.create_command_encoder(&Default::default());
        enc.resolve_query_set(&self.queries, 0..4 * N as u32, &self.resolve, 0);
        enc.copy_buffer_to_buffer(&self.resolve, 0, &self.read, 0, self.read.size());
        let (read, told) = (self.read.clone(), self.told.clone());
        let ms = g.queue.get_timestamp_period() * 1e-6;
        enc.map_buffer_on_submit(&self.read, MapMode::Read, .., move |ok| {
            let mut told = told.lock().unwrap();
            told.reading = false;
            if ok.is_err() {
                return;
            }
            if let Ok(view) = read.get_mapped_range(..) {
                let clocks: &[Clocks] = bytemuck::cast_slice(&view);
                if let Some((frame, passes)) = work(&clocks[0], active) {
                    told.frame = Some(frame as f32 * ms);
                    told.fresh = true;
                    let last = told.passes;
                    told.passes = Some(std::array::from_fn(|i| {
                        let now = passes[i] as f32 * ms;
                        last.map_or(now, |last| now * 0.18 + last[i] * 0.82)
                    }));
                }
            }
            read.unmap();
        });
        self.told.lock().unwrap().reading = true;
        self.frame = READING;
        g.queue.submit([enc.finish()]);
    }
    /// The time the graphics chip worked on a frame, once for every measurement.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn take_span_ms(&self) -> Option<f32> {
        let mut told = self.told.lock().unwrap();
        std::mem::take(&mut told.fresh)
            .then_some(told.frame)
            .flatten()
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn span_ms(&self) -> Option<f32> {
        self.told.lock().unwrap().frame
    }
    /// What each pass added to the frame, evened out over the last few.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn sample(&self) -> Option<[f32; N]> {
        self.told.lock().unwrap().passes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_that_overlaps_counts_once() {
        let mut clocks: Clocks = [[0; 2 * N]; 2];
        let mut set = |frame: usize, pass: usize, from, to| {
            clocks[frame][2 * pass] = from;
            clocks[frame][2 * pass + 1] = to;
        };
        // Triangles of the later pass wait for the pixels of the one before.
        set(0, 3, 100, 500);
        set(0, 17, 110, 700);
        // The next frame starts while the first is still drawn.
        set(1, 3, 450, 1200);
        set(1, 17, 460, 1300);
        let both = (1 << 3) | (1 << 17);
        let (frame, passes) = work(&clocks, [both, both]).unwrap();
        assert_eq!((frame, passes[3], passes[17]), (600, 500, 100));
        let (frame, passes) = work(&clocks, [both, 0]).unwrap();
        assert_eq!((frame, passes[3], passes[17]), (600, 400, 200));
        clocks[1][34] = 0;
        assert!(work(&clocks, [both, both]).is_none());
    }
}
