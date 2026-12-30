//! Follow the actual angle between the skis and the box, including
//! switch entries. Staying in a slide earns no extra rotation.
use firn_sim::grind::GrindSnap;
use std::f64::consts::{PI, TAU};

#[derive(Default)]
pub(super) struct Turns {
    previous: Option<(f64, f64)>,
    travel: f64,
    earned: u16,
}

impl Turns {
    pub(super) fn read(&mut self, now: f64, grind: &GrindSnap) -> Option<u16> {
        if !grind.on || grind.speed.abs() <= 2. || !grind.yaw.is_finite() {
            *self = Self::default();
            return None;
        }
        let (at, yaw) = self.previous.replace((now, grind.yaw))?;
        let delta = (grind.yaw - yaw + PI).rem_euclid(TAU) - PI;
        // More than a quarter turn in a sample at this rate exceeds the
        // skis' turning speed. Treat a jump like missing contact.
        if now - at > 0.10 || delta.abs() > PI * 0.5 {
            self.travel = 0.;
            self.earned = 0;
            return None;
        }
        // atan2 wraps at the tails. Only the furthest completed
        // half-turn on this contact counts, never accumulated jitter.
        self.travel += delta;
        let half_turns = ((self.travel.abs() + 12_f64.to_radians()) / PI) as u16;
        if half_turns <= self.earned {
            return None;
        }
        self.earned = half_turns;
        Some(half_turns.saturating_mul(180))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossing_switch_and_unwinding_cannot_farm_another_spin() {
        for sign in [-1., 1.] {
            let mut turns = Turns::default();
            let mut grind = GrindSnap {
                on: true,
                speed: 32.,
                ..Default::default()
            };
            let mut awards = Vec::new();
            for (i, deg) in (0..=72).chain((0..72).rev()).enumerate() {
                grind.yaw = (sign * f64::from(deg) * 5_f64.to_radians() + 2. * PI - 0.06)
                    .rem_euclid(TAU)
                    - PI;
                if let Some(credit) = turns.read(i as f64 / 120., &grind) {
                    awards.push(credit);
                }
            }
            assert_eq!(awards, [180, 360]);
            grind.on = false;
            assert!(turns.read(2., &grind).is_none());
            grind.on = true;
            assert!(turns.read(2.1, &grind).is_none());
        }
    }

    #[test]
    fn a_slide_and_alternating_quarter_turns_never_add_up_to_a_spin() {
        let mut turns = Turns::default();
        let mut grind = GrindSnap {
            on: true,
            speed: 12.,
            ..Default::default()
        };
        for i in 0..=240 {
            let angle = if i < 60 {
                90
            } else {
                (i % 60 - 30_i32).abs() * 3
            };
            grind.yaw = f64::from(angle).to_radians();
            assert_eq!(turns.read(f64::from(i) / 60., &grind), None);
        }
        // A discontinuous change of heading is not a measured half-turn.
        grind.yaw -= PI;
        assert_eq!(turns.read(4.01, &grind), None);
    }

    #[test]
    fn losing_contact_speed_or_samples_breaks_a_turn() {
        for (on, speed, gap) in [(false, 12., 0.), (true, 1., 0.), (true, 12., 0.2)] {
            let mut turns = Turns::default();
            let mut grind = GrindSnap {
                on: true,
                speed: 12.,
                ..Default::default()
            };
            for i in 0..=60 {
                grind.yaw = f64::from(i * 3).to_radians();
                grind.on = i != 30 || on;
                grind.speed = if i == 30 { speed } else { 12. };
                let now = f64::from(i) / 120. + if i >= 30 { gap } else { 0. };
                assert_eq!(turns.read(now, &grind), None);
            }
        }
    }
}
