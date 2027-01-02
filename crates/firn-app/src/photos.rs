//! The shutter takes one clean exposure at a time. The renderer can keep
//! responding to controls while the previous exposure is being saved.
use crate::{
    game::GameSession,
    render::{Gpu, Renderer},
};
use wgpu::{Texture, TextureFormat};

#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
use native::Job;
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(target_arch = "wasm32")]
use web::Job;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

#[derive(Default)]
pub(crate) struct Photos(Option<Job>);

impl Photos {
    pub fn update(
        &mut self,
        gpu: &Gpu,
        renderer: &mut Renderer,
        game: &mut GameSession,
        format: TextureFormat,
        window: [u32; 2],
    ) {
        if let Some(result) = self.0.as_mut().and_then(Job::finished) {
            self.0 = None;
            game.status_banner = Some((result.unwrap_or_else(save_failed), 3.));
        }
        let Some(photo) = &mut game.photo else { return };
        // Pointer commands arrive after drawing. Sample that exact frame and
        // hold a simultaneous shutter press until its focus is available.
        let eye = photo.camera.view.eye;
        match photo.focus.resolve(|uv| renderer.focus_point(gpu, eye, uv)) {
            Ok(()) => {}
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => {
                photo.shutter = false;
                game.status_banner = Some(("Could not read focus point".into(), 2.));
                return;
            }
        }
        if !std::mem::take(&mut photo.shutter) {
            return;
        }
        let message = if self.0.is_some() {
            "Still saving the previous photo".into()
        } else if matches!(
            format.remove_srgb_suffix(),
            TextureFormat::Rgba8Unorm | TextureFormat::Bgra8Unorm
        ) {
            let image = renderer.photograph(
                gpu,
                format,
                window,
                &mut game.ride,
                &game.last_snapshot,
                photo.view(),
                game.replay.tiles.as_mut(),
            );
            match Job::start(gpu, image) {
                Ok(job) => {
                    self.0 = Some(job);
                    "Saving photo…".into()
                }
                Err(e) => save_failed(e),
            }
        } else {
            "This display format cannot be saved as a photo".into()
        };
        game.status_banner = Some((message, 2.));
    }
}

fn save_failed(reason: String) -> String {
    format!("Photo not saved — {reason}")
}

pub(crate) fn rgba(image: &Texture, pixels: &mut [u8]) {
    if image.format().remove_srgb_suffix() == TextureFormat::Bgra8Unorm {
        for px in pixels.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
        }
    }
}
