//! Read the skier after physics. The line has no write access to the
//! simulation, replay, progression, snow, camera or run clock.
use super::{LEAD, chart::Chart, slope::Bends};
use firn_sim::{
    grind::Exit,
    skier::{Landed, Trick},
    snapshot::{SimEvent, SkierMode, Snapshot},
};
use glam::{DVec2, Vec3Swizzles};

mod air;
mod carve;
mod gates;
mod reach;
mod rotations;

pub use gates::{Gate, Knock};

pub(crate) const WINDOW: f64 = 0.18;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    Carve { right: bool },
    Gate,
    Launch,
    Grind,
    Slide,
    Pop,
    Grab,
    Spin,
    Land,
    Trick(Trick),
}

impl Move {
    fn base(self) -> usize {
        match self {
            Self::Carve { .. } | Self::Launch | Self::Grind => 200,
            Self::Gate | Self::Slide | Self::Land | Self::Spin => 300,
            Self::Pop | Self::Grab => 400,
            Self::Trick(t) => {
                500 + 100 * usize::from(t.spins.unsigned_abs())
                    + 250 * usize::from(t.flips.unsigned_abs())
                    + 200 * usize::from(t.grab.is_some())
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Link {
    pub at: f64,
    pub offset: f64,
    pub action: Move,
    pub rail_spin: Option<u16>,
    // Metres across the slope, credited only on a clean catch.
    pub transfer: f64,
    pub points: usize,
    pub point: DVec2,
}

/// Snow responds at first contact, before the skier settles.
#[derive(Clone, Copy, Debug)]
pub struct Impact {
    pub at: f64,
    pub point: DVec2,
    pub strength: f32,
}

pub struct Line {
    pub chart: Chart,
    pub time: f64,
    pub duration: f64,
    pub direction: DVec2,
    pub speed: f64,
    pub chain: usize,
    pub best: usize,
    pub hits: usize,
    pub score: usize,
    pub last: Option<Link>,
    // Keep the catch readable when the next carve starts immediately.
    pub last_landing: Option<Link>,
    // A carve can score in the same frame as a gate crossing.
    pub last_gate: Option<Link>,
    /// The last flag the skier went through.
    pub knock: Option<Knock>,
    pub impact: Option<Impact>,
    carves: carve::Carves,
    gates: gates::Gates,
    air: air::Air,
    turns: rotations::Turns,
    sideways: Option<f64>,
    slid: bool,
}

impl Line {
    pub fn new(chart: Chart, duration: f64) -> Self {
        Self {
            chart,
            duration,
            time: -LEAD,
            direction: DVec2::ZERO,
            speed: 0.,
            chain: 0,
            best: 0,
            hits: 0,
            score: 0,
            last: None,
            last_landing: None,
            last_gate: None,
            knock: None,
            impact: None,
            carves: Default::default(),
            gates: Default::default(),
            air: Default::default(),
            turns: Default::default(),
            sideways: None,
            slid: false,
        }
    }

    pub fn multiplier(&self) -> usize {
        1 + (self.chain.saturating_sub(1) / 3).min(5)
    }

    pub fn pressure(&self) -> f32 {
        self.carves.pressure
    }

    fn link(&mut self, action: Move, point: DVec2, rail_spin: Option<u16>, transfer: f64) {
        self.hits += 1;
        self.chain += 1;
        self.best = self.best.max(self.chain);
        let spin = if rail_spin.is_some() { 150 } else { 0 };
        let across = if transfer > 0. { 400 } else { 0 };
        let points = (action.base() + spin + across) * self.multiplier();
        self.score += points;

        // A nearby attack can tint any link. Only the optional gate
        // bonus requires one, so quiet sections keep the chain alive.
        let accents = &self.chart.accents;
        let i = accents.partition_point(|a| a.at < self.time - WINDOW);
        let offset = accents.get(i).map_or(f64::INFINITY, |a| self.time - a.at);
        self.last = Some(Link {
            at: self.time,
            offset,
            action,
            rail_spin,
            transfer,
            points,
            point,
        });
        if matches!(action, Move::Land | Move::Trick(_)) {
            self.last_landing = self.last;
        }
    }

    fn follow(&mut self, dt: f64, s: &Snapshot) {
        let velocity = s.velocity.xz();
        let heading = velocity.normalize_or(s.pelvis.forward().xz().normalize_or(DVec2::Y));
        // Follow the line of travel, not a spinning body.
        if self.direction == DVec2::ZERO {
            self.direction = heading;
            self.speed = velocity.length().clamp(8., 48.);
        } else {
            let blend = 1. - (-dt * 5.).exp();
            self.direction = DVec2::from_angle(self.direction.angle_to(heading) * blend)
                .rotate(self.direction)
                .normalize_or(heading);
            self.speed += (velocity.length().clamp(8., 48.) - self.speed) * blend;
        }
    }

    pub fn step(&mut self, now: f64, s: &Snapshot) {
        self.gates.fallen();
        self.riding(now, s, None);
    }

    pub fn riding(&mut self, now: f64, s: &Snapshot, steering: Option<(f64, Bends)>) {
        let dt = (now - self.time).clamp(0., 0.1);
        self.time = self.time.max(now);
        let now = self.time;
        let verdict = s.events.iter().find_map(|event| match *event {
            SimEvent::Trick { trick, landed } => Some((trick, landed)),
            _ => None,
        });
        let cut = s.mode == SkierMode::Crashed
            || s.events.iter().any(|event| {
                matches!(
                    event,
                    SimEvent::Restart
                        | SimEvent::Crash { .. }
                        | SimEvent::Trick {
                            landed: Landed::Bail,
                            ..
                        }
                )
            });
        if cut {
            self.gates.fallen();
            self.last = None;
            self.last_landing = None;
            self.last_gate = None;
            self.chain = 0;
            self.direction = DVec2::ZERO;
        }
        self.follow(dt, s);
        if cut || s.velocity.length_squared() < 9. {
            self.impact = None;
            self.carves = Default::default();
            self.air = Default::default();
            self.reset_rail();
            return;
        }

        let point = (s.skis[0].pose.p.xz() + s.skis[1].pose.p.xz()) * 0.5;
        let lift = s.events.contains(&SimEvent::Takeoff);
        let landing = s.events.iter().find_map(|event| match *event {
            SimEvent::Landing { speed } => Some(speed),
            _ => None,
        });
        // A display frame can contain both departure and a new entry.
        let mut rail = false;
        let mut exit = None;
        for event in &s.events {
            match *event {
                SimEvent::RailOn { .. } => {
                    rail = true;
                    exit = None;
                }
                SimEvent::RailOff { exit: how, .. } => exit = Some(how),
                _ => {}
            }
        }
        if self.impact.is_some_and(|hit| now - hit.at >= 0.8) {
            self.impact = None;
        }
        if steering.is_some()
            && let Some(speed) = landing
            && speed > 0.65
            && !rail
            && !s.grind.on
        {
            self.impact = Some(Impact {
                at: now,
                point,
                strength: ((speed - 0.65) / 6.0).clamp(0., 1.) as f32,
            });
        }

        // A redraw can include a dismount and a new rail contact.
        if rail || exit.is_some() || !s.grind.on {
            self.reset_rail();
        }
        if rail {
            self.link(Move::Grind, point, None, 0.);
        }
        // The skier can still load the tail for a few ticks after popping.
        // That residual pressure is not a second rail or a cancelled jump.
        if exit.is_none() && (rail || (s.grind.on && !self.air.leaving_rail(now))) {
            self.air = Default::default();
            self.carves = Default::default();
            self.ride_rail(s, point);
            return;
        }
        let pop = exit == Some(Exit::Pop);
        if lift || pop {
            self.air.lift(now, pop);
            self.carves = Default::default();
            if pop {
                self.link(Move::Pop, point, None, 0.);
            }
        }
        let arc = steering.map(|(_, arc)| arc);
        if landing.is_some() {
            self.air.touch(now, point, s, arc);
        }
        if s.mode == SkierMode::Airborne {
            if let Some(action) = self.air.flying(now, s) {
                self.link(action, point, None, 0.);
            }
            return;
        }
        if let Some((action, contact, transfer)) = self.air.settle(now, s, verdict) {
            self.link(action, contact, None, transfer);
        }
        let hand = steering.map_or(s.control.stick, |(hand, _)| hand);
        if let Some(right) = self.carves.read(now, s, hand) {
            self.link(Move::Carve { right }, point, None, 0.);
        }
        self.air.approach(s, arc, self.carves.direction(now));
    }

    fn reset_rail(&mut self) {
        self.turns = Default::default();
        self.sideways = None;
        self.slid = false;
    }

    fn ride_rail(&mut self, s: &Snapshot, point: DVec2) {
        let rail = &s.grind;
        if let Some(degrees) = self.turns.read(self.time, rail) {
            self.link(Move::Slide, point, Some(degrees), 0.);
        }
        // Passing through ninety degrees during a rail spin isn't
        // another slide. Hold the skis across the box to earn one.
        if !rail.on || rail.speed.abs() <= 2. || rail.yaw.sin().abs() < 0.90 {
            self.sideways = None;
        } else if !self.slid && self.time - *self.sideways.get_or_insert(self.time) >= 0.15 {
            self.slid = true;
            self.link(Move::Slide, point, None, 0.);
        }
    }
}

#[cfg(test)]
mod tests;
