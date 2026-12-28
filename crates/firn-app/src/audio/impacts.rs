//! Bounded one-shot playback. Each family remembers its last actual take.
use super::config::{ImpactsConfig, RailConfig, UiConfig};
use super::dsp::{OnePoleLp, TakeRng, pan_gains};
use super::params::{SoundEvent, SoundState, UiSound, clamp_finite};
use super::playback::{Clip, Cursor, clip};
use super::synth::DEFAULT_SAMPLE_RATE;
use firn_sim::grind::Matter;

#[derive(Clone, Copy, Debug)]
pub(super) enum Kind {
    Firm,
    Deep,
    Plant,
    Shell,
    Scatter,
    Edge,
    Release,
    Latch,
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
    Wand,
    Flag,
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
            Self::Plant => takes!("plant"),
            Self::Shell => takes!("shell"),
            Self::Scatter => takes!("scatter"),
            Self::Edge => takes!("edge"),
            Self::Release => takes!("release"),
            Self::Latch => takes!("latch"),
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
            Self::Wand => takes!("wand"),
            Self::Flag => takes!("flag"),
        }
    }
}

#[derive(Clone, Copy)]
struct Shot {
    cursor: Cursor,
    wait: usize,
    gains: (f32, f32),
    filter: Option<OnePoleLp>,
    bass: Option<OnePoleLp>,
    step: f64,
    attack: f32,
}

const KINDS: usize = Kind::Flag as usize + 1;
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
        // The close recordings contain boot and mic thumps. Keep the weight
        // of the torso, leave a little body in the baskets and keep UI takes dry.
        let (cut, ms, rate) = match kind {
            Kind::Plant => (100., 12., 0.96),
            Kind::Shell => (0., 8., 0.96),
            Kind::Scatter => (0., 5., 0.91),
            Kind::Edge => (410., 35., 0.86),
            Kind::Deep => (148., 18., 0.94),
            Kind::Body | Kind::Fall => (95., 16., 0.98),
            Kind::Firm | Kind::Rut => (150., 2., 1.),
            Kind::Move | Kind::Select | Kind::Back | Kind::Drop => (0., 0., 1.),
            _ => (0., 1., 1.),
        };
        let rate = if ms > 0. {
            rate * (0.935 + self.rng.unit() * 0.13)
        } else {
            rate
        };
        self.slots[i] = Some(Shot {
            bass: (cut > 0.).then(|| OnePoleLp::new(cut, self.sr)),
            step: f64::from(rate * DEFAULT_SAMPLE_RATE / self.sr),
            attack: 1. / (ms * 0.001 * DEFAULT_SAMPLE_RATE).max(1.),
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

    pub fn event(&mut self, event: SoundEvent, state: &SoundState, c: &ImpactsConfig) {
        let hardness = (state.skis[0].hardness + state.skis[1].hardness) * 0.5;
        let strength =
            |x: f32, full: f32| clamp_finite(x / full, clamp_finite(c.minimum, 0., 1.), 1.);
        let side = |right: bool| if right { c.side_pan } else { -c.side_pan };
        let (kind, level, pan) = match event {
            SoundEvent::Landing { speed, softness } => {
                let hard = 1. - clamp_finite(softness, 0., 1.);
                let soft = 1. - hard;
                let kind = if soft >= c.soft_threshold {
                    Kind::Deep
                } else {
                    Kind::Firm
                };
                // A terrain transition can touch down with no closing
                // speed. Ease in instead of applying the knock minimum.
                let weight = clamp_finite(speed / c.landing_speed, 0., 1.).sqrt();
                let hit = c.landing * weight;
                if self.play(
                    kind,
                    hit * (1. - 0.34 * soft),
                    0.,
                    Some(1250. + 9900. * hard * hard),
                ) {
                    // The bases hit first, then the boots load and the
                    // torso catches up. A soft landing absorbs the crack.
                    self.after(0.014, Kind::Rut, hit * 0.23 * hard, -0.34, Some(1600.));
                    self.after(0.044, Kind::Body, hit * 0.25 * weight, 0.12, Some(530.));
                    self.after(0.009, Kind::Scatter, hit * 0.98 * soft, 0.24, Some(4900.));
                }
                return;
            }
            SoundEvent::RaceGate { speed, pan, panel } => {
                // The wand clicks against the arm first. As the gate folds
                // away the stretched panel wraps round and snaps free.
                let force = clamp_finite(speed / 18., 0., 1.);
                let hit = c.gate * force.sqrt();
                let bright = 2600. + 12200. * force;
                if self.play(Kind::Wand, hit, pan, Some(bright)) && panel {
                    let delay = 0.028 - 0.017 * force;
                    self.after(delay, Kind::Flag, hit * 0.82, pan, Some(0.62 * bright));
                }
                return;
            }
            SoundEvent::PolePush => {
                // Both baskets bear down together. The second one trails by
                // a few milliseconds. A crust lets more of the grains through.
                let side = if self.rng.unit() < 0.5 {
                    c.side_pan
                } else {
                    -c.side_pan
                };
                let force = c.pole * (0.85 + 0.25 * self.rng.unit());
                let bite = 1360. + 2170. * hardness + 450. * (state.speed / 8.).min(1.);
                if self.play(Kind::Plant, force, side, Some(bite)) {
                    let lag = 0.010 + self.rng.unit() * 0.018;
                    self.after(lag, Kind::Plant, force * 0.56, -side, Some(bite * 0.74));
                }
                return;
            }
            // The ski loop already falls quiet and bites again with edge
            // pressure. A change of direction alone makes no impact.
            SoundEvent::EdgeChange { .. } => return,
            SoundEvent::Takeoff => {
                let speed = (state.speed / 22.).min(1.);
                self.play(
                    Kind::Edge,
                    c.edge * speed * 0.34,
                    0.,
                    Some(2050. + 1800. * hardness),
                );
                return;
            }
            SoundEvent::BindingRelease { ski } => (Kind::Release, c.release, side(ski != 0)),
            // The boot closes under the skier, closer and quieter than a ski flying off.
            SoundEvent::BindingLatch { ski } => {
                (Kind::Latch, 0.82 * c.release, 0.6 * side(ski != 0))
            }
            SoundEvent::Crash { energy } => {
                // The obstacle and binding have their own attacks. Let the
                // snow absorb the body instead of stacking three more hits.
                let hit = c.crash * strength(energy, c.energy).sqrt();
                if self.play(Kind::Fall, hit, 0., Some(1350. + 4900. * hardness)) {
                    self.after(
                        0.068,
                        Kind::Scatter,
                        hit * (1. - hardness),
                        -0.26,
                        Some(5200.),
                    );
                }
                return;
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
            SoundEvent::CrustBreak { .. }
            | SoundEvent::TrackCatch { .. }
            | SoundEvent::Rail { .. }
            | SoundEvent::Finish
            | SoundEvent::Ui(_) => return,
        };
        self.play(kind, level, pan, None);
    }

    pub fn next(&mut self) -> (f32, f32) {
        self.clock += 1;
        let mut sum = (0., 0.);
        for slot in &mut self.slots {
            let Some(shot) = slot else { continue };
            if shot.wait > 0 {
                shot.wait -= 1;
                continue;
            }
            let Some(mut x) = shot.cursor.next(shot.step) else {
                *slot = None;
                continue;
            };
            if let Some(f) = &mut shot.filter {
                x = f.process(x);
            }
            if let Some(bass) = &mut shot.bass {
                x -= bass.process(x);
            }
            x *= (shot.cursor.pos as f32 * shot.attack).min(1.);
            sum.0 += x * shot.gains.0;
            sum.1 += x * shot.gains.1;
        }
        sum
    }
}

#[test]
fn no_knock_repeats_fast_enough_to_become_a_tone() {
    use Kind::*;
    for kind in [
        Firm, Deep, Edge, Release, Latch, Fall, Body, Tree, Rock, Crust, Rut, Move, Select, Back,
        Drop, Plant, Shell, Scatter, Clank, Clack,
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
