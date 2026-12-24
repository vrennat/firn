//! Contact sheets of the skier: one row for each pose, one column for each side.
//! `POSES=turn,crash VIEWS=front,chase firn-app --capture skier --out DIR --size 420x520`.
//! `--size` is one picture of the sheet. `LOOKS=all` or a list of places in
//! `data/looks.ron`, `random7` or text codes makes a row for each look, and
//! `COLUMNS=5` puts so many pictures side by side.
use super::{Camera, Gpu, Renderer, Ride, read_pixels, save};
use crate::camera::View;
use crate::character::look::{Look, presets};
use firn_sim::{
    math::Pose,
    pilot::{Pilot, Plan},
    sim::Spawn,
    skier::SkierTuning,
    snapshot::{SkierMode, Snapshot},
    test_hill::Lane,
};
use glam::DVec3;
use std::path::Path;

const DT: f64 = 1. / 60.;

pub(super) const POSES: [&str; 7] = ["stand", "glide", "turn", "tuck", "stop", "air", "crash"];
pub(super) const VIEWS: [&str; 6] = ["front", "quarter", "side", "back", "close", "chase"];

/// A moment of a real run, reached the same way every time.
pub(super) struct Scene {
    pub ride: Ride,
    pub snapshot: Snapshot,
    chase: View,
}

impl Scene {
    pub fn new(pose: &str, renderer: &mut Renderer) -> Result<Self, String> {
        let (plan, seconds, speed) = match pose {
            "stand" => (Plan::Glide, 0.7, 0.),
            "glide" | "air" => (Plan::Glide, 1.6, 9.),
            "turn" => (Plan::Hold(0.55), 2.6, 12.),
            "tuck" => (Plan::Schuss, 2., 13.),
            "stop" => (Plan::Stop, 2.3, 10.),
            "crash" => (Plan::Random, 12., 17.),
            _ => return Err(format!("unknown pose {pose}, expected one of {POSES:?}")),
        };
        let mut tune = SkierTuning::default();
        if pose == "crash" {
            tune.balance = [0.; 2];
            tune.steady.side[1] = 0.;
            tune.steady.fore[1] = 0.;
            tune.steady.body = 0.;
            tune.steady.skis[2] = 0.;
            tune.steady.step[2] = 0.;
            tune.steady.hold[1] = 0.;
        }
        let mut ride =
            Ride::real_test_hill(Lane::Groomed, Default::default(), tune, Default::default());
        ride.restart(Some(Spawn {
            x: Lane::Groomed.centre(),
            z: if pose == "crash" { 194. } else { 45. },
            speed,
            heading: DVec3::Z,
        }));
        let mut pilot = Pilot::new(plan, 43);
        let mut camera = Camera::default();
        let mut snapshot = ride.snapshot().clone();
        let mut chase = camera.update(
            &snapshot,
            &*ride.hill,
            0.,
            Default::default(),
            Default::default(),
        );
        renderer.new_skier();
        let mut fell = None;
        for frame in 0..(seconds / DT) as usize {
            snapshot = ride.advance_driven(DT, |r| pilot.drive(r.sim().unwrap(), &*r.hill), |_| {});
            renderer.animate(&snapshot, &*ride.hill);
            chase = camera.update(
                &snapshot,
                &*ride.hill,
                DT,
                Default::default(),
                Default::default(),
            );
            if snapshot.mode == SkierMode::Crashed {
                let since = *fell.get_or_insert(frame);
                if frame - since > 34 {
                    break;
                }
            }
        }
        if pose == "air" {
            // A clean jump off an edge that the Test Hill does not have.
            for i in 1..=24 {
                let t = f64::from(i) * DT;
                let mut s = snapshot.clone();
                s.mode = SkierMode::Airborne;
                s.time += t;
                s.tick += i as u64 * 17;
                let rise = DVec3::Y * (5.4 * t - 4.9 * t * t);
                let move_by = snapshot.velocity * t * DVec3::new(1., 0.3, 1.) + rise;
                let up = |p: &mut Pose, more: f64| p.p += move_by + DVec3::Y * more;
                let fold = 0.14 * (t * 5.).min(1.);
                up(&mut s.pelvis, 0.);
                up(&mut s.upper, 0.);
                s.boots.iter_mut().for_each(|b| up(b, fold));
                s.skis.iter_mut().for_each(|k| {
                    up(&mut k.pose, fold);
                    k.load = 0.;
                });
                s.com += move_by;
                renderer.animate(&s, &*ride.hill);
                if i == 24 {
                    chase.eye += move_by - rise * 0.4;
                    snapshot = s;
                }
            }
        }
        Ok(Self {
            ride,
            snapshot,
            chase,
        })
    }

    pub fn view(&self, name: &str) -> Result<View, String> {
        let s = &self.snapshot;
        let fallen = s.mode == SkierMode::Crashed;
        let front = if fallen {
            s.velocity
        } else {
            s.pelvis.q * DVec3::Z
        };
        let front = (front * DVec3::new(1., 0., 1.)).normalize_or(DVec3::Z);
        let left = DVec3::Y.cross(front);
        let feet = (s.boots[0].p + s.boots[1].p) * 0.5;
        let middle = if fallen {
            s.pelvis.p
        } else {
            feet.lerp(s.upper.p, 0.62)
        };
        let from = |along: f64, side: f64, up: f64, fov: f64, at: DVec3| {
            let offset = front * along + left * side + DVec3::Y * up;
            let mut eye = at + offset;
            eye.y = eye.y.max(self.ride.hill.height(eye.x, eye.z) + 0.25);
            View {
                eye,
                direction: (at - eye).normalize(),
                fov,
                roll: 0.,
            }
        };
        Ok(match name {
            "front" => from(4.6, 0.25, 0.55, 28., middle),
            "quarter" => from(3.4, -3.2, 0.7, 28., middle),
            "side" => from(0.1, -4.7, 0.45, 28., middle),
            "back" => from(-4.6, -0.4, 0.8, 28., middle),
            "close" => from(1.5, -0.95, 0.3, 32., s.upper.p + DVec3::Y * 0.17),
            "far" => from(-11., 5., 3., 28., middle),
            "chase" => self.chase,
            _ => return Err(format!("unknown view {name}, expected one of {VIEWS:?}")),
        })
    }
}

/// Pictures of one size put together in rows.
pub(super) struct Sheet {
    cell: [usize; 2],
    columns: usize,
    cells: Vec<Vec<u8>>,
}

impl Sheet {
    pub fn new(cell: wgpu::Extent3d, columns: usize) -> Self {
        Self {
            cell: [cell.width as usize, cell.height as usize],
            columns: columns.max(1),
            cells: vec![],
        }
    }

    pub fn push(&mut self, pixels: Vec<u8>) {
        self.cells.push(pixels);
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let [w, h] = self.cell;
        let columns = self.columns.min(self.cells.len().max(1));
        let rows = self.cells.len().div_ceil(columns);
        let mut all = vec![255; w * columns * h * rows * 4];
        for (i, cell) in self.cells.iter().enumerate() {
            let (left, top) = (i % columns * w, i / columns * h);
            for (y, row) in cell.chunks_exact(w * 4).enumerate() {
                let at = ((top + y) * w * columns + left) * 4;
                all[at..at + w * 4].copy_from_slice(row);
            }
        }
        let extent = wgpu::Extent3d {
            width: (w * columns) as u32,
            height: (h * rows) as u32,
            depth_or_array_layers: 1,
        };
        save(path, extent, &all)
    }
}

/// A comma-separated list from the environment.
fn list(name: &str, all: &[&str]) -> Vec<String> {
    match std::env::var(name) {
        Ok(v) => v.split(',').map(|s| s.trim().to_owned()).collect(),
        Err(_) => all.iter().map(|s| (*s).to_owned()).collect(),
    }
}

/// A place in the list of presets, `random` with a seed, or a text code.
fn look(name: &str) -> Result<Look, String> {
    if let Some(seed) = name.strip_prefix("random") {
        return Ok(Look::random(seed.parse().unwrap_or(0)));
    }
    let preset = name.parse().ok().and_then(|i: usize| presets().get(i));
    match preset {
        Some(preset) => Ok(preset.look),
        None => Look::from_code(name).map_err(|e| format!("{name}: {e}")),
    }
}

pub(super) fn run(
    out: &Path,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let views = list("VIEWS", &VIEWS);
    let target = texture.create_view(&Default::default());
    let extent = texture.size();
    let looks = match std::env::var("LOOKS").as_deref() {
        Ok("all") => presets().iter().map(|p| p.look).collect(),
        Ok(_) => list("LOOKS", &[])
            .iter()
            .map(|n| look(n))
            .collect::<Result<_, _>>()?,
        Err(_) => vec![Look::default()],
    };
    let columns = std::env::var("COLUMNS").ok().and_then(|v| v.parse().ok());
    let mut sheet = Sheet::new(extent, columns.unwrap_or(views.len()));
    let poses = list("POSES", &POSES);
    let rows = (poses.iter()).flat_map(|p| looks.iter().map(move |l| (p, l)));
    for (pose, look) in rows {
        renderer.wear(look);
        let mut scene = Scene::new(pose, &mut renderer)?;
        for name in &views {
            let view = scene.view(name)?;
            // The second picture has settled light and shadows.
            for _ in 0..2 {
                renderer.camera_cut();
                renderer.draw(
                    gpu,
                    &target,
                    [extent.width, extent.height],
                    &mut scene.ride,
                    &scene.snapshot,
                    view,
                );
            }
            sheet.push(read_pixels(gpu, texture, extent));
        }
    }
    let path = out.join("skier.png");
    sheet.save(&path)?;
    println!("{}", path.display());
    Ok(())
}
