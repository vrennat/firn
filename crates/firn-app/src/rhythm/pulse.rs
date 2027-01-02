//! A short, distinct contact in the handles. The continuous edge and
//! surface mix for free skiing is too busy at the speed of this course.
use super::line::{Line, Move};
use crate::haptics::mix::{HapticFrame, SideRumble};
use firn_sim::snapshot::SimEvent;

#[derive(Default)]
pub(super) struct Pulse {
    start: f64,
    low: f32,
    high: f32,
    side: f32,
    length: f64,
    accent: Option<(f64, f32, f32)>,
}

/// How long a contact lasts on skis, and a blow in a fall, s.
const CONTACT: f64 = 0.14;
const BLOW: f64 = 0.065;

impl Pulse {
    pub fn listen(&mut self, before: f64, now: f64, events: &[SimEvent], line: &Line, down: bool) {
        if now <= before {
            *self = Self::default();
            return;
        }
        // In a fall only what hits the body counts. The song waits.
        if down {
            // It also cuts off what the skis were still telling.
            if self.length != BLOW {
                *self = Self::default();
            }
            let hardest = events
                .iter()
                .filter_map(|event| match *event {
                    SimEvent::BodyImpact { speed, .. }
                    | SimEvent::ObstacleHit { speed, .. }
                    | SimEvent::Landing { speed } => Some(speed as f32),
                    _ => None,
                })
                .fold(0., f32::max);
            if hardest > 0. {
                // As hard as on the mountain, and the same in both hands.
                let gain = 0.65 * hardest / (hardest + 6.);
                self.strike(now, 0.95 * gain, 0.45 * gain, 0.);
                self.length = BLOW;
            }
            return;
        }
        // Listen only for a new accent crossed by this frame. A pause,
        // rejoin or slow redraw must never deliver a backlog of vibrations.
        let accents = &line.chart.accents;
        let next = accents.partition_point(|a| a.at <= now);
        if let Some(hit) = accents[..next].last()
            && hit.at > before
            && hit.strength >= 0.5
        {
            self.accent = Some((hit.at, hit.strength, hit.bright));
        }
        if let Some(link) = line.last.filter(|l| l.at > before)
            && let Move::Carve { right } = link.action
        {
            self.strike(link.at, 0.10, 0.31, if right { 1. } else { -1. });
        }
        if let Some(hit) = line.last_gate.filter(|g| g.at > before) {
            self.strike(hit.at, 0.23, 0.34, 0.);
        }
        for event in events {
            match *event {
                SimEvent::RailOn { .. } => self.strike(now, 0.14, 0.38, 0.),
                SimEvent::RailOff { .. } => self.strike(now, 0.11, 0.21, 0.),
                SimEvent::Landing { speed } if speed > 1.8 => {
                    self.strike(now, (speed as f32 * 0.074).min(0.62), 0.10, 0.);
                }
                _ => {}
            }
        }
    }

    fn strike(&mut self, start: f64, low: f32, high: f32, side: f32) {
        // A grind, landing and trick can belong to one contact.
        if start - self.start < 0.075 && self.low + self.high >= low + high {
            return;
        }
        *self = Self {
            start,
            low,
            high,
            side,
            length: CONTACT,
            accent: None,
        };
    }

    pub fn frame(&self, time: f64, strength: f32) -> HapticFrame {
        // Contacts take priority. Bass goes to the low motors and brighter
        // attacks to the high ones, leaving silence between accents.
        if let Some((at, weight, bright)) = self.accent
            && (self.low + self.high == 0. || time - self.start >= CONTACT)
            && (0. ..0.072).contains(&(time - at))
        {
            let gain = strength * weight * (1. - ((time - at) / 0.072) as f32).powi(2);
            let tick = SideRumble {
                low: gain * (0.22 - 0.17 * bright),
                high: gain * (0.04 + 0.13 * bright),
            };
            return HapticFrame {
                left: tick,
                right: tick,
                ..HapticFrame::ZERO
            };
        }
        let decay = (1. - ((time - self.start) / self.length.max(BLOW)) as f32).clamp(0., 1.);
        let amplitude = strength * decay * decay;
        let side = |d: f32| {
            let scale = amplitude * (1. + (d * self.side).min(0.) * 0.78);
            SideRumble {
                low: self.low * scale,
                high: self.high * scale,
            }
        };
        HapticFrame {
            left: side(-1.),
            right: side(1.),
            ..HapticFrame::ZERO
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{super::Chart, *};
    use crate::rhythm::decode::Song;

    #[test]
    fn a_fall_is_felt_only_where_the_body_hits() {
        let song = Song {
            rate: 8_000,
            frames: vec![[0; 2]; 8_000 * 3],
        };
        let mut line = Line::new(Chart::read(&song), 3.);
        line.chart.accents.push(firn_afterglow::chart::Accent {
            at: 1.,
            strength: 1.,
            bright: 0.5,
        });
        let felt = |events: &[SimEvent], down| {
            let mut pulse = Pulse::default();
            pulse.listen(0.99, 1.005, events, &line, down);
            [1.006, 1.05, 1.075].map(|t| !pulse.frame(t, 1.).is_silent())
        };
        assert_eq!(felt(&[], false), [true, true, false], "the song on skis");
        assert_eq!(felt(&[], true), [false; 3], "the song in a fall");
        let crash = SimEvent::Crash { energy: 9_000. };
        assert_eq!(felt(&[crash], true), [false; 3]);
        let hit = SimEvent::BodyImpact {
            position: Default::default(),
            speed: 6.,
        };
        assert_eq!(felt(&[crash, hit], true), [true, true, false]);
    }
}
