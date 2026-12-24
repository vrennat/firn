//! Optional pass counters. Never stall the render thread for a readback.
use crate::render::Gpu;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};
use wgpu::*;
const N: usize = 23;
#[cfg(not(target_arch = "wasm32"))]
pub const NAMES: [&str; N] = [
    "near shadow",
    "far shadow",
    "prepass",
    "forward",
    "grooves",
    "ambient + shafts",
    "spawn",
    "spray",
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
    "splat",
    "light powder",
    "march",
    "composite",
    "bake grade",
];
pub struct Timer {
    active: std::cell::Cell<u32>,
    queries: QuerySet,
    resolve: Buffer,
    read: Buffer,
    result: Arc<Mutex<Option<[f32; N]>>>,
    waiting: bool,
    mapping: bool,
    ready: Arc<AtomicU32>,
    span: Arc<AtomicU32>,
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
            count: N as u32 * 2,
        });
        let make = |usage| {
            d.create_buffer(&BufferDescriptor {
                label: None,
                size: N as u64 * 16,
                usage,
                mapped_at_creation: false,
            })
        };
        Some(Self {
            queries,
            resolve: make(BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC),
            read: make(BufferUsages::MAP_READ | BufferUsages::COPY_DST),
            result: Default::default(),
            waiting: false,
            mapping: false,
            ready: Default::default(),
            active: Default::default(),
            span: Default::default(),
        })
    }
    pub fn writes(&self, slot: u32) -> Option<RenderPassTimestampWrites<'_>> {
        if self.waiting {
            return None;
        }
        self.active.set(self.active.get() | (1 << slot));
        Some(RenderPassTimestampWrites {
            query_set: &self.queries,
            beginning_of_pass_write_index: Some(slot * 2),
            end_of_pass_write_index: Some(slot * 2 + 1),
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
    pub fn finish(&mut self, g: &Gpu) {
        if self.mapping {
            let _ = g.device.poll(PollType::Poll);
            self.waiting = self.result.lock().unwrap().is_none();
            self.mapping = self.waiting;
            return;
        }
        if !self.waiting {
            let active = self.active.take();
            let ready = self.ready.clone();
            // Metal can return a zero endpoint for the final pass when
            // resolving in the same submission. Wait for completion via
            // callback so F1 never blocks the render thread.
            g.queue
                .on_submitted_work_done(move || ready.store(active, Ordering::Release));
            self.waiting = true;
        }
        let _ = g.device.poll(PollType::Poll);
        self.resolve_ready(g);
    }
    pub fn resolve_ready(&mut self, g: &Gpu) {
        let active = self.ready.swap(0, Ordering::Acquire);
        if active == 0 {
            return;
        }
        let mut enc = g.device.create_command_encoder(&Default::default());
        enc.resolve_query_set(&self.queries, 0..N as u32 * 2, &self.resolve, 0);
        enc.copy_buffer_to_buffer(&self.resolve, 0, &self.read, 0, N as u64 * 16);
        let read = self.read.clone();
        let result = self.result.clone();
        let span = self.span.clone();
        let scale = g.queue.get_timestamp_period() * 1e-6;
        let previous = result.lock().unwrap().take();
        enc.map_buffer_on_submit(&self.read, MapMode::Read, .., move |ok| {
            let mut ms = [0.; N];
            if ok.is_ok() {
                if let Ok(view) = read.get_mapped_range(..) {
                    let ns: &[u64] = bytemuck::cast_slice(&view);
                    let mut begin = u64::MAX;
                    let mut end = 0;
                    for (i, pair) in ns.as_chunks::<2>().0.iter().enumerate() {
                        if active & (1 << i) != 0 {
                            if pair[0] == 0 || pair[1] < pair[0] {
                                begin = 0;
                            } else {
                                begin = begin.min(pair[0]);
                                end = end.max(pair[1]);
                            }
                            ms[i] = pair[1].saturating_sub(pair[0]) as f32 * scale;
                        }
                    }
                    // Pass intervals overlap on tile GPUs. Report the union's
                    // outer endpoints, never a sum of individual durations.
                    if begin > 0 && end > begin {
                        span.store(((end - begin) as f32 * scale).to_bits(), Ordering::Release);
                    }
                }
                read.unmap();
            }
            if let Some(prev) = previous {
                for i in 0..N {
                    ms[i] = ms[i] * 0.18 + prev[i] * 0.82;
                }
            }
            *result.lock().unwrap() = Some(ms);
        });
        g.queue.submit([enc.finish()]);
        self.mapping = true;
    }
    /// The time the graphics chip took for a frame, once for every measurement.
    pub fn take_span_ms(&self) -> Option<f32> {
        let value = f32::from_bits(self.span.swap(0, Ordering::AcqRel));
        (value > 0.).then_some(value)
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn span_ms(&self) -> Option<f32> {
        let value = f32::from_bits(self.span.load(Ordering::Acquire));
        (value > 0.).then_some(value)
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn sample(&self) -> Option<[f32; N]> {
        *self.result.lock().unwrap()
    }
}
