//! Pass through a fixed opening on the snow. The posts cannot trip a skier.
//! Lay it over the finished hill so jumps, landings and rails keep their room.
use super::{Chart, Slope, chart::Accent, line::WINDOW, player::LEAD, slope::PACE};
use firn_sim::terrain::Terrain;
use glam::DVec2;

// Distances in metres from the path down the valley. Both the inner
// pole and the outer banner sit on the same plane as the scoring line.
pub(super) const INNER: f64 = 1.25;
pub(super) const OUTER: f64 = 4.55;
const APPROACH: f64 = 1.4;
const SWEEP: f64 = 0.78;

pub(super) fn plane(at: f64) -> f64 {
    // At cruise the bindings trail a frictionless skier by about 2 m.
    (at + LEAD) * PACE - 2.1
}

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
pub(super) struct Trace {
    previous: Option<DVec2>,
    approach: [Vec<(f64, f64)>; 2],
    held: Option<Side>,
    pressed_at: Option<f64>,
}

impl Trace {
    pub fn interrupt(&mut self, steer: f64) {
        self.previous = None;
        self.pressed_at = None;
        for side in &mut self.approach {
            side.clear();
        }
        self.push(steer);
    }

    // Require another deliberate edge after a box, lift or long hold.
    // Moving straight across neutral into the other turn also counts.
    fn push(&mut self, x: f64) -> bool {
        if x.abs() < 0.13 {
            self.held = None;
        }
        if x.abs() < 0.24 {
            return false;
        }
        let side = if x > 0. { Side::Right } else { Side::Left };
        self.held.replace(side) != Some(side)
    }

    /// Coordinates are across the bent course (positive to screen
    /// right) and down it. Judge the actual crossing between solver
    /// ticks, never the player's position after passing the pole.
    pub fn pass(
        &mut self,
        now: f64,
        point: DVec2,
        steer: f64,
        cue: Option<Accent>,
    ) -> Option<Side> {
        let before = self.previous.replace(point);
        if self.push(steer) {
            self.pressed_at = Some(now);
        }
        // The stick can change sides before the skis finish the old
        // carve. Follow the inward roll, but keep the original clock.
        if let (Some(press), Some(side)) = (self.pressed_at, self.held)
            && now - press <= 0.25
            && point.x * side.sign() < INNER
        {
            let starts = &mut self.approach[usize::from(side == Side::Right)];
            let inward = |x: f64| (point.x - x) * side.sign() < 0.;
            if starts.last().is_none_or(|&(t, x)| t != press || inward(x)) {
                // Keep longer, unexpired traverses through small corrections.
                starts.retain(|&(since, x)| {
                    now - since <= APPROACH && (point.x - x) * side.sign() > 0.
                });
                starts.push((press, point.x));
            }
        }
        let before = before?;
        let target = cue?;
        let side = target.gate?;
        let z = plane(target.at);
        if before.y >= z || point.y < z {
            return None;
        }
        let x = before.lerp(point, (z - before.y) / (point.y - before.y)).x;
        let valid = self.lined_up(now, x, side);
        self.approach[usize::from(side == Side::Right)].clear();
        if self.held == Some(side) {
            self.pressed_at = None;
        }
        valid.then_some(side)
    }

    // The HUD and the crossing judge agree about whether the skier
    // has traversed into this opening on a fresh edge.
    pub fn lined_up(&self, now: f64, x: f64, side: Side) -> bool {
        (INNER..=OUTER).contains(&(x * side.sign()))
            && self.approach[usize::from(side == Side::Right)]
                .iter()
                .any(|&(since, start)| now - since <= APPROACH && (x - start) * side.sign() >= 0.75)
    }
}

pub(super) fn place(chart: &mut Chart, hill: &Slope, duration: f64) -> Vec<f64> {
    // The skier passes the lip slightly behind the music clock and a
    // pop off a box can stay in the air past its end. Allow for both.
    let mut blocked = hill
        .flights
        .iter()
        .map(|f| f.lip - 0.75 * PACE..=f.catch + 1.20 * PACE)
        .chain(
            hill.rails()
                .iter()
                .map(|r| r.at(0.).p.z - 0.90 * PACE..=r.at(r.length()).p.z + 1.31 * PACE),
        )
        .collect::<Vec<_>>();
    blocked.sort_by(|a, b| a.start().total_cmp(b.start()));
    let mut clear = Vec::new();
    let mut section = 0;
    for &at in &chart.beats {
        let z = plane(at);
        while blocked.get(section).is_some_and(|band| *band.end() < z) {
            section += 1;
        }
        if at + WINDOW > duration || blocked.get(section).is_some_and(|band| band.contains(&z)) {
            continue;
        }
        // Leave a full sweep from one side to the other. On faster
        // tracks the intervening pulse falls under the edge change.
        if clear.last().is_none_or(|&prev| at - prev >= SWEEP) {
            clear.push(at);
        }
    }

    let mut gates = Vec::new();
    let mut side = Side::Left;
    // Always preview at least a pair. Leave isolated attacks open for
    // freestyle carving and don't give two turns overlapping windows.
    for group in clear
        .chunk_by(|a, b| b - a <= 1.52)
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
    let turns = gates.iter().map(|a| a.at + LEAD).collect();
    chart.accents.extend(gates);
    chart.accents.sort_by(|a, b| a.at.total_cmp(&b.at));
    turns
}
