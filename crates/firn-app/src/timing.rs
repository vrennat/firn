//! Optional pass counters. Never stall the render thread for a readback.
use crate::render::Gpu;
use std::sync::{Arc, Mutex};
use wgpu::*;
pub struct Timer {
    queries: QuerySet,
    resolve: Buffer,
    read: Buffer,
    result: Arc<Mutex<Option<[f32; 5]>>>,
    waiting: bool,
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
            count: 10,
        });
        let make = |usage| {
            d.create_buffer(&BufferDescriptor {
                label: None,
                size: 80,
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
        })
    }
    pub fn writes(&self, slot: u32) -> Option<RenderPassTimestampWrites<'_>> {
        (!self.waiting).then_some(RenderPassTimestampWrites {
            query_set: &self.queries,
            beginning_of_pass_write_index: Some(slot * 2),
            end_of_pass_write_index: Some(slot * 2 + 1),
        })
    }
    pub fn finish(&mut self, g: &Gpu, enc: &mut CommandEncoder) {
        if self.waiting {
            let _ = g.device.poll(PollType::Poll);
            self.waiting = self.result.lock().unwrap().is_none();
            return;
        }
        enc.resolve_query_set(&self.queries, 0..10, &self.resolve, 0);
        enc.copy_buffer_to_buffer(&self.resolve, 0, &self.read, 0, 80);
        let read = self.read.clone();
        let result = self.result.clone();
        let scale = g.queue.get_timestamp_period() * 1e-6;
        let previous = result.lock().unwrap().take();
        enc.map_buffer_on_submit(&self.read, MapMode::Read, .., move |ok| {
            let mut ms = [0.; 5];
            if ok.is_ok() {
                if let Ok(view) = read.get_mapped_range(..) {
                    let ns: &[u64] = bytemuck::cast_slice(&view);
                    // Cascades, depth, intervening occlusion, forward, particles + post.
                    for (i, (a, b)) in [(0, 3), (4, 5), (5, 6), (6, 7), (7, 9)]
                        .into_iter()
                        .enumerate()
                    {
                        ms[i] = ns[b].saturating_sub(ns[a]) as f32 * scale;
                    }
                }
                read.unmap();
            }
            if let Some(prev) = previous {
                for i in 0..5 {
                    ms[i] = ms[i] * 0.18 + prev[i] * 0.82;
                }
            }
            *result.lock().unwrap() = Some(ms);
        });
        self.waiting = true;
    }
    #[cfg(not(target_arch = "wasm32"))]
    pub fn sample(&self) -> Option<[f32; 5]> {
        *self.result.lock().unwrap()
    }
}
