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
    start: f32,
    attack: f32,
    fade: f32,
}

impl Shot {
    /// Cue just ahead of the transient. The three offsets for each sound
    /// are measured in its source WAVs, in take order. Both ramps follow
    /// the recording, so a slower knock also takes longer to die away.
    fn cut(&mut self, start_ms: f32, fade_ms: f32, rate: f32) {
        let frames = DEFAULT_SAMPLE_RATE * 0.001;
        self.start = start_ms * frames;
        self.cursor.pos = f64::from(self.start);
        self.fade = 1. / (fade_ms * frames);
        self.step *= f64::from(rate);
    }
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

    fn choose(&mut self, kind: Kind) -> (Clip, usize) {
        let last = &mut self.last[kind as usize];
        let draw = self.rng.next_u32() as usize;
        *last = if *last == 3 {
            draw % 3
        } else {
            (*last + 1 + draw % 2) % 3
        };
        (kind.clips()[*last], *last)
    }

    /// Plays a knock and says whether it did: see `REPEAT_S`.
    pub fn play(&mut self, kind: Kind, gain: f32, pan: f32, cutoff: Option<f32>) -> bool {
        self.strike(kind, gain, pan, cutoff).is_some()
    }

    fn strike(
        &mut self,
        kind: Kind,
        gain: f32,
        pan: f32,
        cutoff: Option<f32>,
    ) -> Option<(&mut Shot, usize)> {
        if !self.admit(kind, gain, pan) {
            return None;
        }
        self.after(0., kind, gain, pan, cutoff)
    }

    /// Apply the repeat limit once to the entire hit, before splitting
    /// its energy between the different recordings.
    fn admit(&mut self, kind: Kind, gain: f32, pan: f32) -> bool {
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
        true
    }

    /// Plays without the limit on repeats. For sounds that follow one that
    /// has passed it.
    pub fn echo(&mut self, kind: Kind, gain: f32, pan: f32, cutoff: Option<f32>) {
        self.after(0., kind, gain, pan, cutoff);
    }

    fn after(
        &mut self,
        seconds: f32,
        kind: Kind,
        gain: f32,
        pan: f32,
        cutoff: Option<f32>,
    ) -> Option<(&mut Shot, usize)> {
        // Under overload prefer dropping a hit to cutting an audible transient.
        if gain <= 0. || !gain.is_finite() {
            return None;
        }
        let i = self.slots.iter().position(Option::is_none)?;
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
        let (clip, take) = self.choose(kind);
        let shot = self.slots[i].insert(Shot {
            bass: (cut > 0.).then(|| OnePoleLp::new(cut, self.sr)),
            step: f64::from(rate * DEFAULT_SAMPLE_RATE / self.sr),
            start: 0.,
            attack: 1. / (ms * 0.001 * DEFAULT_SAMPLE_RATE).max(1.),
            fade: 0.,
            wait: (self.sr * seconds) as usize,
            cursor: Cursor { clip, pos: 0. },
            gains: (l * gain, r * gain),
            filter: cutoff.map(|hz| OnePoleLp::new(hz, self.sr)),
        });
        Some((shot, take))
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

    fn obstacle(&mut self, rock: bool, force: f32, pan: f32, close: f32, c: &ImpactsConfig) {
        // A tip glancing off a trunk gets the dry tick alone. A square
        // hit excites the wood below it. Stone stops much more abruptly.
        let (kind, gain, lead) = if rock {
            (Kind::Rock, c.rock, [21., 4., 9.])
        } else {
            (Kind::Tree, c.tree, [14., 24., 22.])
        };
        let hit = gain * force;
        if !self.admit(kind, hit, pan) {
            return;
        }
        let weight = ((force - 0.25) / 0.75).max(0.);
        let bright = 5300. + 6400. * close;
        let body = hit * weight * (0.62 + 0.14 * close);
        if let Some((shot, take)) = self.after(0., kind, body, pan, Some(bright)) {
            let (decay, rate) = if rock { (145., 0.96) } else { (330., 0.82) };
            shot.cut(lead[take], 55. + decay * weight, rate);
        }
        // The short fracture takes contain both twig and ice attacks.
        let tick = hit * (0.74 - 0.30 * weight);
        let hz = if rock { bright } else { bright * 0.65 };
        if let Some((shot, take)) = self.after(0., Kind::Crust, tick, pan, Some(hz)) {
            shot.cut([8., 5., 10.][take], 42., if rock { 1.18 } else { 0.92 });
        }
        if !rock && let Some((knock, _)) = self.after(0., Kind::Rut, body * 0.56, pan, Some(740.)) {
            // The rut recording is a short wood knock. Keep its low end.
            knock.bass = None;
            knock.cut(0., 76., 0.76);
        }
    }

    // Rock stops the limb sharply. Keep the dull blow through the
    // clothing under a much shorter knock from the exposed stone.
    fn rock_fall(&mut self, force: f32, pan: f32, close: f32, c: &ImpactsConfig) {
        // Compare input strength before compressing the playback gain.
        // A heavier blow can follow a glancing contact within 70 ms.
        if !self.admit(Kind::Rock, c.rock * force, pan) {
            return;
        }
        let weight = force.sqrt() * (0.8 + 0.2 * force);
        let Some((hit, take)) = self.after(
            0.,
            Kind::Rock,
            c.rock * weight,
            pan,
            Some(3900. + 4600. * close),
        ) else {
            return;
        };
        hit.cut([21., 4., 9.][take], 60. + 75. * force, 0.96);
        let centre = pan * (1. - 0.5 * close);
        let body = c.body * weight;
        if let Some((jacket, take)) = self.after(0., Kind::Body, body, centre, Some(1600.)) {
            jacket.cut([20., 23., 11.][take], 185., 0.90);
        }
        if let Some((thud, _)) = self.after(0., Kind::Clack, body * 0.85, centre, Some(460.)) {
            thud.cut(0., 66., 0.80);
        }
    }

    fn tumble(&mut self, force: f32, soft: f32, pan: f32, close: f32, c: &ImpactsConfig) {
        let hit = c.body * force;
        let hard = 1. - soft;
        let hz = c.body_low_hz + (c.body_high_hz - c.body_low_hz) * hard;
        let Some((snow, take)) = self.strike(Kind::Body, hit, pan, Some(hz)) else {
            return;
        };
        // Preserve the original soft tumbles. On a hard stop the pressure
        // reaches the helmet first, more centred than the spray at the limb.
        let blow = ((force - 0.3) / 0.7).max(0.);
        if blow == 0. {
            return;
        }
        snow.cut([20., 23., 11.][take] * blow, 580. / blow, 1.);
        let punch = hit * blow * (0.62 + 0.48 * close) * (0.56 + 0.44 * hard);
        if let Some((thud, _)) = self.after(
            0.,
            Kind::Clack,
            punch,
            pan * (1. - 0.52 * close),
            Some(230. + 320. * hard),
        ) {
            thud.cut(0., 62., 0.66 + 0.12 * hard);
        }
        // Packed snow tears across the jacket. Powder throws a broader puff.
        let grain = if soft >= c.soft_threshold {
            Kind::Scatter
        } else {
            Kind::Edge
        };
        self.after(
            0.018,
            grain,
            hit * blow * 0.52,
            pan,
            Some(2400. + 5200. * hard),
        );
    }

    pub fn event(&mut self, event: SoundEvent, state: &SoundState, c: &ImpactsConfig) {
        let hardness = (state.skis[0].hardness + state.skis[1].hardness) * 0.5;
        let close = state.listener.worn;
        let strength =
            |x: f32, full: f32| clamp_finite(x / full, clamp_finite(c.minimum, 0., 1.), 1.);
        let side = |right: bool| if right { c.side_pan } else { -c.side_pan };
        match event {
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
            }
            // The ski loop already falls quiet and bites again with edge
            // pressure. A change of direction alone makes no impact.
            SoundEvent::EdgeChange { .. } => {}
            SoundEvent::Takeoff => {
                let speed = (state.speed / 22.).min(1.);
                self.play(
                    Kind::Edge,
                    c.edge * speed * 0.34,
                    0.,
                    Some(2050. + 1800. * hardness),
                );
            }
            SoundEvent::BindingRelease { ski } => {
                let pan = side(ski != 0);
                // The spring lets go, then the heel piece hits its stop.
                let hz = 5200. + 6800. * close;
                if let Some((spring, take)) =
                    self.strike(Kind::Release, c.release * 0.78, pan, Some(hz))
                {
                    spring.cut([91., 8., 4.][take], 230., 1.);
                    self.after(0.018, Kind::Clack, c.release * 0.33, pan, Some(3800.));
                }
            }
            // The boot closes under the skier, closer and quieter than a ski flying off.
            SoundEvent::BindingLatch { ski } => {
                self.play(Kind::Latch, 0.82 * c.release, 0.6 * side(ski != 0), None);
            }
            SoundEvent::Crash { energy } => {
                // The fall can start before actual contact. Shorten the
                // longer rolls at speed to leave space for individual blows.
                let force = strength(energy, c.energy);
                let hit = c.crash * force.sqrt();
                if let Some((fall, take)) =
                    self.strike(Kind::Fall, hit, 0., Some(1350. + 4900. * hardness))
                {
                    let roll = ((force - 0.2) / 0.8).max(0.);
                    if roll > 0. {
                        fall.cut([33., 34., 17.][take] * roll, 480. / roll, 1.);
                    }
                    self.after(
                        0.068,
                        Kind::Scatter,
                        hit * (1. - hardness),
                        -0.26,
                        Some(5200.),
                    );
                }
            }
            SoundEvent::BodyOnRock { speed, pan } => {
                self.rock_fall(strength(speed, c.impact_speed), pan, close, c);
            }
            SoundEvent::BodyImpact {
                speed,
                softness,
                pan,
            } => {
                self.tumble(
                    strength(speed, c.impact_speed),
                    clamp_finite(softness, 0., 1.),
                    pan,
                    close,
                    c,
                );
            }
            SoundEvent::ObstacleHit { speed, rock, pan } => {
                self.obstacle(rock, strength(speed, c.impact_speed), pan, close, c);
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
            }
            SoundEvent::CrustBreak { .. }
            | SoundEvent::TrackCatch { .. }
            | SoundEvent::Rail { .. }
            | SoundEvent::Splash { .. }
            | SoundEvent::Ashore
            | SoundEvent::Ui(_) => {}
        }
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
            let age = shot.cursor.pos as f32 - shot.start;
            let tail = 1. - age * shot.fade;
            if tail <= 0. {
                *slot = None;
                continue;
            }
            x *= (age * shot.attack).min(1.) * tail;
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
