//! Where the ski bears relative to each ankle. The ankles respond first,
//! the heavier trunk follows through the legs in the usual stance solver.

use super::ease;
use crate::math::{Pcg32, clamp, fmin, smoothstep};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Balance {
    // Filter the moment, so a ski barely brushing the end has little say.
    moment: [f64; 2],
    force: [f64; 2],
    request: f64,
    width: f64,
    motor: Option<Pcg32>,
    next: f64,
    error: f64,
    drift: f64,
    crosswise: f64,
}

impl Balance {
    pub fn land(&mut self, seed: u64) {
        self.motor = Some(Pcg32::new(seed, 83));
        self.next = 0.;
    }

    // Motor error changes the pressure a skier asks for, never the
    // pose or the impulse of the rail. An unloaded ski cannot act on it.
    pub fn adjust(&mut self, speed: f64, across: f64, dt: f64) {
        // Along the rail the base is supported lengthwise. Contact can
        // travel from tip to tail in a few milliseconds at a kink. Only
        // follow it with the ankles and hips as the ski turns across.
        self.crosswise = smoothstep(0.1, 0.5, across.abs());
        let Some(rng) = &mut self.motor else { return };
        self.next -= dt;
        if self.next <= 0. {
            self.error = rng.range(-1., 1.);
            self.next += rng.range(0.18, 0.36);
        }
        let thin = 1. - smoothstep(0.04, 0.20, self.width);
        let slow = 1. - smoothstep(6., 17., speed.abs());
        let spread = 0.012 + (0.030 + 0.055 * slow) * thin * across * across;
        let centre = 1. - smoothstep(0.01, 0.11, self.request.abs());
        self.drift += (self.error * spread * centre - self.drift) * ease(dt, 0.065);
    }

    pub fn step(&mut self, load: [f64; 2], arm: [f64; 2], stick: f64, width: f64, dt: f64) {
        self.width = width;
        let response = ease(dt, 0.045);
        for i in 0..2 {
            self.moment[i] += (load[i] * arm[i] - self.moment[i]) * response;
            self.force[i] += (load[i] - self.force[i]) * response;
        }
        let want = stick * smoothstep(0.08, 0.3, stick.abs()) * 0.16;
        self.request += (want - self.request) * ease(dt, 0.11);
    }

    /// Fore-aft weight shift at the hips in metres. Follow part of a
    /// loaded ski's deflection while keeping the knees over the boots.
    pub fn reach(&self) -> f64 {
        let force = self.force[0] + self.force[1];
        let moment = self.moment[0] + self.moment[1];
        let arm = moment / (force + 80.);
        let held = smoothstep(0., 200., force);
        self.request * held + self.crosswise * (self.drift * held + 0.45 * clamp(arm, -0.16, 0.16))
    }

    /// A press uses hip travel that would otherwise right the body.
    /// At full extension only the width of the support is left.
    pub fn check(
        &self,
        total: f64,
        bend: f64,
        across: f64,
        offset: f64,
        height: f64,
        mass: f64,
    ) -> f64 {
        let force = self.force[0] + self.force[1];
        let moment = self.moment[0] + self.moment[1];
        let swing = (force * offset - moment) * across / (mass * height);
        // Keep the ordinary leg response while the skier has room
        // to absorb a landing. As they extend, the hips can contribute
        // a diminishing counter-moment before the boots tip over.
        let spent = smoothstep(0.025, 0.14, self.request.abs());
        let ask = total - bend;
        let hip = if ask * swing < 0. {
            (1. - spent) * fmin(0.18 * force, 160.)
        } else {
            0.
        };
        let reserve = (force * self.width + hip) / (mass * height);
        let limited = swing + clamp(ask - swing, -reserve, reserve);
        let w = spent * across * across * smoothstep(40., 300., force);
        total + w * (limited - ask)
    }

    /// Moment about the boot in Nm. The load sets the leverage available
    /// to press the shovel or tail. Don't kick a ski hanging in space.
    pub fn flex(&self, i: usize, load: f64) -> f64 {
        let measured = self.moment[i] / (self.force[i] + 40.);
        let wanted = self.request + self.crosswise * self.drift;
        let arm = wanted + 0.4 * (wanted - self.crosswise * measured);
        fmin(load, self.force[i]) * clamp(arm, -0.23, 0.23)
    }
}

#[test]
fn a_press_spends_hip_travel_and_releasing_it_restores_the_correction() {
    let mut legs = Balance::default();
    let check = |legs: &Balance| legs.check(-6., 0., 1., 0.12, 0.85, 80.);
    for stick in [0., 1., 0.] {
        for _ in 0..400 {
            legs.step([800., 0.], [0., 0.], stick, 0.06, 0.001);
        }
        assert_eq!(legs.flex(1, 0.), 0.);
        if stick == 0. {
            assert_eq!(check(&legs), -6.);
        } else {
            assert!(legs.flex(0, 800.) > 0.);
            assert!(check(&legs) > 0.);
        }
    }
}

#[test]
fn a_contact_travelling_along_a_flat_ski_is_not_a_press() {
    let mut legs = Balance::default();
    legs.land(41);
    for speed in [6., 22., 27.] {
        for i in 0..80 {
            legs.step([1900., 0.], [0.8 - 0.02 * i as f64, 0.], 0., 0.06, 0.001);
            legs.adjust(speed, 0.05, 0.001);
            assert_eq!(legs.reach(), 0.);
            assert_eq!(legs.flex(0, 1900.), 0.);
        }
    }
    legs.adjust(22., 1., 0.001);
    assert!(legs.reach().abs() > 0.01 && legs.flex(0, 1900.).abs() > 1.);
}
