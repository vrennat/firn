//! Clothes in motion: one row for each look, one column for each moment.
//! `SCENES=glide LOOKS=0,3 SPEED=25 CROSS=12 firn-app --capture cloth --out DIR --size 420x520`.
//!
//! | Variable | Meaning |
//! | --- | --- |
//! | `SCENES` | Of [`SCENES`]. `spin` is a 360 in a jump. For falls see `--capture run` |
//! | `LOOKS` | As for `--capture skier` |
//! | `SPEED` | At the start, m/s |
//! | `CROSS`, `ALONG` | Wind from the right and from behind, m/s |
//! | `GUSTS` | 0 to 1 |
//! | `EYES` | `play` for the game camera, `chase` closer up, or a view of `--capture skier` |
//! | `FROM`, `EVERY`, `COUNT` | First moment, s, frames from one to the next, and how many |
//! | `FPS` | Frames a second, 60 if not set |
//! | `FRAMES` | Set: a picture for each moment too, for a clip |
use super::skier::{Scene, Sheet, list, look};
use super::{Gpu, Renderer, Ride, read_pixels, save};
use crate::camera::View;
use firn_sim::{
    math::Pose,
    pilot::{Pilot, Plan},
    sim::{Setup, Spawn},
    snapshot::{SkierMode, Snapshot},
    test_hill::Lane,
};
use glam::{DQuat, DVec3};
use std::path::Path;

const SCENES: [&str; 4] = ["stand", "glide", "carve", "spin"];

fn number(name: &str, usual: f64) -> f64 {
    let set = std::env::var(name).ok();
    set.and_then(|v| v.parse().ok()).unwrap_or(usual)
}

/// A run that is the same every time, one drawn frame after another.
struct Take {
    scene: Scene,
    pilot: Pilot,
    kind: String,
    /// Where a jump or a wait began, and how long ago.
    held: Option<Snapshot>,
    since: f64,
}

impl Take {
    fn new(kind: &str) -> Result<Self, String> {
        let (plan, speed) = match kind {
            "stand" => (Plan::Glide, 0.),
            "glide" | "spin" => (Plan::Glide, 12.),
            "carve" => {
                let (stick, across) = (1., 0.9);
                (Plan::Links { stick, across }, 14.)
            }
            _ => return Err(format!("unknown scene {kind}, expected one of {SCENES:?}")),
        };
        // Runs go toward +Z, which has -X on the right.
        let setup = Setup {
            wind: DVec3::new(number("CROSS", 0.), 0., number("ALONG", 0.)),
            gusts: number("GUSTS", 0.),
            seed: 7,
            ..Default::default()
        };
        let mut ride =
            Ride::real_test_hill(Lane::Groomed, setup, Default::default(), Default::default());
        ride.restart(Some(Spawn {
            x: Lane::Groomed.centre(),
            z: 45.,
            speed: number("SPEED", speed),
            heading: DVec3::Z,
        }));
        Ok(Self {
            scene: Scene::of(ride),
            pilot: Pilot::new(plan, 43),
            kind: kind.into(),
            held: None,
            since: 0.,
        })
    }

    /// The next frame. `now` is the time since the start.
    fn step(&mut self, now: f64, dt: f64) {
        let wait = match self.kind.as_str() {
            "stand" => 0.5,
            "spin" => 0.8,
            _ => f64::INFINITY,
        };
        if now < wait {
            let (pilot, ride) = (&mut self.pilot, &mut self.scene.ride);
            let s = ride.advance_driven(dt, |r| pilot.drive(r.sim().unwrap(), &*r.hill), |_| {});
            self.scene.follow(s, dt);
            return;
        }
        let start = self.held.get_or_insert_with(|| self.scene.snapshot.clone());
        self.since += dt;
        let (t, mut s) = (self.since, start.clone());
        s.events.clear();
        s.time += t;
        s.tick += (t * 1000.) as u64;
        if self.kind == "stand" {
            // The pose has stopped travelling. Leaving the speed of the run
            // here would give a standing skier a headwind even in still air.
            s.velocity = DVec3::ZERO;
        } else if self.kind == "spin" {
            // 1.4 s off a lip that the Test Hill does not have, once around.
            let up = 7.;
            let flat = start.velocity * DVec3::new(1., 0.3, 1.);
            let by = flat * t + DVec3::Y * (up * t - 4.9 * t * t);
            let turn = DQuat::from_rotation_y((t / 1.1).min(1.) * std::f64::consts::TAU);
            let middle = start.com;
            let moved = |p: &mut Pose| {
                p.p = middle + turn * (p.p - middle) + by;
                p.q = turn * p.q;
            };
            s.mode = SkierMode::Airborne;
            s.velocity = flat + DVec3::Y * (up - 9.8 * t);
            s.com += by;
            moved(&mut s.pelvis);
            moved(&mut s.upper);
            s.boots.iter_mut().for_each(moved);
            s.skis.iter_mut().for_each(|k| {
                moved(&mut k.pose);
                k.load = 0.;
            });
        }
        self.scene.follow(s, dt);
    }

    /// Compare the view in play with the same angle closer up.
    fn view(&self, eye: &str) -> Result<View, String> {
        if eye == "play" {
            return self.scene.view("chase");
        }
        let mut view = self.scene.view(eye)?;
        if eye == "chase" {
            view.direction = (self.scene.snapshot.com - view.eye).normalize();
            (view.fov, view.roll) = (24., 0.);
        }
        Ok(view)
    }
}

pub(super) fn run(
    out: &Path,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let target = texture.create_view(&Default::default());
    let extent = texture.size();
    let looks = (list("LOOKS", &["0"]).iter().map(|n| look(n)))
        .collect::<Result<Vec<_>, _>>()?
        .concat();
    let eyes = list("EYES", &["chase"]);
    let dt = 1. / number("FPS", 60.);
    let (from, every) = (number("FROM", 1.5), number("EVERY", 5.) as usize);
    let count = number("COUNT", 8.) as usize;
    let each = std::env::var_os("FRAMES").is_some();
    let first = (from / dt) as usize;
    for kind in list("SCENES", &SCENES) {
        let mut sheet = Sheet::new(extent, count);
        for (row, look) in looks.iter().enumerate() {
            for eye in &eyes {
                renderer.wear(look);
                renderer.new_skier();
                let mut take = Take::new(&kind)?;
                for i in 0..first + (count - 1) * every.max(1) + 1 {
                    take.step(i as f64 * dt, dt);
                    // The last frames before the first picture settle the light.
                    if i + 3 < first {
                        renderer.wind(take.scene.ride.air());
                        renderer.animate(&take.scene.snapshot, &*take.scene.ride.hill);
                        continue;
                    }
                    let view = take.view(eye)?;
                    let Scene { ride, snapshot, .. } = &mut take.scene;
                    let size = [extent.width, extent.height];
                    renderer.draw(gpu, &target, size, ride, snapshot, view);
                    if i >= first && (i - first).is_multiple_of(every.max(1)) {
                        let pixels = read_pixels(gpu, texture, extent);
                        if each {
                            let k = (i - first) / every.max(1);
                            let name = format!("{kind}-{row}-{eye}-{k:03}.png");
                            save(&out.join(name), extent, &pixels)?;
                        }
                        sheet.push(pixels);
                    }
                }
                let s = &take.scene.snapshot;
                eprintln!("{kind} {eye}: {:.1} m/s, {:?}", s.velocity.length(), s.mode);
            }
        }
        sheet.save(&out.join(format!("{kind}.png")))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_pose_has_no_headwind_of_its_own() {
        let mut take = Take::new("stand").unwrap();
        take.scene.snapshot.velocity = DVec3::Z * 12.;
        take.step(0.5, 1. / 60.);
        assert_eq!(take.scene.snapshot.velocity, DVec3::ZERO);
    }
}
