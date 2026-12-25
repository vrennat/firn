//! The snow that the other skier throws. Their poses say how much, and the rest is
//! worked out here as for one's own skis, only coarser: spray costs much of a frame
//! when two throw it.

use firn_sim::{
    ski::{SkiPreset, SkiShape, launch},
    snapshot::{SkierMode, Snapshot},
    snow::{Parcel, Thrown},
    terrain::Terrain,
};
use glam::DVec3;

/// Up to how far from the camera it is thrown this often, m and s. Farther off there
/// is none.
const BUDGET: [(f64, f64); 2] = [(25., 1. / 30.), (70., 1. / 12.)];
/// Slower than this, m/s, or less than this, kg/s, and the snow only falls over.
const SLOW: f64 = 2.5;
const LITTLE: f64 = 0.3;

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
        hill: &dyn Terrain,
        eye: DVec3,
        time: f64,
    ) -> Vec<(f64, Thrown)> {
        let far = s.com.distance(eye);
        let every = BUDGET.iter().find(|(reach, _)| far < *reach);
        let mut out = vec![];
        for (ski, last) in s.skis.iter().zip(&mut self.last) {
            let throws = s.mode == SkierMode::Skiing && ski.attached && ski.spray_rate > LITTLE;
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
            let share = 0.5 + 0.5 * to_left.abs();
            let previous_edge = last.as_ref().map_or(edge, |l| l.edge);
            *last = Some(Cast { time, edge });
            out.push((
                time,
                Thrown {
                    parcel: Parcel {
                        position: (edge[0] + edge[1]) * 0.5,
                        velocity: launch(forward, side, normal, along, slip, bank, density),
                        mass: ski.spray_rate * share * span,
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
    use firn_sim::test_hill::TestHill;

    #[test]
    fn the_spray_of_a_friend_keeps_to_its_budget() {
        let hill = TestHill::default();
        let mut s = Snapshot {
            mode: SkierMode::Skiing,
            velocity: DVec3::new(6., 0., 8.),
            ..Default::default()
        };
        for ski in &mut s.skis {
            (ski.attached, ski.spray_rate) = (true, 1e3);
        }
        let casts = |s: &Snapshot, far: f64, frame: f64| {
            let mut spray = Spray::default();
            let mut all = vec![];
            for i in 0..(1. / frame) as usize {
                let now = 5. + i as f64 * frame;
                all.extend(spray.throw(s, SkiPreset::Powder, &hill, DVec3::Z * far, now));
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
}
