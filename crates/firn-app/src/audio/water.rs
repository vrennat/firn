//! Falling into a lake, made from what happens there. The body slaps the
//! surface part by part and ploughs on until the water has stopped it. The hole
//! behind it closes with a thump and leaves a cloud of bubbles, which rise and
//! thin out. What was thrown up comes down drop by drop. The head is below the
//! surface for a moment, and on the shore the clothes drip.
use super::dsp::{OnePoleLp, Smoother, TakeRng, pan_gains};
use bubbles::Bubbles;
use std::f32::consts::TAU;

mod bubbles;

/// How long the head is below the surface, s.
const UNDER: [f32; 2] = [0.45, 1.25];
/// What is left of the world down there, Hz.
const DULL: f32 = 600.;
/// How much of that is heard instead of the open air.
const CLOSED: f32 = 0.88;
/// Dripping after the skier is back on the shore, s.
const DRIPPING: f32 = 5.;
/// Of all of it, next to the skis and the wind.
const LEVEL: f32 = 0.64;
const GRAVITY: f32 = 9.81;
/// Nothing of a splash is left after this, s.
const OVER: f32 = 4.;
/// Parts of a body that hit the surface one after the other.
const PARTS: usize = 5;

#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Dry,
    /// Seconds since the splash.
    Wet(f32),
    /// Seconds on the shore.
    Shore(f32),
}

/// One way into the water. All of it follows from the speed along the surface
/// and down into it, the depth and how flat the body lies.
#[derive(Clone, Copy, Default)]
struct Entry {
    along: f32,
    /// 0 for somebody who slips in, towards 1 for a fast fall.
    hard: f32,
    /// How deep a hole the body leaves in the water.
    deep: f32,
    /// When each part of the body hits, s, and how hard.
    hits: [(f32, f32); PARTS],
    /// When the hole behind the body closes, s, and the pitch of its air, Hz.
    close: f32,
    thump: f32,
    /// When the last of the thrown water is back, s, and how many drops it is.
    back: f32,
    drops: f32,
}

impl Entry {
    fn new([along, down]: [f32; 2], depth: f32, flat: f32, rng: &mut TakeRng) -> Self {
        let speed = along.hypot(down);
        let steep = down / speed.max(0.1);
        let hard = speed * speed / (speed * speed + 120.);
        // Somebody who goes in on their feet or head first shows the water less
        // of the body. Most falls are in between.
        let broad = (1.7 * flat).min(1.);
        let slap = hard * (0.12 + 0.88 * broad * broad);
        // Arms, legs and skis follow within a body's length.
        let apart = (0.5 / speed.max(1.)).clamp(0.012, 0.12);
        let mut at = 0.;
        let hits = std::array::from_fn(|i| {
            let hit = (at, slap * if i == 0 { 1. } else { 0.25 + 0.4 * rng.unit() });
            at += apart * (0.5 + rng.unit());
            hit
        });
        // The deeper the hole, the later it closes and the more air it holds.
        // There is none in the shallows, and a flat body does not go deep.
        let room = depth / (depth + 0.5);
        let deep = hard * (0.45 + 0.55 * steep * (1. - 0.6 * broad)) * room;
        // Water leaves the edge of the hole at a share of the speed.
        let up = 0.8 + 0.32 * along.min(30.) * (0.4 + 0.6 * hard) + 0.25 * down.min(30.);
        Self {
            along,
            hard,
            deep,
            hits,
            close: 0.07 + 0.10 * deep,
            thump: 3.26 / (0.030 + 0.045 * deep),
            back: 0.5 + 2. * up / GRAVITY,
            drops: 30. + 900. * (0.5 * hard + slap),
        }
    }
}

pub(super) struct Water {
    stage: Stage,
    entry: Entry,
    pan: (f32, f32),
    bubbles: Bubbles,
    /// Part of the body that comes next, drops and bubbles that are due.
    part: usize,
    due: [f32; 2],
    /// What is left of the last slaps and drops, sharp and full.
    sharp: f32,
    full: f32,
    fine: f32,
    thump: f32,
    rng: TakeRng,
    low: OnePoleLp,
    floor: OnePoleLp,
    smack: OnePoleLp,
    middle: OnePoleLp,
    air: OnePoleLp,
    rush: OnePoleLp,
    boil: OnePoleLp,
    /// The churning comes in lumps.
    lump: f32,
    dull: [[OnePoleLp; 2]; 2],
    below: Smoother,
    /// Seconds since the splash for the filter. It takes whole blocks after
    /// the voices have moved on, so it keeps its own time.
    dive: Option<f32>,
    sr: f32,
    dt: f32,
}

impl Water {
    pub fn new(sr: f32) -> Self {
        let low = |hz| OnePoleLp::new(hz, sr);
        Self {
            stage: Stage::Dry,
            entry: Entry::default(),
            pan: (0., 0.),
            bubbles: Bubbles::new(sr),
            part: 0,
            due: [0.; 2],
            sharp: 0.,
            full: 0.,
            fine: 0.,
            thump: 0.,
            rng: TakeRng::new(83, 41),
            low: low(130.),
            floor: low(260.),
            smack: low(1_800.),
            middle: low(1_100.),
            air: low(9_000.),
            rush: low(1_000.),
            boil: low(1_000.),
            lump: 0.,
            dull: [[low(DULL); 2]; 2],
            below: Smoother::new(0., 0.07, sr),
            dive: None,
            sr,
            dt: 1. / sr,
        }
    }

    /// Speed over the surface and down into it, m/s.
    /// The depth, m, and how flat the body lies, 0 to 1.
    pub fn splash(&mut self, speed: [f32; 2], depth: f32, flat: f32, pan: f32) {
        self.stage = Stage::Wet(0.);
        self.dive = Some(0.);
        self.entry = Entry::new(speed, depth, flat, &mut self.rng);
        self.pan = pan_gains(pan);
        self.part = 0;
        self.due = [0.; 2];
        self.thump = 0.;
        self.bubbles.clear();
    }

    /// The skier stands somewhere else. Only a wet one drips.
    pub fn leave(&mut self) {
        self.dive = None;
        if let Stage::Wet(_) = self.stage {
            self.stage = Stage::Shore(0.);
            self.due = [0.; 2];
        }
    }

    /// How many of `rate` a second come now.
    fn count(&mut self, which: usize, rate: f32) -> bool {
        self.due[which] -= rate * self.dt;
        let now = self.due[which] <= 0.;
        if now {
            self.due[which] = -(1. - self.rng.unit()).max(1e-4).ln();
        }
        now
    }

    // Many small ones to each big one.
    fn radius(&mut self, least: f32, most: f32) -> f32 {
        let (a, b) = (least.powf(-1.5), most.powf(-1.5));
        (a + (b - a) * self.rng.unit()).powf(-1. / 1.5)
    }

    fn aside(&mut self, wide: f32) -> f32 {
        (self.rng.unit() * 2. - 1.) * wide
    }

    // It taps the surface and takes a little air down with it.
    fn drop(&mut self, level: f32) {
        let size = self.rng.unit();
        self.fine += level * (0.2 + 0.8 * size * size);
        if self.rng.unit() < 0.45 {
            let radius = self.radius(0.0007, 0.0035);
            let pan = self.aside(0.8);
            self.bubbles
                .add(radius, 1., 0.9 * level * (radius / 0.0015).min(1.6), pan);
        }
    }

    /// One frame, left and right.
    pub fn next(&mut self) -> (f32, f32) {
        let dt = self.dt;
        let mut noise = 0.;
        match self.stage {
            Stage::Dry => return (0., 0.),
            Stage::Wet(t) => {
                self.stage = Stage::Wet(t + dt);
                noise = self.wet(t);
                if t > OVER && self.bubbles.quiet() {
                    // Still wet: the drips wait for the shore.
                    return (0., 0.);
                }
            }
            Stage::Shore(t) => {
                self.stage = Stage::Shore(t + dt);
                if t < DRIPPING {
                    // Fewer and softer as the clothes run dry.
                    let dry = t / DRIPPING;
                    if self.count(0, 2. + 16. * (1. - dry) * (1. - dry)) {
                        self.drop(0.11 * (1. - 0.7 * dry));
                    }
                } else if self.bubbles.quiet() {
                    self.stage = Stage::Dry;
                }
            }
        }
        let white = self.rng.unit() * 2. - 1.;
        noise += self.fine * (self.air.process(white) - self.middle.process(white));
        self.fine *= 1. - 700. * dt;
        let (l, r) = self.bubbles.next();
        (
            LEVEL * (l + noise * self.pan.0),
            LEVEL * (r + noise * self.pan.1),
        )
    }

    fn wet(&mut self, t: f32) -> f32 {
        let dt = self.dt;
        let Entry {
            along, hard, deep, ..
        } = self.entry;
        while let Some(&(at, hit)) = self.entry.hits.get(self.part)
            && t >= at
        {
            self.sharp += hit;
            self.full += hit;
            self.part += 1;
        }
        let white = self.rng.unit() * 2. - 1.;
        let low = self.low.process(white);
        let body = self.smack.process(white) - self.floor.process(white);
        // The slap: a crack of a few thousandths of a second with a smack below it.
        let mut out = 0.95 * self.sharp * white + 1.9 * self.full * body;
        out += 3.5 * low * hard * (t / 0.006).min(1.) * (-t / 0.05).exp();
        self.sharp *= 1. - 330. * dt;
        self.full *= 1. - (80. - 30. * hard) * dt;

        // The water stops the body by its drag, and roars as long as it does.
        let speed = along / (1. + t * along / 2.6);
        let roar = (speed / 26.).powf(1.5).min(1.2) + 0.05 * (-t / 0.18).exp();
        self.rush.set_cutoff(350. + 130. * speed, self.sr);
        let rush = self.rush.process(white);
        out += 0.7 * roar * (t / 0.02).min(1.) * (rush - low);

        // Water falls back into the hole from all sides and churns with the air
        // in it. So many bubbles at once are a rush that sinks as they rise.
        // It keeps on for about a second and then settles.
        let sway = 0.13 * (-t / 1.1).exp() + 0.62 / (1. + (t / 1.05).powi(6));
        let churn = (-t / (0.26 + 0.20 * hard)).exp() + sway;
        let churn = (0.45 * hard + 0.75 * deep) * (1. - (-t / 0.09).exp()) * churn;
        self.boil
            .set_cutoff(560. + 1_100. * (-t / 0.3).exp(), self.sr);
        self.lump += (self.rng.unit() * 2. - 1. - self.lump) * 45. * dt;
        let lumpy = (1. + 14. * self.lump).clamp(0.3, 1.9);
        out += 2.9 * churn * lumpy * (self.boil.process(white) - 0.8 * low);

        // The hole closes on its air, which rings like one big bubble.
        let since = t - self.entry.close;
        if since > 0. {
            let long = 0.07 + 0.09 * deep;
            self.thump = (self.thump + self.entry.thump * (1. + 0.9 * since) * dt).fract();
            let shape = (since / 0.007).min(1.) * (-since / long).exp();
            let tone = (TAU * self.thump).sin() + 0.35 * (2. * TAU * self.thump).sin();
            out += deep * shape * (0.75 * tone + 2.6 * low + 0.3 * body);

            // Its air breaks up. Big bubbles are at the surface first, so the
            // cloud gets finer and thinner.
            let air = 0.12 + 0.88 * deep;
            let left = (-since / (0.40 + 0.50 * deep)).exp() + 0.06 * (-since / 1.6).exp();
            if t < OVER && self.count(1, 6. + 420. * air * left) {
                let most = 0.0035 + 0.0125 * left * (0.4 + 0.6 * air);
                let radius = self.radius(0.0011, most);
                let (near, pan) = (1. - left * self.rng.unit(), self.aside(0.7));
                let level = 0.075 * (radius / 0.004).min(3.) * (0.35 + 0.65 * left);
                self.bubbles.add(radius, near, level, pan);
            }
        }

        // Each drop is down again when its flight is over. Most fly low.
        let share = t / self.entry.back;
        let mut rate = 0.;
        if share < 1. {
            rate += self.entry.drops * 2. * (1. - share) * (t / 0.08).min(1.) / self.entry.back;
        }
        // Water runs off the head as it comes up.
        let up = t - UNDER[1];
        if up > 0. {
            rate += 120. * (up / 0.04).min(1.) * (-up / 0.22).exp();
            out += 0.16 * body * (up / 0.05).min(1.) * (-up / 0.13).exp();
        }
        if rate > 0. && self.count(0, rate) {
            self.drop(0.10 + 0.15 * hard);
        }
        out
    }

    /// Takes the brightness out of everything while the head is below.
    pub fn muffle(&mut self, l: f32, r: f32, paused: bool) -> (f32, f32) {
        if let Some(t) = &mut self.dive
            && !paused
        {
            *t += self.dt;
        }
        let under = self.dive.is_some_and(|t| (UNDER[0]..UNDER[1]).contains(&t));
        let below = self.below.step(f32::from(under && !paused));
        if below == 0. {
            return (l, r);
        }
        let mut dull = [l, r];
        for (x, [a, b]) in dull.iter_mut().zip(&mut self.dull) {
            *x += CLOSED * below * (2.1 * b.process(a.process(*x)) - *x);
        }
        (dull[0], dull[1])
    }
}
