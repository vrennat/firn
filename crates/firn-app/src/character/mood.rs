//! What a skier thinks of a fall, once they are back on their skis: brushes the snow
//! off, shakes the head or throws up the hands. It moves only the head and the arms,
//! so it never keeps anybody from skiing. Steering goes on beneath it, since players
//! steer from the first moment, and it is over as soon as the arms have work to do.
use core::f64::consts::{PI, TAU};

use firn_sim::math::smoothstep;
use firn_sim::skier::Landed;
use firn_sim::snapshot::{SimEvent, SkierMode, Snapshot};
use glam::DVec3;

use super::tuning::MoodTuning;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    Brush,
    Shake,
    HandsUp,
}

/// Head and hands of an act in one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Gesture {
    /// Turn of the head: down, to the left and over, rad.
    pub head: DVec3,
    /// Where each hand is, from the chest, m, and how much of it goes there.
    pub hands: [(DVec3, f64); 2],
}

/// An act being played.
#[derive(Clone, Copy, Debug)]
struct Play {
    act: Act,
    /// Seconds until it starts, and how far it is, 0 to 1.
    wait: f64,
    at: f64,
    secs: f64,
    /// 1: the left hand, -1: the right one.
    side: f64,
    /// Fades as the player takes over, and the part of the hands in it.
    share: f64,
    hands: f64,
}

/// Outlasts a run: nobody does the same twice in a row.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Mood {
    play: Option<Play>,
    last: Option<Act>,
    /// Hardest blow of this fall, m/s.
    worst: f64,
    /// Seconds since a big trick or a fast stretch, if there was one, and how long the
    /// skier has been fast or in the air.
    since: Option<f64>,
    fast: f64,
    aloft: f64,
    fallen: bool,
}

/// An even choice.
fn roll(seed: u64, salt: u64) -> f64 {
    let mut x = seed.wrapping_add(salt.wrapping_mul(0x9e37_79b9_7f4a_7c15));
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((x ^ (x >> 31)) >> 11) as f64 / (1u64 << 53) as f64
}

/// The arms have work to do: they push off, hold the balance in a hard turn, or belong to
/// a tuck or to a move of the body.
fn hands_taken(s: &Snapshot, tune: &MoodTuning) -> bool {
    let c = &s.control;
    let carve = c.stick.abs() > tune.carve[0] && s.velocity.length() > tune.carve[1];
    carve || c.stroke > 0.05 || body_taken(s) || c.draw.abs().max(c.side.abs()) > 0.5
}

/// Nobody shakes the head in the air or in a tuck.
fn body_taken(s: &Snapshot) -> bool {
    s.mode != SkierMode::Skiing || s.control.tuck > 0.12
}

impl Mood {
    /// A restart ends what is being played, and the fall with it.
    pub fn new_run(&mut self) {
        *self = Self {
            last: self.last,
            ..Self::default()
        };
    }

    /// `busy`: no time for it, as in a race.
    pub fn step(&mut self, s: &Snapshot, tune: &MoodTuning, busy: bool, dt: f64) {
        self.watch(s, tune, dt);
        if s.events.contains(&SimEvent::BackUp) {
            self.play = self.choose(s, tune).filter(|_| !busy && !body_taken(s));
            if let Some(play) = self.play {
                self.last = Some(play.act);
            }
            (self.worst, self.since, self.fallen) = (0., None, false);
        }
        let Some(play) = &mut self.play else { return };
        let taken = play.hands < 1. || hands_taken(s, tune);
        if taken {
            play.hands = (play.hands - dt / tune.leave).max(0.);
        }
        // A shake of the head needs no hands.
        let over = body_taken(s) || taken && play.act != Act::Shake;
        if busy || play.share < 1. || over || s.velocity.length() > tune.still {
            play.share -= dt / tune.leave;
        }
        if play.wait > 0. {
            play.wait -= dt;
        } else {
            play.at += dt / play.secs;
        }
        if play.at >= 1. || play.share <= 0. {
            self.play = None;
        }
    }

    /// Remembers the run up to a fall and how hard it was.
    fn watch(&mut self, s: &Snapshot, tune: &MoodTuning, dt: f64) {
        self.since = self.since.map(|t| t + dt);
        for e in &s.events {
            match e {
                SimEvent::BodyImpact { speed, .. } | SimEvent::ObstacleHit { speed, .. } => {
                    self.worst = self.worst.max(*speed);
                }
                SimEvent::Trick { landed, .. } if *landed != Landed::Bail => {
                    self.since = Some(0.);
                }
                _ => {}
            }
        }
        if s.mode == SkierMode::Crashed {
            // What a fall itself throws about is no great line.
            if !self.fallen {
                self.fallen = true;
                self.since = self.since.filter(|t| *t < tune.recent);
            }
            (self.fast, self.aloft) = (0., 0.);
            return;
        }
        let airborne = s.mode == SkierMode::Airborne;
        self.aloft = if airborne { self.aloft + dt } else { 0. };
        let quick = s.velocity.length() > tune.fast[0];
        self.fast = if quick { self.fast + dt } else { 0. };
        if self.aloft > tune.air || self.fast > tune.fast[1] {
            self.since = Some(0.);
        }
    }

    /// Says the same for a fall each time it is seen, at any frame rate: the hardest blow
    /// is the same to the last bit, and the tick at which a frame sees the end is not.
    fn seed(&self, s: &Snapshot) -> u64 {
        if self.worst > 0. {
            self.worst.to_bits()
        } else {
            s.tick >> 10
        }
    }

    fn choose(&self, s: &Snapshot, tune: &MoodTuning) -> Option<Play> {
        let seed = self.seed(s);
        if roll(seed, 1) > tune.often {
            return None;
        }
        let hard = self.worst > tune.hard;
        let free = !hands_taken(s, tune);
        let fits = [
            (Act::Shake, hard),
            (Act::HandsUp, free && self.since.is_some()),
            (Act::Brush, free),
            (Act::Shake, true),
        ];
        let (act, _) = (fits.into_iter()).find(|(act, fits)| *fits && Some(*act) != self.last)?;
        let secs = match act {
            Act::Brush => tune.brush,
            Act::Shake => tune.shake,
            Act::HandsUp => tune.hands_up,
        };
        Some(Play {
            act,
            wait: tune.wait,
            at: 0.,
            secs: secs * (1. + tune.vary * (2. * roll(seed, 2) - 1.)),
            side: if roll(seed, 3) < 0.5 { 1. } else { -1. },
            share: 1.,
            hands: 1.,
        })
    }

    #[cfg(test)]
    pub fn act(&self) -> Option<Act> {
        self.play.map(|play| play.act)
    }

    pub fn playing(&self) -> bool {
        self.play.is_some()
    }

    pub fn gesture(&self) -> Gesture {
        let Some(play) = self.play.filter(|play| play.wait <= 0.) else {
            return Gesture::default();
        };
        let (t, side) = (play.at, play.side);
        let share = smoothstep(0., 1., play.share);
        let mut out = match play.act {
            Act::Brush => brush(t, side),
            Act::Shake => shake(t, side),
            Act::HandsUp => hands_up(t, side),
        };
        out.head *= share;
        let hands = share * smoothstep(0., 1., play.hands);
        for (_, firm) in &mut out.hands {
            *firm *= hands;
        }
        out
    }
}

/// Up at the start and down again at the end.
fn swell(t: f64, [up, down]: [f64; 2]) -> f64 {
    smoothstep(0., up, t) * (1. - smoothstep(down, 1., t))
}

/// Through these places at these moments, with a short rest at each.
fn through(way: &[(f64, DVec3)], t: f64) -> DVec3 {
    let mut p = way[0].1;
    for pair in way.windows(2) {
        let [(from, _), (to, place)] = [pair[0], pair[1]];
        p = p.lerp(place, smoothstep(from, to, t));
    }
    p
}

/// Two sweeps over the chest and two down the thigh, watched from above.
fn brush(t: f64, side: f64) -> Gesture {
    let at = |x: f64, y: f64, z: f64| DVec3::new(side * x, y, z);
    let hand = through(
        &[
            (0.00, at(-0.10, 0.06, 0.27)),
            (0.16, at(-0.10, 0.06, 0.27)),
            (0.28, at(0.34, -0.06, 0.34)),
            (0.38, at(-0.06, -0.06, 0.29)),
            (0.50, at(0.36, -0.18, 0.33)),
            (0.60, at(0.14, -0.36, 0.34)),
            (0.72, at(0.30, -0.56, 0.24)),
            (0.80, at(0.16, -0.38, 0.34)),
            (0.92, at(0.34, -0.56, 0.22)),
        ],
        t,
    );
    let mut hands = [(hand, 0.); 2];
    hands[usize::from(side < 0.)].1 = swell(t, [0.14, 0.86]);
    let look = swell(t, [0.18, 0.84]);
    Gesture {
        head: DVec3::new(0.42 + 0.14 * smoothstep(0.5, 0.65, t), 0.22 * side, 0.) * look,
        hands,
    }
}

/// The head hangs and goes from side to side, slowly. The hands hang with it.
fn shake(t: f64, side: f64) -> Gesture {
    let low = swell(t, [0.20, 0.82]);
    let turn = (TAU * 2. * (t - 0.14) / 0.72).sin() * (PI * ((t - 0.14) / 0.72)).sin().max(0.);
    let during = f64::from(u8::from((0.14..0.86).contains(&t)));
    let hand = |sign: f64| (DVec3::new(sign * 0.30, -0.44, 0.20), 0.8 * low);
    Gesture {
        head: DVec3::new(0.34 * low, 0.80 * side * turn * during, 0.),
        hands: [hand(1.), hand(-1.)],
    }
}

/// Both arms go up, stay there for a moment and are let fall, and the head with them.
fn hands_up(t: f64, side: f64) -> Gesture {
    let hand = |sign: f64| {
        let at = |x: f64, y: f64, z: f64| DVec3::new(sign * x, y, z);
        // One is a little ahead of the other.
        let later = t - 0.02 * (1. + sign * side);
        let way = [
            (0.00, at(0.38, -0.20, 0.34)),
            (0.20, at(0.46, 0.46, 0.20)),
            (0.44, at(0.50, 0.50, 0.14)),
            (0.60, at(0.30, -0.48, 0.16)),
        ];
        (through(&way, later), swell(t, [0.08, 0.80]))
    };
    let up = swell(t, [0.16, 0.50]) * (1. - smoothstep(0.44, 0.60, t));
    let down = smoothstep(0.46, 0.64, t) * (1. - smoothstep(0.82, 1., t));
    Gesture {
        head: DVec3::new(0.42 * down - 0.24 * up, 0.10 * side * down, 0.),
        hands: [hand(1.), hand(-1.)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character::CharacterTuning;

    const DT: f64 = 1. / 60.;

    fn tune() -> MoodTuning {
        CharacterTuning::default().mood
    }

    /// A run with a fall.
    fn fall(mood: &mut Mood, blow: f64, great: bool, busy: bool) -> Snapshot {
        let mut s = Snapshot {
            tick: 1000,
            velocity: DVec3::Z * if great { 30. } else { 5. },
            ..Default::default()
        };
        for _ in 0..600 {
            mood.step(&s, &tune(), busy, DT);
        }
        s.mode = SkierMode::Crashed;
        s.events = vec![SimEvent::BodyImpact {
            position: DVec3::ZERO,
            speed: blow,
        }];
        mood.step(&s, &tune(), busy, DT);
        s.events.clear();
        s.velocity = DVec3::ZERO;
        for _ in 0..120 {
            mood.step(&s, &tune(), busy, DT);
        }
        (s.mode, s.tick) = (SkierMode::Skiing, 4000);
        s.events = vec![SimEvent::BackUp];
        mood.step(&s, &tune(), busy, DT);
        s.events.clear();
        s
    }

    /// A blow of about this speed after which something is played.
    fn lively(blow: f64) -> f64 {
        (0..)
            .map(|i| blow + f64::from(i) * 1e-3)
            .find(|v| roll(v.to_bits(), 1) < tune().often)
            .unwrap()
    }

    #[test]
    fn a_fall_gets_the_answer_that_fits_it() {
        for (blow, great, act) in [
            (3., false, Act::Brush),
            (15., false, Act::Shake),
            (15., true, Act::Shake),
            (5., true, Act::HandsUp),
        ] {
            let mut mood = Mood::default();
            fall(&mut mood, lively(blow), great, false);
            assert_eq!(mood.act(), Some(act), "{blow} m/s, {great}");
        }
    }

    #[test]
    fn about_two_falls_of_three_get_one_and_never_the_same_twice() {
        let (mut mood, mut before, mut played) = (Mood::default(), None, 0);
        for i in 0..300 {
            fall(
                &mut mood,
                3. + (f64::from(i) * 0.377) % 15.,
                i % 4 == 0,
                false,
            );
            if let Some(act) = mood.act() {
                assert_ne!(Some(act), before);
                before = Some(act);
                played += 1;
            }
        }
        assert!((170..230).contains(&played), "{played} of 300");
    }

    #[test]
    fn it_is_over_at_once_when_the_arms_have_work_and_never_starts_in_a_race() {
        let mut mood = Mood::default();
        fall(&mut mood, lively(3.), false, true);
        assert_eq!(mood.act(), None);

        let mut s = fall(&mut mood, lively(3.), false, false);
        for _ in 0..50 {
            mood.step(&s, &tune(), false, DT);
        }
        assert!(mood.gesture().hands.iter().any(|(_, firm)| *firm > 0.9));
        s.control.stick = 1.;
        mood.step(&s, &tune(), false, DT);
        assert!(mood.playing(), "slow steering needs no hands");
        s.velocity = DVec3::Z * 8.;
        let mut last = mood.gesture();
        for _ in 0..8 {
            mood.step(&s, &tune(), false, DT);
            let now = mood.gesture();
            for (a, b) in now.hands.iter().zip(&last.hands) {
                assert!((a.1 - b.1).abs() < 0.35, "the hand is dropped in one frame");
            }
            last = now;
        }
        assert_eq!(mood.gesture(), Gesture::default());
    }

    #[test]
    fn a_fall_gets_the_same_answer_at_any_frame_rate() {
        let mood = Mood {
            worst: 9.3,
            ..Default::default()
        };
        let at = |tick| {
            mood.seed(&Snapshot {
                tick,
                ..Default::default()
            })
        };
        assert_eq!(at(18_270), at(18_291));
    }

    #[test]
    fn a_head_is_shaken_while_the_poles_push_but_not_in_a_tuck() {
        let mut mood = Mood::default();
        let mut s = fall(&mut mood, lively(15.), false, false);
        s.control.stroke = 0.5;
        let mut turned = 0_f64;
        for _ in 0..80 {
            mood.step(&s, &tune(), false, DT);
            let now = mood.gesture();
            turned = turned.max(now.head.y.abs());
            assert!(now.hands.iter().all(|(_, firm)| *firm < 0.05));
        }
        assert!(turned > 0.5, "{turned} rad");
        s.control.tuck = 0.5;
        for _ in 0..10 {
            mood.step(&s, &tune(), false, DT);
        }
        assert!(!mood.playing());
    }

    #[test]
    fn hands_and_head_go_smoothly_from_start_to_end() {
        for act in [Act::Brush, Act::Shake, Act::HandsUp] {
            for side in [1., -1.] {
                let frames = 100;
                let at = |i: usize| {
                    let t = i as f64 / frames as f64;
                    match act {
                        Act::Brush => brush(t, side),
                        Act::Shake => shake(t, side),
                        Act::HandsUp => hands_up(t, side),
                    }
                };
                for end in [at(0), at(frames)] {
                    assert!(end.head.length() < 1e-9, "{act:?}");
                    assert!(end.hands.iter().all(|(_, firm)| *firm < 1e-9), "{act:?}");
                }
                for i in 0..frames {
                    let (a, b) = (at(i), at(i + 1));
                    assert!((a.head - b.head).length() < 0.15, "{act:?} at {i}");
                    for (a, b) in a.hands.iter().zip(&b.hands) {
                        assert!((a.0 - b.0).length() < 0.12, "{act:?} at {i}");
                        assert!((a.1 - b.1).abs() < 0.25, "{act:?} at {i}");
                    }
                }
            }
        }
    }
}
