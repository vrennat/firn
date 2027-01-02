//! How the run moves: the push on the skier, the edges and the breath, each as
//! fast as a body answers to it.
use firn_sim::snapshot::{SimEvent, SkierMode, Snapshot};
use glam::DVec3;

use super::CharacterTuning;

/// The last frame, to measure changes from.
#[derive(Clone, Copy, Debug)]
pub(super) struct Last {
    tick: u64,
    pub mode: SkierMode,
    pub velocity: DVec3,
    edge_target: f64,
    /// Edge angle of each ski, as fast as a knee follows it, rad.
    edges: [f64; 2],
    /// Share of a breath, 0 to 1.
    breath: f64,
}

/// What is smoothed over the frames of a run.
#[derive(Clone, Copy, Debug, Default)]
struct Smooth {
    push: DVec3,
    edge_rate: f64,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Motion {
    /// Starts again with another body and with another run.
    body: Last,
    /// Starts again with another run.
    run: Smooth,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            body: Last {
                tick: 0,
                mode: SkierMode::Skiing,
                velocity: DVec3::ZERO,
                edge_target: 0.,
                edges: [0.; 2],
                breath: 0.,
            },
            run: Smooth::default(),
        }
    }
}

impl Motion {
    /// Whether `s` begins another run, or an earlier part of this one.
    pub fn restarted(&self, s: &Snapshot) -> bool {
        s.tick < self.body.tick || s.events.contains(&SimEvent::Restart)
    }

    pub fn new_body(&mut self, s: &Snapshot, tune: &CharacterTuning) {
        self.body = Last {
            tick: s.tick,
            mode: s.mode,
            velocity: s.velocity,
            edge_target: s.control.edge_target,
            edges: s.skis.each_ref().map(|ski| ski.edge_angle),
            breath: (s.time * tune.breathing_hz).fract(),
        };
    }

    pub fn new_run(&mut self, s: &Snapshot, tune: &CharacterTuning) {
        self.new_body(s, tune);
        self.run = Smooth::default();
    }

    /// A change of effort speeds up the next breath. Multiplying
    /// the whole run by the new rate would skip part of a breath.
    pub fn breathe(&mut self, s: &Snapshot, tune: &CharacterTuning, dt: f64) {
        let effort = s.control.effort.clamp(0., 1.);
        self.body.breath =
            (self.body.breath + dt * tune.breathing_hz * (1. + 0.5 * effort)).fract();
    }

    /// Goes on to `s` and gives back the frame before it.
    pub fn step(&mut self, s: &Snapshot, tune: &CharacterTuning, dt: f64) -> Last {
        let sense = tune.sense;
        let before = self.body;
        let raw_accel = (s.velocity - before.velocity) / dt;
        let clamped_accel = if raw_accel.length() > sense.push[1] {
            raw_accel.normalize() * sense.push[1]
        } else {
            raw_accel
        };
        let accel_alpha = 1.0 - (-dt / sense.push[0]).exp();
        self.run.push = self.run.push.lerp(clamped_accel, accel_alpha);

        let raw_edge_rate = (s.control.edge_target - before.edge_target) / dt;
        let edge_alpha = 1.0 - (-dt / sense.edge).exp();
        self.run.edge_rate += (raw_edge_rate - self.run.edge_rate) * edge_alpha;
        // Over a lip a ski is on its other edge from one tick to the next. Knees are not.
        for (edge, ski) in self.body.edges.iter_mut().zip(&s.skis) {
            *edge += (ski.edge_angle - *edge) * edge_alpha;
        }

        self.body.edge_target = s.control.edge_target;
        self.body.velocity = s.velocity;
        self.body.mode = s.mode;
        self.body.tick = s.tick;
        before
    }

    pub fn mode(&self) -> SkierMode {
        self.body.mode
    }

    pub fn edges(&self) -> [f64; 2] {
        self.body.edges
    }

    /// Change of the wanted edge, rad/s.
    pub fn edge_rate(&self) -> f64 {
        self.run.edge_rate
    }

    /// Acceleration of the skier, m/s².
    pub fn push(&self) -> DVec3 {
        self.run.push
    }

    /// Chest out and in, 1 to -1.
    pub fn breath(&self) -> f64 {
        (self.body.breath * core::f64::consts::TAU).sin()
    }
}
