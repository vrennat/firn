//! The two skis have independent contact, surface blends and stereo positions.
use super::config::AudioConfig;
use super::dsp::{OnePoleLp, Smoother, TakeRng, pan_gains};
use super::params::SkiSoundState;
use super::playback::{Bed, clip};
use firn_sim::snow::SurfaceKind;

pub(super) struct Ski {
    glide: [Bed; 4],
    carve: Bed,
    skid: Bed,
    push: Bed,
    rail: [Bed; 3],
    rail_filter: OnePoleLp,
    filters: [OnePoleLp; 2],
    scrape_filter: OnePoleLp,
    powder_filter: OnePoleLp,
    pan: [Smoother; 2],
    balance: (f32, f32),
    rng: TakeRng,
    chatter: Smoother,
    gap: f32,
    remaining: usize,
    next_break: Option<f64>,
    sr: f32,
}

impl Ski {
    pub fn new(sr: f32, c: &AudioConfig, seed: u64) -> Self {
        let smooth = c.param_smooth_ms * 0.001;
        let bed = |clip, id| Bed::new(clip, seed + id, sr, c.grain_ms, smooth);
        Self {
            glide: [
                bed(clip!("groomed"), 1),
                bed(clip!("hard"), 2),
                bed(clip!("soft"), 3),
                bed(clip!("wet"), 4),
            ],
            carve: bed(clip!("carve"), 5),
            skid: bed(clip!("skid"), 6),
            push: bed(clip!("push"), 7),
            rail: [
                bed(clip!("steel"), 8),
                bed(clip!("plastic"), 9),
                bed(clip!("wood"), 10),
            ],
            rail_filter: OnePoleLp::default(),
            filters: [OnePoleLp::default(); 2],
            scrape_filter: OnePoleLp::default(),
            powder_filter: OnePoleLp::default(),
            pan: [Smoother::new(0., smooth, sr); 2],
            balance: (0., 0.),
            rng: TakeRng::new(seed, 8),
            chatter: Smoother::new(1., c.edge.chatter_ms * 0.00015, sr),
            gap: 1.,
            remaining: 0,
            next_break: None,
            sr,
        }
    }

    pub fn update(&mut self, s: &SkiSoundState, c: &AudioConfig) {
        let g = &c.glide;
        let e = &c.edge;
        let p = &c.powder;
        self.powder_filter.set_cutoff(p.cutoff_hz, self.sr);
        let speed = (s.speed / g.full_speed).min(1.);
        let load = if s.attached {
            (s.load / g.full_load).min(1.)
        } else {
            0.
        };
        let mut contact = (speed * load).sqrt();
        // On a rail the snow is silent.
        let r = &c.rail;
        let pace = (s.speed / r.full_speed).min(1.);
        let push = (s.load / r.full_load).min(1.);
        for (i, bed) in self.rail.iter_mut().enumerate() {
            let on = s.rail.is_some_and(|m| m as usize == i);
            bed.set(if on {
                r.slide[i] * (pace * push).sqrt()
            } else {
                0.
            });
        }
        self.rail_filter
            .set_cutoff(r.low_hz + (r.high_hz - r.low_hz) * pace, self.sr);
        if s.rail.is_some() {
            contact = 0.;
        }
        let depth = (s.sinkage / p.full_sink).min(1.);
        let clear = 1. - p.muffle * depth;
        let base = contact * clear;
        let surface = match s.surface {
            SurfaceKind::Groomed => 0,
            SurfaceKind::Ice | SurfaceKind::Rock | SurfaceKind::WindPack | SurfaceKind::Crust => 1,
            SurfaceKind::Powder | SurfaceKind::Hoar => 2,
            SurfaceKind::Wet => 3,
        };
        for (i, bed) in self.glide.iter_mut().enumerate() {
            bed.set(if i == surface { base * g.base_gain } else { 0. });
        }

        let warning =
            ((s.grip_used - e.warning) / (1. - e.warning).max(f32::EPSILON)).clamp(0., 1.);
        let slip = (s.slip_speed / e.slip_ms).min(1.);
        let wash = slip.max(warning * e.warning_gain);
        let bite = (s.side_force / e.force_n).min(1.);
        self.carve.set(base * e.carve_gain * bite * (1. - wash));
        self.skid
            .set(base * e.scrape_gain * wash * s.hardness.sqrt());
        let spray = (s.spray_rate / p.spray_rate).min(1.);
        self.push.set(
            contact
                * (depth * (p.rush_gain + p.spray_gain * spray)
                    + wash * (1. - s.hardness) * e.push_gain),
        );

        // Keep the slow chatter of slipping ice without opening up the grit
        // as far as the glide hiss at speed. Buried edges fade into the wash.
        let scrape = e.scrape_hz + (p.cutoff_hz - e.scrape_hz) * depth;
        self.scrape_filter.set_cutoff(scrape, self.sr);
        let cutoff = g.low_hz + (g.high_hz - g.low_hz) * speed * speed * clear;
        for filter in &mut self.filters {
            filter.set_cutoff(cutoff, self.sr);
        }
        self.balance = pan_gains(s.pan);
    }

    /// Sparse, randomly spaced surface fractures between large crust events.
    pub fn fracture(&mut self, s: &SkiSoundState, distance: f64, c: &AudioConfig) -> bool {
        if s.surface != SurfaceKind::Crust || !s.attached || s.load == 0. || s.speed == 0. {
            self.next_break = None;
            return false;
        }
        if self.next_break.is_some_and(|at| distance < at) {
            return false;
        }
        let fired = self.next_break.is_some();
        let spacing = c.impacts.crust_spacing_m * (0.5 + self.rng.unit());
        self.next_break = Some(distance + f64::from(spacing.max(0.1)));
        fired
    }

    pub fn next(&mut self, c: &AudioConfig) -> (f32, f32) {
        // Aperiodic loss of contact on hard snow. Never clocked by distance.
        if self.remaining == 0 {
            self.gap = if self.rng.unit() < 0.5 {
                1. - c.edge.chatter_depth
            } else {
                1. + c.edge.chatter_depth
            };
            self.remaining =
                (self.sr * c.edge.chatter_ms * 0.001 * (0.5 + self.rng.unit())) as usize;
        }
        self.remaining = self.remaining.saturating_sub(1);
        let glide: f32 = self.glide.iter_mut().map(Bed::next).sum();
        // Keep the slice clearer than the base hiss, even as a turn slows.
        let scrape = self.scrape_filter.process(self.skid.next()) * self.chatter.step(self.gap);
        let base = self.filters[0].process(glide + scrape);
        let x = self.filters[1].process(base + self.carve.next())
            + self.powder_filter.process(self.push.next())
            + self
                .rail_filter
                .process(self.rail.iter_mut().map(Bed::next).sum());
        (
            x * self.pan[0].step(self.balance.0),
            x * self.pan[1].step(self.balance.1),
        )
    }
}

pub(super) struct Wind {
    gusts: [Bed; 2],
    balance: [(f32, f32); 2],
    pan: [[Smoother; 2]; 2],
}

impl Wind {
    pub fn new(sr: f32, c: &AudioConfig) -> Self {
        let smooth = c.param_smooth_ms * 0.001;
        Self {
            gusts: [101, 102].map(|seed| Bed::new(clip!("wind"), seed, sr, c.grain_ms, smooth)),
            balance: [(0., 0.); 2],
            pan: [[Smoother::new(0., smooth, sr); 2]; 2],
        }
    }

    pub fn update(&mut self, airspeed: f32, azimuth: f32, c: &AudioConfig) {
        let w = &c.wind;
        let speed =
            ((airspeed - w.onset) / (w.full_speed - w.onset).max(f32::EPSILON)).clamp(0., 1.);
        for (i, offset) in [-w.width, w.width].into_iter().enumerate() {
            self.gusts[i].set(w.gain * speed * std::f32::consts::FRAC_1_SQRT_2);
            self.balance[i] = pan_gains(azimuth.sin() * w.pan + offset);
        }
    }

    pub fn next(&mut self) -> (f32, f32) {
        let mut sum = (0., 0.);
        for i in 0..2 {
            let x = self.gusts[i].next();
            sum.0 += x * self.pan[i][0].step(self.balance[i].0);
            sum.1 += x * self.pan[i][1].step(self.balance[i].1);
        }
        sum
    }
}
