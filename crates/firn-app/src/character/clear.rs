//! Hands and poles stay out of the legs and the trunk when the body folds up.

use glam::DVec3;

/// A part of the body as a line with a thickness, m.
#[derive(Clone, Copy, Debug)]
pub struct Thick {
    pub from: DVec3,
    pub to: DVec3,
    pub thick: f64,
}

impl Thick {
    /// How far `p` has to move to be out of it, and that much nothing outside.
    /// Straight out, and to `side` from its middle.
    fn push(&self, p: DVec3, side: DVec3) -> DVec3 {
        let along = self.to - self.from;
        let share = (p - self.from).dot(along) / along.length_squared().max(1e-9);
        let out = p - self.from - along * share.clamp(0., 1.);
        let short = self.thick - out.length();
        if short <= 0. {
            return DVec3::ZERO;
        }
        (out + side * 0.03).normalize_or(side) * short
    }
}

/// The nearest place for a hand that is in none of `parts`.
pub fn hand(p: DVec3, parts: &[Thick], side: DVec3) -> DVec3 {
    // Out of one it may be in the next.
    (0..3).fold(p, |p, _| {
        parts.iter().fold(p, |p, part| p + part.push(p, side))
    })
}

/// The nearest way for a pole of a length from `grip` that goes through none of
/// `parts`.
pub fn pole(grip: DVec3, way: DVec3, length: f64, parts: &[Thick], side: DVec3) -> DVec3 {
    let mut way = way;
    for _ in 0..3 {
        for part in parts {
            // Next to the hand it cannot help being close.
            let deepest = (3..=10)
                .map(|k| grip + way * (length * f64::from(k) / 10.))
                .map(|p| (p, part.push(p, side)))
                .max_by(|a, b| a.1.length_squared().total_cmp(&b.1.length_squared()));
            if let Some((p, push)) = deepest {
                way = (p + push - grip).normalize_or(way);
            }
        }
    }
    way
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn things_go_round_a_leg_and_others_stay() {
        let leg = [Thick {
            from: DVec3::ZERO,
            to: DVec3::new(0., 0., 0.5),
            thick: 0.1,
        }];
        let away = DVec3::new(0.2, 0., 0.2);
        assert_eq!(hand(away, &leg, DVec3::X), away);
        for inside in [DVec3::new(0., 0., 0.2), DVec3::new(0.02, 0.05, 0.4)] {
            let p = hand(inside, &leg, DVec3::X);
            assert!(p.with_z(0.).length() > 0.0999, "{p}");
        }
        let grip = DVec3::new(0.05, 0.3, 0.2);
        let way = pole(grip, DVec3::NEG_Y, 1.2, &leg, DVec3::X);
        for k in 3..=10 {
            let p = grip + way * (0.12 * f64::from(k));
            assert!(p.with_z(0.).length() > 0.09, "{p}");
        }
        assert_eq!(pole(away, DVec3::Y, 1.2, &leg, DVec3::X), DVec3::Y);
    }
}
