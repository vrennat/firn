//! Tracks of another player in the snow of this ride. They are pressed between two
//! ticks and written down with the tick, so that the run can be skied again.
use super::*;
use crate::{bands::Band, cuts::Strip};
use std::collections::VecDeque;

/// Strips that may wait. Whoever brings more has to come again.
const ROOM: usize = 512;
/// Lines kept until the next picture. There is none while the window is hidden.
const DRAWN: usize = 20_000;
/// A long slide sideways takes this many steps for each tick, and the next strip waits
/// until then. Skis that run take one to three steps.
const STEPS: u32 = 12;

/// What changes between ticks, apart from the player's own input.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub enum Change {
    /// A track of somebody else.
    Track(Strip),
    /// The player cleared all tracks.
    Clear,
    /// A collision with another skier.
    Bump(Bump),
}

#[derive(Default)]
pub(super) struct Guest {
    pub(super) bump: Option<Bump>,
    /// Those that are felt change the snow, the others are only drawn.
    // The seat is local queue metadata. Only the strip enters the run log.
    waiting: VecDeque<(Strip, bool, u8)>,
    /// Pressed in the latest frame, and before which of its ticks.
    pressed: Vec<(u32, Change)>,
    /// Ticks until the next strip.
    rest: u32,
    /// To draw, see [`Ride::take_bands`].
    bands: Vec<Band>,
}

impl Guest {
    /// For fresh snow. What the latest frame did has still to be written down.
    pub fn clear(&mut self) {
        self.bump = None;
        self.waiting.clear();
        self.bands.clear();
    }

    pub fn draw(&mut self, strip: &Strip) {
        self.bands.extend(strip.bands());
        let extra = self.bands.len().saturating_sub(DRAWN);
        self.bands.drain(..extra);
    }

    pub fn begin_frame(&mut self) {
        self.pressed.clear();
    }
}

impl Ride {
    /// A meeting is resolved only once, even in a pile-up. Do not mix a
    /// live visitor into a playback or apply a bump to a new start.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub(crate) fn bump(&mut self, bump: Bump) -> bool {
        if self.guest.bump.is_some() || self.is_playing_back() || !bump.sound() {
            return false;
        }
        self.guest.bump = Some(bump);
        true
    }

    pub(super) fn bump_due(&mut self) -> Option<Bump> {
        if let Some(pb) = &mut self.playback {
            return pb
                .bumps
                .pop_front_if(|(at, _)| *at == pb.cursor)
                .map(|(_, hit)| hit);
        }
        let hit = self.guest.bump.take()?;
        let tick = self.inputs.iter().map(|(_, n)| n).sum();
        self.guest.pressed.push((tick, Change::Bump(hit)));
        if let Some(rec) = &mut self.recording {
            rec.bumps.push((rec.length, hit));
        }
        Some(hit)
    }

    /// Another number whenever all snow is fresh again.
    pub fn snow_age(&self) -> u64 {
        self.snow_age
    }

    /// How many more strips [`Ride::follow`] takes now.
    pub fn room(&self) -> usize {
        if self.is_playing_back() {
            return 0;
        }
        ROOM.saturating_sub(self.guest.waiting.len())
    }

    /// Takes tracks of somebody else, one for each tick. Those that are felt are pressed
    /// into the snow, the others only drawn.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub fn follow(&mut self, strips: impl IntoIterator<Item = (Strip, bool)>) {
        self.follow_seat(0, strips);
    }

    pub(crate) fn follow_seat(
        &mut self,
        seat: u8,
        strips: impl IntoIterator<Item = (Strip, bool)>,
    ) {
        let room = self.room();
        self.guest.waiting.extend(
            strips
                .into_iter()
                .take(room)
                .map(|(s, felt)| (s, felt, seat)),
        );
    }

    pub(crate) fn part_seat(&mut self, seat: u8) {
        self.guest.waiting.retain(|&(_, _, who)| who != seat);
    }

    /// Tracks that still wait are drawn, but no longer pressed into the snow.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub fn only_show(&mut self) {
        let waiting = self.guest.waiting.iter_mut();
        waiting.for_each(|(_, felt, _)| *felt = false);
    }

    /// Drops the tracks that still wait: whoever made them is gone.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub fn part(&mut self) {
        self.guest.waiting.clear();
    }

    /// Presses a track into the snow at once.
    pub fn press(&mut self, strip: &Strip) {
        if let Some(sim) = self.sim.real() {
            strip.press(&mut sim.tiles, &*self.hill);
        }
        self.guest.draw(strip);
    }

    /// Presses what is due before the next tick.
    pub(super) fn press_due(&mut self) {
        while let Some(pb) = &mut self.playback {
            let due = pb.strips.front().filter(|(tick, _)| *tick <= pb.cursor);
            let Some((_, strip)) = due.copied() else {
                return;
            };
            pb.strips.pop_front();
            self.press(&strip);
        }
        let tick = self.inputs.iter().map(|(_, n)| n).sum();
        if std::mem::take(&mut self.cleared) {
            self.guest.pressed.push((tick, Change::Clear));
        }
        if self.guest.rest > 0 {
            self.guest.rest -= 1;
            return;
        }
        // A map pause can leave many visitors' tracks waiting. Catch up
        // on short strips using spare work in this tick. An ordinary run,
        // a private pair and long slides keep their one-at-a-time timing.
        let mut spare = STEPS;
        for i in 0..3 {
            let Some(&(strip, felt, seat)) = self.guest.waiting.front() else {
                return;
            };
            // A press includes both endpoints. A long strip always gets
            // its own tick and the usual rest before the next one.
            let cost = strip.steps() + 1;
            if i > 0 && (seat == 0 || self.guest.waiting.len() <= ROOM / 2 || cost > spare) {
                return;
            }
            self.guest.waiting.pop_front();
            self.apply_guest_strip(strip, felt, seat, tick);
            if seat == 0 || cost >= spare || self.guest.rest > 0 {
                return;
            }
            spare -= cost;
        }
    }

    fn apply_guest_strip(&mut self, strip: Strip, felt: bool, seat: u8, tick: u32) {
        if !felt {
            self.guest.draw(&strip);
            return;
        }
        let s = self.sim.snapshot();
        if strip.under(s.com, s.velocity) {
            // The snow under one's own skis stays as it is. Its turn comes later.
            self.guest.waiting.push_back((strip, felt, seat));
            return;
        }
        self.press(&strip);
        self.guest.rest = strip.steps() / STEPS;
        self.guest.pressed.push((tick, Change::Track(strip)));
        if let Some(rec) = &mut self.recording {
            rec.strips.push((rec.length, strip));
        }
    }

    /// What changed the snow in the latest frame, and before which of its ticks.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub fn pressed(&self) -> &[(u32, Change)] {
        &self.guest.pressed
    }

    /// Lines of others that the renderer has not drawn yet.
    pub fn take_bands(&mut self) -> Vec<Band> {
        std::mem::take(&mut self.guest.bands)
    }
}
