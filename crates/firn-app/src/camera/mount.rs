//! Give in the straps of a chest camera and the smaller motion left
//! after the skier's neck takes up the same loads at the helmet.

use super::{Camera, Mode, Rig};
use firn_sim::{
    math::{smoothstep, wrap_angle},
    snapshot::{SkierMode, Snapshot},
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
}

/// When the lens turns past the cheek it must travel with the head.
/// Pivoting in front of a bent chest would look through the near sleeve.
pub(crate) fn helmet_eye(s: &Snapshot, eye: DVec3, direction: DVec3, up: DVec3) -> DVec3 {
    let level = direction - up * direction.dot(up);
    let across = smoothstep(0.6, 0., level.dot(s.upper.forward()))
        * smoothstep(0.9, 0.45, direction.dot(s.upper.forward()));
    let beyond = level / level.length().max(0.45);
    eye.lerp(s.upper.p + up * 0.33 + beyond * 0.28, across)
}

impl Camera {
    /// A body-mounted camera. Use the upper body's rotation for the mount,
    /// including spins and inversions. On snow the neck can look further
    /// into a turn and level out more of the bank than a chest strap can.
    pub(super) fn ride_along(
        &mut self,
        s: &Snapshot,
        dt: f64,
        slope: f64,
        rig: &Rig,
        look: DVec2,
        tilt: DVec2,
    ) -> (DVec3, DVec3, f64) {
        let helmet = self.mode == Mode::Helmet;
        let chest = s.upper.q;
        let carrying = s.trick.on || s.mode == SkierMode::Airborne;
        let backwards = helmet && s.upper.forward().dot(s.velocity.with_y(0.)) < -1.2;
        if !s.trick.on {
            self.mount.trick_neck = None;
        }
        let mut lift = DVec3::Y;
        let target = if self.reduced_motion && carrying {
            self.facing() * DQuat::from_rotation_x(-rig.tilt.to_radians())
        } else if helmet && s.trick.on {
            // Carry the neck turn through a trick. Re-evaluating which end
            // leads in mid-air would reverse the view halfway through a spin.
            let (neck, up) = self.mount.trick_neck.unwrap_or_else(|| {
                let gaze = if backwards {
                    chest.conjugate() * self.mount.on_snow(s, slope, rig, helmet, false)
                } else {
                    DQuat::from_rotation_x(-rig.tilt.to_radians() * 0.45)
                };
                (gaze, chest.conjugate() * DVec3::Y)
            });
            self.mount.trick_neck = Some((neck, up));
            // World up would put the lens at the waist halfway through a flip.
            lift = chest * up;
            chest * neck
        } else if carrying && !backwards {
            chest * DQuat::from_rotation_x(-rig.tilt.to_radians() * 0.45)
        } else {
            // Keep looking over the shoulder on a straight switch jump.
            self.mount
                .on_snow(s, slope, rig, helmet, self.reduced_motion)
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
        if helmet {
            arm = helmet_eye(s, s.com + arm, forward, lift) - s.com;
        }
        if !self.ready || rig.carry == 0. {
            self.drag = arm;
        }
        self.drag += (arm - self.drag) * (1. - (-dt * rig.carry).exp());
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
    fn on_snow(&mut self, s: &Snapshot, slope: f64, rig: &Rig, helmet: bool, calm: bool) -> DQuat {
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
        let toward = if helmet { 0.41 } else { 0.08 };
        let glance = angle.clamp(-1.25, 1.25) * toward * (1. - switch);
        let gaze = if helmet && self.shoulder != 0. {
            // Blend before unwrapping. On a full pivot the exit is over the
            // opposite shoulder, so scaling an unwrapped turn costs a full spin.
            let back = self.shoulder * std::f64::consts::PI;
            back + wrap_angle(glance + angle * switch - back)
        } else {
            glance + self.shoulder * 0.76 * switch
        };
        let heading = yaw + gaze * smoothstep(0.5, 2., speed);
        let ground = slope + rig.level * (-slope).max(0.);
        let pitch = f.y.clamp(-1., 1.).asin();
        let bank = left.y.atan2((shoulders * DVec3::Y).y);
        let mixed = ground + (pitch - ground).clamp(-0.56, 0.56) * if helmet { 0.21 } else { 0.54 };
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

    pub fn step(&mut self, s: &Snapshot, dt: f64, landing: f64, chest: bool) -> DVec2 {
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
        let target = DVec2::new(pitch + 0.009 * chatter, roll + 0.006 * chatter)
            * moving
            * if chest { 1. } else { 0.46 };
        // Exact critically damped step for a fixed target over this frame.
        let w = if chest { 29. } else { 22. };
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
    use crate::ride::Ride;
    use firn_sim::test_hill::Lane;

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
                        assert!(eye.z > 0.18 && eye.length() < 0.5, "step {i} {eye:?}");
                        assert!(view.direction.with_y(0.).normalize().z > 0.95, "step {i}");
                    }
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

    #[test]
    fn landing_flex_is_stronger_on_the_chest_and_recovers_at_any_frame_rate() {
        let mut snap = Snapshot {
            velocity: DVec3::Z * 20.,
            ..Default::default()
        };
        let peak = |hz, chest| {
            let mut mount = Mount::default();
            let dt = 1. / f64::from(hz);
            for _ in 0..hz / 10 {
                mount.step(&snap, dt, 1., chest);
            }
            let pitch = mount.tilt.x;
            assert!(pitch < 0.);
            assert_eq!(mount.step(&snap, 0., 0., chest).x, pitch);
            for _ in 0..hz {
                mount.step(&snap, dt, 0., chest);
            }
            assert!(mount.tilt.length() < 0.0001);
            pitch
        };
        let chest = peak(60, true);
        assert!(chest < peak(60, false) * 2.);
        for rate in [30, 90, 120] {
            assert!((peak(rate, true) - chest).abs() < 1e-9);
        }
        snap.velocity = DVec3::ZERO;
        assert_eq!(Mount::default().step(&snap, 0.1, 1., true), DVec2::ZERO);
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
        let tilt = |s: &Snapshot| Mount::default().step(s, 1. / 60., 0., true).length();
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
