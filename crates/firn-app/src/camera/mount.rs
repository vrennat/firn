//! Give in the straps of a chest camera and the smaller motion left
//! after the skier's neck takes up the same loads at the helmet.

use firn_sim::{math::smoothstep, snapshot::Snapshot};
use glam::{DVec2, DVec3};

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Mount {
    // Pitch and roll in radians, and how quickly the straps are yielding.
    tilt: DVec2,
    rate: DVec2,
    velocity: Option<DVec3>,
    phase: f64,
}

impl Mount {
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
