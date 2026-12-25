//! Bounded one-shot playback. Each family remembers its last actual take.
use super::config::{ImpactsConfig, RailConfig, UiConfig};
use super::dsp::{OnePoleLp, TakeRng, pan_gains};
use super::params::UiSound;
use super::params::{SoundEvent, clamp_finite};
use super::playback::{Clip, Cursor, clip};
use super::synth::DEFAULT_SAMPLE_RATE;
use firn_sim::grind::Matter;

#[derive(Clone, Copy, Debug)]
pub(super) enum Kind {
    Firm,
    Deep,
    Pole,
    Edge,
    Release,
    Fall,
    Body,
    Tree,
    Rock,
    Crust,
    Rut,
    Move,
    Select,
    Back,
    Drop,
    Clank,
    Clack,
}

macro_rules! takes {
    ($name:literal) => {
        [
            clip!(concat!($name, "1")),
            clip!(concat!($name, "2")),
            clip!(concat!($name, "3")),
        ]
    };
}

impl Kind {
    fn clips(self) -> [Clip; 3] {
        match self {
            Self::Firm => takes!("firm"),
            Self::Deep => takes!("deep"),
            Self::Pole => takes!("pole"),
            Self::Edge => takes!("edge"),
            Self::Release => takes!("release"),
            Self::Fall => takes!("fall"),
            Self::Body => takes!("body"),
            Self::Tree => takes!("tree"),
            Self::Rock => takes!("rock"),
            Self::Crust => takes!("crust"),
            Self::Rut => takes!("rut"),
            Self::Move => takes!("move"),
            Self::Select => takes!("select"),
            Self::Back => takes!("back"),
            Self::Drop => takes!("drop"),
            Self::Clank => takes!("clank"),
            Self::Clack => takes!("clack"),
        }
    }
}

#[derive(Clone, Copy)]
struct Shot {
    cursor: Cursor,
    wait: usize,
    gains: (f32, f32),
    filter: Option<OnePoleLp>,
}

const KINDS: usize = Kind::Clack as usize + 1;
pub(super) struct Bank {
    slots: [Option<Shot>; 24],
    rng: TakeRng,
    last: [usize; KINDS],
    /// When each family last played on the left and on the right, in samples,
    /// and how loud.
    heard: [[Option<(u64, f32)>; 2]; KINDS],
    clock: u64,
    sr: f32,
}

/// The same knock over and over is heard as a tone once it comes some 20
/// times a second, whatever raised it. Closer repeats than this are left out
/// unless they are clearly louder.
const REPEAT_S: f32 = 0.07;
const LOUDER: f32 = 1.5;

impl Bank {
    pub fn new(sr: f32) -> Self {
        Self {
            slots: [None; 24],
            rng: TakeRng::new(301, 29),
            last: [3; KINDS],
            heard: [[None; 2]; KINDS],
            clock: 0,
            sr,
        }
    }

    fn choose(&mut self, kind: Kind) -> Clip {
        let last = &mut self.last[kind as usize];
        let draw = self.rng.next_u32() as usize;
        *last = if *last == 3 {
            draw % 3
        } else {
            (*last + 1 + draw % 2) % 3
        };
        kind.clips()[*last]
    }

    /// Plays a knock and says whether it did: see `REPEAT_S`.
    pub fn play(&mut self, kind: Kind, gain: f32, pan: f32, cutoff: Option<f32>) -> bool {
        if gain <= 0. || !gain.is_finite() {
            return false;
        }
        let side = usize::from(pan > 0.);
        if let Some((at, before)) = self.heard[kind as usize][side]
            && ((self.clock - at) as f32) < REPEAT_S * self.sr
            && gain < LOUDER * before
        {
            return false;
        }
        self.heard[kind as usize][side] = Some((self.clock, gain));
        self.echo(kind, gain, pan, cutoff);
        true
    }

    /// Plays without the limit on repeats. For sounds that follow one that
    /// has passed it.
    pub fn echo(&mut self, kind: Kind, gain: f32, pan: f32, cutoff: Option<f32>) {
        self.after(0., kind, gain, pan, cutoff);
    }

    fn after(&mut self, seconds: f32, kind: Kind, gain: f32, pan: f32, cutoff: Option<f32>) {
        // Under overload prefer dropping a hit to cutting an audible transient.
        if gain <= 0. || !gain.is_finite() {
            return;
        }
        let Some(i) = self.slots.iter().position(Option::is_none) else {
            return;
        };
        let (l, r) = pan_gains(clamp_finite(pan, -1., 1.));
        self.slots[i] = Some(Shot {
            wait: (self.sr * seconds) as usize,
            cursor: Cursor {
                clip: self.choose(kind),
                pos: 0.,
            },
            gains: (l * gain, r * gain),
            filter: cutoff.map(|hz| OnePoleLp::new(hz, self.sr)),
        });
    }

    pub fn menu(&mut self, sound: UiSound, c: &UiConfig) {
        let (kind, gain) = match sound {
            UiSound::Move => (Kind::Move, c.move_gain),
            UiSound::Select => (Kind::Select, c.select_gain),
            UiSound::Back => (Kind::Back, c.back_gain),
            UiSound::Drop => (Kind::Drop, c.drop_gain),
        };
        self.play(kind, gain, 0., None);
    }

    fn knock(matter: Matter) -> Kind {
        match matter {
            Matter::Steel => Kind::Clank,
            Matter::Plastic => Kind::Clack,
            Matter::Wood => Kind::Tree,
        }
    }

    /// The rail stiffens over its supports. A muted change in the
    /// slide, well below the level of getting on the rail.
    pub fn support(&mut self, matter: Matter, speed: f32, load: f32, c: &RailConfig) {
        let force = (speed / c.full_speed * load / c.full_load)
            .clamp(0., 1.)
            .sqrt();
        let hz = [1750., 1180., 740.][matter as usize];
        let level = c.slide[matter as usize] * c.support * force * (0.7 + 0.55 * self.rng.unit());
        self.play(Self::knock(matter), level, 0., Some(hz));
    }

    /// Skis or a body on a rail.
    pub fn rail(&mut self, matter: Matter, speed: f32, off: bool, c: &RailConfig) {
        let kind = Self::knock(matter);
        let full = c.knock[matter as usize];
        if off {
            self.play(kind, full * c.off, 0., Some(c.off_hz));
        } else {
            let hard = clamp_finite(speed / c.knock_speed, clamp_finite(c.least, 0., 1.), 1.);
            self.play(kind, full * hard, 0., None);
        }
    }

    pub fn event(&mut self, event: SoundEvent, c: &ImpactsConfig) {
        let strength =
            |x: f32, full: f32| clamp_finite(x / full, clamp_finite(c.minimum, 0., 1.), 1.);
        let side = |right: bool| if right { c.side_pan } else { -c.side_pan };
        let (kind, level, pan) = match event {
            SoundEvent::Landing { speed, softness } => {
                let hard = 1. - clamp_finite(softness, 0., 1.);
                let kind = if softness >= c.soft_threshold {
                    Kind::Deep
                } else {
                    Kind::Firm
                };
                let weight = strength(speed, c.landing_speed);
                let hit = c.landing * weight;
                if self.play(kind, hit, 0., Some(2300. + 9500. * hard)) {
                    // The bases hit first, then the boots load and the
                    // torso catches up. A soft landing absorbs the crack.
                    self.after(0.014, Kind::Rut, hit * 0.23 * hard, -0.34, Some(1600.));
                    self.after(0.032, Kind::Body, hit * 0.40 * weight, 0.12, Some(270.));
                }
                return;
            }
            SoundEvent::PolePush => {
                // The pair plant a few milliseconds apart. Move between
                // hands and use a different take for the quieter one.
                let side = if self.rng.unit() < 0.5 {
                    c.side_pan
                } else {
                    -c.side_pan
                };
                if self.play(Kind::Pole, c.pole * 0.84, side, None) {
                    let lag = 0.012 + self.rng.unit() * 0.023;
                    self.after(lag, Kind::Pole, c.pole * 0.64, -side, Some(4700.));
                }
                return;
            }
            SoundEvent::Takeoff => (Kind::Edge, c.edge * 0.7, 0.),
            SoundEvent::EdgeChange { right, load } => {
                (Kind::Edge, c.edge * strength(load, c.load_n), side(right))
            }
            SoundEvent::BindingRelease { ski } => (Kind::Release, c.release, side(ski != 0)),
            SoundEvent::Crash { energy } => {
                // Only the edge of the map hits this hard. Under the fall goes
                // a boom: the heaviest thuds together, with the top cut off.
                if energy >= 50_000. {
                    for (kind, gain, hz) in [
                        (Kind::Rock, 1., 260.),
                        (Kind::Tree, 1., 420.),
                        (Kind::Body, 1., 900.),
                    ] {
                        self.play(kind, gain, 0., Some(hz));
                    }
                }
                (Kind::Fall, c.crash * strength(energy, c.energy).sqrt(), 0.)
            }
            SoundEvent::BodyImpact {
                speed,
                softness,
                pan,
            } => {
                let gain = c.body * strength(speed, c.impact_speed);
                self.play(
                    Kind::Body,
                    gain,
                    pan,
                    Some(
                        c.body_low_hz
                            + (c.body_high_hz - c.body_low_hz)
                                * (1. - clamp_finite(softness, 0., 1.)),
                    ),
                );
                return;
            }
            SoundEvent::ObstacleHit { speed, rock, pan } => {
                let (kind, gain) = if rock {
                    (Kind::Rock, c.rock)
                } else {
                    (Kind::Tree, c.tree)
                };
                (kind, gain * strength(speed, c.impact_speed), pan)
            }
            SoundEvent::BranchBrush { intensity, pan } => {
                let level = clamp_finite(intensity, 0.05, 1.0);
                // Crisp twig snap + soft snow-shed puff from the brushed pine bough.
                self.play(
                    Kind::Tree,
                    c.tree * 0.42 * level,
                    pan,
                    Some(2200. + 2400. * level),
                );
                self.echo(
                    Kind::Deep,
                    c.landing * 0.28 * level,
                    pan,
                    Some(900. + 700. * level),
                );
                return;
            }
            SoundEvent::CrustBreak { .. } | SoundEvent::Rail { .. } | SoundEvent::Ui(_) => return,
        };
        self.play(kind, level, pan, None);
    }

    pub fn next(&mut self) -> (f32, f32) {
        self.clock += 1;
        let mut sum = (0., 0.);
        let step = f64::from(DEFAULT_SAMPLE_RATE / self.sr);
        for slot in &mut self.slots {
            let Some(shot) = slot else { continue };
            if shot.wait > 0 {
                shot.wait -= 1;
                continue;
            }
            let Some(mut x) = shot.cursor.next(step) else {
                *slot = None;
                continue;
            };
            if let Some(f) = &mut shot.filter {
                x = f.process(x);
            }
            sum.0 += x * shot.gains.0;
            sum.1 += x * shot.gains.1;
        }
        sum
    }
}

#[test]
fn consecutive_contacts_use_different_recordings() {
    use Kind::*;
    let mut bank = Bank::new(48000.);
    for kind in [
        Firm, Deep, Pole, Edge, Release, Fall, Body, Tree, Rock, Crust, Rut, Move, Select, Back,
        Drop, Clank, Clack,
    ] {
        let mut last = bank.choose(kind);
        for _ in 0..100 {
            let next = bank.choose(kind);
            assert!(last != next, "repeat in {kind:?}");
            last = next;
        }
    }
}

#[test]
fn no_knock_repeats_fast_enough_to_become_a_tone() {
    use Kind::*;
    for kind in [
        Firm, Deep, Pole, Edge, Release, Fall, Body, Tree, Rock, Crust, Rut, Move, Select, Back,
        Drop, Clank, Clack,
    ] {
        let mut bank = Bank::new(48000.);
        let mut played = 0;
        for _ in 0..1000 {
            played += usize::from(bank.play(kind, 0.5, 0.2, None));
            for _ in 0..48 {
                bank.next();
            }
        }
        assert!((10..=15).contains(&played), "{kind:?}: {played} a second");
        // A real blow in the middle of a scrape still sounds, and so does the
        // other ski.
        assert!(!bank.play(kind, 0.5, 0.2, None));
        assert!(bank.play(kind, 1., 0.2, None));
        assert!(bank.play(kind, 0.5, -0.2, None));
    }
}
