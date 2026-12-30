//! The two skis have independent contact, surface blends and stereo positions.
use super::config::AudioConfig;
use super::dsp::{OnePoleLp, Smoother, TakeRng, pan_gains};
use super::params::{SkiSoundState, SoundState};
use super::playback::{Bed, clip};
use firn_sim::snow::SurfaceKind;

pub(super) struct Ski {
    glide: [Bed; 4],
    carve: Bed,
    skid: Bed,
    push: Bed,
    spray: Bed,
    spray_low: OnePoleLp,
    spray_high: OnePoleLp,
    change: f32,
    change_decay: f32,
    rumble: OnePoleLp,
    rail: [Bed; 3],
    rail_filter: OnePoleLp,
    filters: [OnePoleLp; 2],
    scrape_filter: OnePoleLp,
    powder_filter: OnePoleLp,
    flex: OnePoleLp,
    weight: Smoother,
    thrum: f32,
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
            // Loose powder and its finer plume disperse more slowly than
            // the cut itself. The airborne gate still lifts both off at once.
            push: Bed::new(clip!("push"), seed + 7, sr, c.grain_ms, 0.058),
            spray: Bed::new(clip!("powder"), seed + 11, sr, c.grain_ms, 0.039),
            spray_low: OnePoleLp::new(840., sr),
            spray_high: OnePoleLp::default(),
            change: 0.,
            change_decay: (-1. / (0.095 * sr)).exp(),
            rumble: OnePoleLp::new(138., sr),
            rail: [
                bed(clip!("steel"), 8),
                bed(clip!("plastic"), 9),
                bed(clip!("wood"), 10),
            ],
            rail_filter: OnePoleLp::default(),
            filters: [OnePoleLp::default(); 2],
            scrape_filter: OnePoleLp::default(),
            powder_filter: OnePoleLp::default(),
            flex: OnePoleLp::new(215., sr),
            weight: Smoother::new(0., 0.024, sr),
            thrum: 0.,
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

    /// One plume for the new outside ski. A flurry of edge reversals
    /// sustains it, without stacking one drum-like attack per reversal.
    pub fn change_edge(&mut self, load: f32, c: &AudioConfig) {
        let strength = (load / c.impacts.load_n).clamp(0., 1.);
        self.change = self.change.max(strength * c.impacts.edge);
    }

    pub fn update(&mut self, s: &SkiSoundState, c: &AudioConfig) {
        let g = &c.glide;
        let e = &c.edge;
        let p = &c.powder;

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
        let push = if s.attached {
            (s.load / r.full_load).min(1.)
        } else {
            0.
        };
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
        let soft = 1. - s.hardness;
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
        let angle = (s.edge_angle / 0.94).min(1.);
        let smear = (s.slip_angle / 0.62).min(1.);
        self.carve
            .set(base * clear * e.carve_gain * bite * (1. - wash) * (0.94 + 0.25 * angle));
        // A loaded ski drags over stone even when it points along the fall line.
        let rock = s.surface == SurfaceKind::Rock;
        let rasp = if rock { 0.72 } else { 0. };
        self.skid
            .set(base * e.scrape_gain * wash.max(rasp) * s.hardness.sqrt());
        // As the ski flexes under pressure a little of the low, solid
        // part of the contact reaches the skier through the boots.
        self.thrum = load * s.hardness * (0.12 + 0.28 * bite + 0.13 * smear);
        let spray = (s.spray_rate / p.spray_rate).min(1.);
        // Sinkage and sideways slip often spike together in powder. They
        // describe the same snow going under the base. Keep a separate,
        // brighter spray above it driven by the actual mass leaving the ski.
        // A loaded turn displaces more snow than a straight glide at
        // the same immersion. Let the outside ski carry that swell.
        let drive = 0.77 + 0.37 * bite + 0.26 * wash;
        self.push
            .set(contact * drive * (depth * p.rush_gain).max(wash * soft * e.push_gain));
        self.powder_filter
            .set_cutoff(p.cutoff_hz * (0.47 + 0.61 * speed), self.sr);
        self.spray
            .set(contact * (self.change + p.spray_gain * soft * spray));
        self.spray_high
            .set_cutoff(1020. + 5400. * speed * (1. - 0.68 * depth), self.sr);

        // Keep the slow chatter of slipping ice without opening up the grit
        // as far as the glide hiss at speed. Buried edges fade into the wash.
        let scrape_hz = e.scrape_hz * if rock { 1.55 } else { 1. };
        let scrape = scrape_hz + (p.cutoff_hz - scrape_hz) * depth;
        let scrape = scrape * (1. + 0.24 * smear * s.hardness);
        self.scrape_filter.set_cutoff(scrape, self.sr);
        let cutoff = g.low_hz * (1. - 0.38 * depth)
            + (g.high_hz - g.low_hz) * speed * (0.31 + 0.69 * speed) * clear;
        for filter in &mut self.filters {
            filter.set_cutoff(cutoff, self.sr);
        }
        self.balance = pan_gains((s.pan * 1.22).clamp(-1., 1.));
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
        if self.change > 0. {
            self.change *= self.change_decay;
            if self.change < 1e-5 {
                self.change = 0.;
            }
        }
        let plume = self.spray_high.process(self.spray.next());
        let plume = plume - self.spray_low.process(plume);
        let snow = self.filters[1].process(base + self.carve.next())
            + self.powder_filter.process(self.push.next())
            + self.flex.process(base) * self.weight.step(self.thrum);
        let x = snow - 0.72 * self.rumble.process(snow)
            + plume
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
    flight: Smoother,
    gusts: [Bed; 2],
    rush: [OnePoleLp; 2],
    body: [OnePoleLp; 2],
    race: Smoother,
    edge: [f32; 2],
    pressure: [OnePoleLp; 2],
    low: [Bed; 2],
    sr: f32,
    balance: [(f32, f32); 2],
    pan: [[Smoother; 2]; 2],
}

impl Wind {
    pub fn new(sr: f32, c: &AudioConfig) -> Self {
        let smooth = c.param_smooth_ms * 0.001;
        let control_rate = sr / super::voices::CONTROL_BLOCK as f32;
        Self {
            flight: Smoother::new(0., 0.044, control_rate),
            gusts: [101, 102].map(|seed| Bed::new(clip!("wind"), seed, sr, c.grain_ms, smooth)),
            // Longer, independent gusts below the brighter wind layer.
            low: [103, 104].map(|seed| Bed::new(clip!("trees"), seed, sr, c.grain_ms * 1.6, 0.064)),
            pressure: [OnePoleLp::new(145., sr); 2],
            rush: [OnePoleLp::default(); 2],
            body: [OnePoleLp::new(2300., sr); 2],
            race: Smoother::new(0., smooth, control_rate),
            edge: [0.; 2],
            sr,
            balance: [(0., 0.); 2],
            pan: [[Smoother::new(0., smooth, sr); 2]; 2],
        }
    }

    pub fn update(&mut self, s: &SoundState, c: &AudioConfig) {
        let w = &c.wind;
        let air = (s.airspeed - w.onset) / (w.full_speed - w.onset).max(0.1);
        let speed = air.clamp(0., 1.25);
        // Above full gust level (40.75 m/s by default), carry acceleration
        // in the timbre of the rush. Leave the low pressure bed alone.
        let race = self.race.step((air - 1.25).clamp(0., 1.25));
        let side = s.wind_azimuth.sin();
        // Short hops barely change the sound. Above the ground, pull the
        // bright rush away first. Wind and low pressure still give the
        // listener speed and direction when there's no ski contact.
        let gap = if s.airborne {
            (s.listener.clearance - 0.06).max(0.)
        } else {
            0.
        };
        let open_air = self.flight.step(gap / (gap + 0.35));
        // Leave a stronger reference in a crosswind and a storm.
        let gap_mix = open_air * (1. - 0.24 * side.abs()) * (1. - 0.26 * s.ambience.murk);
        // The shoulders screen the mic less in a crosswind.
        let shelter = s.listener.tuck * (1. - side.abs()) * f32::from(!s.airborne);
        let worn = s.listener.worn;
        let level = w.gain
            * speed
            * (0.54 + 0.46 * speed)
            * std::f32::consts::FRAC_1_SQRT_2
            * (1. - w.shelter * shelter)
            * (0.93 + 0.16 * worn);
        for (i, offset) in [-w.width, w.width].into_iter().enumerate() {
            let lee = (-offset.signum() * side).max(0.);
            let open = (1. - 0.52 * shelter) * (1. - 0.56 * lee);
            let bright = 860. + 6600. * speed * open;
            self.rush[i].set_cutoff(bright / (1. + 6.0 * gap_mix * gap_mix), self.sr);
            // Lift the band above 2.3 kHz, trimming the gust for similar RMS.
            self.edge[i] = 0.8 * race * open * (1. - gap_mix);
            self.gusts[i].set(level * (1. - 0.53 * gap_mix) * (1. - 0.20 * self.edge[i]));
            self.low[i].set(level * speed * w.buffet * (0.52 + 1.2 * worn));
            self.balance[i] = pan_gains(side * w.pan + offset);
        }
    }

    pub fn next(&mut self) -> (f32, f32) {
        let mut sum = (0., 0.);
        for i in 0..2 {
            let rush = self.rush[i].process(self.gusts[i].next());
            let x = rush
                + self.edge[i] * (rush - self.body[i].process(rush))
                + self.pressure[i].process(self.low[i].next());
            sum.0 += x * self.pan[i][0].step(self.balance[i].0);
            sum.1 += x * self.pan[i][1].step(self.balance[i].1);
        }
        sum
    }
}
