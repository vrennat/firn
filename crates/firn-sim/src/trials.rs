//! Named robot runs: what a good skier must be able to do. The gain search,
//! the trace tool and the scenario runner all use this list.

use crate::math::{fmax, fmin};
use crate::pilot::{Pilot, Plan, Report, aim, ski};
use crate::sim::{Setup, Sim, Spawn};
use crate::ski::SkiPreset;
use crate::skier::SkierTuning;
use crate::snow::SnowPreset;
use crate::test_hill::Plane;

#[derive(Clone, Copy, Debug)]
pub struct Trial {
    pub name: &'static str,
    pub plan: Plan,
    /// Slope, degrees, and snow.
    pub slope: f64,
    pub snow: SnowPreset,
    pub speed: f64,
    pub seconds: f64,
    /// Start angle from the fall line, rad.
    pub start: f64,
}

const fn trial(
    name: &'static str,
    plan: Plan,
    (slope, snow): (f64, SnowPreset),
    speed: f64,
    seconds: f64,
    start: f64,
) -> Trial {
    Trial {
        name,
        plan,
        slope,
        snow,
        speed,
        seconds,
        start,
    }
}

const fn links(stick: f64, across: f64) -> Plan {
    Plan::Links { stick, across }
}

const ACROSS: f64 = core::f64::consts::FRAC_PI_2;

pub const TRIALS: &[Trial] = &{
    use Plan::{Glide, Hold, Random, Reach, Slip, Stop};
    use SnowPreset::{ColdPowder, FirmGroomed, Hardpack, Ice, SoftGroomed};
    const STEEP: Plan = Reach {
        x: 0.0,
        z: 5000.0,
        speed: 9.0,
    };
    [
        trial(
            "links-firm",
            links(0.55, 0.7),
            (15.0, FirmGroomed),
            9.0,
            12.0,
            0.0,
        ),
        trial(
            "links-soft",
            links(0.55, 0.8),
            (18.0, SoftGroomed),
            9.0,
            12.0,
            0.0,
        ),
        trial(
            "links-gentle",
            links(0.3, 0.5),
            (10.0, FirmGroomed),
            7.0,
            10.0,
            0.0,
        ),
        trial(
            "links-hard",
            links(0.45, 0.8),
            (15.0, Hardpack),
            9.0,
            10.0,
            0.0,
        ),
        trial(
            "links-full",
            links(1.0, 1.0),
            (18.0, FirmGroomed),
            11.0,
            10.0,
            0.0,
        ),
        trial(
            "links-powder",
            links(0.55, 0.7),
            (25.0, ColdPowder),
            10.0,
            10.0,
            0.0,
        ),
        trial(
            "powder-gentle",
            links(0.3, 0.4),
            (22.0, ColdPowder),
            10.0,
            10.0,
            0.0,
        ),
        trial("turn-powder", Hold(0.6), (20.0, ColdPowder), 10.0, 6.0, 0.0),
        trial("turn-firm", Hold(0.5), (12.0, FirmGroomed), 9.0, 6.0, 0.0),
        trial("turn-left", Hold(-0.9), (14.0, FirmGroomed), 12.0, 6.0, 0.0),
        trial("turn-ice", Hold(0.5), (12.0, Ice), 8.0, 6.0, 0.0),
        trial("traverse", Glide, (25.0, FirmGroomed), 8.0, 6.0, ACROSS),
        // Hands off, pointing almost straight down.
        trial("straight", Glide, (30.0, FirmGroomed), 2.5, 12.0, 0.03),
        trial("straight-far", Glide, (22.0, FirmGroomed), 10.0, 12.0, 0.3),
        trial("nudge", Hold(0.2), (30.0, FirmGroomed), 2.5, 12.0, 0.03),
        // Runs uphill until it stops, then has to stand there.
        trial("halt", Glide, (20.0, FirmGroomed), 6.0, 7.0, ACROSS + 0.35),
        trial("slip", Slip, (25.0, FirmGroomed), 0.5, 5.5, ACROSS),
        trial("stop", Stop, (20.0, FirmGroomed), 20.0, 8.0, 0.0),
        trial("stop-slow", Stop, (12.0, SoftGroomed), 12.0, 6.0, 0.0),
        trial("steep", STEEP, (30.0, FirmGroomed), 8.0, 14.0, 0.5),
        trial("random", Random, (15.0, FirmGroomed), 8.0, 12.0, 0.0),
        trial("random-soft", Random, (20.0, SoftGroomed), 9.0, 10.0, 0.0),
    ]
};

impl Trial {
    pub fn named(name: &str) -> Option<&'static Self> {
        TRIALS.iter().find(|t| t.name == name)
    }

    pub fn hill(&self, steeper: f64) -> Plane {
        Plane::preset(self.slope + steeper, self.snow)
    }

    /// The skier at the start. `faster` changes the speed by that share.
    pub fn sim(&self, hill: &Plane, faster: f64, tune: &SkierTuning) -> Sim {
        let spawn = Spawn {
            x: 0.0,
            z: 0.0,
            heading: aim(-self.start),
            speed: self.speed * (1.0 + faster),
        };
        let setup = Setup {
            ski: if self.snow == SnowPreset::ColdPowder {
                SkiPreset::Powder
            } else {
                SkiPreset::AllMountain
            },
            ..Setup::default()
        };
        Sim::with_tuning(hill, spawn, setup, tune.clone())
    }

    /// Runs it with the start nudged by `jitter`: degrees of slope and share of
    /// speed.
    pub fn run(&self, tune: &SkierTuning, jitter: [f64; 2], seed: u64) -> Report {
        let hill = self.hill(jitter[0]);
        let mut sim = self.sim(&hill, jitter[1], tune);
        ski(
            &mut sim,
            &hill,
            &mut Pilot::new(self.plan, seed),
            self.seconds,
        )
    }

    /// How badly it went. 0 is perfect; a fall costs 3 to 9.
    pub fn cost(&self, r: &Report) -> f64 {
        let fell = 1.0 - r.stood / r.asked;
        let mut cost = 6.0 * fell + if fell > 0.0 { 3.0 } else { 0.0 };
        cost += 4.0 * r.lag + 4.0 * r.light + 12.0 * r.rough + r.strain + 2.0 * r.slouch;
        match self.plan {
            // Metres to stop, over what the snow could do.
            Plan::Stop => {
                let brakes = 0.8 * crate::math::G - 9.8 * self.slope.to_radians();
                let best = self.speed * self.speed / (2.0 * brakes) + self.speed;
                cost += fmin(fmax(r.braked / best - 1.0, 0.0), 3.0);
                // Curving away uphill without falling is not a stop.
                cost += 4.0 * fmin(fmax(r.speed - 1.0, 0.0) / self.speed, 1.0);
            }
            Plan::Slip => cost += fmin(0.5 * fmax(r.braked - 1.0, 0.0), 3.0),
            Plan::Random => {}
            Plan::Reach { speed, .. } => {
                cost += fmin(0.4 * fmax(r.top_speed - speed - 2.0, 0.0), 4.0);
            }
            Plan::Hold(_) => {
                cost += 4.0 * r.skid + 2.0 * fmax(r.answer[0] - 0.05, 0.0);
                cost += 2.0 * fmin(fmax(r.answer[1] - 0.4, 0.0), 1.0);
            }
            // Staying up by not turning is no answer.
            Plan::Links { .. } => {
                let turns = f64::from(r.turns) + 1.0;
                cost += 4.0 * r.skid + 3.0 * fmax(1.0 - turns * 4.5 / r.asked, 0.0);
            }
            _ => cost += 4.0 * r.skid,
        }
        cost
    }
}
