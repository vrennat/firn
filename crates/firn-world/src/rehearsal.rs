//! Scripted rides over the home mountain. The same script gives the same ride to
//! the last bit, so two builds that ski alike print the same numbers.
//! `examples/fingerprint.rs` prints them, and the drawn skier is checked on them too.

use crate::{HOME, World, mountain};
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::math::Pcg32;
use firn_sim::sim::{Setup, Sim, Spawn};
use firn_sim::ski::SkiPreset;
use firn_sim::snapshot::Snapshot;
use firn_sim::snow::SnowTuning;
use firn_sim::terrain::Terrain;
use firn_sim::weather::WeatherPreset;
use glam::DVec3;

/// The home mountain under this weather, as in a live run.
pub fn world(weather: &WeatherPreset) -> World {
    let mut world = World::build(mountain(HOME).expect("home")).expect("home");
    world.apply_conditions(weather, &SnowTuning::default());
    world
}

/// A start and a stick that does something else every moment.
#[derive(Clone, Debug)]
pub struct Ride {
    pub name: String,
    pub spawn: Spawn,
    pub setup: Setup,
    pub seed: u64,
    pub ticks: usize,
    /// Share of the stick used: little of it keeps the skier on the way to a rail.
    pub reach: f64,
}

/// One from every start, and two onto every rail.
pub fn rides(world: &World, weather: &WeatherPreset, round: u64) -> Vec<Ride> {
    let mut out: Vec<Ride> = vec![];
    let mut add = |name: String, spawn: Spawn, ticks: usize, reach: f64| {
        let seed = round * 1000 + out.len() as u64;
        let ski = SkiPreset::ALL[(seed as usize + round as usize) % SkiPreset::ALL.len()];
        let setup = Setup {
            seed,
            ..Setup::in_weather(ski, weather)
        };
        out.push(Ride {
            name,
            spawn,
            setup,
            seed,
            ticks,
            reach,
        });
    };
    for drop in world.drop_points() {
        let spawn = Spawn {
            x: drop.position.x,
            z: drop.position.z,
            heading: drop.facing,
            speed: 6. + 2. * (round % 5) as f64,
        };
        add(drop.name.clone(), spawn, 25_000, 1.);
    }
    for (i, rail) in world.rails().iter().enumerate() {
        let start = rail.at(0.).p;
        let way = (rail.at(1.).p - start).with_y(0.).normalize_or(DVec3::Z);
        let across = DVec3::new(way.z, 0., -way.x);
        for (offset, reach) in [(0., 0.12), (0.35, 0.5)] {
            let from = start - way * 14. + across * offset;
            let spawn = Spawn {
                x: from.x,
                z: from.z,
                heading: way,
                speed: 7. + ((i as u64 + round) % 6) as f64,
            };
            let name = format!("{} {i} {offset}", rail.plan.name);
            add(name, spawn, 6_000, reach);
        }
    }
    out
}

/// Every control a player has, each held for a moment.
struct Hands {
    rng: Pcg32,
    left: usize,
    held: InputFrame,
    reach: f64,
}

impl Hands {
    fn next(&mut self) -> InputFrame {
        if self.left == 0 {
            self.left = 120 + (self.rng.unit() * 1100.) as usize;
            let mut any = |most: f64| self.rng.range(-most, most);
            let push = |v: f64| ((v - 0.35) / 0.65).max(0.);
            let steer = any(1.) * self.reach;
            let [stance, go, slow] = [any(0.7), push(any(1.)), push(any(1.))];
            let [body, side] = [any(1.), any(1.)].map(|v| push(v) - push(-v));
            let pressure = any(1.);
            let pressure = push(pressure) - push(-pressure);
            let mut buttons = Buttons::default();
            for (button, share) in [
                (Buttons::SWITCH, 0.12),
                (Buttons::AIR_SPIN, 0.3),
                (Buttons::SLIDE, 0.12),
                (Buttons::TUCK, 0.2),
                (Buttons::POLE_PUSH, 0.1),
            ] {
                if any(1.).abs() < share {
                    buttons = buttons.with(button);
                }
            }
            self.held = InputFrame::from_axes(steer, stance, go, slow, buttons)
                .with_body(body, side * self.reach.max(0.3))
                .with_pressure(pressure);
        }
        self.left -= 1;
        self.held
    }
}

impl Ride {
    /// Skis it, and shows every tick.
    pub fn ski(&self, terrain: &dyn Terrain, mut each: impl FnMut(&Snapshot)) {
        let mut sim = Sim::new(terrain, self.spawn, self.setup);
        let mut hands = Hands {
            rng: Pcg32::new(self.seed, 29),
            left: 700,
            held: InputFrame::default(),
            reach: self.reach,
        };
        for _ in 0..self.ticks {
            sim.step(terrain, &hands.next());
            each(sim.snapshot());
        }
    }
}

/// A running number for everything added to it.
#[derive(Clone, Copy, Debug)]
pub struct Print(pub u64);

impl Default for Print {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Print {
    pub fn numbers(&mut self, values: impl IntoIterator<Item = f64>) {
        for v in values {
            self.0 = (self.0 ^ v.to_bits())
                .wrapping_mul(0x0000_0100_0000_01b3)
                .rotate_left(23);
        }
    }

    /// Numbers are written with all their digits.
    pub fn text(&mut self, value: &impl std::fmt::Debug) {
        for b in format!("{value:?}").bytes() {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    /// The bodies on every tick, and all there is of every 20th.
    pub fn tick(&mut self, s: &Snapshot) {
        for pose in [s.pelvis, s.upper, s.boots[0], s.boots[1]]
            .iter()
            .chain(s.skis.iter().map(|ski| &ski.pose))
        {
            self.numbers(pose.p.to_array());
            self.numbers(pose.q.to_array());
        }
        if !s.events.is_empty() {
            self.text(&s.events);
        }
        if s.tick.is_multiple_of(20) {
            self.text(s);
        }
    }
}
