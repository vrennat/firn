//! External cameras step back to watch a fall: the
//! whole body in the picture, from a steady place behind, above the snow and clear
//! of trees. It never turns with the skier, and hands the view back when they
//! stand again.
use firn_sim::{
    math::{smoothstep, wrap_angle},
    snapshot::{SkierMode, Snapshot},
    terrain::{Obstacle, ObstacleKind, Terrain},
};
use glam::{DVec2, DVec3};
use serde::{Deserialize, Serialize};

use crate::models::branches;
mod orbit;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Tuning {
    /// Behind and above the body, m.
    pub back: f64,
    pub up: f64,
    /// Swings this far to the side, radians, to show more than a back.
    pub aside: f64,
    /// Field of view, degrees, and bend of the lens.
    pub fov: f64,
    pub bend: f64,
    /// Seconds to step back when it goes fast, when it goes slowly, and to
    /// return behind the skier.
    pub ease: [f64; 3],
    /// How fast it turns, per second, and catches up with the body.
    pub turn: f64,
    pub follow: f64,
    /// Looks this far above the middle of the body, m.
    pub over: f64,
    /// Room above the snow and beside trees and rocks, m.
    pub floor: f64,
    pub room: f64,
    /// Never closer than this, m.
    pub near: f64,
    /// Slower than this it keeps the view while the camera of the skier would stand
    /// in a tree, m/s.
    pub leave: f64,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            back: 4.7,
            up: 1.7,
            aside: 0.8,
            fov: 64.,
            bend: 0.15,
            ease: [0.55, 1.1, 0.75],
            turn: 2.,
            follow: 6.,
            over: 0.25,
            floor: 1.1,
            room: 0.45,
            near: 3.,
            leave: 4.,
        }
    }
}

/// Where the camera stands during a fall.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Witness {
    /// How much of the picture is its own, 0 to 1, before easing.
    weight: f64,
    /// Point it looks at and speed of that point.
    middle: DVec3,
    glide: DVec3,
    /// Way it looks over the ground, and the turning speed.
    yaw: f64,
    swing: f64,
    orbit: Option<orbit::Orbit>,
    /// Steepness of the snow, as smooth as the camera moves.
    pitch: f64,
    /// Which side it steps to, and how far to pass a tree.
    side: f64,
    dodge: f64,
    raised: f64,
    fast: f64,
    /// The view when it began: the eye from the middle of the body, and the way
    /// it looked. And how far that has turned into the view of a skier again.
    first: [DVec3; 2],
    live: f64,
    /// Its own eye, and the way it looks.
    own: [DVec3; 2],
}

impl Witness {
    pub fn manual(&self) -> bool {
        self.orbit.is_some()
    }

    pub fn weight(&self) -> f64 {
        smoothstep(0., 1., self.weight)
    }

    /// The way it looks over the ground, for the view that takes over.
    pub fn yaw(&self) -> f64 {
        self.orbit.map_or(self.yaw, |o| o.angles.x)
    }

    /// Between the eye and the way of the view in use and its own.
    pub fn mix(&self, com: DVec3, [eye, way]: [DVec3; 2]) -> (DVec3, DVec3) {
        let (live, own) = (smoothstep(0., 1., self.live), self.weight());
        let from = (com + self.first[0]).lerp(eye, live);
        let look = self.first[1].lerp(way, live);
        (
            from.lerp(self.own[0], own),
            look.lerp(self.own[1], own).normalize_or(way),
        )
    }

    /// Follows the fall. `last` is the eye and the way of the last picture, `next`
    /// the eye of the view that takes over, from the middle of the body.
    pub fn step(
        &mut self,
        t: &Tuning,
        s: &Snapshot,
        terrain: &dyn Terrain,
        dt: f64,
        last: [DVec3; 2],
        next: DVec3,
        look: DVec2,
    ) {
        let down = s.mode == SkierMode::Crashed;
        let speed = s.velocity.length();
        if !down && self.weight <= 0. {
            return;
        }
        let facing = last[1].x.atan2(last[1].z);
        let ground = |x: f64, z: f64| terrain.height(x, z);
        if self.weight <= 0. || down && self.live > 0. {
            let left = s.pelvis.left();
            *self = Self {
                middle: s.com,
                glide: s.velocity,
                yaw: facing,
                side: if left.x * facing.sin() + left.z * facing.cos() > 0. {
                    -1.
                } else {
                    1.
                },
                fast: smoothstep(3., 9., speed),
                pitch: slope(&ground, s.com, facing),
                first: [last[0] - (s.com - s.velocity * dt), last[1]],
                ..Self::default()
            };
        }
        let secs = if down {
            t.ease[1] + (t.ease[0] - t.ease[1]) * self.fast
        } else {
            t.ease[2]
        };
        self.live = if down {
            0.
        } else {
            (self.live + dt / t.ease[2]).min(1.)
        };
        // Beside the tree that ended the ride, the view behind the skier is full of
        // branches until they glide on.
        let stays = down || speed < t.leave && among_branches(terrain, s.com + next, t.room);
        let step = if stays { dt } else { -dt };
        self.weight = (self.weight + step / secs).clamp(0., 1.);

        // A body that stops dead lets the camera run on a little.
        let soft = |rate: f64| 1. - (-dt * rate).exp();
        self.glide += (s.velocity - self.glide) * soft(14.);
        self.middle += self.glide * dt;
        self.middle += (s.com - self.middle) * soft(t.follow);
        let off = (self.middle - s.com).clamp_length_max(1.2);
        self.middle = s.com + off;

        // Behind the way it slides, a little aside. At rest it stays, and when
        // the skier gets up it goes behind the skis.
        let skis = s.skis[0].pose.forward() + s.skis[1].pose.forward();
        let up = smoothstep(0.35, 0.8, if down { s.rise } else { 1. });
        let aside = t.aside * self.side * self.fast * (1. - up);
        let goal = if up > 0. && skis.with_y(0.).length() > 0.5 {
            skis.x.atan2(skis.z)
        } else if speed > 2.5 {
            s.velocity.x.atan2(s.velocity.z) + aside
        } else {
            self.yaw
        };
        let pace = t.turn * (1. + up);
        let away = wrap_angle(self.yaw - goal);
        // Critically damped, and never a whip.
        let pull = -away * pace * pace - 2. * pace * self.swing;
        self.swing = (self.swing + pull * dt).clamp(-1.4, 1.4);
        self.yaw = wrap_angle(self.yaw + self.swing * dt);
        let pitch = slope(&ground, self.middle, self.yaw);
        self.pitch += (pitch - self.pitch) * soft(2.5);

        // The first free way past trees and rocks, near the last one.
        let at = self.middle + DVec3::Y * t.over;
        let pitch = t.up.atan2(t.back) - (self.pitch * 0.8).clamp(-0.75, 0.35);
        let home = DVec2::new(self.yaw, pitch);
        if down && look.length_squared() > 1e-6 && self.orbit.is_none() {
            self.orbit = Some(orbit::Orbit::new(home));
        }
        if let Some(orbit) = &mut self.orbit {
            orbit.step(dt, if down { look } else { DVec2::ZERO }, home);
        }
        let angles = self.orbit.map_or(home, |o| o.angles);
        let place = |turn: f64| {
            let yaw = angles.x + turn;
            let back = -DVec3::new(yaw.sin(), 0., yaw.cos());
            at + (back * angles.y.cos() + DVec3::Y * angles.y.sin()) * t.back.hypot(t.up)
        };
        let mut best = (f64::MIN, 0.);
        for k in [0., 0.35, -0.35, 0.7, -0.7, 1.1, -1.1, 1.6, -1.6, 2.4, -2.4] {
            let eye = place(k);
            let free = clear(terrain, at, eye, t.room).min(0.);
            let score = 40. * free - k.abs() - 0.8 * (k - self.dodge).abs();
            if score > best.0 {
                best = (score, k);
            }
        }
        // A gap between branches can move from one side of the trunk to
        // the other in a single frame. Share one angular speed limit with
        // the orbit following the slide, including when both turn together.
        let follow = self.swing * dt;
        let turn = follow + (best.1 - self.dodge) * soft(3.5);
        self.dodge += turn.clamp(-1.65 * dt, 1.65 * dt) - follow;
        let mut eye = place(self.dodge);
        if let Some(orbit) = &mut self.orbit {
            eye = orbit.above_snow(terrain, at, eye, t.floor);
        } else {
            // Over the rim of the pit and over any bump on the way.
            let mut lift: f64 = 0.;
            for k in 1..=8 {
                let share = f64::from(k) / 8.;
                let p = at.lerp(eye, share);
                let need = 0.25 + (t.floor - 0.25) * share;
                lift = lift.max((ground(p.x, p.z) + need - p.y) / share);
            }
            self.raised += (lift - self.raised) * soft(if lift > self.raised { 9. } else { 2. });
            eye.y += self.raised;
        }
        let away = eye - s.com;
        if away.length() < t.near {
            eye = s.com + away.normalize_or(DVec3::Y) * t.near;
        }
        eye.y = eye.y.max(ground(eye.x, eye.z) + 0.6);
        self.own = [eye, (at - eye).normalize_or(DVec3::Z)];
    }
}

/// Steepness along the way, radians, over a few metres.
fn slope(ground: &impl Fn(f64, f64) -> f64, at: DVec3, yaw: f64) -> f64 {
    let (x, z) = (yaw.sin() * 4., yaw.cos() * 4.);
    ((ground(at.x + x, at.z + z) - ground(at.x - x, at.z - z)) / 8.).atan()
}

/// Room to the nearest tree or rock along the line of sight, less `room`. What
/// the body itself lies against does not count.
fn clear(terrain: &dyn Terrain, at: DVec3, eye: DVec3, room: f64) -> f64 {
    let line = eye - at;
    let mut free = f64::MAX;
    terrain.obstacles(at.x, at.z, line.length() + 1.5, &mut |o| {
        let v = o.position - at;
        let flat = line.x * line.x + line.z * line.z;
        let t = ((v.x * line.x + v.z * line.z) / flat.max(1e-3)).clamp(0.15, 1.1);
        for share in [0.4, 0.6, 0.8, 1.] {
            free = free.min(beside(o, at + line * share) - room);
        }
        let gap = v - line * t;
        let r = if o.kind == ObstacleKind::Rock {
            gap.length()
        } else if -gap.y > o.height + 0.5 {
            return;
        } else {
            gap.x.hypot(gap.z)
        };
        free = free.min(r - o.radius - room);
    });
    free
}

/// Room between a place and the branches of a tree, m.
fn beside(tree: &Obstacle, p: DVec3) -> f64 {
    let v = p - tree.position;
    match branches(tree, v.y) {
        0. => f64::MAX,
        reach => v.x.hypot(v.z) - reach,
    }
}

fn among_branches(terrain: &dyn Terrain, p: DVec3, room: f64) -> bool {
    let mut among = false;
    terrain.obstacles(p.x, p.z, 6., &mut |o| among |= beside(o, p) < room);
    among
}

#[cfg(test)]
mod tests {
    use super::among_branches;
    use crate::camera::{Camera, Mode};
    use firn_sim::{
        crash::trial::{Cause, cases},
        input::InputFrame,
        sim::{Setup, Sim, Spawn},
        snapshot::SkierMode,
        terrain::Terrain,
    };
    use glam::{DVec2, DVec3};

    #[test]
    fn the_helmet_stays_on_the_head_through_a_fall() {
        use firn_sim::snapshot::RagdollBone::Head;
        let dt = 1. / 60.;
        let mut frames = 0;
        for case in cases().iter().step_by(9) {
            let ground = case.ground();
            let mut sim = Sim::new(&ground, Spawn::default(), Setup::default());
            let mut cameras = [false, true].map(|reduced_motion| Camera {
                mode: Mode::Helmet,
                reduced_motion,
                ..Camera::default()
            });
            for cam in &mut cameras {
                cam.update(
                    sim.snapshot(),
                    &ground,
                    dt,
                    InputFrame::default(),
                    DVec2::ZERO,
                );
            }
            sim.topple(&case.start);
            for tick in 1..4000 {
                sim.step(&ground, &InputFrame::default());
                if tick % 17 != 0 {
                    continue;
                }
                let s = sim.snapshot();
                if s.mode != SkierMode::Crashed {
                    break;
                }
                for cam in &mut cameras {
                    let view = cam.update(s, &ground, dt, InputFrame::default(), DVec2::ZERO);
                    frames += 1;
                    let at = s.ragdoll[Head as usize].p;
                    let gap = view.eye.with_y(at.y).distance(at);
                    assert_eq!(view.shot.worn, 1., "{} at {tick}", case.name);
                    assert!(
                        gap < 0.43,
                        "{} {:?} at {tick}, gap {gap}",
                        case.name,
                        cam.mode
                    );
                    assert!(view.eye.distance(at) >= 0.15, "{} at {tick}", case.name);
                    assert!(view.eye.y > ground.height(view.eye.x, view.eye.z));
                    assert!(view.direction.is_normalized());
                    if cam.reduced_motion {
                        assert_eq!(view.roll, 0.);
                    }
                }
            }
        }
        assert!(frames > 500);
        println!("Checked {frames} worn camera views during falls");
    }

    #[test]
    fn looking_around_a_fall_moves_each_outside_camera() {
        let case = &cases()[0];
        let ground = case.ground();
        let mut sim = Sim::new(&ground, Spawn::default(), Setup::default());
        sim.topple(&case.start);
        sim.step(&ground, &InputFrame::default());
        let s = sim.snapshot();
        assert_eq!(s.mode, SkierMode::Crashed);
        for mode in [Mode::Action, Mode::Chase, Mode::Ski, Mode::Drone] {
            let eye = |look| {
                let mut camera = Camera {
                    mode,
                    ..Camera::default()
                };
                let mut view = camera.update(s, &ground, 0.016, InputFrame::default(), DVec2::ZERO);
                for _ in 0..60 {
                    view = camera.update(s, &ground, 0.016, InputFrame::default(), look);
                }
                view.eye
            };
            assert!(eye(DVec2::X).distance(eye(-DVec2::X)) > 1., "{mode:?}");
        }
    }

    /// Whole falls, with the ride before them and what comes after.
    #[test]
    fn a_fall_is_seen_whole_from_a_steady_place() {
        let dt = 1. / 60.;
        let mut poor = Vec::new();
        // Keep the same case-to-camera cycle. The old helmet slot now
        // checks the chase view as well as the worn checks above.
        let views = [Mode::Chase, Mode::Action, Mode::Chase, Mode::Drone];
        for (case, mode) in cases().iter().step_by(9).zip(views.into_iter().cycle()) {
            let ground = case.ground();
            let mut sim = Sim::new(&ground, Spawn::default(), Setup::default());
            sim.topple(&case.start);
            sim.step(&ground, &InputFrame::default());
            let mut camera = Camera {
                mode,
                ..Camera::default()
            };
            let mut see = |s: &_| camera.update(s, &ground, dt, InputFrame::default(), DVec2::ZERO);
            for i in -60..0 {
                let mut s = sim.snapshot().clone();
                s.mode = SkierMode::Skiing;
                let back = s.velocity * (f64::from(i) * dt);
                s.com += back;
                s.pelvis.p += back;
                s.upper.p += back;
                for ski in &mut s.skis {
                    ski.pose.p += back;
                }
                see(&s);
            }
            let (mut whole, mut frames, mut after) = (0., 0., 0);
            let mut last: Option<(DVec3, DVec3)> = None;
            for tick in 1..16_000 {
                sim.step(&ground, &InputFrame::default());
                if tick % 17 != 0 {
                    continue;
                }
                let s = sim.snapshot();
                let v = see(s);
                let name = &case.name;
                let low = v.eye.y - ground.height(v.eye.x, v.eye.z);
                assert!(low > 0.4, "{name}: {low} m above the snow at {tick}");
                if let Some((eye, way)) = last {
                    let turn = v.direction.angle_between(way) / dt;
                    assert!(turn < 2., "{name}: turns at {turn} rad/s at {tick}");
                    let own = (v.eye - eye) / dt - s.velocity;
                    assert!(own.length() < 25., "{name}: jumps at {tick}, {own}");
                }
                last = Some((v.eye, v.direction));
                if s.mode != SkierMode::Crashed {
                    after += 1;
                    if after > 90 {
                        break;
                    }
                    continue;
                }
                // Allow time to settle into the wider view.
                if tick < 500 {
                    continue;
                }
                let near = s.ragdoll.map(|b| b.p.distance(v.eye));
                let near = near.into_iter().fold(f64::MAX, f64::min);
                assert!(near > 1., "{name}: {near} m from the body at {tick}");
                let seen = |p| {
                    let at = v.project_uv(p, 16. / 9.);
                    at.is_some_and(|(x, y)| x.min(y) > 0. && x.max(y) < 1.)
                };
                frames += 1.;
                whole += f64::from(u8::from(s.ragdoll.iter().all(|b| seen(b.p))));
            }
            if whole < 0.95 * frames {
                poor.push(format!("{} {:.2}", case.name, whole / frames));
            }
        }
        assert!(poor.is_empty(), "body out of the picture: {poor:?}");
    }

    /// The player saw the branches from inside after riding into a tree. The skier gets up
    /// beside the trunk and stands there, or glides on slowly.
    #[test]
    fn no_view_from_inside_a_tree() {
        let dt = 1. / 60.;
        let (mut inside, mut frames, mut falls) = (0, 0, 0);
        for case in cases().iter().filter(|c| c.cause == Cause::Tree) {
            let ground = case.ground();
            let mut sim = Sim::new(&ground, Spawn::default(), Setup::default());
            sim.topple(&case.start);
            sim.step(&ground, &InputFrame::default());
            let mut camera = Camera::default();
            let (mut within, mut after) = (0, 0);
            for tick in 1..12_000 {
                sim.step(&ground, &InputFrame::default());
                if tick % 17 != 0 {
                    continue;
                }
                let s = sim.snapshot();
                let v = camera.update(s, &ground, dt, InputFrame::default(), DVec2::ZERO);
                after += usize::from(s.mode != SkierMode::Crashed);
                if after > 120 {
                    break;
                }
                if tick > 1000 && s.velocity.length() < 4. {
                    frames += 1;
                    within += usize::from(among_branches(&ground, v.eye, 0.));
                }
            }
            inside += within;
            falls += usize::from(within > 6);
        }
        println!("in branches for {inside} of {frames} frames, in {falls} falls");
        assert!(frames > 500, "{frames}");
        assert!(inside * 100 < frames, "{inside} of {frames}, {falls} falls");
    }
}
