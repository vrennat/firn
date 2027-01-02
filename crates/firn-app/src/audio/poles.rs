//! A ski pole tapping a solid prop. Only the drawn arms know where the poles
//! went. Play the hollow clack of a bare race wand, without a gate or a flag.
use super::MixVolumes;
use firn_sim::{
    math::closest,
    snapshot::{SimEvent, SkierMode, Snapshot},
    terrain::{ContactKind, ObstacleKind, Terrain},
};
use firn_world::course::poles::Knock;
use glam::DVec3;

type Shaft = [DVec3; 2];
const RADIUS: f64 = 0.008;

struct Frame {
    shafts: [Shaft; 2],
    time: f64,
    /// Ride start and whether the poses come from an instant replay.
    source: (u64, bool),
}

#[derive(Default)]
pub(super) struct Taps {
    last: Option<Frame>,
}

impl Taps {
    pub fn follow(
        &mut self,
        shafts: Option<[Shaft; 2]>,
        s: &Snapshot,
        hill: &dyn Terrain,
        source: (u64, bool),
        mix: MixVolumes,
    ) -> Option<Knock> {
        let audible = !mix.paused && mix.master > 0. && mix.snow > 0.;
        let Some(shafts) = shafts.filter(|_| audible && s.mode != SkierMode::Crashed) else {
            self.last = None;
            return None;
        };
        let old = self.last.replace(Frame {
            shafts,
            time: s.time,
            source,
        })?;
        let dt = s.time - old.time;
        if old.source != source || dt <= 0. || dt > 0.1 || s.events.contains(&SimEvent::Restart) {
            return None;
        }
        // A restart, seek or change of outfit can move the poles in one frame.
        let mut reach = 0_f64;
        let mut travel = [0_f64; 2];
        for i in 0..2 {
            for (a, b) in old.shafts[i].into_iter().zip(shafts[i]) {
                travel[i] = travel[i].max(a.distance(b));
                reach = reach.max(a.distance(s.com)).max(b.distance(s.com));
            }
        }
        if travel.into_iter().all(|d| d < dt) || reach > 10. {
            return None;
        }
        let mut best: Option<Knock> = None;
        let mut check = |axis: Shaft, radius| {
            for i in 0..2 {
                if travel[i] >= dt
                    && travel[i] <= 75. * dt + 0.035
                    && let Some(hit) = strike(old.shafts[i], shafts[i], travel[i], dt, axis, radius)
                    && best.is_none_or(|b| hit.speed > b.speed)
                {
                    best = Some(hit);
                }
            }
        };
        let (x, z) = (s.com.x, s.com.z);
        hill.contacts(x, z, reach + RADIUS, s.time, &mut |c| {
            // Marker also covers the cloth of a flag, much wider than its rod.
            if c.kind == ContactKind::Barrier || (c.kind == ContactKind::Marker && c.radius < 0.1) {
                check(c.axis, c.radius);
            }
        });
        hill.obstacles(x, z, reach + RADIUS, &mut |o| {
            let height = if o.kind == ObstacleKind::Tree {
                o.height
            } else {
                0.
            };
            check([o.position, o.position + DVec3::Y * height], o.radius);
        });
        best
    }
}

// A 4 cm marker can be between two pictures even at 240 Hz. No point of
// the shaft travels faster than its faster end. Skip the part of the sweep
// that cannot close the gap, then measure only the incoming normal speed.
fn strike(
    before: Shaft,
    after: Shaft,
    travel: f64,
    dt: f64,
    axis: Shaft,
    radius: f64,
) -> Option<Knock> {
    let [a, b] = before;
    let [da, db] = [after[0] - a, after[1] - b];
    let mut t = 0.;
    for _ in 0..12 {
        let shaft = [a + da * t, b + db * t];
        let (u, v) = closest(shaft, axis);
        let at = shaft[0].lerp(shaft[1], u);
        let delta = at - axis[0].lerp(axis[1], v);
        let gap = delta.length() - radius - RADIUS;
        if gap <= 0.0005 {
            let speed = -da.lerp(db, u).dot(delta.normalize_or_zero()) / dt;
            return (t > 0. && speed >= 1.).then_some(Knock {
                at,
                speed,
                panel: false,
            });
        }
        t += gap / travel;
        if t > 1. {
            break;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    // The pole passes broadside. Neither grip nor tip hits the post.
    fn pole(p: DVec3, z: f64) -> Shaft {
        [-0.5, 0.5].map(|x| p + DVec3::new(x, 1., z))
    }

    #[test]
    fn a_thin_post_can_pass_between_frames_but_not_beyond_the_tip() {
        let axis = [DVec3::ZERO, DVec3::Y * 2.];
        let sweep = |p, z: f64, end: f64| {
            strike(pole(p, z), pole(p, end), (end - z).abs(), 0.02, axis, 0.035)
        };
        let hit = sweep(DVec3::ZERO, -0.2, 0.2).unwrap();
        assert!((hit.speed - 20.).abs() < 1e-6 && !hit.panel);
        assert!(sweep(0.55 * DVec3::X, -0.2, 0.2).is_none());
        assert!(sweep(DVec3::ZERO, -0.04, 0.02).is_none()); // already touching
        assert!(sweep(DVec3::ZERO, -0.05, -0.04).is_none()); // gentle placement
    }

    #[test]
    fn only_sweep_between_audible_frames_of_the_same_run() {
        let hill = firn_sim::test_hill::TestHill::default();
        let mut tree = None;
        hill.obstacles(0., 0., 40., &mut |o| {
            if o.kind == ObstacleKind::Tree && tree.is_none() {
                tree = Some(o.position);
            }
        });
        let p = tree.unwrap();
        let mut taps = Taps::default();
        let on = MixVolumes::default();
        let mut pass = |time, z, source, mix, restart| {
            let mut s = Snapshot {
                time,
                com: p + DVec3::Y,
                ..Default::default()
            };
            if restart {
                s.events.push(SimEvent::Restart);
            }
            let shafts = [pole(p, z), pole(p + DVec3::X * 2., z)];
            taps.follow(Some(shafts), &s, &hill, source, mix).is_some()
        };
        let live = (1, false);
        let replay = (1, true);
        assert!(!pass(0., -0.35, live, on, false));
        assert!(pass(0.02, 0.35, live, on, false));
        assert!(!pass(0.04, -0.35, replay, on, false));
        assert!(pass(0.06, 0.35, replay, on, false));
        assert!(!pass(0.06, -0.35, replay, on, false));
        assert!(!pass(0.02, 0.35, replay, on, false));
        assert!(!pass(0.7, -0.35, replay, on, false));
        assert!(!pass(1., -0.35, live, on, false));
        assert!(!pass(1.02, 0.35, live, on, true));
        assert!(!pass(1.04, -0.35, (2, false), on, false));
        for mute in [
            MixVolumes { paused: true, ..on },
            MixVolumes { master: 0., ..on },
            MixVolumes { snow: 0., ..on },
        ] {
            assert!(!pass(2., -0.35, live, on, false));
            assert!(!pass(2.02, 0.35, live, mute, false));
            assert!(!pass(2.04, -0.35, live, on, false));
        }
    }
}
