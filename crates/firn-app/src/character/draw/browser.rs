//! The browser has no shared memory or Rust threads. A second instance of
//! the same module makes the pieces in a Web Worker. Both sides stop after
//! a millisecond each frame. A single slow piece only delays the worker.

use super::{
    BufferUsages, Closet, Detail, Gpu, Look, Mesh, Order, Sewing, Shape, SkiPreset, buffer,
};
use crate::character::cloth::hem::{self, Hem};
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

    pub fn hem(&self) -> Vec<u8> {
        Hem::make(&self.0.shape.look()).map_or_else(Vec::new, |h| bytemuck::bytes_of(&h).to_vec())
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
let worker, parts, retry, serial = 0;
function fail(error) {
    console.warn('Finishing the skier on the page', error);
    worker?.terminate();
    worker = undefined;
    retry = true;
}
export function fit(code, ski, detail) {
    parts = undefined;
    retry = false;
    ++serial;
    try {
        if (!worker) {
            if (!code) return;
            worker = new Worker('./worker.js', { type: 'module' });
            worker.onmessage = ({data}) => {
                if (data.serial !== serial) return;
                if (data.error) fail(data.error);
                else parts = data.parts;
            };
            worker.onerror = worker.onmessageerror = e => {
                e.preventDefault();
                fail(e);
            };
        }
        worker.postMessage({type:'fit', serial, code, ski, detail});
    } catch (e) { fail(e); }
}
export function failed() { return retry; }
export function made(...buffers) { parts = buffers; retry = false; }
export function size(part) { return parts?.[part].length ?? 0; }
export function chunk(part, start, end) { return parts[part].subarray(start, end); }
export function release() { parts = undefined; }
")]
extern "C" {
    fn fit(code: &str, ski: usize, detail: usize);
    fn failed() -> bool;
    fn made(vertices: Vec<u8>, indices: Vec<u8>, hem: Vec<u8>);
    fn size(part: usize) -> usize;
    fn chunk(part: usize, start: usize, end: usize) -> Vec<u8>;
    fn release();
}

#[derive(Default)]
pub(super) struct Worker {
    wanted: Option<Order>,
    upload: Option<(Mesh, usize)>,
    page: Option<Box<Outfit>>,
}

impl Worker {
    pub fn request(&mut self, g: &Gpu, wanted: Option<Order>) -> Option<Mesh> {
        if self.wanted != wanted {
            self.wanted = wanted;
            self.upload = None;
            self.page = None;
            if let Some(order) = wanted {
                fit(
                    &order.shape.look().code(),
                    order.shape.skis as usize,
                    order.detail as usize,
                );
            } else {
                fit("", 0, 0);
            }
            return None;
        }
        let order = wanted?;
        let until = now() + 0.001;
        if failed() {
            let outfit = self
                .page
                .get_or_insert_with(|| Box::new(Outfit(Sewing::new(order.shape, order.detail))));
            while now() < until {
                if outfit.piece() {
                    made(outfit.vertices(), outfit.indices(), outfit.hem());
                    self.page = None;
                    break;
                }
            }
            return None;
        }
        let vertices = size(0);
        if vertices == 0 {
            return None;
        }
        let indices = size(1);
        let (mesh, sent) = self.upload.get_or_insert_with(|| {
            (
                Mesh {
                    vertices: buffer(&g.device, vertices, BufferUsages::VERTEX),
                    indices: buffer(&g.device, indices, BufferUsages::INDEX),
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
            g.queue
                .write_buffer(target, offset as u64, &chunk(part, offset, end));
            *sent += end - offset;
            if *sent == vertices + indices {
                let len = size(2);
                let hem = (len != 0).then(|| bytemuck::pod_read_unaligned(&chunk(2, 0, len)));
                hem::deliver(&order.shape.look(), hem);
                release();
                self.wanted = None;
                return self.upload.take().map(|(mesh, _)| mesh);
            }
        }
        None
    }
}
