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
                    let mut thrown = Thrown {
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
                    };
                    let kg_per_m = mass / (speed * span);
                    if let Some(mut bow) =
                        peel(&mut thrown, i == 0, kg_per_m, forward, normal, along)
                    {
                        bow.parcel.position = surface(bow.parcel.position, tiles);
                        spray.throw(bow);
                    }
                    spray.throw(thrown);
                }
            }
        }
    }
}

/// The upturned end carries some loose snow with the ski until it peels
/// off. On a switch turn the tail leads. Both strips keep the full sweep
/// in time, but the bow only leaves the leading third of the loaded edge.
fn peel(
    rest: &mut Thrown,
    tip: bool,
    kg_per_m: f64,
    forward: DVec3,
    normal: DVec3,
    along: f64,
) -> Option<Thrown> {
    if tip != (along > 0.) {
        return None;
    }
    let loose = 1. - smoothstep(112., 210., rest.parcel.density);
    let running = smoothstep(4., 10., along.abs());
    let load = smoothstep(0.012, 0.15, kg_per_m);
    let share = 0.22 * loose * running * load;
    if share <= 0. {
        return None;
    }

    let front = |[a, b]: [DVec3; 2]| {
        if tip {
            [a, a.lerp(b, 0.32)]
        } else {
            [a.lerp(b, 0.68), b]
        }
    };
    let mut bow = *rest;
    bow.edge = front(bow.edge);
    bow.previous_edge = front(bow.previous_edge);
    bow.parcel.position = (bow.edge[0] + bow.edge[1]) * 0.5;

    // Shift momentum from the rest of the spray, keeping the original
    // mass and net impulse on each side of each ski.
    let extra =
        forward * (0.57 * along) + normal * fmin(1.05, 4.75 - rest.parcel.velocity.dot(normal));
    bow.parcel.mass *= share;
    bow.parcel.velocity += extra;
    rest.parcel.mass *= 1. - share;
    rest.parcel.velocity -= extra * (share / (1. - share));
    Some(bow)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bow_follows_the_leading_end_and_conserves_total_impulse() {
        let forward = DVec3::new(0., -0.6, 0.8);
        let normal = DVec3::new(0., 0.8, 0.6);
        for along in [16_f64, -16.] {
            let tip = along > 0.;
            let at = forward * along.signum();
            let edge = if tip {
                [at, DVec3::ZERO]
            } else {
                [DVec3::ZERO, at]
            };
            let velocity = launch(forward, DVec3::X, normal, along, 4., 0.65, 110.);
            let step = forward * (0.014 * along);
            let mut rest = Thrown {
                parcel: Parcel {
                    position: 0.5 * at,
                    velocity,
                    mass: 0.08,
                    density: 110.,
                    age: 0.,
                },
                edge,
                previous_edge: edge.map(|p| p - step),
                span: 0.014,
            };
            let original = rest;
            for (end, load) in [(!tip, 0.4), (tip, 0.01)] {
                assert!(peel(&mut rest, end, load, forward, normal, along).is_none());
                assert_eq!(rest, original);
            }
            let bow = peel(&mut rest, tip, 0.4, forward, normal, along).unwrap();
            let sum = bow.parcel.mass + rest.parcel.mass;
            let impulse =
                bow.parcel.velocity * bow.parcel.mass + rest.parcel.velocity * rest.parcel.mass;
            assert!((sum - original.parcel.mass).abs() < 1e-14);
            assert!(impulse.distance(velocity * original.parcel.mass) < 1e-13);
            assert!((bow.parcel.mass / sum - 0.22).abs() < 1e-12);
            assert!(bow.parcel.position.dot(at) > 0.8);
            assert!((bow.parcel.velocity.dot(forward) - 0.95 * along).abs() < 1e-12);
            for (i, point) in bow.edge.iter().enumerate() {
                assert!(point.distance(bow.previous_edge[i] + step) < 1e-12);
            }
        }
    }
}
