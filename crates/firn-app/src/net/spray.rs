//! The snow that the other skier throws. It is worked out here from how their skis
//! move and how deep they are, as for one's own skis but coarser: spray costs much of
//! a frame when two throw it. The rate in a pose is no use, because it is that of one
//! tick, and most ticks press no new snow.

use firn_sim::{
    ski::{SkiPreset, SkiShape, launch},
    snapshot::{SkierMode, Snapshot},
    snow::{CELL, Parcel, SnowTuning, Thrown},
    terrain::Terrain,
};
use glam::DVec3;

/// Up to how far from the camera it is thrown this often, m and s. Farther off there
/// is none.
const BUDGET: [(f64, f64); 2] = [(25., 1. / 30.), (70., 1. / 12.)];
/// Slower than this, m/s, or less than this, kg/s for a ski, and the snow only falls
/// over.
const SLOW: f64 = 2.5;
const LITTLE: f64 = 0.01;

#[derive(Default)]
pub struct Spray {
    last: [Option<Cast>; 2],
}

struct Cast {
    time: f64,
    edge: [DVec3; 2],
}

impl Spray {
    /// What the skis of `s` have thrown since the last time, for a camera at `eye`.
    /// `time` is that of the player's own run.
    pub fn throw(
        &mut self,
        s: &Snapshot,
        skis: SkiPreset,
        (hill, snow): (&dyn Terrain, &SnowTuning),
        eye: DVec3,
        time: f64,
    ) -> Vec<(f64, Thrown)> {
        let far = s.com.distance(eye);
        let every = BUDGET.iter().find(|(reach, _)| far < *reach);
        let mut out = vec![];
        for (ski, last) in s.skis.iter().zip(&mut self.last) {
            let throws = s.mode == SkierMode::Skiing && ski.attached && ski.sinkage > 0.;
            let Some((_, every)) = every.filter(|_| throws) else {
                *last = None;
                continue;
            };
            // Another run, or a jump in its time.
            last.take_if(|l| !(0.0..0.3).contains(&(time - l.time)));
            let span = last.as_ref().map_or(*every, |l| time - l.time);
            if span < *every {
                continue;
            }
            let at = ski.pose.p;
            let normal = hill.surface(at.x, at.z).normal();
            let forward = ski.pose.forward().reject_from(normal).normalize_or_zero();
            let left = normal.cross(forward);
            let (slip, along) = (s.velocity.dot(left), s.velocity.dot(forward));
            if s.velocity.reject_from(normal).length() < SLOW {
                continue;
            }
            let bank = (2.5 * ski.edge_angle).clamp(-1., 1.);
            let to_left = (slip / 0.55 + bank).clamp(-1., 1.);
            let side = if to_left >= 0. { left } else { -left };
            let shape = SkiShape::preset(skis);
            let edge = [-shape.rise_from_tail, shape.rise_from_tip].map(|along| {
                let p = at + forward * along + side * shape.half_width(along);
                DVec3::new(p.x, hill.height(p.x, p.z), p.z)
            });
            let density = f64::from(hill.appearance(at.x, at.z).density);
            // What the solver moves aside of the snow that the ski comes over anew.
            let ploughing = (slip.abs() / 3.).min(1.);
            let moved =
                snow.displace_straight + (snow.displace_side - snow.displace_straight) * ploughing;
            // A tilted ski touches hard snow with a narrow edge only.
            let width = 2. * shape.half_width(0.);
            let tilt = ski.edge_angle.sin().abs();
            let touching = (ski.sinkage / tilt.max(1e-6)).min(width);
            let depth = ski.sinkage - 0.5 * tilt * touching;
            let cover = (touching / CELL).min(1.);
            let area =
                along.abs() * width + slip.abs() * (shape.rise_from_tail + shape.rise_from_tip);
            let rate = depth * cover * density * moved * area;
            if rate < LITTLE {
                continue;
            }
            let share = 0.5 + 0.5 * to_left.abs();
            let previous_edge = last.as_ref().map_or(edge, |l| l.edge);
            *last = Some(Cast { time, edge });
            out.push((
                time,
                Thrown {
                    parcel: Parcel {
                        position: (edge[0] + edge[1]) * 0.5,
                        velocity: launch(forward, side, normal, along, slip, bank, density),
                        mass: rate * share * span,
                        density,
                        age: 0.,
                    },
                    edge,
                    previous_edge,
                    span,
                },
            ));
        }
        out
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::net::tests::{TURNS, game, start};
    use crate::ride::Ride;
    use firn_sim::{
        pilot::{Pilot, Plan},
        sim::Spawn,
        test_hill::{Lane, TestHill},
    };

    #[test]
    fn the_spray_of_a_friend_keeps_to_its_budget() {
        let hill = TestHill::default();
        let mut s = Snapshot {
            mode: SkierMode::Skiing,
            velocity: DVec3::new(6., 0., 8.),
            ..Default::default()
        };
        for ski in &mut s.skis {
            (ski.attached, ski.sinkage) = (true, 1.);
        }
        let casts = |s: &Snapshot, far: f64, frame: f64| {
            let mut spray = Spray::default();
            let snow = SnowTuning::default();
            let on: (&dyn Terrain, _) = (&hill, &snow);
            let mut all = vec![];
            for i in 0..(1. / frame) as usize {
                let now = 5. + i as f64 * frame;
                all.extend(spray.throw(s, SkiPreset::Powder, on, DVec3::Z * far, now));
            }
            for (_, t) in &all {
                let p = t.parcel;
                assert!(p.velocity.is_finite() && p.velocity.length() < 60. && p.mass > 0.);
                assert!(t.edge[0].distance(t.edge[1]) < 2.);
            }
            all.len()
        };
        // Two skis for a second, at any number of frames.
        for frame in [1. / 240., 1. / 60., 1. / 20.] {
            let near = casts(&s, 5., frame);
            assert!((30..=62).contains(&near), "{near} at {frame}");
        }
        assert!((16..=26).contains(&casts(&s, 50., 1. / 60.)));
        assert_eq!(casts(&s, 90., 1. / 60.), 0);
        s.mode = SkierMode::Airborne;
        assert_eq!(casts(&s, 5., 1. / 60.), 0);
    }

    /// Against what the solver throws from the same skis.
    #[test]
    fn a_friend_throws_about_as_much_as_they_do_at_home() {
        for (name, lane, plan) in [
            ("firm, turns", Lane::Groomed, TURNS),
            ("firm, wild", Lane::Groomed, Plan::Random),
            ("powder, turns", Lane::Powder, TURNS),
            ("powder, wild", Lane::Powder, Plan::Random),
        ] {
            let mut own = game(Spawn {
                x: lane.centre(),
                ..start(12.)
            });
            let mut pilot = Pilot::new(plan, 43);
            let (mut spray, mut real, mut shown) = (Spray::default(), 0., 0.);
            own.take_pending_spray();
            for _ in 0..900 {
                let drive = |r: &Ride| pilot.drive(r.sim().unwrap(), &*r.hill);
                own.ride.advance_driven(1. / 60., drive, |_| ());
                let sim = own.ride.sim_mut().unwrap();
                real += sim
                    .spray
                    .drain_new()
                    .iter()
                    .map(|t| t.parcel.mass)
                    .sum::<f64>();
                let (sim, s) = (own.ride.sim().unwrap(), own.ride.sim().unwrap().snapshot());
                let skis = SkiPreset::AllMountain;
                let now = spray.throw(s, skis, (&*own.ride.hill, &sim.snow), s.com, s.time);
                shown += now.iter().map(|(_, t)| t.parcel.mass).sum::<f64>();
            }
            println!("{name}: {real:.1} kg from the solver, {shown:.1} kg here");
            assert!(real > 0.5 && (real / 3.0..real * 3.0).contains(&shown));
        }
    }
}
