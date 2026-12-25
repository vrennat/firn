//! Follow changes in ski contact without attaching the horizon to ski vibration.
use super::{DVec3, SkierMode, Snapshot, smoothstep};

#[derive(Clone, Default)]
pub(super) struct Response {
    pub wide: f64,
    pub lean: f64,
    velocity: DVec3,
    load: f64,
    /// Deflection of the mount, in units of the rig's landing travel.
    pub compression: f64,
    rate: f64,
    chatter: f64,
}

impl Response {
    pub fn update(&mut self, s: &Snapshot, dt: f64, cut: bool) {
        let speed = s.velocity.length();
        let wide = (speed / 32.).min(1.);
        let load = s.skis[0].load + s.skis[1].load;
        let lean = s.control.edge_target;
        if cut {
            *self = Self {
                wide,
                lean,
                load,
                velocity: s.velocity,
                ..Self::default()
            };
            return;
        }
        let follow = |rate: f64| 1. - (-rate * dt).exp();
        self.wide += (wide - self.wide) * follow(2.5);
        // Bank with the actual curve. An edge set during a skid can point
        // across the run long before the skier changes direction.
        let right = s.velocity.cross(DVec3::Y).normalize_or_zero();
        let dv = s.velocity - self.velocity;
        self.velocity = s.velocity;
        let bank = if dt > 0. && dv.length() < 6. && s.mode == SkierMode::Skiing {
            (dv.dot(right) / (10. * dt)).clamp(-1., 1.) * smoothstep(1., 7., speed)
        } else {
            0.
        };
        self.lean += (0.32 * lean + 0.68 * bank - self.lean) * follow(6.);

        // Exact damped spring step. Peak travel about 65 ms after contact,
        // then a small rebound, independent of display refresh rate.
        let (sin, cos) = (16. * dt).sin_cos();
        let decay = (-11. * dt).exp();
        let x = self.compression;
        let y = (self.rate + 11. * x) / 16.;
        self.compression = decay * (x * cos + y * sin);
        self.rate = 16. * decay * (y * cos - x * sin) - 11. * self.compression;

        // Reject a steady load, even in a hard carve. A skidding edge on
        // hardpack also vibrates under sustained lateral slip.
        let pulse = smoothstep(70., 600., (load - self.load).abs());
        self.load += (load - self.load) * follow(12.);
        let mut rough: f64 = 0.;
        if s.mode == SkierMode::Skiing {
            for k in &s.skis {
                let bite = smoothstep(20., 260., k.load) * k.hardness.clamp(0., 1.);
                rough = rough.max(bite * (pulse + 0.55 * smoothstep(0.4, 3., k.slip_speed.abs())));
            }
        }
        let target = rough.min(1.) * smoothstep(3., 14., speed);
        self.chatter += (target - self.chatter) * follow(20.);
    }

    pub fn land(&mut self, strength: f64) {
        // A second ski touching down cannot double the compression.
        self.rate = self
            .rate
            .max(35. * (strength - self.compression.max(0.)).max(0.));
    }

    pub fn vibration(&self, time: f64) -> f64 {
        self.chatter * (0.075 * (43. * time).sin() + 0.045 * (67. * time).sin())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_mount_compresses_then_recovers_at_any_refresh_rate() {
        let s = Snapshot::default();
        for hz in [30, 60, 120] {
            let mut r = Response::default();
            r.land(1.);
            assert_eq!(r.compression, 0.);
            let mut peak = 0_f64;
            let mut rebound = 0_f64;
            for i in 1..=hz {
                r.update(&s, 1. / f64::from(hz), false);
                peak = peak.max(r.compression);
                rebound = rebound.min(r.compression);
                if i == hz / 15 {
                    let expected = 35. / 16. * (-11_f64 / 15.).exp() * (16_f64 / 15.).sin();
                    assert!((r.compression - expected).abs() < 1e-9);
                }
            }
            assert!((0.90..0.95).contains(&peak));
            assert!((-0.13..-0.08).contains(&rebound));
            assert!(r.compression.abs() < 0.001);
            r.land(1.);
            r.update(&s, 0.04, false);
            r.update(&s, 0., true);
            assert_eq!((r.compression, r.rate), (0., 0.));
        }
    }

    #[test]
    fn banking_follows_the_arc_more_than_the_edge() {
        let turn = |side: f64| {
            let mut r = Response::default();
            let mut s = Snapshot::default();
            s.control.edge_target = 1.;
            s.velocity.z = 15.;
            r.update(&s, 0., true);
            for _ in 0..60 {
                s.velocity.x -= side * 0.15;
                r.update(&s, 1. / 60., false);
            }
            r.lean
        };
        assert!(turn(1.) > 0.8);
        assert!(turn(-1.) < -0.15);
        assert!(turn(0.).abs() < 0.35);
    }

    #[test]
    fn rough_contact_is_bounded_and_cuts_clear_it() {
        let mut s = Snapshot {
            mode: SkierMode::Skiing,
            ..Default::default()
        };
        s.velocity.z = 20.;
        s.skis[0].load = 800.;
        s.skis[0].slip_speed = 4.;
        s.skis[0].hardness = 1.;
        let mut r = Response::default();
        r.update(&s, 0., true);
        for _ in 0..60 {
            r.update(&s, 1. / 60., false);
        }
        assert!(r.chatter > 0.5 && r.chatter <= 1.);
        s.skis[0].hardness = 0.;
        for _ in 0..60 {
            r.update(&s, 1. / 60., false);
        }
        assert!(r.chatter < 0.001);
        s.velocity.z = 0.;
        r.update(&s, 1. / 60., false);
        assert!(r.wide > 0.4);
        r.update(&s, 0., true);
        assert_eq!((r.wide, r.chatter), (0., 0.));
    }
}
