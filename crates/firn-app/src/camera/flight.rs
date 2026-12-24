//! The camera of a long flight. It eases back and lower, so that the ground falls
//! away, looks down the path to where the skier comes down, and closes in again
//! with the landing. On a hop it stays where it is.

use crate::fall::touchdown;
use firn_sim::{
    math::{lerp, smoothstep},
    snapshot::{SkierMode, Snapshot},
    terrain::Terrain,
};
use glam::DVec3;
use serde::{Deserialize, Serialize};

/// How the views change in the air. Every view takes its own share, `Rig::aloft`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tuning {
    /// Flights from this to that long, s: from one that the camera only follows to
    /// one with everything below.
    pub from: [f64; 2],
    /// How long it takes to ease out there, s, and to come back after the landing.
    pub ease: [f64; 2],
    /// Farther behind and lower than on the snow, m.
    pub back: f64,
    pub down: f64,
    /// Looks further down, degrees, and wider, degrees.
    pub tilt: f64,
    pub wide: f64,
    /// Share of the way from the path to the landing that it looks, early and late,
    /// and the steepest it looks down, degrees.
    pub toward: [f64; 2],
    pub steepest: f64,
    /// The skier may leave its height by this much, m, so that he is seen to
    /// rise and to drop.
    pub slack: f64,
    /// On the snow it looks down a slope this much steeper than the skier can
    /// follow, rad, and no more. The rest is an edge to fly over.
    pub edge: f64,
}

/// Which way a skier goes in the next `far` metres without snow below, up from
/// level, rad.
pub fn path(v: DVec3, far: f64) -> f64 {
    let secs = far / v.x.hypot(v.z).max(0.5);
    ((v.y - 4.905 * secs) * secs / far).atan()
}

/// How far ahead the end of a flight is looked for, s.
const FORESEE: f64 = 8.;

/// The flight as the camera takes it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Flight {
    time: f64,
    /// All of it, s, as far as can be told.
    whole: f64,
    pull: DVec3,
    last: DVec3,
    /// Share of the change it has taken on, 0 to 1, and how fast that changes.
    share: f64,
    rate: f64,
    /// Which way to look, up from level, rad.
    pitch: f64,
}

impl Flight {
    pub fn step(&mut self, c: &Tuning, s: &Snapshot, terrain: &dyn Terrain, dt: f64) {
        let off = s.mode == SkierMode::Airborne;
        let change = (s.velocity - self.last) / dt.max(1e-4);
        self.last = s.velocity;
        let mut to = 0.;
        if off {
            if self.time == 0. {
                self.pull = DVec3::NEG_Y * 9.81;
                self.whole = 0.;
            }
            self.time += dt;
            if change.length() < 40. {
                self.pull += (change - self.pull) * (1. - (-dt / 0.2).exp());
            }
            let skis = (s.skis[0].pose.p + s.skis[1].pose.p) * 0.5;
            let ground = |x, z| terrain.height(x, z);
            let end = touchdown(skis, s.velocity, self.pull, &ground, FORESEE);
            let left = end.map_or(FORESEE, |e| e.secs);
            let whole = self.time + left;
            if self.whole == 0. {
                self.whole = whole;
            }
            self.whole += (whole - self.whole) * (1. - (-dt / 0.15).exp());
            to = smoothstep(c.from[0], c.from[1], self.whole);
            let down = |v: DVec3| v.y.atan2(v.x.hypot(v.z).max(0.5));
            let path = down(s.velocity);
            let place = end.map_or(path, |e| {
                // Close to the snow the way there and the path are the same.
                let far = smoothstep(0.1, 0.5, e.secs);
                lerp(path, down(e.place - skis), far)
            });
            let far = (self.time / self.whole.max(0.1)).min(1.);
            let share = lerp(c.toward[0], c.toward[1], smoothstep(0.1, 0.7, far));
            self.pitch = lerp(path, place, share).max(-c.steepest.to_radians());
        } else {
            self.time = 0.;
        }
        // A spring without a swing: no jerk when it starts, none when it ends.
        let w = 3.4 / c.ease[usize::from(!off)].max(0.05);
        let b = self.rate + w * (self.share - to);
        let e = (-w * dt).exp();
        self.share = to + (self.share - to + b * dt) * e;
        self.rate = (self.rate - b * w * dt) * e;
    }

    /// How much of the change a view that takes `aloft` of it shows now.
    pub fn share(&self, aloft: f64) -> f64 {
        self.share.clamp(0., 1.) * aloft
    }

    /// Which way to look in the air for a view that would look `usual`, rad.
    pub fn pitch(&self, usual: f64, aloft: f64) -> f64 {
        lerp(usual, self.pitch, self.share(aloft))
    }
}

#[cfg(test)]
mod tests {
    use crate::camera::{Camera, Mode, View};
    use firn_sim::{
        input::InputFrame,
        snapshot::{SkierMode, Snapshot},
        snow::{ContactProfile, SurfaceDesc},
        terrain::{Bounds, Obstacle, SurfacePoint, Terrain},
    };
    use glam::{DVec2, DVec3};

    /// An easy slope that ends at a cliff, with a steeper one below.
    #[derive(Clone, Copy)]
    struct Cliff {
        deep: f64,
        below: f64,
    }

    const HIGH: Cliff = Cliff {
        deep: 32.,
        below: 0.6,
    };
    const LOW: Cliff = Cliff {
        deep: 6.,
        below: 0.6,
    };
    const ROLL: Cliff = Cliff {
        deep: 0.1,
        below: 0.3,
    };

    const LIP: f64 = 200.;

    impl Terrain for Cliff {
        fn surface(&self, _: f64, z: f64) -> SurfacePoint {
            let (dhdz, height) = if z < LIP {
                (-0.2, -0.2 * z)
            } else {
                (-self.below, -0.2 * LIP - self.deep - self.below * (z - LIP))
            };
            SurfacePoint {
                height,
                dhdx: 0.,
                dhdz,
            }
        }
        fn profile(&self, _: f64, _: f64, _: &mut ContactProfile) {}
        fn appearance(&self, _: f64, _: f64) -> SurfaceDesc {
            SurfaceDesc::default()
        }
        fn obstacles(&self, _: f64, _: f64, _: f64, _: &mut dyn FnMut(&Obstacle)) {}
        fn bounds(&self) -> Bounds {
            Bounds {
                min_x: -1e3,
                min_z: -1e3,
                max_x: 1e3,
                max_z: 1e3,
            }
        }
    }

    /// One picture of the ride: the time since the lip, how long the flight is, the
    /// skier, the place where they land, and the view.
    struct Shot {
        t: f64,
        secs: f64,
        com: DVec3,
        landing: DVec3,
        view: View,
    }

    /// Over the edge at 20 m/s, with the camera behind.
    fn over(mode: Mode, hill: Cliff, aloft: Option<f64>) -> Vec<Shot> {
        let mut camera = Camera {
            mode,
            ..Camera::default()
        };
        for rig in [&mut camera.cfg.chase, &mut camera.cfg.action] {
            rig.aloft = aloft.unwrap_or(rig.aloft);
        }
        let v = DVec3::new(0., -4., 20.);
        // Where the path comes down on the slope below.
        let fall = |t: f64| -0.2 * LIP - 4. * t - 4.905 * t * t;
        let secs = (1..)
            .map(|i| f64::from(i) * 1e-3)
            .find(|&t| fall(t) < hill.height(0., LIP + 20. * t))
            .unwrap();
        let landing = DVec3::new(0., fall(secs), LIP + 20. * secs);
        let dt = 1. / 60.;
        (-180..=((secs + 2.) / dt) as i32)
            .map(|i| {
                let t = f64::from(i) * dt;
                let air = (0. ..secs).contains(&t);
                let (feet, velocity) = if t < 0. {
                    (DVec3::new(0., -0.2 * (LIP + 20. * t), LIP + 20. * t), v)
                } else if air {
                    let p = DVec3::new(0., fall(t), LIP + 20. * t);
                    (p, v - DVec3::Y * 9.81 * t)
                } else {
                    let on = DVec3::new(0., -20. * hill.below, 20.);
                    (landing + on * (t - secs), on)
                };
                let mut s = Snapshot {
                    time: 3. + t,
                    velocity,
                    com: feet + DVec3::Y * 0.9,
                    ..Default::default()
                };
                s.pelvis.p = s.com;
                s.upper.p = s.com + DVec3::Y * 0.4;
                s.boots.iter_mut().for_each(|b| b.p = feet);
                s.skis.iter_mut().for_each(|k| k.pose.p = feet);
                s.mode = if air {
                    SkierMode::Airborne
                } else {
                    SkierMode::Skiing
                };
                let view = camera.update(&s, &hill, dt, InputFrame::default(), DVec2::ZERO);
                Shot {
                    t,
                    secs,
                    com: s.com,
                    landing,
                    view,
                }
            })
            .collect()
    }

    fn away(s: &Shot) -> f64 {
        (s.view.eye - s.com).length()
    }

    fn at(shots: &[Shot], t: f64) -> &Shot {
        shots.iter().find(|s| s.t >= t).unwrap()
    }

    #[test]
    fn a_long_flight_shows_its_height_and_where_it_ends() {
        for mode in [Mode::Action, Mode::Chase] {
            let shots = over(mode, HIGH, None);
            let secs = shots[0].secs;
            assert!(secs > 3., "{secs:.1} s is not long");
            let usual = away(at(&shots, -0.1));
            let far = away(at(&shots, 0.6 * secs));
            let after = away(shots.last().unwrap());
            println!("{mode:?}, {secs:.1} s: {usual:.1} m away, {far:.1} in the air, {after:.1}");
            assert!(far > usual + 1.2, "stays as close as on the snow");
            assert!((after - usual).abs() < 0.5, "does not come back");
            for s in &shots {
                let inside = |p: DVec3| {
                    let at = s.view.project_uv(p, 3024. / 1964.);
                    at.is_some_and(|(x, y)| (0.03..0.97).contains(&x) && (0.03..0.97).contains(&y))
                };
                assert!(inside(s.com), "{mode:?}: lost the skier at {:.2} s", s.t);
                // With a second and more to go the player sees the landing.
                if s.t > 0.4 * s.secs && s.t < s.secs {
                    assert!(inside(s.landing), "{mode:?}: no landing at {:.2} s", s.t);
                }
            }
        }
    }

    #[test]
    fn it_eases_there_and_back_without_a_jerk() {
        for (mode, hill) in [
            (Mode::Chase, LOW),
            (Mode::Chase, HIGH),
            (Mode::Action, LOW),
            (Mode::Action, HIGH),
        ] {
            let shots = over(mode, hill, None);
            let mut worst = [[0_f64; 2]; 2];
            for w in shots[60..].windows(2) {
                let moved = (w[1].view.eye - w[1].com) - (w[0].view.eye - w[0].com);
                let turned = w[0].view.direction.angle_between(w[1].view.direction);
                // This landing is a hard corner without legs to soften it, which
                // jolts any camera. There it may do what every view may.
                let corner = (-0.02..0.15).contains(&(w[1].t - w[1].secs));
                let [step, turn] = &mut worst[usize::from(corner)];
                *step = step.max(moved.length());
                *turn = turn.max(turned);
            }
            let [air, corner] = worst;
            println!(
                "{mode:?}, {} m: {air:.4?} m and rad in a frame, {corner:.4?} at the snow",
                hill.deep
            );
            assert!(air[0] < 0.10 && air[1] < 0.012, "{mode:?} jumps: {air:?}");
            assert!(corner[0] < 0.45 && corner[1] < 0.12, "{corner:?}");
        }
    }

    #[test]
    fn a_hop_leaves_the_camera_alone() {
        let [with, without] = [None, Some(0.)].map(|aloft| over(Mode::Chase, ROLL, aloft));
        assert!(with[0].secs < 0.9, "{:.2} s", with[0].secs);
        for (a, b) in with.iter().zip(&without) {
            let off = (a.view.eye - b.view.eye).length();
            assert!(off < 0.05, "{off:.2} m at {:.2} s", a.t);
        }
    }
}
