//! The tracks of both skiers. Each side sends what its skis cut, and the other one
//! presses the same into its own snow.
//!
//! Messages may be lost. So cuts are counted, the receiver says every now and then
//! how many it has, and the sender goes on from there. What it gets goes through
//! [`Tracks::hear`], which lets in only what skis could have done.

use firn_sim::{ski::SkiPreset, terrain::Terrain};
use glam::{DVec2, Vec3Swizzles};
use std::collections::VecDeque;

use super::wire::{Cuts, Have, Moment};
use crate::{
    cuts::{Cut, Recorder, Strip},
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
/// They count only so near to the way of the other skier, m, in the poses that came in
/// so many seconds. After a silence the way goes on from the last pose before it.
const REACH: f64 = 6.;
const RECENT: f64 = 10.;
const POSES: usize = 400;
/// Nobody is faster, m/s, so this is no way but a leap.
const FASTEST: f64 = 80.;
/// How much longer than the straight line a way in turns is.
const TURNS: f64 = 1.3;
/// Strips that may wait while the player is in a menu: ten minutes of skiing.
const WAITING: usize = 24_000;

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
    /// Cuts that may still come now, and when that was counted.
    left: f64,
    at: f64,
}

/// Where the other skier was, by a pose that came at a time of this machine.
struct Trace {
    came: f64,
    stretch: u16,
    /// In the time of the other machine, s.
    time: f64,
    at: DVec2,
}

impl Default for Theirs {
    fn default() -> Self {
        Self {
            log: 0,
            count: 0,
            last: None,
            news: true,
            said: f64::NEG_INFINITY,
            left: BURST,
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
    trace: VecDeque<Trace>,
    /// Whoever made the strips that this ride still has is gone.
    parted: bool,
}

impl Tracks {
    /// Call after every frame, whether anybody is there or not. `jumped` tells that the skier was put elsewhere.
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
                // Fresh snow is no way to more of them.
                let Theirs { left, at, .. } = self.theirs;
                self.theirs = Theirs {
                    left,
                    at,
                    ..Theirs::default()
                };
            }
        }
    }

    /// The other one is gone, or on another mountain. What was pressed stays, and the
    /// rest is dropped. Nobody goes on from where they were.
    pub fn part(&mut self) {
        self.strips.clear();
        self.trace.clear();
        self.theirs.last = None;
        self.parted = true;
    }

    /// The other skier is there now.
    pub fn seen(&mut self, moment: &Moment, now: f64) {
        while self.trace.len() >= POSES
            || (self.trace.front()).is_some_and(|t| t.came < now - RECENT)
        {
            self.trace.pop_front();
        }
        self.trace.push_back(Trace {
            came: now,
            stretch: moment.stretch,
            time: f64::from(moment.time) * 1e-3,
            at: moment.skier.com.xz(),
        });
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

    /// Takes cuts of the other side as far as they go on from those it has. Those
    /// that are not where the other skier was lately, or too many, are left out.
    pub fn hear(&mut self, message: Cuts, hill: &dyn Terrain, now: f64) {
        let theirs = &mut self.theirs;
        theirs.left = (theirs.left + (now - theirs.at).max(0.) * RATE).min(BURST);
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
            theirs.count += 1;
            let there = cut.at().is_some_and(|at| near(&self.trace, at, now));
            if !there || theirs.left < 1. || self.strips.len() + 2 > WAITING {
                theirs.last = None;
                continue;
            }
            theirs.left -= 1.;
            cut.hold(hill);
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

    /// Hands the new ones to the ride, as far as it has room.
    pub fn follow(&mut self, ride: &mut Ride, felt: bool) {
        if std::mem::take(&mut self.parted) {
            ride.part();
        }
        let count = ride.room().min(self.strips.len());
        ride.follow(self.strips.drain(..count), felt);
    }
}

/// Whether the other skier went past `at` lately.
fn near(trace: &VecDeque<Trace>, at: DVec2, now: f64) -> bool {
    let recent = || trace.iter().filter(|t| t.came >= now - RECENT);
    recent().any(|t| t.at.distance(at) < REACH)
        || recent().zip(recent().skip(1)).any(|(a, b)| {
            let straight = a.at.distance(b.at);
            let time = b.time - a.time;
            let goes = a.stretch == b.stretch && time > 0. && straight < FASTEST * time;
            goes && a.at.distance(at) + at.distance(b.at) < TURNS * straight + 2. * REACH
        })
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

    /// The other skier stands there, after `time` of the other machine, ms.
    fn pose(at: DVec2, stretch: u16, time: u32) -> Moment {
        Moment {
            stretch,
            time,
            knocks: Default::default(),
            skier: firn_sim::snapshot::Snapshot {
                com: glam::DVec3::new(at.x, 0., at.y),
                ..Default::default()
            },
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
            let at = DVec2::new(rng.range(0., 65.), rng.range(0., 65.));
            tracks.seen(&pose(at, 1, i as u32 * 5), now);
            tracks.hear(message(count, cuts), &hill, now);
            count += many;
            let new = std::mem::take(&mut tracks.strips);
            strips += new.len();
            for strip in new {
                strip.press(&mut tiles, &hill);
                assert!(strip.bands().count() <= 24);
            }
        }
        for (_, tile) in tiles.tiles() {
            for c in &tile.cells {
                assert!(c.packed.is_finite() && c.loose >= 0. && c.scraped <= 1.);
                worst = worst.max(c.packed);
            }
        }
        // 150 s: what may come at once, and then as much as one skier makes.
        let most = 2. * (BURST + 150. * RATE);
        println!("{strips} strips of {count} cuts, {worst} m deep");
        assert!(strips > 1000 && strips as f64 <= most, "{strips}");
        assert!(worst > 0.01 && worst <= 1.2);
    }

    #[test]
    fn nothing_is_taken_twice_nor_out_of_turn() {
        let hill = TestHill::default();
        let made = crate::cuts::tests::some();
        let mut tracks = Tracks::default();
        tracks.seen(&pose(made[4].at().unwrap(), 1, 0), 1.);
        let mut hear = |first: usize, count: usize| {
            let cuts = made[first..first + count].to_vec();
            tracks.hear(message(first as u32, cuts), &hill, 1.);
            (tracks.strips.drain(..).count(), tracks.theirs.count)
        };
        assert_eq!(hear(0, 4).1, 4);
        assert_eq!(hear(0, 4), (0, 4));
        assert_eq!(hear(6, 4), (0, 4), "two are missing");
        let (strips, count) = hear(2, 6);
        assert!((1..=8).contains(&strips) && count == 8);
    }

    #[test]
    fn cuts_count_only_where_the_other_skier_went_by() {
        let hill = TestHill::default();
        let cut = (crate::cuts::tests::some().into_iter())
            .find(|c| c.at().is_some())
            .unwrap();
        let (at, x) = (cut.at().unwrap(), DVec2::X);
        // Poses by when they came, where, and in which stretch at what time.
        let taken = |poses: &[(f64, DVec2, u16, u32)], now: f64| {
            let mut tracks = Tracks::default();
            for (came, at, stretch, time) in poses {
                tracks.seen(&pose(*at, *stretch, *time), *came);
            }
            tracks.hear(message(0, vec![cut]), &hill, now);
            !tracks.strips.is_empty()
        };
        assert!(taken(&[(1., at + x * 3., 1, 0)], 1.1));
        assert!(!taken(&[(1., at + x * 9., 1, 0)], 1.1));
        assert!(!taken(&[(1., at, 1, 0)], 12.), "long ago");
        // Three seconds without news, and the way in between.
        let way = |stretch, time| {
            let before = (1., at - x * 30., 1, 0);
            taken(&[before, (4., at + x * 30., stretch, time)], 4.1)
        };
        assert!(way(1, 3000));
        assert!(!way(2, 3000), "another start");
        assert!(!way(1, 100), "nobody is that fast");
    }

    /// Whoever comes back does not start with a full allowance, and nobody goes on
    /// from the last place of the one before.
    #[test]
    fn a_new_connection_gets_nothing_from_the_old_one() {
        let hill = TestHill::default();
        let made = crate::cuts::tests::some();
        let first = made.iter().position(|c| c.skis[0].is_some()).unwrap();
        let (a, b) = (made[first], made[first + 1]);
        let mut tracks = Tracks::default();
        let here = pose(a.at().unwrap(), 1, 0);
        tracks.seen(&here, 1.);
        tracks.hear(message(0, vec![a]), &hill, 1.);
        assert!(!tracks.strips.is_empty());
        let left = tracks.theirs.left;
        tracks.part();
        assert!(tracks.strips.is_empty());
        tracks.hear(message(1, vec![b]), &hill, 1.);
        assert!(tracks.strips.is_empty(), "nobody was seen yet");
        tracks.seen(&here, 1.);
        tracks.hear(message(2, vec![b]), &hill, 1.);
        let alone: Vec<Strip> = b.since(None, SkiPreset::Powder).collect();
        assert_eq!(tracks.strips, alone);
        assert_eq!(tracks.theirs.left, left - 1.);
    }

    #[test]
    fn no_felt_history_without_a_pose() {
        let hill = TestHill::default();
        let mut tracks = Tracks::default();
        let cut = crate::cuts::tests::some()
            .into_iter()
            .find(|c| c.at().is_some())
            .unwrap();

        let mut accepted = 0usize;
        for i in 0..36_000u32 {
            let now = f64::from(i) / 200.;
            tracks.hear(message(i, vec![cut]), &hill, now);
            accepted += tracks.strips.drain(..).count();
        }

        assert_eq!(accepted, 0, "strips accepted without a pose");
    }
}
