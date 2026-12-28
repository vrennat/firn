//! One conifer on an empty hill, bare and snowy: a quarter turn around it at 120 m, and
//! straight up to it from 300 m, both at 30 m/s and 60 frames a second. Tells how often
//! its picture jumps, which is a change that the motion before and after does not explain,
//! and saves both sides of the largest jumps:
//! `firn --capture trees --size 1920x1080 --out dir`.
use super::{Gpu, Renderer, read_pixels, save};
use crate::{
    camera::View,
    ride::{Hill, Ride},
};
use firn_sim::{
    terrain::{Obstacle, ObstacleKind},
    test_hill::{Lane, TestHill},
};
use glam::DVec3;
use std::path::Path;

const TALL: f64 = 14.;
/// Brightness out of 255 by which the average pixel of the tree changes more than in the
/// frames around, for a player to see a jump.
const JUMP: f64 = 3.;
/// Frames before and after that say how much motion changes.
const AROUND: usize = 4;

/// The part of the picture that the tree fills, a square about its middle.
struct Cut {
    side: u32,
    pixels: Vec<u8>,
}

impl Cut {
    fn new(picture: &[u8], [width, height]: [u32; 2], share: f64) -> Self {
        let side = ((share * f64::from(height)) as u32).clamp(64, height) & !1;
        let row = |y: u32| {
            let from = (y * width + (width - side) / 2) * 4;
            &picture[from as usize..(from + side * 4) as usize]
        };
        let top = (height - side) / 2;
        let pixels = (top..top + side).flat_map(row).copied().collect();
        Self { side, pixels }
    }
    /// How far the same place in the middle of both pictures changed, on average.
    fn step(&self, before: &Self) -> f64 {
        let side = self.side.min(before.side);
        let at = |cut: &Self, x: u32, y: u32| {
            let inset = (cut.side - side) / 2;
            let i = (((y + inset) * cut.side + x + inset) * 4) as usize;
            [0, 1, 2].map(|k| f64::from(cut.pixels[i + k]))
        };
        let mut sum = 0.;
        // The tree is a third as wide as it is high.
        for y in 0..side {
            for x in side / 10 * 3..side / 10 * 7 {
                let [a, b] = [at(self, x, y), at(before, x, y)];
                sum += (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>();
            }
        }
        (sum / f64::from(side * (side / 10 * 4) * 3)).sqrt()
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
    let extent = texture.size();
    let size = [extent.width, extent.height];
    let target = texture.create_view(&Default::default());
    // Trees with a number that 13 divides have lost their snow.
    for (snow, variant) in [("bare", 0), ("snowy", 1)] {
        let place = DVec3::new(20., ride.hill.height(20., 420.), 420.);
        let tree = Obstacle {
            kind: ObstacleKind::Tree,
            position: place,
            radius: 0.25,
            height: TALL,
            variant,
        };
        ride.hill = Hill::Fixture(TestHill::with_only(tree).into());
        let middle = place + DVec3::Y * 0.5 * TALL;
        let turn = (0..377).map(|i| {
            let (sin, cos) = (0.5 * f64::from(i) / 120.).sin_cos();
            middle + DVec3::new(sin, 0.25, -cos) * 120.
        });
        let ahead = (0..584).map(|i| {
            let z = place.z - 300. + 0.5 * f64::from(i);
            DVec3::new(place.x, ride.hill.height(place.x, z) + 2.5, z)
        });
        let drives: [(_, Vec<_>); 2] = [("turn", turn.collect()), ("ahead", ahead.collect())];
        for (drive, eyes) in drives {
            let mut cuts: Vec<(f64, Cut)> = vec![];
            for eye in eyes {
                let view = View {
                    eye,
                    direction: (middle - eye).normalize(),
                    fov: 60.,
                    ..Default::default()
                };
                renderer.camera_cut();
                renderer.draw(gpu, &target, size, &mut ride, &s, view);
                let far = middle.distance(eye);
                let share = 1.2 * TALL / far / (2. * 30_f64.to_radians().tan());
                cuts.push((
                    far,
                    Cut::new(&read_pixels(gpu, texture, extent), size, share),
                ));
            }
            let steps: Vec<f64> = cuts.windows(2).map(|w| w[1].1.step(&w[0].1)).collect();
            let mut jumps = vec![];
            for (i, step) in steps.iter().enumerate() {
                let near = i.saturating_sub(AROUND)..(i + AROUND + 1).min(steps.len());
                let mut near: Vec<f64> = near.filter(|&k| k != i).map(|k| steps[k]).collect();
                near.sort_by(f64::total_cmp);
                jumps.push((step - near[near.len() / 2], i));
            }
            jumps.sort_by(|a, b| b.0.total_cmp(&a.0));
            let many = jumps.iter().filter(|j| j.0 > JUMP).count();
            let mean = steps.iter().sum::<f64>() / steps.len() as f64;
            println!(
                "{snow} {drive}: {many} jumps in {} frames, steps of {mean:.2}",
                cuts.len()
            );
            for (rank, &(jump, i)) in jumps.iter().take(3).enumerate() {
                println!("  {jump:.1} at {:.1} m", cuts[i].0);
                let pair = [&cuts[i].1, &cuts[i + 1].1];
                let side = pair[0].side.min(pair[1].side);
                let line = |y: u32| {
                    pair.map(|c| &c.pixels[(y * c.side * 4) as usize..][..(side * 4) as usize])
                };
                let both: Vec<u8> = (0..side).flat_map(line).flatten().copied().collect();
                let extent = wgpu::Extent3d {
                    width: side * 2,
                    height: side,
                    depth_or_array_layers: 1,
                };
                save(
                    &out.join(format!("{snow}-{drive}-{rank}.png")),
                    extent,
                    &both,
                )?;
            }
        }
    }
    Ok(())
}
