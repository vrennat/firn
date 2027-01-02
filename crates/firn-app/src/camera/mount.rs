//! Helmet motion after the skier's neck takes up a load.

use super::{Camera, Rig};
use firn_sim::{
    math::{smoothstep, wrap_angle},
    snapshot::{RagdollBone, SkierMode, Snapshot},
};
use glam::{DQuat, DVec2, DVec3};

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Mount {
    // Pitch and roll in radians, and how quickly the straps are yielding.
    tilt: DVec2,
    rate: DVec2,
    velocity: Option<DVec3>,
    phase: f64,
    // The optical frame before free look. Keep the previous chest
    // orientation to distinguish actual rotation from a change of support.
    q: DQuat,
    chest: Option<DQuat>,
    // Gaze and the vertical at takeoff, both in chest space.
    trick_neck: Option<(DQuat, DVec3)>,
    look: DVec2,
    shoulder: f64,
    // The way down before takeoff, rad, and how much the flight sets the view.
    way: f64,
    flown: f64,
}

/// When the lens turns past the cheek it must travel with the head.
/// Pivoting in front of a bent chest would look through the near sleeve.
pub(crate) fn helmet_eye(s: &Snapshot, eye: DVec3, direction: DVec3, up: DVec3) -> DVec3 {
    let level = direction - up * direction.dot(up);
    let across = smoothstep(0.6, 0., level.dot(s.upper.forward()))
        * smoothstep(0.9, 0.45, direction.dot(s.upper.forward()));
    let beyond = level / level.length().max(0.45);
    eye.lerp(s.upper.p + up * 0.39 + beyond * 0.31, across)
}

impl Camera {
    /// Carry the torso's rotation through tricks. On snow the neck lets
    /// the skier look into the turn and level out some of the bank.
    pub(super) fn ride_along(
        &mut self,
        s: &Snapshot,
        dt: f64,
        slope: f64,
        rig: &Rig,
        look: DVec2,
        tilt: DVec2,
    ) -> (DVec3, DVec3, f64) {
        let fallen = s.mode == SkierMode::Crashed;
        let anchor = if fallen {
            s.ragdoll[RagdollBone::Head as usize]
        } else {
            s.upper
        };
        let chest = anchor.q;
        let carrying = fallen || s.trick.on || s.mode == SkierMode::Airborne;
        let backwards = s.upper.forward().dot(s.velocity.with_y(0.)) < -1.2;
        if !s.trick.on {
            self.mount.trick_neck = None;
        }
        let slope = self
            .mount
            .falling(s, dt, slope, self.ready, self.reduced_motion);
        let mut lift = DVec3::Y;
        let target = if self.reduced_motion && carrying {
            self.facing() * DQuat::from_rotation_x(-rig.tilt.to_radians())
        } else if fallen {
            // The head and torso can now turn independently.
            anchor.q
        } else if s.trick.on {
            // Carry the neck turn through a trick. Re-evaluating which end
            // leads in mid-air would reverse the view halfway through a spin.
            let (neck, up) = self.mount.trick_neck.unwrap_or_else(|| {
                let gaze = if backwards {
                    chest.conjugate() * self.mount.on_snow(s, slope, rig, false)
                } else {
                    DQuat::from_rotation_x(-rig.tilt.to_radians() * 0.45)
                };
                (gaze, chest.conjugate() * DVec3::Y)
            });
            self.mount.trick_neck = Some((neck, up));
            // World up would put the lens at the waist halfway through a flip.
            lift = chest * up;
            chest * neck
        } else {
            // In the helmet a straight jump keeps the view from the snow.
            self.mount.on_snow(s, slope, rig, self.reduced_motion)
        };
        let offset = DVec2::new(-look.x * 1.65, look.y * 0.68);
        if !self.ready {
            self.mount.look = offset;
            self.mount.q = target;
        }
        self.mount.look += (offset - self.mount.look) * (1. - (-dt * 18.).exp());
        let arc = self.mount.q.angle_between(target);
        // A ski leaving the snow for one frame on a traverse mustn't
        // whip the camera round. Admit a faster turn only to track a
        // matching movement of the torso.
        let prev = self.mount.chest.replace(chest).unwrap_or(chest);
        let step_max = if carrying && !self.reduced_motion {
            (chest.angle_between(prev) + 2. * dt).clamp(6.4 * dt, 16. * dt)
        } else {
            6.4 * dt
        };
        let step = (1. - (-dt * rig.spring).exp()).min(step_max / arc.max(1e-8));
        self.mount.q = self.mount.q.slerp(target, step).normalize();
        let q = self.mount.q
            * DQuat::from_rotation_y(self.mount.look.x)
            * DQuat::from_rotation_x(-self.mount.look.y - tilt.x)
            * DQuat::from_rotation_z(tilt.y);

        let forward = q * DVec3::Z;
        let mut arm = s.upper.p - s.com + s.upper.up() * rig.up - s.upper.left() * rig.side
            + s.upper.forward() * rig.back;
        if fallen {
            // Keep the same spring through impact. By the time the skier
            // stands, the shoulders are carrying the camera again.
            let high = anchor.p - s.com + anchor.up() * 0.22 + forward * 0.12;
            arm = high.lerp(arm, smoothstep(0.65, 1., s.rise));
        } else {
            arm = helmet_eye(s, s.com + arm, forward, lift) - s.com;
        }
        if !self.ready || rig.carry == 0. {
            self.drag = arm;
        }
        self.drag += (arm - self.drag) * (1. - (-dt * rig.carry).exp());
        if fallen {
            // During a fast tumble the head can move a long way relative
            // to the hips before the mount has caught up.
            let head = anchor.p - s.com;
            self.drag = head + (self.drag - head).clamp_length_max(0.35);
        }
        let eye = s.com + self.drag + s.upper.up() * (rig.press * tilt.x);
        let roll = if self.reduced_motion {
            0.0
        } else {
            let up = q * DVec3::Y;
            let right = forward.cross(DVec3::Y).normalize_or(DVec3::X);
            up.dot(right).atan2(up.dot(right.cross(forward)))
        };
        (eye, forward, roll)
    }
}

impl Mount {
    /// The slope to look along. The ground under a jump comes and goes, so
    /// keep to the way before takeoff and tip down with the fall from there.
    fn falling(&mut self, s: &Snapshot, dt: f64, slope: f64, ready: bool, calm: bool) -> f64 {
        let aloft = s.mode == SkierMode::Airborne && !s.trick.on;
        let flat = s.velocity.x.hypot(s.velocity.z);
        let path = s.velocity.y.atan2(flat.max(0.5));
        if !ready {
            (self.way, self.flown) = (path, f64::from(u8::from(aloft)));
        }
        if s.mode == SkierMode::Skiing {
            self.way += (path - self.way) * (1. - (-dt / 0.12).exp());
        }
        let to = f64::from(u8::from(aloft && !calm));
        self.flown += (to - self.flown) * (1. - (-dt / 0.15).exp());
        slope + (self.way.min(path) - slope) * self.flown
    }

    fn on_snow(&mut self, s: &Snapshot, slope: f64, rig: &Rig, calm: bool) -> DQuat {
        // The top of the spine is more upright than the hinged trunk.
        let shoulders = s.upper.q * DQuat::from_rotation_x(-0.25);
        let f = shoulders * DVec3::Z;
        let left = shoulders * DVec3::X;
        let ahead = f.with_y(0.).normalize_or(DVec3::Z);
        let yaw = ahead.x.atan2(ahead.z);
        let travel = s.velocity.with_y(0.);
        let speed = travel.length();
        let path = travel.normalize_or(ahead);
        let angle = wrap_angle(path.x.atan2(path.z) - yaw);
        // Look back over one shoulder when travelling tails first.
        // Latch the side so crossing exactly backwards can't swap it.
        if speed < 1.2 || ahead.dot(path) > -0.12 {
            self.shoulder = 0.;
        } else if self.shoulder == 0. && ahead.dot(path) < -0.18 {
            self.shoulder = angle.signum();
        }
        let switch = smoothstep(-0.18, -0.95, ahead.dot(path));
        let glance = angle.clamp(-1.25, 1.25) * 0.41 * (1. - switch);
        let gaze = if self.shoulder != 0. {
            // Blend before unwrapping. On a full pivot the exit is over the
            // opposite shoulder, so scaling an unwrapped turn costs a full spin.
            let back = self.shoulder * std::f64::consts::PI;
            back + wrap_angle(glance + angle * switch - back)
        } else {
            glance
        };
        let heading = yaw + gaze * smoothstep(0.5, 2., speed);
        let ground = slope + rig.level * (-slope).max(0.);
        let pitch = f.y.clamp(-1., 1.).asin();
        let bank = left.y.atan2((shoulders * DVec3::Y).y);
        let mixed = ground + (pitch - ground).clamp(-0.56, 0.56) * 0.21;
        let mount_pitch = (mixed + rig.tilt.to_radians()).clamp(-1.35, 0.81);
        let roll = if calm {
            0.
        } else {
            bank.clamp(-1.2, 1.2) * rig.roll
        };
        DQuat::from_rotation_y(heading)
            * DQuat::from_rotation_x(-mount_pitch)
            * DQuat::from_rotation_z(roll)
    }

    pub fn step(&mut self, s: &Snapshot, dt: f64, landing: f64) -> DVec2 {
        if dt <= 0. {
            return self.tilt;
        }
        let old = self.velocity.replace(s.velocity).unwrap_or(s.velocity);
        let change = (s.velocity - old) / dt;
        let forward = s.velocity.normalize_or_zero();
        let speed = s.velocity.length();
        let moving = smoothstep(0.8, 6., speed);
        let braking = (-change.dot(forward) * 0.08).clamp(-0.6, 1.);
        let turn = (change.dot(forward.cross(DVec3::Y)) * 0.048).clamp(-1., 1.);
        let load = s.skis[0].load + s.skis[1].load + s.grind.load.iter().sum::<f64>();
        let pressure = smoothstep(60., 650., load);
        let hard = if s.grind.on {
            1.
        } else {
            (s.skis[0].hardness + s.skis[1].hardness) * 0.5
        };
        // Small high-speed vibration only while a ski is loaded. Keep
        // its upper frequency below the Nyquist limit even at 30 fps.
        self.phase += speed.min(38.) * dt;
        let buzz = (self.phase * 1.25).sin() + 0.5 * (self.phase * 1.97).sin();
        let chatter = pressure * hard * smoothstep(5., 27., speed) * buzz;
        let flex = (load / 850. - 1.).clamp(-0.45, 1.6) * pressure;
        let pole = (s.control.stroke * std::f64::consts::PI).sin();
        let pitch = -0.024 * braking - 0.014 * flex - 0.016 * pole - 0.078 * landing;
        let roll = 0.055 * turn + 0.032 * s.grind.sway;
        let target = DVec2::new(pitch + 0.009 * chatter, roll + 0.006 * chatter) * moving * 0.46;
        // Exact critically damped step for a fixed target over this frame.
        let w = 22.;
        let b = self.rate + (self.tilt - target) * w;
        let e = (-w * dt).exp();
        self.tilt = target + (self.tilt - target + b * dt) * e;
        self.rate = (self.rate - w * b * dt) * e;
        self.tilt
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{camera::Mode, ride::Ride};
    use firn_sim::{
        snow::{ContactProfile, SurfaceDesc},
        terrain::{Bounds, Obstacle, SurfacePoint, Terrain},
        test_hill::Lane,
    };

    #[test]
    fn switch_helmet_looks_past_either_shoulder_on_a_cut_and_while_turning() {
        let ride = Ride::new(Lane::Groomed);
        let mut s = ride.snapshot().clone();
        s.velocity = DVec3::new(0., -4., 19.);
        for sign in [-1., 1.] {
            let mut camera = Camera {
                mode: Mode::Helmet,
                ..Default::default()
            };
            let mut last = None;
            for i in 0..=240 {
                // Cross dead backwards and return over the same shoulder.
                let yaw = sign * (3.35 - (i as f64 - 120.).abs() * 3.35 / 120.);
                s.upper.q = DQuat::from_rotation_y(yaw) * DQuat::from_rotation_x(0.6);
                s.upper.p = s.com + s.upper.up() * 0.32;
                let v = camera.update(&s, &*ride.hill, 1. / 60., Default::default(), DVec2::ZERO);
                if let Some((eye, aim)) = last {
                    assert!(v.eye.distance(eye) < 0.10, "step {i}");
                    assert!(v.direction.angle_between(aim) < 0.11, "step {i}");
                }
                last = Some((v.eye, v.direction));
                if (yaw.abs() - std::f64::consts::PI).abs() < 0.22 {
                    let mut cut = Camera {
                        mode: Mode::Helmet,
                        ..Default::default()
                    };
                    let seek = cut.update(&s, &*ride.hill, 0., Default::default(), DVec2::ZERO);
                    for view in [v, seek] {
                        let eye = view.eye - s.upper.p;
                        assert!(eye.y > 0.37, "step {i} {eye:?}");
                        assert!(eye.z > 0.18 && eye.length() < 0.5, "step {i} {eye:?}");
                        assert!(view.direction.with_y(0.).normalize().z > 0.95, "step {i}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_helmet_changes_support_without_a_step_at_either_end_of_a_fall() {
        let ride = Ride::new(Lane::Groomed);
        let mut s = ride.snapshot().clone();
        s.com += DVec3::Y * 2.;
        s.upper.p = s.com + DVec3::Y * 0.3;
        s.upper.q = DQuat::IDENTITY;
        let head = RagdollBone::Head as usize;
        s.ragdoll[head] = s.upper;
        s.ragdoll[head].p.y += 0.28;
        for hz in [30, 60, 120] {
            let mut camera = Camera {
                mode: Mode::Helmet,
                shake: 0.,
                ..Default::default()
            };
            let mut last = None;
            for frame in 0..=hz * 3 {
                s.mode = if (hz..2 * hz).contains(&frame) {
                    SkierMode::Crashed
                } else {
                    SkierMode::Skiing
                };
                s.rise = ((frame as f64 / hz as f64 - 1.5) * 2.).clamp(0., 1.);
                let view = camera.update(
                    &s,
                    &*ride.hill,
                    1. / hz as f64,
                    Default::default(),
                    DVec2::ZERO,
                );
                if let Some(old) = last {
                    assert!(view.eye.distance(old) < 0.08, "{hz} Hz, frame {frame}");
                }
                last = Some(view.eye);
                if frame == hz * 3 / 2 {
                    assert!(view.eye.y - s.ragdoll[head].p.y >= 0.19);
                }
            }
        }
    }

    #[test]
    fn a_full_pivot_through_switch_does_not_swing_the_helmet_uphill() {
        let ride = Ride::new(Lane::Groomed);
        let mut s = ride.snapshot().clone();
        s.velocity = DVec3::new(0., -4., 19.);
        for sign in [-1., 1.] {
            let mut camera = Camera {
                mode: Mode::Helmet,
                ..Default::default()
            };
            for degree in 0..=360 {
                let yaw = f64::from(degree).to_radians() * sign;
                s.upper.q = DQuat::from_rotation_y(yaw) * DQuat::from_rotation_x(0.6);
                s.upper.p = s.com + s.upper.up() * 0.32;
                let v = camera.update(&s, &*ride.hill, 1. / 60., Default::default(), DVec2::ZERO);
                assert!(
                    v.direction.z > 0.,
                    "turned {yaw} rad, looking {:?}",
                    v.direction
                );
            }
        }
    }

    #[test]
    fn switch_helmet_keeps_the_landing_in_sight_through_takeoff_and_touchdown() {
        let ride = Ride::new(Lane::Groomed);
        let mut s = ride.snapshot().clone();
        s.velocity = DVec3::new(0., -3., 20.);
        s.upper.q = DQuat::from_rotation_y(3.0) * DQuat::from_rotation_x(0.6);
        let mut camera = Camera {
            mode: Mode::Helmet,
            ..Default::default()
        };
        for frame in 0..180 {
            s.mode = if (15..135).contains(&frame) {
                SkierMode::Airborne
            } else {
                SkierMode::Skiing
            };
            if frame == 70 {
                camera.reset_cut();
            }
            s.trick.on = (100..135).contains(&frame);
            let view = camera.update(&s, &*ride.hill, 1. / 60., Default::default(), DVec2::ZERO);
            assert!(
                view.direction.with_y(0.).normalize().z > 0.95,
                "frame {frame}"
            );
            assert!(view.eye.z > s.upper.p.z + 0.18, "frame {frame}");
        }
    }

    /// Falls away by this many metres at the origin, then runs out this steep.
    struct Step(f64, f64);

    impl Terrain for Step {
        fn surface(&self, _: f64, z: f64) -> SurfacePoint {
            let steep = if z < 0. { 0.25 } else { self.1 };
            SurfacePoint {
                height: -steep * z - if z < 0. { 0. } else { self.0 },
                dhdx: 0.,
                dhdz: -steep,
            }
        }
        fn profile(&self, _: f64, _: f64, _: &mut ContactProfile) {}
        fn appearance(&self, _: f64, _: f64) -> SurfaceDesc {
            Default::default()
        }
        fn obstacles(&self, _: f64, _: f64, _: f64, _: &mut dyn FnMut(&Obstacle)) {}
        fn bounds(&self) -> Bounds {
            Bounds {
                min_x: -500.,
                min_z: -500.,
                max_x: 500.,
                max_z: 500.,
            }
        }
    }

    #[test]
    fn the_helmet_holds_steady_over_a_hop_and_tips_down_with_a_long_fall() {
        // Speed up at takeoff, then the hill.
        for (up, hill) in [
            (2.5, Step(0., 0.25)),
            (1.5, Step(12., 0.45)),
            (1.5, Step(12., 0.05)),
        ] {
            for hz in [30., 60., 120.] {
                let mut camera = Camera {
                    mode: Mode::Helmet,
                    ..Default::default()
                };
                let ground = |t: f64| hill.height(0., 18. * t);
                let fall = |t: f64| (up - 4.5) * t - 0.5 * 9.81 * t * t;
                let mut land = 0.02;
                while fall(land) > ground(land) {
                    land += 0.001;
                }
                let spot = DVec3::new(0., ground(land), 18. * land);
                let (mut before, mut most) = (0., 0_f64);
                for i in 0..((1.5 + land) * hz) as usize {
                    let t = i as f64 / hz - 1.5;
                    let mut s = Snapshot {
                        time: t + 1.5,
                        mode: SkierMode::Skiing,
                        velocity: DVec3::new(0., -4.5, 18.),
                        ..Default::default()
                    };
                    let mut feet = DVec3::new(0., -4.5 * t, 18. * t);
                    if t >= 0. {
                        s.mode = SkierMode::Airborne;
                        s.velocity.y += up - 9.81 * t;
                        feet.y = fall(t);
                    }
                    s.com = feet + DVec3::Y;
                    s.upper.q = DQuat::from_rotation_x(0.5);
                    s.upper.p = s.com + DVec3::Y * 0.25;
                    s.pelvis = s.upper;
                    let v = camera.update(&s, &hill, 1. / hz, Default::default(), DVec2::ZERO);
                    let pitch = |d: DVec3| d.normalize().y.asin().to_degrees();
                    let view = pitch(v.direction);
                    if t < 0. {
                        before = view;
                    } else if hill.0 == 0. {
                        most = most.max((view - before).abs());
                    } else if (0.5..land - 0.3).contains(&t) {
                        most = most.max((view - pitch(spot - v.eye)).abs());
                    }
                }
                println!(
                    "{} m, runs out at {}, {hz} Hz: {most:.1} degrees",
                    hill.0, hill.1
                );
                assert!(most < if hill.0 == 0. { 5. } else { 10. }, "{most}");
            }
        }
    }

    #[test]
    fn helmet_flex_on_landing_recovers_at_any_frame_rate() {
        let mut snap = Snapshot {
            velocity: DVec3::Z * 20.,
            ..Default::default()
        };
        let peak = |hz| {
            let mut mount = Mount::default();
            let dt = 1. / f64::from(hz);
            for _ in 0..hz / 10 {
                mount.step(&snap, dt, 1.);
            }
            let pitch = mount.tilt.x;
            assert!(pitch < 0.);
            assert_eq!(mount.step(&snap, 0., 0.).x, pitch);
            for _ in 0..hz {
                mount.step(&snap, dt, 0.);
            }
            assert!(mount.tilt.length() < 0.0001);
            pitch
        };
        let pitch = peak(60);
        for rate in [30, 90, 120] {
            assert!((peak(rate) - pitch).abs() < 1e-9);
        }
        snap.velocity = DVec3::ZERO;
        assert_eq!(Mount::default().step(&snap, 0.1, 1.), DVec2::ZERO);
    }

    #[test]
    fn chatter_needs_pressure_and_a_hard_surface() {
        let mut s = Snapshot {
            velocity: DVec3::Z * 30.,
            ..Default::default()
        };
        for ski in &mut s.skis {
            ski.hardness = 1.;
        }
        let tilt = |s: &Snapshot| Mount::default().step(s, 1. / 60., 0.).length();
        assert_eq!(tilt(&s), 0.);
        for ski in &mut s.skis {
            ski.load = 425.;
        }
        assert!(tilt(&s) > 0.0001);
        for ski in &mut s.skis {
            ski.hardness = 0.;
        }
        assert_eq!(tilt(&s), 0.);
    }
}
