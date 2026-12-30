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
}

impl Pulse {
    pub fn listen(&mut self, before: f64, now: f64, events: &[SimEvent], line: &Line) {
        if now <= before {
            *self = Self::default();
            return;
        }
        if let Some(link) = line.last.filter(|l| l.at > before)
            && let Move::Carve { right } = link.action
        {
            self.strike(link.at, 0.10, 0.31, if right { 1. } else { -1. });
        }
        for event in events {
            match *event {
                SimEvent::Crash { .. } => self.strike(now, 0.64, 0.19, 0.),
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
        };
    }

    pub fn frame(&self, time: f64, strength: f32) -> HapticFrame {
        let decay = (1. - (time - self.start) as f32 / 0.14).clamp(0., 1.);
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
