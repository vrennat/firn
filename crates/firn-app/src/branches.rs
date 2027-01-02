//! Trees and small plants that a skier brushes past. A branch keeps its length: it
//! turns about the trunk, out of the way and back, and only the branches where the
//! skier is do. A sapling or a bush bends over from the root as a whole. The shader
//! (`objects.wgsl`) does the bending. Here is how far, for each of them.

use firn_sim::{math::smoothstep, terrain::Obstacle};
use glam::{DVec2, DVec3, Vec3Swizzles, Vec4};

use crate::character::springs::{DampedSpring1, DampedSpring3};

mod snow;
pub(crate) use snow::{Canopy, Release};

/// So many plants can be swaying from contact at once.
const MOST: usize = 32;
/// Two reports from closer together than this are about the same plant, m.
const SAME: f64 = 0.75;
/// The simulation reports a brush every 0.085 s. Without news for this long it is over, s.
const HOLD: f64 = 0.12;
/// Room that a passing body needs beside its middle, m, and the farthest a branch turns
/// for it, rad.
const ROOM: f64 = 0.5;
const TURN: f64 = 0.65;
/// How far the top of a small plant goes over, rad.
const LEAN: f64 = 1.1;
/// How fast a branch is out of the way, 1/s, and how it swings back: 1/s and damping.
const PUSHED: f64 = 28.;
const SWINGS: [f64; 2] = [11.5, 0.28];
/// The middle of a skier is below the hips by this, m.
const MIDDLE: f64 = 0.1;

/// One plant, relative to the eye, as the shader wants it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Bent {
    /// The foot, but at the height of the skier. 1 in use, 0 the end of the list.
    at: Vec4,
    /// Direction from the trunk to the skier, angle of the branches there about the
    /// trunk, rad, and the way round that the skier goes: 1 or -1.
    turn: Vec4,
    /// Direction in which a small plant bends, and how far, rad.
    lean: Vec4,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct Lift {
    /// Foot of the tree above the fallen skier, at shoulder height,
    /// relative to the eye. Pressure on the branches in w.
    trunk: Vec4,
    /// Horizontal direction from the trunk to the skier.
    toward: Vec4,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Uniform {
    lifts: [Lift; 2],
    bent: [Bent; MOST],
}

#[derive(Clone, Copy, Debug)]
struct Brushed {
    foot: DVec3,
    amp: f64,
    /// Last report, s.
    last: f64,
    toward: DVec2,
    way: DVec2,
    round: f64,
    /// Angle about the trunk and angle over, rad.
    turn: DampedSpring1,
    lean: DampedSpring3,
    /// First impact in this pass, in seconds. Only for piste markers.
    struck: Option<f64>,
}

/// The two trunks the skier can be between, each with the shoulder position.
pub(crate) type ShoulderContacts = [Option<(Obstacle, DVec3)>; 2];

#[derive(Default)]
struct Boughs {
    trunk: DVec3,
    pressure: DampedSpring3,
}

#[derive(Default)]
pub struct Branches {
    list: Vec<Brushed>,
    time: f64,
    boughs: [Boughs; 2],
}

impl Branches {
    pub fn clear(&mut self) {
        self.list.clear();
        self.boughs = Default::default();
    }

    /// The skier touches the plant that stands at `foot`, a little (0) or in full (1).
    pub fn brush(&mut self, foot: DVec3, amp: f64, time: f64) {
        self.touch(foot, amp, time, None);
    }

    /// A glancing blow sweeps the shaft to the outside of the passing skier.
    pub fn slap(&mut self, foot: DVec3, amp: f64, s: &firn_sim::snapshot::Snapshot) {
        let way = s.velocity.xz().normalize_or_zero();
        let across = way.perp();
        let side = (foot - s.com).xz().dot(across);
        let kick = (way + across * (side / ROOM).clamp(-1., 1.)).normalize_or_zero();
        self.touch(foot, amp, s.time, Some(kick));
    }

    fn touch(&mut self, foot: DVec3, amp: f64, time: f64, kick: Option<DVec2>) {
        let amp = amp.clamp(0., 1.);
        let near = |b: &&mut Brushed| {
            b.struck.is_some() == kick.is_some() && (b.foot - foot).xz().length() < SAME
        };
        if let Some(b) = self.list.iter_mut().find(near) {
            if (0. ..HOLD).contains(&(time - b.last)) {
                // The second ski can hit the same pole. Keep its first swing.
                if kick.is_none() {
                    b.amp = b.amp.max(amp);
                }
            } else {
                b.amp = amp;
                if let Some(kick) = kick {
                    b.struck = Some(time);
                    b.way = kick;
                }
            }
            b.last = time;
            return;
        }
        if self.list.len() >= MOST {
            self.list.remove(0);
        }
        self.list.push(Brushed {
            foot,
            amp,
            last: time,
            toward: DVec2::X,
            way: kick.unwrap_or(DVec2::X),
            round: 1.,
            turn: DampedSpring1::new(0.),
            lean: DampedSpring3::new(DVec3::ZERO),
            struck: kick.map(|_| time),
        });
    }

    /// Moves them all on to `time`, for a skier with the hips at `hip`.
    pub fn step(&mut self, hip: DVec3, velocity: DVec3, mut under: ShoulderContacts, time: f64) {
        // Back to the start, or to an earlier moment of a replay.
        self.list.retain(|b| time >= b.last && time - b.last < 2.);
        let dt = (time - self.time).clamp(0., 0.1);
        if time < self.time {
            self.boughs = Default::default();
        }
        // The nearer trunk can change every frame in a narrow gap. Keep
        // each spring on its tree, including while the other one lets go.
        if under[0].is_some_and(|(tree, _)| self.boughs[1].on(tree))
            || under[1].is_some_and(|(tree, _)| self.boughs[0].on(tree))
        {
            under.swap(0, 1);
        }
        for (boughs, contact) in self.boughs.iter_mut().zip(under) {
            boughs.lift(contact, dt);
        }
        self.time = time;
        for b in &mut self.list {
            if let Some(hit) = b.struck {
                // Solve from the hit time, including across held frames. Peak
                // at 54 ms, through upright at 131 ms, first rebound at 185 ms.
                let t = time - hit;
                let angle = 3.15 * b.amp * (-7. * t).exp() * (24. * t).sin();
                b.lean.pos = b.way.extend(0.) * angle;
                continue;
            }
            if time - b.last >= HOLD {
                b.turn.step(0., SWINGS[0], SWINGS[1], dt);
                b.lean.step(DVec3::ZERO, SWINGS[0], SWINGS[1], dt);
                continue;
            }
            let from = (hip - b.foot).xz();
            let far = from.length();
            b.toward = from.normalize_or(b.toward);
            b.way = velocity.xz().normalize_or(b.way);
            b.foot.y = hip.y - MIDDLE;
            // Straight at the trunk no side is the right one.
            let across = (b.toward.perp_dot(b.way) / 0.35).clamp(-1., 1.);
            // A glancing brush still shows. A skier resting against
            // the trunk should barely stir it.
            let much = b.amp.sqrt();
            let turn = (ROOM / far.max(0.5)).min(TURN) * much * across;
            b.turn.step(turn, PUSHED, 1., dt);
            // Change sides only as the branch passes back through rest.
            // After a rebound the skier can reverse long before the wood.
            b.round = b.turn.pos.signum();
            b.lean
                .step(b.way.extend(0.) * (LEAN * much), PUSHED, 1., dt);
        }
    }
}

impl Boughs {
    fn on(&self, tree: Obstacle) -> bool {
        self.pressure.pos != DVec3::ZERO && self.trunk.xz() == tree.position.xz()
    }

    // A brush ends long before the skier stands up. Follow the shoulders
    // under the low branches, easing both the pressure and its direction.
    fn lift(&mut self, under: Option<(Obstacle, DVec3)>, dt: f64) {
        let mut push = DVec3::ZERO;
        if let Some((tree, shoulders)) = under {
            let height = shoulders.y - tree.position.y;
            let reach = crate::models::branches(&tree, height + 0.27);
            let out = (shoulders - tree.position).with_y(0.);
            if reach > 0. && out.length() < reach + 0.26 {
                if self.trunk.xz() != tree.position.xz() {
                    self.pressure = DampedSpring3::default();
                }
                // Only the shoulder height moves. Interpolating x and z can
                // round the trunk off its own position and reset the spring.
                let height = if self.pressure.pos.length_squared() < 1e-6 {
                    shoulders.y
                } else {
                    self.trunk.y + (shoulders.y - self.trunk.y) * (1. - (-21. * dt).exp())
                };
                self.trunk = tree.position.with_y(height);
                let load = 1. - smoothstep(reach - 0.56, reach + 0.26, out.length());
                push = out.normalize_or_zero() * load;
            }
        }
        if push == DVec3::ZERO {
            // At rest both springs can stay asleep for most of the run.
            if self.pressure.pos.length_squared() < 1e-10
                && self.pressure.vel.length_squared() < 1e-8
            {
                self.pressure = DampedSpring3::default();
                return;
            }
            self.pressure.step(push, SWINGS[0], 1., dt);
        } else {
            self.pressure.step(push, 23., 1., dt);
        }
    }

    fn uniform(&self, eye: DVec3) -> Lift {
        let pressure = self.pressure.pos.as_vec3();
        Lift {
            trunk: (self.trunk - eye).as_vec3().extend(pressure.length()),
            toward: pressure.normalize_or_zero().extend(0.),
        }
    }
}

impl Branches {
    /// Up to 40% of the pole's length sweeps back toward a chase lens
    /// on the first rebound. Reserve that room before it swings through.
    pub fn recoil_at(&self, foot: DVec3) -> f32 {
        for b in &self.list {
            if let Some(hit) = b.struck
                && b.foot.xz() == foot.xz()
            {
                let t = self.time - hit;
                return (0.4 * b.amp * smoothstep(0., 0.13, t) * (-7. * (t - 0.185).max(0.)).exp())
                    as f32;
            }
        }
        0.
    }

    /// Returns the active skier-brush lean `(dir_xz, radians)` for a pole standing at `foot`.
    pub fn lean_at(&self, foot: DVec3) -> Option<(glam::Vec2, f32)> {
        let mut best = None;
        for b in &self.list {
            if b.foot.xz().distance(foot.xz()) <= 0.85 {
                let lean = b.lean.pos.xy();
                let rad = lean.length() as f32;
                if rad > 1e-4 {
                    best = Some((lean.normalize_or_zero().as_vec2(), rad));
                }
            }
        }
        best
    }

    pub fn uniform(&self, eye: DVec3) -> Uniform {
        let mut all = Uniform {
            lifts: self.boughs.each_ref().map(|b| b.uniform(eye)),
            ..Uniform::default()
        };
        for (to, b) in all.bent.iter_mut().zip(&self.list) {
            let toward = b.toward.as_vec2();
            let lean = b.lean.pos.xy();
            let way = lean.normalize_or_zero().as_vec2();
            *to = Bent {
                at: (b.foot - eye).as_vec3().extend(1.),
                turn: Vec4::new(toward.x, toward.y, b.turn.pos as f32, b.round as f32),
                lean: Vec4::new(way.x, way.y, lean.length() as f32, 0.),
            };
        }
        all
    }
}

/// Pack the root and direction once per bough so the cards, the needles
/// and the pad of snow turn together, even on a sector boundary. Share the
/// flex channel (24 exact integer bits) with the existing wind response.
pub(crate) fn hinge(vertices: &mut [crate::mesh::PropVertex], dir: glam::Vec3, y: f32) {
    let axis = |x: f32| ((x + 1.) * 31.5).round() as u32;
    let pivot =
        (axis(dir.x) << 18) | (axis(dir.z) << 12) | (((y * 127.).round() as u32).min(127) << 5);
    for v in vertices {
        v.meta[1] = (pivot | (31. * v.meta[1]).round() as u32) as f32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 1. / 60.;

    /// Past a tree at the origin, 1.2 m beside it, with the reports of the simulation.
    fn pass(speed: f64) -> Vec<Bent> {
        let mut all = Branches::default();
        let mut told = -1.;
        (0..240)
            .map(|k| {
                let time = f64::from(k) * DT;
                let hip = DVec3::new(1.2, 1., -4. + speed * time);
                if hip.z.abs() < 1.8 && time - told > 0.085 {
                    all.brush(DVec3::ZERO, 0.8, time);
                    told = time;
                }
                all.step(hip, DVec3::Z * speed, [None; 2], time);
                all.uniform(DVec3::ZERO).bent[0]
            })
            .collect()
    }

    #[test]
    fn branches_go_with_the_skier_without_a_jump_and_come_to_rest() {
        for speed in [4., 12., 25.] {
            let all = pass(speed);
            let turn: Vec<f32> = all.iter().map(|b| b.turn.z).collect();
            let most = turn.iter().fold(0_f32, |a, v| a.max(v.abs()));
            assert!(most > 0.12 && most < TURN as f32, "{speed} m/s: {most}");
            // From +X to +Z is the way round that the skier goes.
            assert!(turn.contains(&most), "{speed} m/s");
            for pair in turn.windows(2) {
                let step = (pair[1] - pair[0]).abs();
                assert!(step < 0.16, "{speed} m/s: {step} rad in a frame");
            }
            assert!(turn[239].abs() < 0.01, "{speed} m/s: {}", turn[239]);
        }
    }

    #[test]
    fn the_shoulders_hold_up_the_branches_until_the_skier_slides_clear() {
        let tree = Obstacle {
            kind: firn_sim::terrain::ObstacleKind::Tree,
            position: DVec3::new(15., 205., 62.),
            height: 9.5,
            radius: 0.16,
            variant: 1,
        };
        for hz in [30, 60, 120] {
            let mut all = Branches::default();
            let eye = tree.position - 2. * DVec3::Z;
            let mut last = 0.;
            for i in 1..=hz * 3 {
                let time = f64::from(i) / f64::from(hz);
                let hip = tree.position + DVec3::X * (0.8 + 3. * (time - 2.).max(0.));
                let shoulder = hip + DVec3::Y * time.min(1.2);
                all.step(hip, DVec3::ZERO, [Some((tree, shoulder)), None], time);
                let b = all.uniform(eye).lifts[0];
                let lift = b.trunk.w;
                assert!((lift - last).abs() < 0.31, "{hz} Hz, {last} to {lift}");
                last = lift;
                if (1.5..=2.).contains(&time) {
                    assert!(lift > 0.98 && b.toward.x > 0.99);
                    assert!((b.trunk.y - 1.2).abs() < 0.01);
                    assert_eq!(b.trunk.z, 2.);
                }
                if i == hz * 3 {
                    assert!(lift < 0.01);
                }
            }
            all.step(DVec3::ZERO, DVec3::ZERO, [None; 2], 0.);
            assert_eq!(all.uniform(eye).lifts[0].trunk.w, 0.);
        }
    }

    #[test]
    fn moving_closer_to_the_other_trunk_does_not_drop_the_first_bough() {
        let left = Obstacle {
            kind: firn_sim::terrain::ObstacleKind::Tree,
            position: DVec3::NEG_X * 0.83,
            height: 9.5,
            radius: 0.25,
            variant: 1,
        };
        let right = Obstacle {
            position: -left.position,
            ..left
        };
        let mut all = Branches::default();
        for i in 1..=60 {
            let shoulder = DVec3::new((f64::from(i) - 30.5) * 0.001, 1.2, 0.);
            let trees = if shoulder.x < 0. {
                [left, right]
            } else {
                [right, left]
            };
            let contacts = trees.map(|tree| Some((tree, shoulder)));
            all.step(shoulder, DVec3::ZERO, contacts, f64::from(i) * DT);
            if i >= 30 {
                let [a, b] = all.uniform(DVec3::ZERO).lifts;
                assert!(
                    a.trunk.w > 0.95 && b.trunk.w > 0.95,
                    "frame {i}, {a:?} {b:?}"
                );
                assert!(a.trunk.x < 0. && a.toward.x > 0.99);
                assert!(b.trunk.x > 0. && b.toward.x < -0.99);
            }
        }
        // Leaving the first tree releases only its branches.
        for i in 61..=90 {
            let shoulder = DVec3::new(0.1, 1.2, 0.);
            all.step(
                shoulder,
                DVec3::ZERO,
                [Some((right, shoulder)), None],
                f64::from(i) * DT,
            );
            let [a, b] = all.uniform(DVec3::ZERO).lifts;
            assert!(b.trunk.w > 0.95);
            if i == 61 {
                assert!(a.trunk.w > 0.9);
            }
            if i == 90 {
                assert!(a.trunk.w < 0.05);
            }
        }
    }

    #[test]
    fn a_tap_barely_tips_a_sapling() {
        let mut all = Branches::default();
        all.brush(DVec3::ZERO, 0.005, 0.);
        for i in 1..20 {
            all.step(DVec3::X, DVec3::Z, [None; 2], f64::from(i) * DT);
            let b = all.uniform(DVec3::ZERO).bent[0];
            assert!(b.lean.z < 0.1 && b.turn.z.abs() < 0.05, "{b:?}");
        }
    }

    #[test]
    fn a_sapling_cannot_reverse_in_a_frame_when_the_skier_rebounds() {
        let mut all = Branches::default();
        let mut bend = |k: i32, way: DVec3| {
            let time = f64::from(k) * DT;
            all.brush(DVec3::ZERO, 1., time);
            all.step(DVec3::X, way, [None; 2], time);
            let b = all.uniform(DVec3::ZERO).bent[0];
            (b.lean.y * b.lean.z, b.turn.z, b.turn.w)
        };
        for k in 0..10 {
            bend(k, DVec3::Z);
        }
        let (over, _, _) = bend(10, DVec3::Z);
        let (next, turn, round) = bend(11, -DVec3::Z);
        assert!(over > 0.8 && (next - over).abs() < 0.25, "{over} -> {next}");
        assert!(turn * round > 0., "the loaded bough switched sides");
        for k in 12..24 {
            bend(k, -DVec3::Z);
        }
        assert!(bend(24, -DVec3::Z).0 < -0.8);
    }

    #[test]
    fn a_long_brush_pushes_once() {
        // Twenty reports in a row hold the branch. They do not shake it.
        let mut all = Branches::default();
        let mut turn = Vec::new();
        for k in 0..100 {
            let time = f64::from(k) * DT;
            if k % 5 == 0 {
                all.brush(DVec3::ZERO, 0.8, time);
            }
            all.step(DVec3::X, DVec3::Z, [None; 2], time);
            turn.push(all.list[0].turn.pos);
        }
        assert!(turn.windows(2).all(|w| w[1] >= w[0] - 1e-9), "{turn:?}");
    }

    #[test]
    fn a_restart_leaves_nothing_bent() {
        let mut all = Branches::default();
        all.brush(DVec3::ZERO, 1., 50.);
        all.step(DVec3::X, DVec3::Z, [None; 2], 50.);
        all.step(DVec3::X, DVec3::Z, [None; 2], 0.);
        assert_eq!(all.uniform(DVec3::ZERO).bent[0].at.w, 0.);
    }
}
