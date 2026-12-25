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
        ROOM.saturating_sub(self.guest.waiting.len())
    }

    /// Takes tracks of somebody else. `felt` ones are pressed into the snow, one
    /// each tick, others are only drawn.
    pub fn follow(&mut self, strips: impl IntoIterator<Item = Strip>, felt: bool) {
        for strip in strips {
            if !felt {
                self.guest.bands.extend(strip.bands());
            } else if self.room() > 0 {
                self.guest.waiting.push_back(strip);
            }
        }
    }

    /// Presses a track into the snow at once.
    pub fn press(&mut self, strip: &Strip) {
        if let Some(sim) = self.sim_mut() {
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
                if let Driver::Sim(sim) = &mut self.sim {
                    strip.press(&mut sim.tiles);
                }
                self.guest.bands.extend(strip.bands());
            }
            return;
        }
        let Some(strip) = self.guest.waiting.pop_front() else {
            return;
        };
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
    pub fn pressed(&self) -> &[(u32, Strip)] {
        &self.guest.pressed
    }

    /// Lines of others that the renderer has not drawn yet.
    pub fn take_bands(&mut self) -> Vec<Band> {
        std::mem::take(&mut self.guest.bands)
    }
}
