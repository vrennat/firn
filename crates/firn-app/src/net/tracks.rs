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
/// Unconfirmed cuts that go along with new ones where there is room. At 20 cuts a second
/// a message mostly carries one new cut, so this many may be lost in a row without a gap.
const REPEAT: usize = 3;
/// Messages sent in one go, and how often, s. Four of them bring 700 cuts a second.
const BATCH: usize = 4;
const EVERY: f64 = 0.05;
/// An unchanged count after a round trip means the peer is still
/// waiting at the gap. Give a silent peer twice as long, s.
const ROUND_TRIP: f64 = 0.25;
const AGAIN: f64 = 0.5;
/// How often it is said what has come, s: with news and without.
const SAY: [f64; 2] = [0.1, 0.5];
/// Cuts that may come near the other skier in a second, and how many more at once.
/// One who skis makes 20.
const RATE: f64 = 25.;
const BURST: f64 = 100.;
/// They count only so near to the way of the other skier, m: the straight lines between
/// the poses that came in so many seconds. Robots in turns were up to 7.5 m beside the
/// line after three seconds of silence.
const REACH: f64 = 8.;
const RECENT: f64 = 10.;
const POSES: usize = 400;
/// Nobody is faster, m/s, so this is no way but a leap.
const FASTEST: f64 = 80.;
/// Two poses may come so much closer together than they were sent, s.
const LATE: f64 = 0.25;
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
pub struct Trace {
    came: f64,
    stretch: u16,
    /// In the time of the other machine, s.
    time: f64,
    at: DVec2,
}

impl Trace {
    pub fn new(moment: &Moment, now: f64) -> Self {
        Self {
            came: now,
            stretch: moment.stretch,
            time: f64::from(moment.time) * 1e-3,
            at: moment.skier.com.xz(),
        }
    }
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
    /// What came since the last picture, and what still waits for the ride. That keeps
    /// whether the player wanted to feel tracks when it came.
    strips: Vec<Strip>,
    waiting: VecDeque<(Strip, bool)>,
    trace: VecDeque<Trace>,
    /// Whoever made the strips that this ride still has is gone.
    parted: bool,
    /// Cuts that were in the snow but not near the way.
    #[cfg(test)]
    pub refused: u32,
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
                self.drop_waiting();
                self.theirs.last = None;
            } else if fresh {
                self.drop_waiting();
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

    fn drop_waiting(&mut self) {
        self.strips.clear();
        self.waiting.clear();
    }

    /// The other one is gone, or one of the two is on another mountain. What was pressed
    /// stays, and the rest is dropped. Nobody goes on from where they were, and what may
    /// still come does not grow.
    pub fn part(&mut self) {
        self.drop_waiting();
        self.trace.clear();
        self.theirs.last = None;
        self.parted = true;
    }

    /// The other skier is there now. Only for poses that are also shown.
    pub fn seen(&mut self, trace: Trace) {
        while self.trace.len() >= POSES
            || (self.trace.front()).is_some_and(|t| t.came < trace.came - RECENT)
        {
            self.trace.pop_front();
        }
        self.trace.push_back(trace);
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
        let stalled = has == own.has && has < own.sent && now - own.moved >= ROUND_TRIP;
        if !own.wanted || has < own.has || stalled {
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
            let confirmed = own.has.max(own.cuts.gone);
            let left = (confirmed + AHEAD).saturating_sub(own.sent) as usize;
            if left == 0 || own.sent >= own.cuts.end() {
                break;
            }
            // Never displace fresh cuts or repeat confirmed ones.
            let spare = Cuts::MOST.saturating_sub((own.cuts.end() - own.sent) as usize);
            let overlap = spare.min(REPEAT).min((own.sent - confirmed) as usize);
            let first = (own.sent - own.cuts.gone) as usize - overlap;
            let cuts: Vec<Cut> = (own.cuts.cuts.iter().skip(first))
                .take((left + overlap).min(Cuts::MOST))
                .copied()
                .collect();
            let count = (cuts.len() - overlap) as u32;
            out.push(Cuts {
                log: own.cuts.log,
                gone: own.cuts.gone,
                first: own.sent - overlap as u32,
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
        let map = hill.bounds();
        for mut cut in message.cuts.into_iter().skip(known) {
            theirs.count += 1;
            // Only what is left of it has to be in the right place, but all of that.
            cut.fit(&map);
            let mut skis = cut.skis.iter().flatten().peekable();
            let some = skis.peek().is_some();
            let there = skis.all(|g| near(&self.trace, g.at(), now));
            #[cfg(test)]
            {
                self.refused += u32::from(!there);
            }
            let full = self.strips.len() + self.waiting.len() + 2 > WAITING;
            if !some || !there || theirs.left < 1. || full {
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

    /// Hands the new ones to the ride, as far as it has room. `felt` is for those that
    /// came since the last call.
    pub fn follow(&mut self, ride: &mut Ride, felt: bool) {
        if std::mem::take(&mut self.parted) {
            ride.part();
        }
        let new = self.strips.drain(..).map(|s| (s, felt));
        self.waiting.extend(new);
        if !felt {
            // Whoever wants tracks only seen feels none from now on.
            self.waiting.iter_mut().for_each(|(_, felt)| *felt = false);
            ride.only_show();
        }
        let count = ride.room().min(self.waiting.len());
        ride.follow(self.waiting.drain(..count));
    }
}

/// Whether the other skier went past `at` lately.
fn near(trace: &VecDeque<Trace>, at: DVec2, now: f64) -> bool {
    away(trace, at, now) < REACH
}

/// How far `at` is from the way of the other skier, m.
fn away(trace: &VecDeque<Trace>, at: DVec2, now: f64) -> f64 {
    let recent = || trace.iter().filter(|t| t.came >= now - RECENT);
    let poses = recent().map(|t| t.at.distance(at));
    let lines = recent().zip(recent().skip(1)).filter_map(|(a, b)| {
        let way = b.at - a.at;
        // By both clocks: the other side says what it likes about its own.
        let time = (b.time - a.time).min(b.came - a.came + LATE);
        let goes = a.stretch == b.stretch && b.time > a.time;
        (goes && way.length() < FASTEST * time).then(|| {
            let t = (at - a.at).dot(way) / way.length_squared().max(1e-9);
            at.distance(a.at + way * t.clamp(0., 1.))
        })
    });
    poses.chain(lines).fold(f64::INFINITY, f64::min)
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
            tracks.seen(Trace::new(&pose(at, 1, i as u32 * 5), now));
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
        tracks.seen(Trace::new(&pose(made[4].at().unwrap(), 1, 0), 1.));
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
    fn repeated_acknowledgement_of_a_gap_resends_the_missing_cut() {
        let mut sender = Tracks::default();
        let mut other = Tracks::default();
        let skis = SkiPreset::AllMountain;
        let first = Have {
            log: sender.own.cuts.log,
            count: 0,
        };
        sender.told(first, 0.);
        // Drop one cut more than the next packet repeats.
        for _ in 1..REPEAT {
            sender.own.cuts.cuts.push_back(Cut::default());
        }
        for tick in 0..3 {
            sender.own.cuts.cuts.push_back(Cut::default());
            let now = f64::from(tick) * EVERY;
            let (mut sent, _) = sender.say(skis, now);
            if tick == 2 {
                other.hear(sent.pop().unwrap(), &TestHill::default(), now);
            }
        }
        let made = REPEAT as u32 + 2;
        assert_eq!(other.progress(&sender), (0, made));
        // Don't race a packet that could still be in flight.
        let (_, early) = other.say(skis, 0.12);
        sender.told(early.unwrap(), 0.14);
        assert!(sender.say(skis, 0.15).0.is_empty());
        sender.own.cuts.cuts.push_back(Cut::default());
        let (mut later, _) = sender.say(skis, 0.21);
        other.hear(later.pop().unwrap(), &TestHill::default(), 0.24);
        // Skiing may have stopped. A second report of the gap should
        // repair the end of the track before the silence timer expires.
        let (_, same) = other.say(skis, 0.28);
        sender.told(same.unwrap(), 0.30);
        let (sent, _) = sender.say(skis, 0.31);
        for packet in sent {
            other.hear(packet, &TestHill::default(), 0.35);
        }
        assert_eq!(other.progress(&sender), (made + 1, made + 1));
    }

    #[test]
    fn the_next_live_cut_recovers_a_few_lost_packets() {
        let skis = SkiPreset::AllMountain;
        for lost in 1..=REPEAT as u32 {
            let mut sender = Tracks::default();
            let mut other = Tracks::default();
            sender.told(
                Have {
                    log: sender.own.cuts.log,
                    count: 0,
                },
                0.,
            );
            for i in 0..=lost {
                sender.own.cuts.cuts.push_back(Cut::default());
                let now = f64::from(i) * EVERY;
                let (mut packets, _) = sender.say(skis, now);
                assert_eq!(packets.len(), 1);
                if i == lost {
                    other.hear(packets.pop().unwrap(), &TestHill::default(), now);
                }
            }
            let count = lost + 1;
            assert_eq!(other.progress(&sender), (count, count));
            let (_, have) = other.say(skis, 0.2);
            sender.told(have.unwrap(), 0.2);
            assert!(sender.say(skis, 0.25).0.is_empty());
            sender.own.cuts.cuts.push_back(Cut::default());
            let (sent, _) = sender.say(skis, 0.35);
            assert_eq!(sent[0].first, count, "confirmed cuts stay home");
        }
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
                tracks.seen(Trace::new(&pose(*at, *stretch, *time), *came));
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
        // The same way, beside the piece.
        let beside = |off: f64| {
            let [a, b] = [-30., 30.].map(|x| at + DVec2::new(x, off));
            taken(&[(1., a, 1, 0), (4., b, 1, 3000)], 4.1)
        };
        assert!(beside(7.) && !beside(9.));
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
        tracks.seen(Trace::new(&here, 1.));
        tracks.hear(message(0, vec![a]), &hill, 1.);
        assert!(!tracks.strips.is_empty());
        let left = tracks.theirs.left;
        tracks.part();
        assert!(tracks.strips.is_empty());
        tracks.hear(message(1, vec![b]), &hill, 1.);
        assert!(tracks.strips.is_empty(), "nobody was seen yet");
        tracks.seen(Trace::new(&here, 1.));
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

    fn cut_at(points: &[(i32, i32)]) -> Cut {
        assert!((1..=2).contains(&points.len()));
        let mut bytes = vec![(1u8 << points.len()) - 1];

        for &(x, z) in points {
            bytes.extend((x * 1000).to_le_bytes());
            bytes.extend((z * 1000).to_le_bytes());
            bytes.extend(0u16.to_le_bytes());

            // Two edge depths followed by five pressed depths.
            for _ in 0..7 {
                bytes.extend(100u16.to_le_bytes());
            }

            bytes.extend([0u8, 20, 50]);
        }

        Cut::take(&mut &bytes[..]).unwrap()
    }

    #[test]
    fn invalid_first_ski_cannot_authorize_distant_second_ski() {
        let hill = TestHill::default();
        let mut tracks = Tracks::default();

        tracks.seen(Trace::new(&pose(DVec2::new(-19., 45.), 1, 0), 1.));
        let cut = cut_at(&[(-21, 45), (200, 45)]);
        tracks.hear(message(0, vec![cut]), &hill, 1.);

        assert!(
            tracks.strips.is_empty(),
            "a distant second ski survived the location check"
        );
    }

    #[test]
    fn missing_poses_do_not_widen_the_permitted_path() {
        let hill = TestHill::default();
        let mut tracks = Tracks::default();

        tracks.seen(Trace::new(&pose(DVec2::new(20., 45.), 1, 0), 1.));
        tracks.seen(Trace::new(&pose(DVec2::new(220., 45.), 1, 3000), 4.));

        let cut = cut_at(&[(120, 125)]);
        tracks.hear(message(0, vec![cut]), &hill, 4.1);

        assert!(
            tracks.strips.is_empty(),
            "accepted a cut 80 m sideways from the path"
        );
    }

    #[test]
    fn sender_time_cannot_create_an_instant_long_path() {
        let hill = TestHill::default();
        let mut tracks = Tracks::default();

        tracks.seen(Trace::new(&pose(DVec2::new(20., 45.), 1, 0), 1.));
        tracks.seen(Trace::new(&pose(DVec2::new(220., 45.), 1, 3000), 1.05));

        let cut = cut_at(&[(120, 45)]);
        tracks.hear(message(0, vec![cut]), &hill, 1.06);

        assert!(
            tracks.strips.is_empty(),
            "sender time authorized 200 m of movement in 50 ms"
        );
    }
}
