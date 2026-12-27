//! No Rust threads in the browser. Stop between pieces and between writes.
//! A half-filled pair of buffers never goes into a draw call.

use super::{BufferUsages, Closet, Gpu, Mesh, Order, Sewing, buffer};
use crate::shell::now;

#[derive(Default)]
pub(super) struct Worker {
    work: Option<(Order, Sewing)>,
    upload: Option<(Mesh, usize)>,
    closet: Closet,
}

impl Worker {
    pub fn request(&mut self, g: &Gpu, wanted: Option<Order>) -> Option<Mesh> {
        let until = now() + 0.001;
        if self.work.as_ref().map(|w| w.0) != wanted {
            self.work = wanted.map(|o| (o, Sewing::new(o.shape, o.detail)));
            self.upload = None;
        }
        let (_, work) = self.work.as_mut()?;
        while now() < until {
            if self.upload.is_none() {
                if work.step(&mut self.closet) {
                    let mesh = Mesh {
                        vertices: buffer(
                            &g.device,
                            size_of_val(work.mesh.vertices.as_slice()),
                            BufferUsages::VERTEX,
                        ),
                        indices: buffer(
                            &g.device,
                            size_of_val(work.mesh.indices.as_slice()),
                            BufferUsages::INDEX,
                        ),
                        count: work.mesh.indices.len() as u32,
                    };
                    self.upload = Some((mesh, 0));
                }
                continue;
            }
            let (mesh, sent) = self.upload.as_mut().unwrap();
            let vertices: &[u8] = bytemuck::cast_slice(&work.mesh.vertices);
            let indices: &[u8] = bytemuck::cast_slice(&work.mesh.indices);
            let (target, bytes, offset) = if *sent < vertices.len() {
                (&mesh.vertices, vertices, *sent)
            } else {
                (&mesh.indices, indices, *sent - vertices.len())
            };
            let end = (offset + 128 * 1024).min(bytes.len());
            g.queue
                .write_buffer(target, offset as u64, &bytes[offset..end]);
            *sent += end - offset;
            if *sent == vertices.len() + indices.len() {
                self.work = None;
                return self.upload.take().map(|(mesh, _)| mesh);
            }
        }
        None
    }
}
