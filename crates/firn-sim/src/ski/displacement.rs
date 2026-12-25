//! Snow lifted by the shovel and tail. Keep the two sources separate and
//! send the drawing code the actual sweep of each edge between releases.

use super::{Body, SkiReport, SkiShape};
use crate::math::{Pose, clamp, fmax, fmin, smoothstep};
use crate::snow::{Parcel, SnowTiles, Spray, Thrown};
use crate::terrain::Terrain;
use glam::DVec3;

/// Mass and its first moments, accumulated over a short strip of track.
#[derive(Clone, Debug, Default)]
struct Batch {
    mass: f64,
    density: f64,
    position: DVec3,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Displacement {
    lifted: [Batch; 2],
    elapsed: f64,
    /// Tip, waist and tail on the left and right edges.
    previous: Option<[[DVec3; 3]; 2]>,
}

impl Displacement {
    pub fn lift(&mut self, s: f64, position: DVec3, mass: f64, density: f64) {
        let batch = &mut self.lifted[usize::from(s < 0.)];
        batch.mass += mass;
        batch.density += density * mass;
        batch.position += position * mass;
    }

    pub fn mass(&self) -> f64 {
        self.lifted[0].mass + self.lifted[1].mass
    }

    /// Leave a partial batch in its own track when the ski loses contact
    /// or the skier moves to another part of the hill.
    pub fn settle(&mut self, tiles: &mut SnowTiles) {
        for batch in &self.lifted {
            if batch.mass > 0. {
                let p = batch.position / batch.mass;
                tiles.deposit(p.x, p.z, batch.mass, 0.1, 200.);
            }
        }
        *self = Self::default();
    }

    pub fn release(
        &mut self,
        shape: &SkiShape,
        body: &Body,
        pose: Pose,
        report: &SkiReport,
        normal: DVec3,
        terrain: &dyn Terrain,
        tiles: &mut SnowTiles,
        spray: &mut Spray,
        dt: f64,
    ) {
        if !report.contact {
            self.settle(tiles);
            return;
        }
        self.elapsed += dt;
        if self.elapsed < 0.014 {
            return;
        }
        let span = core::mem::take(&mut self.elapsed);
        if self.mass() == 0. {
            self.previous = None;
            return;
        }

        // Work in the slope plane even when a ski is rolled or its nose
        // is riding above a deeply buried boot. Loose snow clears the rim
        // of the trench, never the bottom of it.
        let left = normal.cross(pose.forward()).normalize_or(pose.left());
        let forward = left.cross(normal);
        let surface = |mut p: DVec3, tiles: &SnowTiles| {
            p.y = terrain.height(p.x, p.z) + fmax(0., tiles.height_change(p.x, p.z)) + 0.018;
            p
        };
        let edges = [1., -1.].map(|side| {
            [shape.wide_tip, 0., -shape.wide_tail].map(|s| {
                let point = pose.p + forward * s + left * (side * (shape.half_width(s) + 0.01));
                surface(point, tiles)
            })
        });
        let previous = self.previous.replace(edges).unwrap_or(edges);
        for (i, batch) in core::mem::take(&mut self.lifted).into_iter().enumerate() {
            if batch.mass <= 0. {
                continue;
            }
            let density = batch.density / batch.mass;
            // The tail can be moving in the opposite direction to the
            // shovel during a pivot. Use the velocity where snow was cut.
            let velocity = body.velocity_at(batch.position / batch.mass);
            let slip = velocity.dot(left);
            let along = velocity.dot(forward);
            let speed = velocity.reject_from(normal).length();
            let bank = clamp(2.5 * report.edge_angle, -1., 1.);
            let to_left = 0.5 + 0.5 * clamp(slip / 0.55 + bank, -1., 1.);
            for (j, share) in [to_left, 1. - to_left].into_iter().enumerate() {
                let mass = batch.mass * share;
                if mass <= 0. {
                    continue;
                }
                let side = if j == 0 { left } else { -left };
                let strip = |edge: [DVec3; 3]| [edge[i], edge[i + 1]];
                let edge = strip(edges[j]);
                let centre = (edge[0] + edge[1]) * 0.5;
                if speed < 2.5 || mass < 1e-5 {
                    let berm = centre + side * 0.05;
                    tiles.deposit(berm.x, berm.z, mass, 0.08, 200.);
                    continue;
                }
                // Split displaced mass between pushed lateral snow berm along the outside edge
                // and airborne spray rooster tail (conserving total mass exactly).
                let soft = 1.0 - smoothstep(100.0, 380.0, density);
                let air_share = clamp(
                    smoothstep(2.0, 14.0, speed) * (0.46 + 0.30 * soft)
                        + 0.14 * clamp(slip.abs() / 6.0, 0.0, 1.0),
                    0.25,
                    0.82,
                );
                let mut berm_mass = mass * (1.0 - air_share);
                let spray_mass = mass - berm_mass;
                // On steep faces (>32 deg) in soft snow, part of the cut berm sluffs downhill.
                if normal.y < 0.848 && density < 250.0 && berm_mass > 1e-4 {
                    let steep = smoothstep(0.848, 0.65, normal.y);
                    let sluff_mass = berm_mass * (0.42 * steep);
                    berm_mass -= sluff_mass;
                    let downhill = (-DVec3::Y).reject_from(normal).normalize_or(forward);
                    let sluff_pos = surface(centre + side * 0.09, tiles);
                    spray.throw(Thrown {
                        parcel: Parcel {
                            position: sluff_pos,
                            velocity: downhill * (2.4 + 2.2 * steep) + side * 0.45 + normal * 0.18,
                            mass: sluff_mass,
                            density,
                            age: 0.0,
                        },
                        edge,
                        previous_edge: strip(previous[j]),
                        span,
                    });
                }
                if berm_mass > 0.0 {
                    let berm = centre + side * 0.075;
                    tiles.deposit(
                        berm.x,
                        berm.z,
                        berm_mass,
                        0.085,
                        fmax(density * 1.12, 190.0),
                    );
                }
                if spray_mass > 1e-6 {
                    let position = surface(centre, tiles);
                    let velocity = launch(forward, side, normal, along, slip, bank, density);
                    spray.throw(Thrown {
                        parcel: Parcel {
                            position,
                            velocity,
                            mass: spray_mass,
                            density,
                            age: 0.,
                        },
                        edge,
                        previous_edge: strip(previous[j]),
                        span,
                    });
                }
            }
        }
    }
}

/// Retain part of the ski's forward motion. The fan opens with lateral
/// cutting speed. A running edge chips dense snow low, powder rolls higher.
pub fn launch(
    forward: DVec3,
    side: DVec3,
    normal: DVec3,
    along: f64,
    slip: f64,
    bank: f64,
    density: f64,
) -> DVec3 {
    let soft = 1. - smoothstep(100., 370., density);
    let run = fmin(along.abs(), 28.);
    let cut = fmin(slip.abs(), 12.);
    let out = 0.3 + run * (0.035 + 0.04 * bank.abs()) + 0.82 * cut;
    // A hard edge cuts a thin sheet even on packed snow. Its upward
    // speed follows the cross-ski motion. Ice breaks into lower chips.
    let chip = smoothstep(500., 600., density);
    let lift = (0.25 + run * (0.065 + 0.04 * bank.abs())) * (0.56 + 0.6 * soft)
        + cut * (0.24 + 0.04 * soft - 0.1 * chip);
    forward * (0.38 * along) + side * out + normal * fmin(lift, 4.5)
}
