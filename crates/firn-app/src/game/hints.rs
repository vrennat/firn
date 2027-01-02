//! The on-snow hints follow the run clock. A paused run, an egui repaint
//! or a skipped render must never replay a cue or shorten its lifetime.
use super::*;
use firn_sim::{grind::Mode as RailMode, skier::TrickSnap};

pub(crate) mod contact;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod timing;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cue {
    Start,
    Push,
    Pin,
    Pop,
    Rail,
    Air,
    Grab,
    Forward,
    Lift(usize),
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Hints {
    pub cue: Option<Cue>,
    pub opacity: f32,
    pub switch: f32,
    pub underfoot: contact::Underfoot,
    pub release: f32,
    pub feature: f32,
    pub flight: TrickSnap,
    landing_wait: f32,
    landed_switch: bool,
    intro_done: bool,
    departure_lift: Option<usize>,
    slow_time: f32,
    air_time: f32,
    air_done: bool,
    crouch_time: f32,
    wall_pop: WallPop,
    pin_left: f32,
}

/// Follow one taught crouch through the flick and the push. A passive
/// hop or a flick that never leaves the wall still needs the next cue.
#[derive(Clone, Copy, Debug, Default)]
enum WallPop {
    #[default]
    Ready,
    Cued(f64),
    Pushing(f64),
    Done,
}

/// Ease both ends, including when a change of mind reverses a fade.
pub(crate) fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Hints {
    pub(super) fn at_drop(lift: Option<usize>) -> Self {
        Self {
            departure_lift: lift,
            ..Default::default()
        }
    }

    /// Repeating the same line shouldn't replay the drop-in instructions.
    pub(super) fn restart(&mut self) {
        *self = Self {
            intro_done: true,
            ..Default::default()
        };
    }

    pub(super) fn pin_set(&mut self) {
        self.pin_left = 1.35;
        self.intro_done = true;
    }

    /// The live angles stop at touchdown. Firn then waits for the skis to
    /// settle before calling a landing. Bridge that gap with the last actual
    /// measurement, without guessing a trick name or a grade.
    fn readout(&mut self, dt: f32, flight: Option<TrickSnap>, result: bool) {
        if let Some(trick) = flight {
            self.flight = trick;
            self.landing_wait = 0.30;
        } else if result {
            self.flight = TrickSnap::default();
            self.landing_wait = 0.;
        } else {
            self.landing_wait = (self.landing_wait - dt).max(0.);
        }
        if flight.is_some() || result {
            self.feature = (self.feature + dt / 0.18).min(1.);
        } else if self.landing_wait == 0. {
            // A small rotation can finish without a named trick.
            self.feature = (self.feature - dt / 0.18).max(0.);
            if self.feature == 0. {
                self.flight = TrickSnap::default();
            }
        }
    }

    fn transition(&mut self, next: Option<Cue>, dt: f32) {
        // Never cross-fade two different instructions on top of each other.
        if self.cue != next && self.opacity > 0. {
            let quick = matches!(self.cue, Some(Cue::Air | Cue::Grab | Cue::Pop | Cue::Rail));
            let duration = if next == Some(Cue::Pop) {
                0.07
            } else if quick || next.is_some() {
                0.10
            } else {
                0.32
            };
            self.opacity = (self.opacity - dt / duration).max(0.);
            if self.opacity == 0. {
                self.cue = None;
            }
        } else if let Some(cue) = next {
            self.cue = Some(cue);
            let duration = match cue {
                Cue::Pop => 0.09,
                Cue::Rail | Cue::Air | Cue::Grab => 0.13,
                _ => 0.22,
            };
            self.opacity = (self.opacity + dt / duration).min(1.);
        }
    }
}

impl GameSession {
    pub(crate) fn step_hints(&mut self, dt: f32) {
        let snap = &self.last_snapshot;
        let skier = self.ride.sim().map(|s| &s.skier);
        let switch = snap.mode == SkierMode::Skiing && skier.is_some_and(|s| s.tricks.in_switch());
        let rail = self.segment.slide.is_some_and(|s| s.exit.is_none())
            || skier.is_some_and(|s| s.grind.mode == RailMode::Aim);
        let wall_skier = skier.filter(|s| s.ride.on());
        let wall = wall_skier.is_some();
        let climbing = snap.velocity.y > 0.5;
        let air =
            snap.trick.on || snap.trick.grab.is_some() || wall && snap.mode == SkierMode::Airborne;
        let release = self.says_let_go();
        let speed = snap.velocity.length();
        let lift = self.nearby_lift();
        let hints = &mut self.hints;
        let interrupted = self.camera.mode == CamMode::Scout
            || snap.mode == SkierMode::Crashed
            || self
                .expedition
                .as_ref()
                .is_some_and(|e| e.outcome.is_some());
        // Once the player has moved on, never re-teach the starting controls
        // during this descent, even if the first feature was right by the drop.
        hints.intro_done |= interrupted
            || self.segment.stats.time >= 4.5
            || speed >= 12.5
            || switch
            || rail
            || air
            || self.segment.trick_note.is_some()
            || wall
            || self.segment.restart_hold_progress > 0.;
        if interrupted {
            hints.restart();
            return;
        }
        hints.underfoot.step(
            snap,
            self.segment.slide.is_some_and(|s| s.exit.is_none()),
            dt,
        );
        hints.pin_left = if self.ride.pin().is_some() && self.segment.restart_hold_progress == 0. {
            (hints.pin_left - dt).max(0.)
        } else {
            0.
        };
        // A wall ride includes the floor, descent and short hops. Use the
        // same landing estimate as the skier, including over a pipe lip.
        let [elapsed, left] = skier.map_or([0.; 2], |s| {
            s.ride
                .flight()
                .unwrap_or([s.control.flight.air, s.control.flight.left])
        });
        hints.air_time = if air { hints.air_time + dt } else { 0. };
        let hands_busy = snap.trick.grab.is_some() || snap.trick.due;
        hints.air_done =
            air && (hints.air_done || hands_busy || (hints.air_time >= 0.24 && left <= 0.45));
        // A grab or landing cancels the suggestion immediately. Even the
        // outgoing text would contradict "Let go to land".
        if matches!(hints.cue, Some(Cue::Air | Cue::Grab)) && (!air || hands_busy)
            || hints.cue == Some(Cue::Pop) && (air || snap.mode == SkierMode::Airborne)
        {
            hints.cue = None;
            hints.opacity = 0.;
        }
        hints.release = if air {
            (hints.release + if release { dt / 0.07 } else { -dt / 0.10 }).clamp(0., 1.)
        } else {
            0.
        };
        hints.readout(
            dt,
            air.then_some(snap.trick),
            self.segment.slide.is_some() || self.segment.trick_note.is_some(),
        );
        hints.switch = (hints.switch + if switch { dt / 0.24 } else { -dt / 0.18 }).clamp(0., 1.);
        // A 180 out of switch ends facing forward. A deliberate pivot
        // while that score is visible must not revive the landing cue.
        hints.landed_switch = switch
            && self
                .segment
                .trick_note
                .is_some_and(|(trick, landed, _)| trick.spins % 2 != 0 && landed != Landed::Bail)
            && (hints.landed_switch
                || snap
                    .events
                    .iter()
                    .any(|e| matches!(e, SimEvent::Trick { .. })));
        // Don't bring back help for a momentary loss of speed in a turn.
        if speed < 1.5 {
            hints.slow_time += dt;
        } else if speed > 2.5 || hints.slow_time <= 0.35 {
            hints.slow_time = 0.;
        }
        // Some drops start inside a boarding area. Teach skiing while
        // leaving it, but offer the lift if the skier stops or comes back.
        if hints.slow_time > 0.35
            || (snap.mode == SkierMode::Skiing && lift.map(|l| l.drop) != hints.departure_lift)
        {
            hints.departure_lift = None;
        }
        let lift = lift.filter(|l| Some(l.drop) != hints.departure_lift);
        // Only coach a deliberate crouch. On a wall the skier must
        // actually be climbing, not traversing or coming back down.
        hints.crouch_time = if snap.control.draw > 0.45
            && snap.mode == SkierMode::Skiing
            && !air
            && (!wall || climbing)
        {
            hints.crouch_time + dt
        } else {
            0.
        };

        let next = if self.segment.restart_hold_progress > 0. {
            None
        } else if let Some(lift) = lift {
            self.settings
                .ui
                .button_hints
                .then_some(Cue::Lift(lift.drop))
        } else if hints.pin_left > 0. && !air && !rail && !wall && hints.crouch_time < 0.10 {
            Some(Cue::Pin)
        } else if !self.settings.ui.button_hints {
            None
        } else if rail {
            Some(Cue::Rail)
        } else if air {
            let [spin, flip] = snap.trick.turned;
            // A trick can start well after takeoff. Allow half a second
            // to read a new prompt before the cue ends or landing begins.
            let age = elapsed.max(f64::from(hints.air_time));
            if !(0.24..0.95).contains(&hints.air_time) || hints.air_done {
                None
            } else if matches!(hints.cue, Some(Cue::Air | Cue::Grab)) {
                hints.cue
            } else if age > 0.45 || left < 0.95 {
                None
            } else if spin.abs() > 0.5 || flip.abs() > TURNED_OVER {
                Some(Cue::Grab)
            } else {
                // Don't teach the turn while the skier is winding it up.
                (snap.trick.tuck <= 0.2).then_some(Cue::Air)
            }
        } else if wall {
            (hints.crouch_time >= 0.20 && !matches!(hints.wall_pop, WallPop::Done))
                .then_some(Cue::Pop)
        } else if switch {
            hints.landed_switch.then_some(Cue::Forward)
        } else if hints.crouch_time >= 0.10 {
            hints.intro_done = true;
            Some(Cue::Pop)
        } else if self.segment.trick_note.is_some() || self.segment.slide.is_some() {
            None
        } else if hints.slow_time > 0.35 {
            hints.intro_done = true;
            Some(Cue::Push)
        } else if !hints.intro_done {
            Some(Cue::Start)
        } else {
            None
        };
        if self.settings.ui.reduced_motion
            && (matches!(next, Some(Cue::Lift(_))) || matches!(hints.cue, Some(Cue::Lift(_))))
        {
            hints.cue = next;
            hints.opacity = if next.is_some() { 1. } else { 0. };
        } else {
            hints.transition(next, dt);
        }
        // A shown cue can lead to a flick across neutral and a takeoff
        // after the text fades. An airborne flip is too late to count.
        hints.wall_pop = if let Some(s) = wall_skier {
            let pop = &s.tune.pop;
            let [up, wait, _] = pop.flick;
            let dt = f64::from(dt);
            match hints.wall_pop {
                WallPop::Done => WallPop::Done,
                WallPop::Pushing(_) if climbing && snap.mode == SkierMode::Airborne => {
                    WallPop::Done
                }
                _ if !climbing || air || snap.mode != SkierMode::Skiing => WallPop::Ready,
                WallPop::Cued(_) if -snap.control.draw > up => WallPop::Pushing(pop.push),
                _ if next == Some(Cue::Pop) && hints.cue == next => WallPop::Cued(wait),
                WallPop::Cued(left) if left > dt => WallPop::Cued(left - dt),
                WallPop::Pushing(left) if left > dt => WallPop::Pushing(left - dt),
                _ => WallPop::Ready,
            }
        } else {
            WallPop::Ready
        };
    }
}
