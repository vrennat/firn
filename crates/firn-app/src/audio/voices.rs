//! Weather, sliding contact, airborne envelope and distance-delayed hits.
use super::config::AudioConfig;
use super::dsp::{AttackRelease, OnePoleLp, pan_gains};
use super::impacts::Kind;
use super::params::SoundState;
use super::playback::{Bed, clip};

pub const CONTROL_BLOCK: usize = 32;

pub(super) struct Mountain {
    lift: super::lift::Machinery,
    air: [Bed; 2],
    trees: [Bed; 2],
    rush: [Bed; 2],
    slide: Bed,
    scuff: Bed,
    sluff: [RollingSnow; 2],
    glide: [Bed; 2],
    scrape: [Bed; 2],
    spread: (f32, f32),
}

impl Mountain {
    pub fn new(sr: f32, c: &AudioConfig) -> Self {
        let bed = |clip, seed| Bed::new(clip, seed, sr, c.grain_ms, c.param_smooth_ms * 0.001);
        Self {
            lift: super::lift::Machinery::new(sr),
            air: [201, 202].map(|seed| bed(clip!("air"), seed)),
            trees: [203, 204].map(|seed| bed(clip!("trees"), seed)),
            rush: [207, 208].map(|seed| bed(clip!("wind"), seed)),
            slide: bed(clip!("push"), 205),
            scuff: bed(clip!("skid"), 206),
            sluff: [211, 213].map(|seed| RollingSnow::new(sr, c, seed)),
            glide: [215, 216].map(|seed| bed(clip!("groomed"), seed)),
            scrape: [217, 218].map(|seed| bed(clip!("skid"), seed)),
            spread: (0., 0.),
        }
    }

    pub fn update(&mut self, s: &SoundState, c: &AudioConfig) {
        let env = s.ambience;
        self.lift.update(&s.listener);
        let a = &c.ambience;
        self.spread = pan_gains(a.width);
        let air = a.exposure * env.altitude
            + a.storm * env.murk
            + a.wind * (env.wind_speed / a.full_wind).min(1.);
        for bed in &mut self.air {
            bed.set(air);
        }
        for (bed, gust) in self.trees.iter_mut().zip(s.listener.rustle) {
            bed.set(a.foliage * env.trees_nearby + a.rustle * gust);
        }
        let speed = (s.speed / c.glide.full_speed).min(1.3);
        for (bed, close) in self.rush.iter_mut().zip(s.listener.passing) {
            bed.set(close * speed * speed * a.pass);
        }
        for (bank, level) in self.sluff.iter_mut().zip(s.listener.sluff) {
            bank.set(level, c.powder.sluff_gain);
        }
        for i in 0..2 {
            self.glide[i].set(s.listener.glide[i] * c.glide.base_gain * 0.82);
            self.scrape[i].set(s.listener.scrape[i] * c.edge.scrape_gain * 0.62);
        }
        let slide = if s.crashed {
            s.listener.body_contact * (s.speed / c.glide.full_speed).min(1.).sqrt()
        } else {
            0.
        };
        let hard = s.listener.body_hardness;
        self.slide.set(c.impacts.slide * slide * (1. - hard * 0.7));
        self.scuff.set(c.impacts.scuff * slide * hard);
    }

    pub fn next(&mut self) -> (f32, f32) {
        let l = self.air[0].next() + self.trees[0].next() + self.rush[0].next();
        let r = self.air[1].next() + self.trees[1].next() + self.rush[1].next();
        let (far, near) = self.spread;
        let [left, right] = self.lift.next();
        (l * near + r * far + left, r * near + l * far + right)
    }

    pub fn nearby_snow(&mut self) -> [[f32; 3]; 2] {
        // Loose snow has its own position. Keep the original summation
        // order in stereo and only turn the other two voices with a skier.
        [0, 1].map(|i| {
            [
                self.sluff[i].next(),
                self.glide[i].next(),
                self.scrape[i].next(),
            ]
        })
    }

    pub fn slide(&mut self) -> f32 {
        (self.slide.next() + self.scuff.next()) * std::f32::consts::FRAC_1_SQRT_2
    }
}

/// Low rolling clumps and a faster, brighter hiss from powder breaking
/// above them. The hiss drops off faster than the rumble as the head recedes.
struct RollingSnow {
    clumps: Bed,
    dust: Bed,
    low: OnePoleLp,
    high: OnePoleLp,
}

impl RollingSnow {
    fn new(sr: f32, c: &AudioConfig, seed: u64) -> Self {
        Self {
            clumps: Bed::new(clip!("push"), seed, sr, c.grain_ms, 0.049),
            dust: Bed::new(clip!("powder"), seed + 1, sr, c.grain_ms * 0.61, 0.024),
            low: OnePoleLp::new(510., sr),
            high: OnePoleLp::new(3250., sr),
        }
    }

    fn set(&mut self, level: f32, gain: f32) {
        self.clumps.set(gain * level);
        self.dust.set(gain * 0.56 * level * level);
    }
    fn next(&mut self) -> f32 {
        self.low.process(self.clumps.next()) + self.high.process(self.dust.next())
    }
}

/// Gate envelope that cuts ski contact within ~60 ms on takeoff and
/// smoothly restores them on landing.
pub struct AirborneGate {
    env: AttackRelease,
}

impl AirborneGate {
    pub fn new(sample_rate: f32, cut_ms: f32, recover_ms: f32) -> Self {
        // An exponential decay reaches -30 dB (~0.0316) in 3.45 * tau.
        // Setting tau = cut_ms / 4.2 guarantees >36 dB attenuation within `cut_ms`
        // and >60 dB within 100 ms.
        let cut_tau = (cut_ms * 1e-3 / 4.2).max(0.002);
        let rec_tau = (recover_ms * 1e-3 / 3.0).max(0.002);
        Self {
            env: AttackRelease::new(1.0, rec_tau, cut_tau, sample_rate),
        }
    }

    #[inline]
    pub fn step(&mut self, airborne: bool) -> f32 {
        // Remove the exponential tail below -60 dB so ski contact
        // reaches digital silence instead of leaking through a long jump.
        let gain = self.env.step(if airborne { 0.0 } else { 1.0 });
        ((gain - 0.001) / 0.999).max(0.)
    }
}

// ============================================================================
// TailEchoQueue (distance-delayed ski-tail texture echoes ~1.0 m behind shovel)
// ============================================================================

const MAX_TAIL_ECHOES: usize = 24;

#[derive(Clone, Copy, Debug)]
pub struct PendingTailEcho {
    pub active: bool,
    pub(super) kind: Kind,
    pub ski: u8,
    pub trigger_dist_m: f64,
    pub age_s: f32,
    pub amp: f32,
    pub pan: f32,
}

impl Default for PendingTailEcho {
    fn default() -> Self {
        Self {
            active: false,
            kind: Kind::Rut,
            ski: 0,
            trigger_dist_m: 0.0,
            age_s: 0.0,
            amp: 0.0,
            pan: 0.0,
        }
    }
}

/// Fixed-capacity spatial delay queue that fires quieter, darker tail echoes
/// when a ski has travelled `offset_m` (~1.0 m) past a shovel texture event.
pub struct TailEchoQueue {
    slots: [PendingTailEcho; MAX_TAIL_ECHOES],
    cursor: usize,
}

impl Default for TailEchoQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl TailEchoQueue {
    pub const fn new() -> Self {
        Self {
            slots: [PendingTailEcho {
                active: false,
                kind: Kind::Rut,
                ski: 0,
                trigger_dist_m: 0.0,
                age_s: 0.0,
                amp: 0.0,
                pan: 0.0,
            }; MAX_TAIL_ECHOES],
            cursor: 0,
        }
    }

    pub(super) fn schedule(
        &mut self,
        kind: Kind,
        ski: u8,
        current_dist_m: f64,
        offset_m: f32,
        amp: f32,
        pan: f32,
    ) {
        if offset_m <= 0.01 || amp <= 1.0e-4 {
            return;
        }
        let idx = self
            .slots
            .iter()
            .position(|s| !s.active)
            .unwrap_or_else(|| {
                let c = self.cursor;
                self.cursor = (self.cursor + 1) % MAX_TAIL_ECHOES;
                c
            });
        self.slots[idx] = PendingTailEcho {
            active: true,
            kind,
            ski: ski.min(1),
            trigger_dist_m: current_dist_m + f64::from(offset_m),
            age_s: 0.0,
            amp,
            pan,
        };
    }

    /// Advances ages, expires stale echoes, and invokes `on_ready` for every
    /// tail echo whose ski has covered its scheduled distance while on snow.
    pub fn poll(
        &mut self,
        ski_dist_m: [f64; 2],
        ski_loads: [f32; 2],
        airborne: bool,
        dt_s: f32,
        max_age_s: f32,
        mut on_ready: impl FnMut(PendingTailEcho),
    ) {
        let max_age = max_age_s.max(0.2);
        for slot in &mut self.slots {
            if !slot.active {
                continue;
            }
            slot.age_s += dt_s;
            if slot.age_s > max_age {
                slot.active = false;
                continue;
            }
            let idx = usize::from(slot.ski.min(1));
            if !airborne && ski_loads[idx] > 5.0 && ski_dist_m[idx] >= slot.trigger_dist_m {
                let ready = *slot;
                slot.active = false;
                on_ready(ready);
            }
        }
    }
}
