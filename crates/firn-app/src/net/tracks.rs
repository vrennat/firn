//! The tracks of both skiers. Each side sends what its skis cut, and the other one
//! presses the same into its own snow.
//!
//! Messages may be lost. So cuts are counted, the receiver says every now and then
//! how many it has, and the sender goes on from there. What it gets goes through
//! [`Tracks::hear`], which lets in only what skis could have done.

use firn_sim::{ski::SkiPreset, terrain::Terrain};
use glam::DVec2;

use super::wire::{Cuts, Have};
use crate::{
    cuts::{Cut, KEPT, Recorder, Strip},
    ride::Ride,
};

/// Cuts sent before the other side said that it has them.
const AHEAD: u32 = 400;
/// Messages sent in one go, and how often, s. Four of them bring 700 cuts a second.
const BATCH: usize = 4;
const EVERY: f64 = 0.05;
/// Without any news for so long they are sent again, s. News takes a quarter of a
/// second on a poor network.
const AGAIN: f64 = 0.5;
/// How often it is said what has come, s: with news and without.
const SAY: [f64; 2] = [0.1, 0.5];
/// Cuts that may come near the other skier in a second, and how many more at once.
/// One who skis makes 20.
const RATE: f64 = 25.;
const BURST: f64 = 100.;

/// What this side sends.
#[derive(Default)]
struct Own {
    cuts: Recorder,
    /// The other side asked for them.
    wanted: bool,
    /// As far as the other side has them, and as far as they were sent.
    has: u32,
    sent: u32,
    moved: f64,
    next: f64,
}

/// What came from the other side.
struct Theirs {
    log: u32,
    count: u32,
    last: Option<Cut>,
    news: bool,
    said: f64,
    /// Cuts that may still come near the other skier, and anywhere else: those from
    /// before the two met. There is no more of the second until the snow is fresh.
    near: f64,
    old: f64,
    at: f64,
}

impl Default for Theirs {
    fn default() -> Self {
        Self {
            log: 0,
            count: 0,
            last: None,
            news: true,
            said: f64::NEG_INFINITY,
            near: BURST,
            old: KEPT as f64,
            at: 0.,
        }
    }
}

#[derive(Default)]
pub struct Tracks {
    own: Own,
    theirs: Theirs,
    /// Which snow of this ride has theirs, and which start of it that was.
    snow: Option<(u64, u64)>,
    strips: Vec<Strip>,
}

impl Tracks {
    /// Call after every frame, whether anybody is there or not: whoever comes later
    /// gets the tracks from before. `jumped` tells that the skier was put elsewhere.
    pub fn look(&mut self, ride: &Ride, jumped: bool) {
        self.own.cuts.look(ride, jumped);
        let snow = (ride.snow_age(), ride.start().0);
        if self.snow != Some(snow) {
            let cleared = self
                .snow
                .is_some_and(|(age, start)| age != snow.0 && start == snow.1);
            let fresh = self.snow.is_none_or(|(age, _)| age != snow.0);
            self.snow = Some(snow);
            if cleared {
                // The player wanted the snow without tracks. Only new ones come.
                self.strips.clear();
                self.theirs.last = None;
            } else if fresh {
                self.strips.clear();
                self.theirs = Theirs::default();
            }
        }
    }

    /// Somebody new is there, or the same one again.
    pub fn meet(&mut self) {
        self.own.wanted = false;
        self.theirs.news = true;
    }

    /// The other side says what it has.
    pub fn told(&mut self, have: Have, now: f64) {
        let own = &mut self.own;
        let all = own.cuts.end();
        let has = if have.log == own.cuts.log {
            have.count.min(all)
        } else {
            0
        };
        if !own.wanted || has < own.has {
            own.sent = has;
            own.moved = now;
        } else if has > own.has {
            own.moved = now;
        }
        own.has = has;
        own.sent = own.sent.max(has);
        own.wanted = true;
    }

    /// What to send now.
    pub fn say(&mut self, skis: SkiPreset, now: f64) -> (Vec<Cuts>, Option<Have>) {
        let theirs = &mut self.theirs;
        let due = now - theirs.said >= SAY[usize::from(!theirs.news)];
        let have = due.then(|| {
            (theirs.said, theirs.news) = (now, false);
            Have {
                log: theirs.log,
                count: theirs.count,
            }
        });
        let own = &mut self.own;
        if !own.wanted || now < own.next {
            return (vec![], have);
        }
        own.next = now + EVERY;
        if own.sent > own.has && now - own.moved > AGAIN {
            // Something was lost on the way.
            own.sent = own.has;
            own.moved = now;
        }
        if own.sent == own.has {
            own.moved = now;
        }
        let mut out = vec![];
        for _ in 0..BATCH {
            own.sent = own.sent.max(own.cuts.gone);
            let first = (own.sent - own.cuts.gone) as usize;
            let left = (own.has.max(own.cuts.gone) + AHEAD).saturating_sub(own.sent) as usize;
            let cuts: Vec<Cut> = (own.cuts.cuts.iter().skip(first))
                .take(left.min(Cuts::MOST))
                .copied()
                .collect();
            if cuts.is_empty() {
                break;
            }
            let count = cuts.len() as u32;
            out.push(Cuts {
                log: own.cuts.log,
                gone: own.cuts.gone,
                first: own.sent,
                skis,
                cuts,
            });
            own.sent += count;
        }
        (out, have)
    }

    /// Takes cuts of the other side as far as they go on from those it has, and as
    /// far as there is `room` for them. `near` tells whether the other skier was
    /// around there lately.
    pub fn hear(
        &mut self,
        message: Cuts,
        hill: &dyn Terrain,
        room: usize,
        near: impl Fn(DVec2) -> bool,
        now: f64,
    ) {
        let theirs = &mut self.theirs;
        theirs.near = (theirs.near + (now - theirs.at).max(0.) * RATE).min(BURST);
        theirs.at = now;
        if message.log != theirs.log {
            // It began anew over there. Its old tracks stay in this snow.
            (theirs.log, theirs.count, theirs.last) = (message.log, 0, None);
        }
        if theirs.count < message.gone {
            (theirs.count, theirs.last) = (message.gone, None);
        }
        theirs.news = true;
        if message.first > theirs.count {
            return;
        }
        let known = (theirs.count - message.first) as usize;
        for mut cut in message.cuts.into_iter().skip(known) {
            if self.strips.len() + 2 > room {
                return;
            }
            theirs.count += 1;
            cut.hold(hill);
            let left = match cut.at() {
                Some(at) if near(at) && theirs.near >= 1. => &mut theirs.near,
                _ => &mut theirs.old,
            };
            if *left < 1. {
                theirs.last = None;
                continue;
            }
            *left -= 1.;
            self.strips.extend(cut.since(theirs.last, message.skis));
            theirs.last = Some(cut);
        }
    }

    /// Cuts of `other` that came, and all it has made.
    #[cfg(test)]
    pub fn progress(&self, other: &Self) -> (u32, u32) {
        let own = &other.own.cuts;
        let got = (self.theirs.log == own.log).then_some(self.theirs.count);
        (got.unwrap_or(0), own.end())
    }

    /// New ones to press, see [`Ride::follow`].
    pub fn take(&mut self) -> Vec<Strip> {
        std::mem::take(&mut self.strips)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use firn_sim::{math::Pcg32, snow::SnowTiles, test_hill::TestHill};

    fn message(first: u32, cuts: Vec<Cut>) -> Cuts {
        Cuts {
            log: 7,
            gone: 0,
            first,
            skis: SkiPreset::Powder,
            cuts,
        }
    }

    /// Any bytes that can be read as cuts, and far more than anybody makes.
    #[test]
    fn no_cuts_do_harm() {
        let hill = TestHill::default();
        let mut rng = Pcg32::new(1, 9);
        let (mut tracks, mut tiles) = (Tracks::default(), SnowTiles::default());
        let (mut count, mut strips, mut worst) = (0, 0, 0_f32);
        for i in 0..30_000 {
            let now = f64::from(i) * 0.005;
            let mut cuts = vec![];
            while cuts.len() < Cuts::MOST {
                let mut bytes = [0; Cut::MOST];
                bytes.iter_mut().for_each(|b| *b = rng.next_u32() as u8);
                bytes[0] &= 31;
                for at in [1, 1 + Cut::MOST / 2] {
                    // Most of them somewhere on the map.
                    bytes[at + 2..at + 4].fill(0);
                    bytes[at + 6..at + 8].fill(0);
                }
                cuts.extend(Cut::take(&mut &bytes[..]));
            }
            let many = cuts.len() as u32;
            tracks.hear(message(count, cuts), &hill, 512, |_| i % 2 == 0, now);
            count += many;
            let new = tracks.take();
            strips += new.len();
            if i % 50 == 0 {
                for strip in new {
                    strip.press(&mut tiles);
                    assert!(strip.bands().count() <= 24);
                }
            }
        }
        for (_, tile) in tiles.tiles() {
            for c in &tile.cells {
                assert!(c.packed.is_finite() && c.loose >= 0. && c.scraped <= 1.);
                worst = worst.max(c.packed);
            }
        }
        // 150 s: what may come at once, and then as much as one skier makes.
        let most = 2. * (KEPT as f64 + BURST + 150. * RATE);
        println!("{strips} strips of {count} cuts, {worst} m deep");
        assert!(strips > 1000 && strips as f64 <= most, "{strips}");
        assert!(worst > 0.01 && worst <= 1.2);
    }

    #[test]
    fn nothing_is_taken_twice_nor_out_of_turn_nor_without_room() {
        let hill = TestHill::default();
        let made = crate::cuts::tests::some();
        let mut tracks = Tracks::default();
        let mut hear = |first: usize, count: usize, room| {
            let cuts = made[first..first + count].to_vec();
            tracks.hear(message(first as u32, cuts), &hill, room, |_| true, 1.);
            (tracks.take().len(), tracks.theirs.count)
        };
        assert_eq!(hear(0, 4, 512).1, 4);
        assert_eq!(hear(0, 4, 512), (0, 4));
        assert_eq!(hear(6, 4, 512), (0, 4), "two are missing");
        let (strips, count) = hear(2, 6, 512);
        assert!((1..=8).contains(&strips) && count == 8);
        assert_eq!(hear(8, 4, 0), (0, 8));
        assert_eq!(hear(8, 4, 3).1, 9);
    }
}
