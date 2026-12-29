//! Slalom is an instruction to change edges, never a collision object.
//! Lay it over the finished hill so jumps, landings and rails keep their room.
use super::{Chart, Slope, chart::Accent, line::WINDOW, player::LEAD, slope::PACE};
use firn_sim::terrain::Terrain;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    Left,
    Right,
}

impl Side {
    pub fn sign(self) -> f64 {
        match self {
            Self::Left => -1.,
            Self::Right => 1.,
        }
    }

    fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

#[derive(Default)]
pub(super) struct Stick(Option<Side>);

impl Stick {
    /// Count a fresh push or a direct reversal. A small tremor at the
    /// threshold and a held turn should each make just one input.
    pub fn tap(&mut self, x: f64) -> Option<Side> {
        if x.abs() < 0.16 {
            self.0 = None;
        }
        if x.abs() < 0.29 {
            return None;
        }
        let side = if x < 0. { Side::Left } else { Side::Right };
        (self.0.replace(side) != Some(side)).then_some(side)
    }
}

pub(super) fn place(chart: &mut Chart, hill: &Slope, duration: f64) {
    // The skier passes the lip slightly behind the music clock and a
    // pop off a box can stay in the air past its end. Allow for both.
    let mut blocked = hill
        .flights
        .iter()
        .map(|f| f.lip - 0.60 * PACE..=f.catch + 0.96 * PACE)
        .chain(
            hill.rails()
                .iter()
                .map(|r| r.at(0.).p.z - 0.57 * PACE..=r.at(r.length()).p.z + 1.36 * PACE),
        )
        .collect::<Vec<_>>();
    blocked.sort_by(|a, b| a.start().total_cmp(b.start()));
    let mut clear = Vec::new();
    let mut section = 0;
    for &at in &chart.beats {
        let z = (at + LEAD) * PACE;
        while blocked.get(section).is_some_and(|band| *band.end() < z) {
            section += 1;
        }
        if at + WINDOW > duration || blocked.get(section).is_some_and(|band| band.contains(&z)) {
            continue;
        }
        if clear.last().is_none_or(|&prev| at - prev >= 2. * WINDOW) {
            clear.push(at);
        }
    }

    let mut gates = Vec::new();
    let mut side = Side::Left;
    // Always preview at least a pair. Leave isolated attacks open for
    // freestyle carving and don't give two turns overlapping windows.
    for group in clear
        .chunk_by(|a, b| b - a <= 1.32)
        .filter(|g| g.len() >= 2)
    {
        for &at in group {
            let light = chart.light(at);
            gates.push(Accent {
                at,
                strength: 0.76 + 0.24 * light.level,
                bright: light.bright,
                gate: Some(side),
            });
            side = side.other();
        }
    }
    let mut next = 0;
    chart.accents.retain(|cue| {
        while gates.get(next).is_some_and(|a| a.at < cue.at - 2. * WINDOW) {
            next += 1;
        }
        gates.get(next).is_none_or(|a| a.at > cue.at + 2. * WINDOW)
    });
    chart.accents.extend(gates);
    chart.accents.sort_by(|a, b| a.at.total_cmp(&b.at));
}
