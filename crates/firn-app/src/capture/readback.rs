//! Queue a copy beside the draw that produced it. Movie frames reuse the
//! staging buffers, while photos and offscreen captures request one copy.
use crate::render::Gpu;
use std::{sync::mpsc, time::Duration};
use wgpu::*;

#[derive(Clone)]
pub(crate) struct Staging {
    buffer: Buffer,
    extent: Extent3d,
    stride: u32,
}

impl Staging {
    pub fn new(gpu: &Gpu, extent: Extent3d) -> Self {
        let stride = (extent.width * 4).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = gpu.device.create_buffer(&BufferDescriptor {
            label: Some("Frame readback"),
            size: u64::from(stride) * u64::from(extent.height),
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        Self {
            buffer,
            extent,
            stride,
        }
    }

    pub fn copy(&self, enc: &mut CommandEncoder, texture: &Texture) -> Pending {
        enc.copy_texture_to_buffer(
            texture.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &self.buffer,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.stride),
                    rows_per_image: None,
                },
            },
            self.extent,
        );
        let (tx, ready) = mpsc::sync_channel(1);
        enc.map_buffer_on_submit(&self.buffer, MapMode::Read, .., move |r| {
            let _ = tx.send(r);
        });
        Pending {
            staging: self.clone(),
            ready,
        }
    }
}

pub(crate) struct Pending {
    staging: Staging,
    ready: mpsc::Receiver<Result<(), BufferAsyncError>>,
}

impl Pending {
    pub fn read(
        self,
        gpu: &Gpu,
        blocking: impl Fn() -> bool,
        pixels: &mut Vec<u8>,
    ) -> Result<(), String> {
        // Submissions service the callback during play. A blocking device poll
        // shares a lock with present, so only use it offscreen or at shutdown.
        loop {
            if blocking() {
                gpu.device
                    .poll(PollType::wait_indefinitely())
                    .map_err(|e| e.to_string())?;
            }
            match self.ready.recv_timeout(Duration::from_millis(25)) {
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(e) => return Err(e.to_string()),
                Ok(result) => {
                    result.map_err(|e| e.to_string())?;
                    break;
                }
            }
        }
        let Staging {
            buffer,
            stride,
            extent,
        } = self.staging;
        let data = buffer.get_mapped_range(..).map_err(|e| e.to_string())?;
        let row = extent.width as usize * 4;
        pixels.clear();
        if row == stride as usize {
            pixels.extend_from_slice(&data);
        } else {
            pixels.reserve(row * extent.height as usize);
            for padded in data.chunks_exact(stride as usize) {
                pixels.extend_from_slice(&padded[..row]);
            }
        }
        drop(data);
        buffer.unmap();
        Ok(())
    }
}
