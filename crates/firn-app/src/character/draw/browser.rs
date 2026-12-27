//! The browser has no shared memory or Rust threads. A second instance of
//! the same module makes the pieces in a Web Worker, and the page takes over what is
//! finished for a millisecond each frame. A single slow piece only delays the worker.

use super::orders::Tailor;
use super::{
    BufferUsages, Closet, Detail, Gpu, Look, Mesh, Order, Sewing, Shape, SkiPreset, buffer,
};
use crate::shell::now;
use std::cell::RefCell;
use std::sync::mpsc::TryRecvError;
use wasm_bindgen::prelude::*;

thread_local! {
    static CLOSET: RefCell<Closet> = RefCell::default();
}

/// Used only by the worker. The coat field lives until the last piece that
/// needs it, or until another request takes its place.
#[wasm_bindgen]
pub struct Outfit(Sewing);

#[wasm_bindgen]
impl Outfit {
    #[wasm_bindgen(constructor)]
    pub fn new(code: &str, skis: usize, detail: usize) -> Result<Outfit, JsValue> {
        let look = Look::from_code(code).map_err(|e| JsValue::from_str(&e.to_string()))?;
        let ski = SkiPreset::ALL.get(skis).ok_or("unknown ski")?;
        let detail = Detail::ALL.get(detail).ok_or("unknown detail")?;
        Ok(Self(Sewing::new(Shape::new(&look, *ski), *detail)))
    }

    pub fn piece(&mut self) -> bool {
        CLOSET.with_borrow_mut(|closet| self.0.step(closet))
    }

    pub fn vertices(&self) -> Vec<u8> {
        bytemuck::cast_slice(&self.0.mesh.vertices).to_vec()
    }

    pub fn indices(&self) -> Vec<u8> {
        bytemuck::cast_slice(&self.0.mesh.indices).to_vec()
    }
}

// Leave the transferred arrays in JavaScript. Copy only the next small
// write into the game's memory, even on a close-up of a whole new outfit.
#[wasm_bindgen(inline_js = "
let worker, parts, broken, serial = 0;
function fail(error) {
    console.warn('An outfit was not made:', error);
    broken = true;
}
export function fit(code, ski, detail) {
    parts = undefined;
    broken = false;
    ++serial;
    try {
        if (!worker) {
            const own = worker = new Worker('./worker.js', { type: 'module' });
            own.onmessage = ({data}) => {
                if (data.serial !== serial) return;
                if (data.error) fail(data.error);
                else parts = data.parts;
            };
            own.onerror = own.onmessageerror = e => {
                e.preventDefault();
                if (own === worker) fail(e);
            };
        }
        worker.postMessage({type:'fit', serial, code, ski, detail});
    } catch (e) { fail(e); }
}
export function dismiss() {
    worker?.terminate();
    worker = undefined;
}
export function failed() { return !!broken; }
export function size(part) { return parts?.[part].length ?? 0; }
export function chunk(part, start, end) { return parts[part].subarray(start, end); }
export function release() { parts = undefined; }
export function note(outfit) { console.warn('No such outfit:', outfit); }
")]
extern "C" {
    fn fit(code: &str, ski: usize, detail: usize);
    fn dismiss();
    fn failed() -> bool;
    fn size(part: usize) -> usize;
    fn chunk(part: usize, start: usize, end: usize) -> Vec<u8>;
    fn release();
    pub(super) fn note(outfit: &str);
}

pub(super) struct Worker {
    device: wgpu::Device,
    queue: wgpu::Queue,
    upload: Option<(Mesh, usize)>,
}

impl Worker {
    pub fn new(g: &Gpu) -> Self {
        Self {
            device: g.device.clone(),
            queue: g.queue.clone(),
            upload: None,
        }
    }
}

impl Tailor for Worker {
    type Made = Mesh;

    fn begin(&mut self, order: Order) {
        self.upload = None;
        fit(
            &order.shape.look().code(),
            order.shape.skis as usize,
            order.detail as usize,
        );
    }

    fn finished(&mut self) -> Result<Mesh, TryRecvError> {
        if failed() {
            return Err(TryRecvError::Disconnected);
        }
        let until = now() + 0.001;
        let vertices = size(0);
        if vertices == 0 {
            return Err(TryRecvError::Empty);
        }
        let indices = size(1);
        let (mesh, sent) = self.upload.get_or_insert_with(|| {
            (
                Mesh {
                    vertices: buffer(&self.device, vertices, BufferUsages::VERTEX),
                    indices: buffer(&self.device, indices, BufferUsages::INDEX),
                    count: (indices / size_of::<u32>()) as u32,
                },
                0,
            )
        });
        while now() < until {
            let (target, part, offset, len) = if *sent < vertices {
                (&mesh.vertices, 0, *sent, vertices)
            } else {
                (&mesh.indices, 1, *sent - vertices, indices)
            };
            let end = (offset + 128 * 1024).min(len);
            self.queue
                .write_buffer(target, offset as u64, &chunk(part, offset, end));
            *sent += end - offset;
            if *sent == vertices + indices {
                release();
                let whole = self.upload.take().map(|(mesh, _)| mesh);
                return whole.ok_or(TryRecvError::Disconnected);
            }
        }
        Err(TryRecvError::Empty)
    }

    fn coming(&self) -> bool {
        self.upload.is_some()
    }

    fn dismiss(&mut self) {
        dismiss();
    }
}
