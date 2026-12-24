//! A sheet of every model: `firn-app --capture models --out DIR` stands them in
//! rows on the test hill, scaled to one height, and takes a picture of each row.
use super::{Camera, Gpu, Renderer, read_pixels, save};
use crate::ride::Ride;
use firn_sim::test_hill::Lane;
use firn_world::scenery::{Model, Thing};
use glam::{DVec2, DVec3};
use std::path::Path;

/// Models side by side in one picture, and metres between them.
const ROW: usize = 8;
const GAP: f64 = 7.;

/// Metres that a model is high at size 1.
fn tall(model: Model) -> f64 {
    use Model::*;
    match model {
        Log | Stump | FallenChair => 1.4,
        Hut | RimeHut | Barn => 6.4,
        Refuge => 13.,
        Chalet => 9.,
        Church => 23.,
        Bell | Cross | Station => 5.,
        Mast => 31.,
        Cairn => 1.3,
        Sign | Lantern | PaperLantern | SnowBridge => 3.,
        Pole | SlatFence => 1.9,
        Footbridge => 11.,
        Pylon => 10.,
        Chair | Cabin => 4.,
        GondolaTower => 18.,
        _ => 1.,
    }
}

pub(super) fn run(
    out: &Path,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    let mut ride = Ride::new(Lane::Groomed);
    let s = ride.advance(0., Default::default());
    let mut view =
        Camera::default().update(&s, &*ride.hill, 0., Default::default(), Default::default());
    let target = texture.create_view(&Default::default());
    let extent = texture.size();
    let size = [extent.width, extent.height];
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let (x, z) = (52., 158.);
    view.eye = DVec3::new(x, ride.hill.height(x, z - 34.) + 3., z - 34.);
    view.fov = 34.;
    view.roll = 0.;
    // The hill is new to the renderer, so the first picture only settles it.
    renderer.draw(gpu, &target, size, &mut ride, &s, view);
    for (row, models) in Model::ALL.chunks(ROW).enumerate() {
        let things: Vec<_> = models
            .iter()
            .enumerate()
            .map(|(i, &model)| {
                let at = x - (i as f64 - (ROW - 1) as f64 * 0.5) * GAP * 0.72;
                let size = 5. / tall(model);
                let hung = if matches!(model, Model::Chair | Model::Cabin) {
                    5.
                } else {
                    0.
                };
                Thing {
                    model,
                    position: DVec3::new(at, ride.hill.height(at, z) + hung, z),
                    front: DVec2::new(0.42, -0.9).normalize(),
                    size,
                    sink: 0.,
                    variant: i as u32,
                }
            })
            .collect();
        renderer.show_models(&things);
        view.direction = (DVec3::new(x, ride.hill.height(x, z) + 2., z) - view.eye).normalize();
        renderer.camera_cut();
        renderer.draw(gpu, &target, size, &mut ride, &s, view);
        let pixels = read_pixels(gpu, texture, extent);
        save(
            &out.join(format!("models-{}.png", row + 1)),
            extent,
            &pixels,
        )?;
    }
    Ok(())
}
