//! The browser owns the download directory and handles name collisions.
use super::{Gpu, Texture, rgba};
use std::sync::mpsc;
use wasm_bindgen::prelude::*;
use wgpu::{BufferDescriptor, BufferUsages, MapMode, TexelCopyBufferInfo, TexelCopyBufferLayout};

#[wasm_bindgen(inline_js = "
let serial = 0;
export async function downloadPhoto(width, height, bytes) {
    const canvas = document.createElement('canvas');
    canvas.width = width;
    canvas.height = height;
    const pixels = new ImageData(new Uint8ClampedArray(bytes), width, height);
    canvas.getContext('2d').putImageData(pixels, 0, 0);
    const blob = await new Promise(resolve => canvas.toBlob(resolve, 'image/png'));
    if (!blob) throw new Error('PNG encoding failed');
    const link = document.createElement('a');
    link.download = 'Firn-' + Date.now() + '-' + ++serial + '.png';
    link.href = URL.createObjectURL(blob);
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 60000);
}
")]
extern "C" {
    #[wasm_bindgen(catch, js_name = downloadPhoto)]
    async fn download(width: u32, height: u32, bytes: Vec<u8>) -> Result<JsValue, JsValue>;
}

pub(super) struct Job(mpsc::Receiver<Result<String, String>>);

impl Job {
    pub fn start(gpu: &Gpu, image: Texture) -> Result<Self, String> {
        let size = image.size();
        let width = size.width * 4;
        let stride = width.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = gpu.device.create_buffer(&BufferDescriptor {
            label: Some("Photo download"),
            size: u64::from(stride) * u64::from(size.height),
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            image.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &buffer,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(stride),
                    rows_per_image: None,
                },
            },
            size,
        );
        gpu.queue.submit([enc.finish()]);
        let (tx, rx) = mpsc::channel();
        buffer.clone().map_async(MapMode::Read, .., move |result| {
            wasm_bindgen_futures::spawn_local(async move {
                let result = async {
                    result.map_err(|_| "Cannot read photo")?;
                    let mut pixels = Vec::with_capacity((width * size.height) as usize);
                    {
                        let view = buffer
                            .get_mapped_range(..)
                            .map_err(|_| "Cannot read pixels")?;
                        for row in view.chunks_exact(stride as usize) {
                            pixels.extend_from_slice(&row[..width as usize]);
                        }
                    }
                    buffer.unmap();
                    rgba(&image, &mut pixels);
                    download(size.width, size.height, pixels)
                        .await
                        .map_err(|_| "Download failed")?;
                    Ok("Photo sent to Downloads".into())
                }
                .await;
                let _ = tx.send(result);
            });
        });
        Ok(Self(rx))
    }

    pub fn finished(&mut self) -> Option<Result<String, String>> {
        match self.0.try_recv() {
            Ok(result) => Some(result),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(_) => Some(Err("Download interrupted".into())),
        }
    }
}
