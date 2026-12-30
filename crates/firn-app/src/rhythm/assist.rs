//! Arcade assistance lives upstream of the real skis. The guide only
//! shapes controls. Contact, rotations and the verdict still come from Sim.
use super::Slope;
use crate::ride::Ride;
use firn_sim::{
    input::{Buttons, InputFrame},
    snapshot::SkierMode,
};

pub(super) const FULL_EDGE: f64 = 0.48;

#[derive(Default)]
pub(super) struct Assist {
    edge: f64,
    takeoff: Option<f64>,
    gesture: Gesture,
    rotate: Throw,
    open: Opening,
    support: f64,
    rail: f64,
    entry_edge: f64,
}

/// A short push still gets its wind-up. Neutral after that or an
/// immediate brake hands both axes back, even before the release cue.
#[derive(Default)]
enum Throw {
    #[default]
    Waiting,
    Started {
        at: f64,
        axes: [f64; 2],
    },
    Free,
}

impl Throw {
    fn guide(&mut self, now: f64, hand: [f64; 2]) -> [f64; 2] {
        match *self {
            Self::Waiting => [0.; 2],
            Self::Free => hand,
            Self::Started { at, axes } => {
                let along = hand[0] * axes[0] + hand[1] * axes[1];
                // A spin commits sooner and can open for a half turn.
                let windup = if axes[0] != 0. {
                    0.26
                } else {
                    super::slope::THROW
                };
                if along < -0.18 || (now - at >= windup && along < 0.18) {
                    *self = Self::Free;
                    hand
                } else {
                    axes
                }
            }
        }
    }
}

/// Open a held trick once, without locking the skier out of the rest of
/// the jump. Keep the four stick axes independent so a grab can outlast
/// a spin or a fresh push can brake it.
#[derive(Default)]
struct Opening {
    at: Option<f64>,
    held: [f64; 4],
}

impl Opening {
    fn guide(&mut self, now: f64, due: bool, hand: InputFrame, [spin, flip]: [f64; 2]) -> [f64; 4] {
        let raw = [hand.steer(), hand.stance(), hand.body(), hand.side()];
        let mut air = [spin, flip, raw[2], raw[3]];
        if self.at.is_none() && !due {
            // The cue describes the previous solver tick. A change on
            // the very next tick is already the player's response.
            self.held = raw;
            return air;
        }
        let at = *self.at.get_or_insert(now + 0.19);
        for ((held, input), value) in self.held.iter_mut().zip(raw).zip(&mut air) {
            // Neutral, reversal or a harder push returns this axis to
            // the player. It must not re-arm on later release cues.
            if held.abs() < 0.18 || input * held.signum() < 0.15 || input.abs() > held.abs() + 0.30
            {
                *held = 0.;
                *value = if input.abs() >= 0.18 { input } else { 0. };
            } else if now >= at {
                *value = 0.;
            } else if input * *value < 0. {
                // Honour a brake already held against the assisted throw.
                // Never turn the suppressed part of a diagonal into a trick.
                *value = input;
            }
        }
        air
    }
}

/// Remember the push, not just the value of the stick on the first
/// airborne tick. Neutral arms an axis again, as does a reversal.
#[derive(Default)]
struct Gesture {
    held: [f64; 2],
    buffered: Option<(f64, [f64; 2])>,
}

impl Gesture {
    fn read(&mut self, t: f64, request: InputFrame, lifted: bool) {
        let axes = [request.steer(), request.stance()];
        let axis = usize::from(axes[1].abs() > axes[0].abs());
        for (held, x) in self.held.iter_mut().zip(axes) {
            if x.abs() < 0.2 || x.signum() != held.signum() {
                *held = 0.;
            }
        }
        let x = axes[axis];
        let peak = self.held[axis].abs();
        // Pushing from a light carve to a hard spin in the same direction
        // is also a new throw. Carrying the same edge over the lip isn't.
        let punch = lifted && axis == 0 && peak < 0.62 && x.abs() >= 0.8;
        if (peak == 0. && x.abs() >= 0.36) || punch {
            let mut turn = [0.; 2];
            turn[axis] = x.signum();
            self.buffered = Some((t, turn));
        }
        if x.abs() >= 0.36 && x.abs() > peak {
            self.held[axis] = x;
        }
    }

    fn take(&mut self, now: f64, takeoff: f64, left: f64) -> Option<[f64; 2]> {
        let (at, turn) = self.buffered?;
        // A steering input on snow could just be the approach. Give
        // the first airborne input a chance to replace it, including
        // at 30 Hz. A fresh throw in flight still starts immediately.
        let approach = at < takeoff && turn[0] != 0.;
        if approach && now - takeoff < 0.05 {
            return None;
        }
        // The solver projects the boots onto the slope, so even a
        // 2.25 s jump can read under two seconds as the knees lift.
        let room = if turn[0] != 0. { 1.32 } else { 1.58 };
        if takeoff - at <= 0.41 && left >= room {
            self.buffered = None;
            Some(turn)
        } else {
            None
        }
    }
}

impl Assist {
    fn box_turn(&mut self, t: f64, tail: f64, x: f64) -> f64 {
        // Keep a held approach to one stance change. After that the
        // rider can tap again, reverse or sustain a fresh spin until
        // the exit needs the skis back in line.
        let elapsed = t - self.rail;
        // Match the slalom's light taps to the sim's press/release travel.
        let turn = (1.5 * x).clamp(-0.84, 0.84);
        if turn.abs() < 0.20 || turn * self.entry_edge < 0. {
            self.entry_edge = 0.;
        }
        if elapsed < 0.052 {
            return 0.;
        }
        if elapsed < 0.215 {
            if turn.abs() > 0.35 {
                self.entry_edge = turn;
            }
        } else if self.entry_edge != 0. || tail < 0.72 {
            return 0.;
        }
        turn
    }

    pub fn guide(&mut self, hill: &Slope, ride: &Ride, request: InputFrame) -> InputFrame {
        let s = ride.snapshot();
        let t = s.time;
        let x = request.steer();
        let y = request.stance();
        let mut buttons = request.buttons;
        if !s.grind.on {
            self.rail = t;
            self.entry_edge = 0.;
        }
        let lifted = s.mode == SkierMode::Airborne;
        let z = s.com.z;
        let big = hill
            .flights
            .iter()
            .any(|f| (f.lip - 9. ..f.catch + 15.).contains(&z));
        self.gesture.read(t, request, lifted);
        let mut out = request;
        if lifted && !s.grind.on {
            let Some(sim) = ride.sim() else {
                return request;
            };
            let left = sim.skier.control.flight.left;
            let takeoff = *self.takeoff.get_or_insert(t);
            self.edge = 0.;
            // A flick just before the lip still throws the trick. A
            // long-held tuck, an ordinary turn and a box hop do not.
            if big
                && matches!(self.rotate, Throw::Waiting)
                && let Some(axes) = self.gesture.take(t, takeoff, left)
            {
                self.rotate = Throw::Started { at: t, axes };
            }
            let turn = self.rotate.guide(t, [x, y]);
            let [spin, flip, body, side] = self.open.guide(t, s.trick.due, request, turn);
            if left < 0.44 {
                return InputFrame::default();
            }
            if !big {
                if self.open.at.is_some_and(|at| t >= at) {
                    return InputFrame::default();
                }
                // The short side hit has time for a grab. Keep steering
                // into it separate from throwing a full rotation.
                let side_hit = hill.fork(z).is_some_and(|f| {
                    (0. ..55.).contains(&(z - f.lip)) && (hill.arc.x(z) - s.com.x) * f.side > 3.
                });
                return if side_hit {
                    InputFrame::default().with_body(request.body(), request.side())
                } else {
                    InputFrame::default()
                };
            }
            // A/D and some stick layouts carry only an axis. Mark the
            // resulting spin regardless of which device supplied it.
            buttons.0 &= !(Buttons::AIR_SPIN.0 | Buttons::POLE_PUSH.0 | Buttons::TUCK.0);
            if spin != 0. {
                buttons = buttons.with(Buttons::AIR_SPIN);
            }
            return InputFrame::from_axes(spin, flip, 0., 0., buttons).with_body(body, side);
        }
        if self.takeoff.take().is_some() {
            self.support = t + 0.48;
        }
        self.rotate = Throw::Waiting;
        self.open = Opening::default();
        if s.grind.on {
            self.edge = 0.;
            let tail = (s.grind.end.z - s.grind.at.z) / s.grind.speed.max(1.);
            let turn = if y.abs() < 0.55 && request.slow() < 0.5 {
                x
            } else {
                0.
            };
            let sweep = self.box_turn(t, tail, turn);
            self.support = t + 0.34;
            return InputFrame::from_axes(sweep, 0., 0., 0., buttons)
                .with_body(if tail < 0.72 { request.body() } else { 0. }, 0.);
        }
        // Same edge everywhere. Take about 32 ms to roll into a tap,
        // retaining the knee-safe slew limit on hard reversals.
        let settle = ((t - self.support) / 0.31 + 1.).clamp(0., 1.);
        self.edge += ((x * FULL_EDGE - self.edge) * 0.031).clamp(-0.012, 0.012);
        let planted = s.skis.iter().any(|ski| ski.load > 20.);
        let ahead = hill
            .flights
            .iter()
            .find(|f| f.lip >= z)
            .map_or(999., |f| f.lip - z);
        let lip = ((ahead - 12.) / 36.).clamp(0., 1.);
        let box_approach = hill
            .nose(z)
            .map_or(1., |r| ((r.lip().top.z - z - 15.) / 45.).clamp(0., 1.));
        let drive = settle * lip * box_approach * if planted { 1. } else { 0.3 };
        out.go = (request.go() * 0.42 * drive * 65535.) as u16;
        // The stick still chooses a line on a rail approach. Only lean
        // and throttle taper for the lip.
        out.steer = (self.edge * settle * 32767.) as i16;
        out.stance = (y * drive * 0.13 * 32767.) as i16;
        out.slow = (request.slow() * 0.2 * drive * 65535.) as u16;
        let launch = request.body() < -0.94 || request.body() > 0.94;
        out.body = (request.body() * drive * if launch { 0.68 } else { 0.44 } * 32767.) as i16;
        out.side = (request.side() * drive * 0.09 * 32767.) as i16;
        out.buttons.0 &= !(Buttons::AIR_SPIN.0 | Buttons::SLIDE.0);
        out.pressure = 0;
        out.split = 0;
        out.lead = 0;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_edge_can_turn_on_the_box_after_the_entry() {
        for side in [-1., 1.] {
            let mut assist = Assist::default();
            let tap = 0.30 * side;
            assert!(assist.box_turn(0.10, 2., tap) * side > 0.35);
            assert_eq!(assist.box_turn(0.30, 1.8, tap), 0.);
            assert!(assist.box_turn(0.32, 1.78, -tap) * side < -0.35);
            assert_eq!(assist.box_turn(0.45, 1.65, 0.), 0.);
            assert!(assist.box_turn(0.55, 1.55, tap) * side > 0.35);
            assert_eq!(assist.box_turn(1.5, 0.60, tap), 0.);
        }
    }

    #[test]
    fn a_flick_opens_before_the_cue_and_a_brake_cancels_the_wind_up() {
        let start = || Throw::Started {
            at: 1.,
            axes: [1., 0.],
        };
        let mut flick = start();
        assert_eq!(flick.guide(1.15, [0.; 2]), [1., 0.]);
        assert_eq!(flick.guide(1.32, [0.; 2]), [0.; 2]);
        assert_eq!(flick.guide(1.33, [0., 0.8]), [0., 0.8]);

        let mut brake = start();
        assert_eq!(brake.guide(1.03, [-0.4, 0.]), [-0.4, 0.]);
        assert_eq!(brake.guide(1.04, [0.; 2]), [0.; 2]);
    }

    #[test]
    fn release_is_per_axis_and_uses_the_hold_that_led_to_the_cue() {
        let mut open = Opening::default();
        let stick = |x, y| InputFrame::from_axes(x, y, 0., 0., Buttons::default());
        let held = stick(0.9, 0.4).with_body(0., 1.);
        let mut guide = |t, due, hand| open.guide(t, due, hand, [1., 0.]);
        assert_eq!(guide(1., false, held), [1., 0., 0., 1.]);
        // Reverse the spin on the first cue tick. The weaker diagonal
        // component must remain suppressed until deliberately punched.
        let brake = stick(-1., 0.4).with_body(0., 1.);
        assert_eq!(guide(1.01, true, brake), [-1., 0., 0., 1.]);
        assert_eq!(guide(1.19, false, brake), [-1., 0., 0., 1.]);
        assert_eq!(guide(1.21, true, brake), [-1., 0., 0., 0.]);
        let punch = stick(-1., 1.).with_body(-1., 1.);
        assert_eq!(guide(1.22, true, punch), [-1., 1., -1., 0.]);
        assert_eq!(guide(1.5, true, punch), [-1., 1., -1., 0.]);
    }

    #[test]
    fn a_flick_ends_at_the_cue_but_a_grab_can_stay() {
        let mut open = Opening::default();
        let grab = InputFrame::default().with_body(1., 0.);
        assert_eq!(open.guide(0., false, grab, [1., 0.]), [1., 0., 1., 0.]);
        assert_eq!(open.guide(0.1, true, grab, [1., 0.]), [0., 0., 1., 0.]);
        assert_eq!(open.guide(0.3, false, grab, [1., 0.]), [0.; 4]);
    }
}
