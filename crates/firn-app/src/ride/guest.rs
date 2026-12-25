//! Tracks of another player in the snow of this ride. They are pressed between two
//! ticks and written down with the tick, so that the run can be skied again.
use super::*;
use crate::{bands::Band, cuts::Strip};
use std::collections::VecDeque;

/// Strips that may wait. Whoever brings more has to come again.
const ROOM: usize = 512;

#[derive(Default)]
pub(super) struct Guest {
    waiting: VecDeque<Strip>,
    /// They change the snow, and are not only drawn.
    felt: bool,
    /// Pressed in the latest frame, and before which of its ticks.
    pressed: Vec<(u32, Strip)>,
    /// To draw, see [`Ride::take_bands`].
    bands: Vec<Band>,
}

impl Guest {
    pub fn clear(&mut self) {
        self.waiting.clear();
        self.pressed.clear();
        self.bands.clear();
    }

    pub fn begin_frame(&mut self) {
        self.pressed.clear();
    }
}

impl Ride {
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

    /// Takes tracks of somebody else, one for each tick. If they are `felt` they are
    /// pressed into the snow, else only drawn.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub fn follow(&mut self, strips: impl IntoIterator<Item = Strip>, felt: bool) {
        self.guest.felt = felt;
        let room = self.room();
        self.guest.waiting.extend(strips.into_iter().take(room));
    }

    /// Presses a track into the snow at once.
    pub fn press(&mut self, strip: &Strip) {
        if let Some(sim) = self.sim.real() {
            strip.press(&mut sim.tiles);
        }
        self.guest.bands.extend(strip.bands());
    }

    /// Presses what is due before the next tick.
    pub(super) fn press_due(&mut self) {
        if let Some(pb) = &mut self.playback {
            while let Some((tick, strip)) = pb.strips.front().copied()
                && tick <= pb.cursor
            {
                pb.strips.pop_front();
                if let Some(sim) = self.sim.real() {
                    strip.press(&mut sim.tiles);
                }
                self.guest.bands.extend(strip.bands());
            }
            return;
        }
        let Some(strip) = self.guest.waiting.pop_front() else {
            return;
        };
        if !self.guest.felt {
            self.guest.bands.extend(strip.bands());
            return;
        }
        let s = self.sim.snapshot();
        if strip.under(s.com, s.velocity) {
            // The snow under one's own skis stays as it is. Its turn comes later.
            self.guest.waiting.push_back(strip);
            return;
        }
        self.press(&strip);
        let tick = self.inputs.iter().map(|(_, n)| n).sum();
        self.guest.pressed.push((tick, strip));
        if let Some(rec) = &mut self.recording {
            rec.strips.push((rec.length, strip));
        }
    }

    /// Tracks pressed in the latest frame, and before which of its ticks.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub fn pressed(&self) -> &[(u32, Strip)] {
        &self.guest.pressed
    }

    /// Lines of others that the renderer has not drawn yet.
    pub fn take_bands(&mut self) -> Vec<Band> {
        std::mem::take(&mut self.guest.bands)
    }
}
