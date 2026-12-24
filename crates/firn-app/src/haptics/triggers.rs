//! How the triggers of a DualSense push back.
//!
//! The left one slows, so it gets stiffer with speed and shakes when the skis scrape
//! over hard snow. The right one goes, so it is light, and heavy while the poles push.
//! Both are loose in the air and in a fall.

use firn_sim::snapshot::{SkierMode, Snapshot};
use serde::{Deserialize, Serialize};

/// What a finger feels on one trigger.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum TriggerFeel {
    #[default]
    Loose,
    /// Pushes back this hard at the top and at the bottom of its travel, 0 to 1.
    Firm([f32; 2]),
    /// Shakes this hard, 0 to 1, this often, Hz.
    Shake(f32, f32),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TriggerConfig {
    /// The left one at the top and at the bottom of its travel, standing still.
    pub slow: [f32; 2],
    /// The same at `slow_speed`.
    pub slow_fast: [f32; 2],
    pub slow_speed: f32,
    /// The skis scrape from this speed sideways on, and until this one, m/s.
    pub scrape: [f32; 2],
    /// Snow at least this hard shakes, 0 powder to 1 ice.
    pub scrape_hardness: f32,
    /// How hard the shaking is, and how often: at `scrape[0]`, and more for each m/s, Hz.
    pub shake: f32,
    pub shake_hz: [f32; 2],
    /// The right one, and while the poles push.
    pub go: [f32; 2],
    pub push: [f32; 2],
}

impl Default for TriggerConfig {
    fn default() -> Self {
        Self {
            slow: [0.1, 0.3],
            slow_fast: [0.25, 0.8],
            slow_speed: 25.0,
            scrape: [3.0, 2.0],
            scrape_hardness: 0.7,
            shake: 0.45,
            shake_hz: [18.0, 1.5],
            go: [0.05, 0.15],
            push: [0.45, 0.75],
        }
    }
}

/// Remembers whether the skis scrape, so that the shaking does not come and go.
#[derive(Clone, Copy, Debug, Default)]
pub struct TriggerMix {
    scraping: bool,
}

impl TriggerMix {
    /// The left and the right trigger, `strength` 0 to 1.
    pub fn step(&mut self, snap: &Snapshot, c: &TriggerConfig, strength: f32) -> [TriggerFeel; 2] {
        if snap.mode != SkierMode::Skiing || strength <= 1e-4 {
            self.scraping = false;
            return [TriggerFeel::Loose; 2];
        }
        let fine = |x: f64| if x.is_finite() { x as f32 } else { 0.0 };
        let on = |s: &&firn_sim::snapshot::SkiSnap| s.attached && s.load > 50.0;
        let slip = snap.skis.iter().filter(on);
        let slip = slip.fold(0.0, |m: f32, s| m.max(fine(s.slip_speed.abs())));
        let hard = snap.skis.iter().filter(on);
        let hard = hard.fold(0.0, |m: f32, s| m.max(fine(s.hardness)));
        let least = c.scrape[usize::from(self.scraping)];
        self.scraping = slip > least && hard >= c.scrape_hardness;
        let left = if self.scraping {
            let hz = c.shake_hz[0] + c.shake_hz[1] * (slip - c.scrape[0]).max(0.0);
            // Steps of 4 Hz: each change is a message to the pad.
            TriggerFeel::Shake(c.shake * strength, ((hz / 4.0).round() * 4.0).min(40.0))
        } else {
            let fast = fine(snap.velocity.length()) / c.slow_speed.max(1.0);
            firm(c.slow, c.slow_fast, fast, strength)
        };
        // The first half of a stroke is the push, the second swings the poles forward.
        let stroke = fine(snap.control.stroke);
        let pushing = stroke > 0.0 && stroke < 1.0;
        let right = firm(c.go, c.push, f32::from(u8::from(pushing)), strength);
        [left, right]
    }
}

fn firm(a: [f32; 2], b: [f32; 2], t: f32, strength: f32) -> TriggerFeel {
    let t = t.clamp(0.0, 1.0);
    let at = |i: usize| ((a[i] + (b[i] - a[i]) * t) * strength).clamp(0.0, 1.0);
    // Steps of a twentieth, for the same reason.
    TriggerFeel::Firm([at(0), at(1)].map(|x| (x * 20.0).round() / 20.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use firn_sim::snapshot::SkiSnap;
    use glam::DVec3;

    fn ride(speed: f64, slip: f64, hardness: f64) -> Snapshot {
        let ski = SkiSnap {
            attached: true,
            load: 400.0,
            slip_speed: slip,
            hardness,
            ..SkiSnap::default()
        };
        Snapshot {
            velocity: DVec3::Z * speed,
            skis: [ski; 2],
            ..Snapshot::default()
        }
    }

    fn feel(snap: &Snapshot) -> [TriggerFeel; 2] {
        TriggerMix::default().step(snap, &TriggerConfig::default(), 1.0)
    }

    #[test]
    fn the_brake_is_stiffer_at_speed_and_shakes_on_ice() {
        let stiff = |speed| match feel(&ride(speed, 0.0, 1.0))[0] {
            TriggerFeel::Firm([top, bottom]) => {
                assert!(bottom > top);
                bottom
            }
            other => panic!("{other:?}"),
        };
        assert!(stiff(20.0) > stiff(8.0) + 0.1 && stiff(8.0) > stiff(0.0));
        assert!(matches!(
            feel(&ride(15.0, 8.0, 0.95))[0],
            TriggerFeel::Shake(..)
        ));
        // Powder never shakes.
        assert!(matches!(
            feel(&ride(15.0, 8.0, 0.1))[0],
            TriggerFeel::Firm(_)
        ));
    }

    #[test]
    fn scraping_does_not_flicker() {
        let (mut mix, c) = (TriggerMix::default(), TriggerConfig::default());
        let mut changes = 0;
        let mut last = None;
        for i in 0..200 {
            let slip = 3.0 + 0.6 * f64::from(i).sin();
            let shakes = matches!(
                mix.step(&ride(12.0, slip, 0.9), &c, 1.0)[0],
                TriggerFeel::Shake(..)
            );
            changes += usize::from(last.is_some_and(|l| l != shakes));
            last = Some(shakes);
        }
        assert!(changes <= 1, "{changes}");
    }

    #[test]
    fn the_right_one_is_heavy_only_while_the_poles_push() {
        let mut s = ride(3.0, 0.0, 0.5);
        let idle = feel(&s)[1];
        s.control.stroke = 0.5;
        assert_ne!(feel(&s)[1], idle);
        s.control.stroke = 1.5;
        assert_eq!(feel(&s)[1], idle);
    }

    #[test]
    fn both_are_loose_in_the_air_in_a_fall_and_when_turned_off() {
        for mode in [SkierMode::Airborne, SkierMode::Crashed] {
            let s = Snapshot {
                mode,
                ..ride(20.0, 9.0, 1.0)
            };
            assert_eq!(feel(&s), [TriggerFeel::Loose; 2]);
        }
        let off = TriggerMix::default().step(&ride(20., 0., 1.), &TriggerConfig::default(), 0.0);
        assert_eq!(off, [TriggerFeel::Loose; 2]);
    }
}
