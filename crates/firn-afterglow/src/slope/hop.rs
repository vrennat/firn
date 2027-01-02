//! A bump between the marked jumps can throw the skier too short a way for a
//! whole spin. A pop still asks for a trick. Without one a firm sideways
//! push can aim for switch, while ordinary steering bends and comes back.
//! Where even half a turn takes too long, every push does no more than that.
use super::Slope;
use firn_sim::{
    grind::Mode,
    input::{Buttons, InputFrame},
    sim::{Sim, TICK},
    skier::TrickTuning,
};
use std::f64::consts::TAU;

/// Time to let go after the cue, s.
const RELEASE: f64 = 0.25;
/// The most a push turns the skier there, rad.
const BEND: f64 = 0.3;
/// Time left at which they begin to come back, and are straight again, s.
const BACK: [f64; 2] = [0.8, 0.4];
/// The least time left for half a turn, s.
const HALF: f64 = 0.42;
/// How long it takes until the length of the flight shows, s. A throw begins
/// no earlier, and up to then every push bends.
const SHOWS: f64 = 0.12;
/// With less a push bends the skier a little further, rad, and they come back
/// later. Landing some degrees off is safe, and less would not be seen.
const LOW_BEND: f64 = 0.35;
const LOW_BACK: [f64; 2] = [0.2, 0.];
/// A take-off this far before or past a lip belongs to the marked jump, m.
const MARKED: [f64; 2] = [11., 12.];

impl Slope {
    /// Decides at takeoff whether there is time for a whole spin, and keeps to
    /// it until the skis are down.
    pub(super) fn hop(&self, sim: &mut Sim, mut input: InputFrame) -> InputFrame {
        let z = sim.snapshot().com.z;
        let skier = &mut sim.skier;
        let flight = &skier.control.flight;
        let (air, left) = (flight.air, flight.left);
        let popped = skier.tricks.popped();
        let normal = TrickTuning::default();
        let turns = &mut skier.tune.tricks;
        // The narrower bend also remembers the decision.
        let short = if air == 0. || skier.grind.mode != Mode::Free {
            false
        } else if air < 1.5 * TICK {
            let [out, over, _] = turns.plan[0];
            let whole = out + TAU * over / turns.fastest[0];
            air + left < whole + RELEASE && !popped && !self.marked(z)
        } else {
            turns.bends[0] < normal.bends[0]
        };
        // Keep the takeoff observation for the whole hop. The first
        // sideways push restores the steering limits before the throw.
        if air < 1.5 * TICK || skier.grind.mode != Mode::Free {
            skier.tricks.short_hop = short;
            skier.tricks.side_hop = false;
        }
        // Who only steers never asks for a turn, and keeps the old bend.
        let sideways = input.buttons.has(Buttons::SIDE_SPIN) && input.steer().abs() > turns.push[0];
        skier.tricks.side_hop |= sideways && air > 0.;
        let early = air < SHOWS;
        let low = short
            && if early {
                air + left < SHOWS + HALF
            } else {
                left < HALF
            };
        skier.tricks.low_hop = low && skier.tricks.side_hop;
        // A deliberate sideways push may end in switch or a fall. Restore
        // both normal limits together before the trick solver sees it.
        let attempt = sideways && !low && !early;
        if !short || attempt {
            turns.bends[0] = normal.bends[0];
            turns.steer_grace = normal.steer_grace;
            return input;
        }
        // A carve held over the lip never gets here, so a push counts at once.
        turns.steer_grace = 0.;
        let (bend, [from, to]) = if skier.tricks.low_hop {
            (LOW_BEND, LOW_BACK)
        } else {
            (BEND, BACK)
        };
        turns.bends[0] = bend * ((left - to) / (from - to)).clamp(0., 1.);

        // Just under what counts as a push for a trick. A stance that is the
        // weaker part of it shrinks as well, or it would become a flip.
        let (steer, stance) = (input.steer(), input.stance());
        let most = 0.98 * turns.push[0];
        if steer.abs() > most {
            let scale = most / steer.abs();
            input.steer = (f64::from(input.steer) * scale) as i16;
            if stance.abs() <= turns.both * steer.abs() {
                input.stance = (f64::from(input.stance) * scale) as i16;
            }
        }
        input
    }

    pub(super) fn marked(&self, z: f64) -> bool {
        let [before, past] = MARKED;
        self.flights
            .iter()
            .any(|f| (-before..past).contains(&(z - f.lip)))
    }
}
