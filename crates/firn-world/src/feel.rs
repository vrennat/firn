//! Reference rides: short scripted rides on Alderhorn and the Test Hill, each told in a few
//! numbers a player would feel. `data/feel.ron` holds what they are now and how far each may
//! move, `tests/all/feel.rs` compares them and `cargo xtask feel` prints or rewrites them.
//! `docs/feel.md` explains it for everybody.
//!
//! Every ride is skied several times, a little faster or slower, to one side and later on
//! the stick. The numbers are the averages, so that one lucky landing decides nothing.

mod meter;
mod rides;

use crate::share;
use crate::{HOME, World, mountain};
use firn_sim::skier::SkierTuning;
use firn_sim::snow::SnowTuning;
use firn_sim::test_hill::TestHill;
use firn_sim::weather::presets;
use serde::Deserialize;
use std::fmt::Write;

pub use rides::RIDES;

/// What the rides are expected to give, as it is in `data/feel.ron`.
pub const EXPECTED: &str = include_str!("../../../data/feel.ron");

/// Where the rides take place, and the skier who takes them.
pub struct Hills {
    pub hill: TestHill,
    pub home: World,
    pub tune: SkierTuning,
}

impl Hills {
    /// The Test Hill, and the home mountain in the first of the weathers.
    pub fn new(tune: SkierTuning) -> Self {
        let mut home = World::build(mountain(HOME).expect("home")).expect("home");
        home.apply_conditions(&presets()[0], &SnowTuning::default());
        Self {
            hill: TestHill::default(),
            home,
            tune,
        }
    }
}

/// How one try differs from the others.
#[derive(Clone, Copy, Debug)]
pub struct Try {
    /// Speed over the usual one.
    pub pace: f64,
    /// Metres to one side.
    pub aside: f64,
    /// Seconds until the thumb follows the eye.
    pub late: f64,
    /// The side of the first turn, -1 left and 1 right.
    pub side: f64,
}

/// Spread evenly and in no order, so that no two of the differences go together.
const TRIES: [Try; 8] = {
    /// `i` times an odd number is another order of the eight. From -1 to 1.
    const fn spread(i: usize, by: usize, from: usize) -> f64 {
        ((i * by + from) % 8) as f64 / 3.5 - 1.
    }
    let mut all = [Try {
        pace: 1.,
        aside: 0.,
        late: 0.,
        side: 1.,
    }; 8];
    let mut i = 0;
    while i < all.len() {
        all[i] = Try {
            pace: 1. + 0.04 * spread(i, 5, 3),
            aside: 0.4 * spread(i, 3, 1),
            late: 0.18 + 0.05 * spread(i, 7, 6),
            side: if i.count_ones() % 2 == 0 { 1. } else { -1. },
        };
        i += 1;
    }
    all
};

/// One number of one try.
#[derive(Clone, Copy, Debug)]
pub struct Number {
    pub name: &'static str,
    pub unit: &'static str,
    /// The least change that somebody who knows the game would notice, in this unit.
    pub notice: f64,
    pub value: f64,
}

/// A ride and how to measure it.
pub struct Ride {
    pub name: &'static str,
    pub about: &'static str,
    pub ski: fn(&Hills, &Try) -> Vec<Number>,
}

/// One number of a ride over all its tries.
#[derive(Clone, Debug)]
pub struct Score {
    pub ride: &'static str,
    pub name: &'static str,
    pub unit: &'static str,
    pub now: f64,
    /// How far the tries lie apart, as a standard deviation.
    pub spread: f64,
    /// How far the number may move either way.
    pub room: f64,
}

/// Skis all rides and scores them, in order.
pub fn score(hills: &Hills) -> Vec<Score> {
    let jobs: Vec<_> = (RIDES.iter())
        .flat_map(|ride| TRIES.iter().map(move |way| (ride, way)))
        .collect();
    let told = share(&jobs, |(ride, way)| (ride.ski)(hills, way));
    let rides = RIDES.iter().zip(told.chunks(TRIES.len()));
    rides
        .flat_map(|(ride, tries)| (0..tries[0].len()).map(move |k| one(ride.name, tries, k)))
        .collect()
}

fn one(ride: &'static str, tries: &[Vec<Number>], k: usize) -> Score {
    let first = tries[0][k];
    let n = tries.len() as f64;
    let values = tries.iter().map(|t| t[k].value);
    let now = values.clone().sum::<f64>() / n;
    let spread = (values.map(|v| (v - now) * (v - now)).sum::<f64>() / (n - 1.)).sqrt();
    Score {
        ride,
        name: first.name,
        unit: first.unit,
        now,
        spread,
        // Twice how sure the average is: a harmless change shuffles the tries that much.
        room: (2. * spread / n.sqrt()).max(first.notice),
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Expected {
    ride: String,
    /// For the reader of the file.
    #[serde(rename = "about")]
    _about: String,
    numbers: Vec<Range>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Range {
    name: String,
    #[serde(rename = "unit")]
    _unit: String,
    #[serde(rename = "now")]
    _now: f64,
    /// How far the tries lay apart when the range was made.
    #[serde(rename = "spread")]
    _spread: f64,
    range: (f64, f64),
}

/// The scores beside what `text`, a file like [`EXPECTED`], expects.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// One line for each number, for people.
    pub table: String,
    /// One sentence for each number that has left its range.
    pub wrong: Vec<String>,
}

pub fn compare(scores: &[Score], text: &str) -> Result<Report, String> {
    let expected: Vec<Expected> = ron::from_str(text).map_err(|e| format!("feel.ron: {e}"))?;
    let mut ranges: Vec<_> = (expected.iter())
        .flat_map(|e| e.numbers.iter().map(move |n| (&e.ride, n)))
        .collect();
    let mut out = Report::default();
    let mut last = "";
    for s in scores {
        if s.ride != last {
            _ = writeln!(out.table, "{}", s.ride);
            last = s.ride;
        }
        let at = (ranges.iter()).position(|(ride, n)| *ride == s.ride && n.name == s.name);
        let Some((_, Range { range, .. })) = at.map(|i| ranges.remove(i)) else {
            out.wrong
                .push(format!("{}: {} is not in feel.ron", s.ride, s.name));
            continue;
        };
        let now = digits(s.now, s.room);
        let [low, high] = [range.0, range.1].map(|v| digits(v, s.room));
        // As it is written, so that a number on the edge reads right.
        let value: f64 = now.parse().map_err(|_| format!("{now} is no number"))?;
        let inside = (range.0..=range.1).contains(&value);
        _ = writeln!(
            out.table,
            "  {:<34} {now:>8} {:<8} expected {low} to {high}{}",
            s.name,
            s.unit,
            if inside { "" } else { "   <-- moved" }
        );
        if !inside {
            out.wrong.push(format!(
                "{}: {} {now} {}, expected {low} to {high}",
                s.ride, s.name, s.unit
            ));
        }
    }
    for (ride, n) in ranges {
        out.wrong
            .push(format!("{ride}: {} is measured no more", n.name));
    }
    Ok(out)
}

/// As many digits as matter for a number that may move by `room`.
fn digits(value: f64, room: f64) -> String {
    let places = match room {
        r if r < 0.02 => 3,
        r if r < 0.2 => 2,
        r if r < 5. => 1,
        _ => 0,
    };
    let text = format!("{value:.places$}");
    // No "-0.0".
    if text.trim_start_matches(['-', '0', '.']).is_empty() {
        format!("{:.places$}", 0.)
    } else {
        text
    }
}

/// The scores as a new `data/feel.ron`.
pub fn write(scores: &[Score]) -> String {
    let mut out = String::from(
        "// How the game skis, in numbers a player would feel. docs/feel.md explains them.\n\
         // `cargo xtask feel` compares the game with this file. After a change that is meant to be\n\
         // felt, `cargo xtask feel --write` rewrites it, and it goes into the same commit.\n[\n",
    );
    for ride in RIDES {
        _ = writeln!(out, "    (");
        _ = writeln!(out, "        ride: {:?},", ride.name);
        _ = writeln!(out, "        about: {:?},", ride.about);
        _ = writeln!(out, "        numbers: [");
        for s in scores.iter().filter(|s| s.ride == ride.name) {
            // Nothing that is counted from nothing goes below it.
            let least = if s.now < 0. { f64::MIN } else { 0. };
            let [now, spread, low, high] =
                [s.now, s.spread, (s.now - s.room).max(least), s.now + s.room]
                    .map(|v| digits(v, s.room));
            _ = writeln!(
                out,
                "            (name: {:?}, unit: {:?}, now: {now}, spread: {spread}, range: ({low}, {high})),",
                s.name, s.unit
            );
        }
        _ = writeln!(out, "        ],\n    ),");
    }
    out + "]\n"
}
