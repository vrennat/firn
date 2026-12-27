//! The browser has no shared memory or Rust threads. A second instance of
//! the same module makes the pieces in a Web Worker, and the page takes over what is
//! finished for a millisecond each frame. A single slow piece only delays the worker.
//! The page hands over its own copy of the module. Where the browser keeps no files the
//! worker would load all 20 MB again.

use super::orders::{News, Tailor};
use super::{
    BufferUsages, Closet, Detail, Gpu, Look, Mesh, Order, Sewing, Shape, SkiPreset, buffer,
};
use crate::shell::now;
use std::cell::RefCell;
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
let worker, here, parts, serial = 0, begun = 0, broken = 0;
export function fit(module, code, ski, detail) {
    if (broken) dismiss();
    parts = undefined;
    ++serial;
    try {
        if (!worker) {
            here = false;
            const own = worker = new Worker('./worker.js', { type: 'module' });
            const fail = (why, over) => {
                if (own !== worker || broken) return;
                console.warn('An outfit was not made:', why);
                broken = over;
            };
            own.onmessage = ({data}) => {
                if (own !== worker) return;
                if (data.lost) return fail(data.lost, -1);
                here = true;
                if (data.error) return fail(data.error, data.serial);
                begun = data.serial;
                if (begun === serial) parts = data.parts;
            };
            own.onerror = own.onmessageerror = e => {
                e.preventDefault();
                fail(e.message || e.type, begun || -1);
            };
            own.postMessage({type:'game', module});
        }
        worker.postMessage({type:'fit', serial, code, ski, detail});
    } catch (e) {
        console.warn('No worker for outfits:', e);
        dismiss();
    }
}
export function dismiss() {
    worker?.terminate();
    worker = undefined;
    begun = broken = 0;
}
export function news() {
    if (!worker || broken < 0) return 0;
    if (broken) return broken === serial ? 5 : 6;
    if (!here) return 1;
    if (begun !== serial) return 2;
    return parts ? 4 : 3;
}
export function size(part) { return parts[part].length; }
export function chunk(part, start, end) { return parts[part].subarray(start, end); }
export function release() { parts = undefined; }
export function note(outfit) { console.warn('No such outfit:', outfit); }
")]
extern "C" {
    fn fit(module: JsValue, code: &str, ski: usize, detail: usize);
    fn dismiss();
    fn news() -> u8;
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
            wasm_bindgen::module(),
            &order.shape.look().code(),
            order.shape.skis as usize,
            order.detail as usize,
        );
    }

    fn news(&mut self) -> News<Mesh> {
        match news() {
            0 => return News::Nobody,
            1 => return News::Expected,
            2 => return News::Later,
            3 => return News::InHand,
            4 => {}
            n => return News::Broken { this: n == 5 },
        }
        let until = now() + 0.001;
        let (vertices, indices) = (size(0), size(1));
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
                let whole = self.upload.take();
                return whole.map_or(News::Nobody, |(mesh, _)| News::Made(mesh));
            }
        }
        News::Sent
    }

    fn dismiss(&mut self) {
        dismiss();
    }
}
