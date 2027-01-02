//! Points from live skiing, sampled once per physics tick.

use firn_sim::{
    grind::{Exit, Matter},
    sim::TICK,
    skier::{Landed, Trick},
    snapshot::{SimEvent, SkierMode, Snapshot},
};
use glam::DVec2;

mod near;

const COMBO_TICKS: u16 = 5_000;
const NOTICE_TICKS: u16 = 1_500;
const AIR_RIDEOUT: u16 = 1_100;
const RAIL_RIDEOUT: u16 = 350;
const MAX_MULTIPLIER: u32 = 5;
const MAX_COMBO: u64 = 50_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Move {
    NearMiss,
    Carve,
    SwitchCarve,
    Hangtime,
    Air(Trick),
    Grind(Matter),
}

impl Move {
    fn name(self, base: u64) -> String {
        match self {
            Self::NearMiss => "Near miss",
            Self::Carve if base >= 120 => "Clean carve",
            Self::Carve if base <= 80 => "Skidded carve",
            Self::Carve => "Carve",
            Self::SwitchCarve if base >= 192 => "Clean switch carve",
            Self::SwitchCarve if base <= 128 => "Skidded switch carve",
            Self::SwitchCarve => "Switch carve",
            Self::Hangtime => "Hangtime",
            Self::Air(trick) => return trick.name(),
            Self::Grind(Matter::Steel) => "Rail grind",
            Self::Grind(Matter::Plastic) => "Box slide",
            Self::Grind(Matter::Wood) => "Wood slide",
        }
        .into()
    }
}

#[derive(Debug, Clone, Copy)]
struct Arc {
    right: bool,
    switch: bool,
    start: DVec2,
    distance: f64,
    mean_slip: f64,
    ticks: u16,
}

#[derive(Debug, Default, Clone)]
struct Carves {
    arc: Option<Arc>,
    last_side: Option<bool>,
    gap: u16,
}

impl Carves {
    fn step(&mut self, snap: &Snapshot) -> Option<(Move, u64)> {
        let travel = DVec2::new(snap.velocity.x, snap.velocity.z);
        let speed = travel.length();
        let ski = &snap.skis[usize::from(snap.skis[1].load > snap.skis[0].load)];
        let tips = ski.pose.forward();
        let alignment = travel.dot(DVec2::new(tips.x, tips.z).normalize_or_zero());
        let switch = alignment < 0.0;
        let slip_limit = if switch { 0.18 } else { 0.28 };
        if speed < 5.0
            || !ski.attached
            || ski.load < 100.0
            || ski.edge_angle.abs() < 0.16
            || ski.side_force.abs() < ski.load * 0.08
            || alignment.abs() < speed * 0.86
            || ski.slip_angle.abs() > slip_limit
            || ski.slip_speed.abs() > (speed * 0.24).max(0.95)
        {
            self.gap = self.gap.saturating_add(1);
            if self.gap >= 100 {
                self.arc = None;
            }
            if self.gap >= 450 {
                self.last_side = None;
            }
            return None;
        }

        self.gap = 0;
        let way = travel / speed;
        let right = (ski.edge_angle > 0.0) != switch;
        if self
            .arc
            .is_none_or(|arc| (arc.right, arc.switch) != (right, switch))
        {
            self.arc = Some(Arc {
                right,
                switch,
                start: way,
                distance: 0.0,
                mean_slip: 0.0,
                ticks: 0,
            });
        }
        let arc = self.arc.as_mut().unwrap();
        if self.last_side == Some(right) {
            return None;
        }
        arc.ticks = arc.ticks.saturating_add(1);
        arc.distance += speed * TICK;
        // Average the loaded ski across the qualifying arc. A late edge
        // set cannot erase a skid, nor can opposite slips cancel.
        arc.mean_slip += (ski.slip_angle.abs() - arc.mean_slip) / f64::from(arc.ticks);
        // Compare the path at both ends of the loaded arc. Flat running,
        // edge chatter and skis pivoting across the path gain no credit.
        if arc.ticks < 280
            || arc.distance < 4.0
            || arc.start.dot(way) > 0.982
            || (arc.start.perp_dot(way) > 0.0) != right
        {
            return None;
        }
        self.last_side = Some(right);
        // 140 for no sideways slip, 100 at 0.08 rad, 50 at 0.18.
        let points = (140. - 500. * arc.mean_slip).max(50.);
        Some(if switch {
            (Move::SwitchCarve, (points * 1.6).round() as u64)
        } else {
            (Move::Carve, points.round() as u64)
        })
    }
}

#[derive(Debug, Default, Clone)]
struct Grind {
    ticks: u16,
    distance: f64,
}

impl Grind {
    fn step(&mut self, speed: f64) {
        if speed >= 3.0 {
            self.ticks = (self.ticks + 1).min(2_000);
            self.distance = (self.distance + speed * TICK).min(16.0);
        }
    }

    fn base(self, exit: Exit) -> u64 {
        if self.ticks < 350 || self.distance < 2.5 || exit == Exit::Lost {
            return 0;
        }
        let dismount = match exit {
            Exit::End => 25,
            Exit::Pop => 40,
            _ => 0,
        };
        120 + u64::from(self.ticks) / 10 + (10.0 * self.distance) as u64 + dismount
    }
}

/// Reserve a straight air until the simulation has had time to name a
/// trick. Small corrections can set `trick.on` without earning a verdict.
#[derive(Debug, Clone)]
struct Landing {
    air: u16,
    ticks: u16,
    clean: bool,
}

#[derive(Debug, Clone, Default)]
struct Hangtime {
    snow: u16,
    air: u16,
    landing: Option<Landing>,
}

impl Hangtime {
    fn step(&mut self, snap: &Snapshot, airborne: bool, touching: bool) -> Option<u64> {
        const SUPPORT: u16 = 200;
        // Allow one outstanding verdict. A second qualifying flight always
        // needs a settled approach and at least 900 confirmed ticks of air.
        const MIN_AIR: u16 = 900;

        if snap.grind.on
            || snap.events.iter().any(|e| {
                matches!(
                    e,
                    SimEvent::RailOn { .. }
                        | SimEvent::RailOff { .. }
                        | SimEvent::Trick { .. }
                        | SimEvent::BackUp
                )
            })
        {
            *self = Self::default();
            return None;
        }
        if airborne {
            if self.snow == SUPPORT {
                self.air = self.air.saturating_add(1);
            } else {
                self.snow = 0;
            }
        } else {
            let air = std::mem::take(&mut self.air);
            if air > 0 {
                self.snow = 0;
            }
            if air >= MIN_AIR
                && let Some(speed) = snap.events.iter().find_map(|e| match e {
                    SimEvent::Landing { speed } => Some(*speed),
                    _ => None,
                })
            {
                self.landing = Some(Landing {
                    air,
                    ticks: 0,
                    clean: speed <= 5.0,
                });
            }
            if touching {
                self.snow = (self.snow + 1).min(SUPPORT);
            } else if self.snow < SUPPORT {
                // Keep an established approach through the 120 ms between
                // losing contact and the simulation confirming a takeoff.
                self.snow = 0;
            }
        }

        let landing = self.landing.as_mut()?;
        if landing.ticks < SUPPORT {
            if !touching || airborne {
                self.landing = None;
                return None;
            }
            landing.clean &= snap
                .skis
                .iter()
                .all(|ski| !ski.attached || ski.load <= 20.0 || ski.slip_angle.abs() <= 0.28);
        }
        landing.ticks += 1;
        if landing.ticks < AIR_RIDEOUT {
            return None;
        }
        // Even a long cliff drop is worth less than a clean 180.
        let landing = self.landing.take()?;
        let points = u64::from(landing.air.min(3_000)) * 60 / 1_000;
        Some(if landing.clean { points } else { points / 2 })
    }
}

#[derive(Debug, Clone)]
pub struct Score {
    pub banked: u64,
    /// The sum of the gains already multiplied on each link.
    pub pending: u64,
    pub best: u64,
    pub links: u32,
    pub multiplier: u32,
    pub technique: u64,
    pub freestyle: u64,
    pub last: Option<(String, u64)>,
    pub remaining: f32,
    pending_technique: u64,
    clock: u16,
    notice: u16,
    rideout: u16,
    airborne: bool,
    awaiting_trick: bool,
    history: [Option<Move>; 4],
    passes: near::Passes,
    carves: Carves,
    hangtime: Hangtime,
    grind: Option<Grind>,
}

impl Default for Score {
    fn default() -> Self {
        Self {
            banked: 0,
            pending: 0,
            best: 0,
            links: 0,
            multiplier: 1,
            technique: 0,
            freestyle: 0,
            last: None,
            remaining: 0.0,
            pending_technique: 0,
            clock: 0,
            notice: 0,
            rideout: 0,
            airborne: false,
            awaiting_trick: false,
            history: [None; 4],
            passes: near::Passes::default(),
            carves: Carves::default(),
            hangtime: Hangtime::default(),
            grind: None,
        }
    }
}

impl Score {
    #[cfg(test)]
    fn tick(&mut self, snap: &Snapshot) {
        self.tick_on(snap, None);
    }

    pub(super) fn tick_on(&mut self, snap: &Snapshot, world: Option<&firn_world::World>) {
        if snap.events.contains(&SimEvent::Restart) {
            *self = Self::default();
            return;
        }
        self.notice = self.notice.saturating_sub(1);
        if self.pending == 0 && self.notice == 0 {
            self.last = None;
        }
        if snap.mode == SkierMode::Crashed
            || snap.events.iter().any(|event| {
                matches!(
                    event,
                    SimEvent::Crash { .. }
                        | SimEvent::Trick {
                            landed: Landed::Bail,
                            ..
                        }
                )
            })
        {
            if self.pending != 0 {
                self.end_combo("Combo lost", 0);
            }
            self.passes.fall();
            self.carves = Carves::default();
            self.hangtime = Hangtime::default();
            self.grind = None;
            self.airborne = false;
            self.awaiting_trick = false;
            self.rideout = 0;
            return;
        }

        let links = self.links;
        let airborne = snap.mode == SkierMode::Airborne || snap.events.contains(&SimEvent::Takeoff);
        if self.airborne && !airborne {
            self.rideout = AIR_RIDEOUT;
        }
        for &event in &snap.events {
            match event {
                SimEvent::RailOn { .. } if self.grind.is_none() => {
                    self.grind = Some(Grind::default());
                }
                SimEvent::RailOff { matter, exit } => {
                    if let Some(grind) = self.grind.take() {
                        self.award(Move::Grind(matter), grind.base(exit));
                        self.rideout = self.rideout.max(RAIL_RIDEOUT);
                    }
                }
                SimEvent::Trick { trick, landed }
                    if self.awaiting_trick && !airborne && trick != Trick::default() =>
                {
                    self.awaiting_trick = false;
                    let base = 110 * u64::from(trick.spins.unsigned_abs().min(6))
                        + 320 * u64::from(trick.flips.unsigned_abs().min(3))
                        + 140 * u64::from(trick.grab.is_some());
                    let base = match landed {
                        Landed::Clean => base + 80,
                        Landed::Sketchy => base / 2,
                        Landed::Bail => 0,
                    };
                    self.award(Move::Air(trick), base);
                }
                _ => {}
            }
        }
        if airborne && !self.airborne {
            self.awaiting_trick = true;
        }
        let touching = snap.skis.iter().any(|ski| ski.attached && ski.load > 20.0);
        self.near_miss(snap, world, touching && !airborne && !snap.grind.on);
        if let Some(points) = self.hangtime.step(snap, airborne, touching) {
            self.award(Move::Hangtime, points);
        }
        self.airborne = airborne;

        if snap.grind.on
            && let Some(grind) = &mut self.grind
        {
            grind.step(snap.grind.speed.abs());
        }
        if airborne || snap.grind.on {
            self.carves = Carves::default();
            return;
        }

        if let Some((carve, base)) = self.carves.step(snap) {
            self.award(carve, base);
        }
        // The sim labels a touchdown immediately, but can take one second
        // to judge the trick. Wait for loaded snow contact on the rideout.
        if self.rideout != 0 {
            if touching {
                self.rideout -= 1;
            }
            return;
        }
        self.awaiting_trick = false;
        // The air flag can lag lost ski contact by 120 ms.
        if self.pending != 0 && self.links == links && touching {
            self.clock = self.clock.saturating_sub(1);
            self.remaining = f32::from(self.clock) / f32::from(COMBO_TICKS);
            if self.clock == 0 {
                self.bank();
            }
        }
    }

    /// Bank the current combo once, also used when crossing a finish.
    pub fn bank(&mut self) {
        if self.pending == 0 {
            return;
        }
        self.banked = self.banked.saturating_add(self.pending);
        self.best = self.best.max(self.pending);
        self.technique = self.technique.saturating_add(self.pending_technique);
        self.freestyle = self
            .freestyle
            .saturating_add(self.pending - self.pending_technique);
        self.end_combo("Banked", self.pending);
    }

    fn award(&mut self, action: Move, base: u64) {
        if base == 0 || self.pending == MAX_COMBO {
            return;
        }
        let name = action.name(base);
        let repeats = self
            .history
            .iter()
            .filter(|&&old| old == Some(action))
            .count();
        let percent = [100, 75, 60, 50, 50][repeats];
        let technique = matches!(action, Move::Carve | Move::SwitchCarve | Move::NearMiss);
        let variety = !technique && repeats == 0 && self.links != 0;
        let base = (base * percent / 100).max(1) + if variety { 25 } else { 0 };

        self.history.rotate_right(1);
        self.history[0] = Some(action);
        self.links += 1;
        self.multiplier = self.links.min(MAX_MULTIPLIER);
        let gain = (base * u64::from(self.multiplier)).min(MAX_COMBO - self.pending);
        self.pending += gain;
        if technique {
            self.pending_technique += gain;
        }
        self.last = Some((name, gain));
        self.clock = COMBO_TICKS;
        self.remaining = 1.0;
    }

    fn end_combo(&mut self, notice: &str, gain: u64) {
        self.pending = 0;
        self.pending_technique = 0;
        self.links = 0;
        self.multiplier = 1;
        self.clock = 0;
        self.remaining = 0.0;
        self.last = Some((notice.into(), gain));
        self.notice = NOTICE_TICKS;
    }
}

#[cfg(test)]
mod tests;
