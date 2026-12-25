//! Follow changes in ski contact without attaching the horizon to ski vibration.
use super::{SkierMode, Snapshot, smoothstep};

#[derive(Clone, Default)]
pub(super) struct Response {
    pub wide: f64,
    pub lean: f64,
    load: f64,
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
                chatter: 0.,
            };
            return;
        }
        let follow = |rate: f64| 1. - (-rate * dt).exp();
        self.wide += (wide - self.wide) * follow(4.);
        self.lean += (lean - self.lean) * follow(8.);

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

    pub fn vibration(&self, time: f64) -> f64 {
        self.chatter * (0.075 * (43. * time).sin() + 0.045 * (67. * time).sin())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
