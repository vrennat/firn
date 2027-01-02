//! Read only the skier's actual path. A pair is planted once on the
//! approach. It cannot move if the skier brakes, turns away or goes wide.
use super::{Line, Move, WINDOW, reach::Drift};
use crate::{
    Slope,
    chart::{Accent, Chart},
};
use firn_sim::{
    snapshot::{SkierMode, Snapshot},
    terrain::Terrain,
};
use glam::{DVec2, Vec3Swizzles};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gate {
    pub opened: f64,
    pub at: f64,
    pub center: DVec2,
    pub half: f64,
    pub right: bool,
    edged: bool,
    crossed: bool,
    pub knock: Option<Knock>,
}

/// The skier went through the flag on one side of a gate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Knock {
    pub at: f64,
    /// Where the inner pole of that flag stands.
    pub pole: DVec2,
    /// From the pole out over the cloth, along x: 1 or -1.
    pub side: f64,
}

impl Gate {
    const PREVIEW: f64 = 2.4;
    /// No gate shows up later than this before its beat. Until then keep
    /// looking for a place, this often.
    const LATEST: f64 = 1.3;
    const RETRY: f64 = 0.05;
    /// Until this long before it, only the other side will do after a pause.
    const PATIENT: f64 = 1.7;
    /// A split takes longer to read. It shows up between these two.
    const SPLIT: [f64; 2] = [2.5, 3.];
    /// The first split, and the time from one to the next.
    const FIRST: f64 = 8.;
    const APART_SPLITS: f64 = 32.;
    /// Gates stop for up to this long to make room for a split. If none
    /// fits, try again after a while.
    const PAUSE: f64 = 4.5;
    /// A gate just before a split leaves this much time for it.
    const ROOM: f64 = 1.5;
    const AGAIN: f64 = 12.;
    /// The gate behind a landing is there this long before the lip, and its beat
    /// comes this long after the skis are down.
    const BEFORE: [f64; 2] = [0.05, 0.2];
    const AFTER: [f64; 2] = [0.9, 2.];
    /// At this speed over the lip, m/s, a popped flight comes down so far past
    /// the catch, m, and so much farther for each m/s more.
    const LONG: [f64; 3] = [31., 12., 6.];
    /// Share of that speed kept on average until such a gate, and how much less
    /// of it for each m/s more and for the biggest jump.
    const KEPT: [f64; 3] = [0.965, 0.007, 0.025];
    pub const TAIL: f64 = 2. * WINDOW;
    /// The least time between two gates.
    const SPACING: f64 = 0.6;
    /// How long a skier may take to act on a gate and still make it, and
    /// how long both sides of a split stay possible.
    const NOTICE: f64 = 0.5;
    const CHOICE: f64 = 1.2;
    /// Speed and line jump about for this long after a landing or a rail.
    const SETTLE: f64 = 0.3;
    const LINK: f64 = 1.12;
    /// Nobody can plan further than this many gates ahead.
    const AHEAD: usize = 2;
    /// Clear snow from one gate to the next down the hill, m.
    const APART: f64 = 16.;
    /// A held turn passes at most this many gates after its first.
    const FOLLOW: u8 = 2;
    // Include the last crossing throughout its fade.
    pub const CAPACITY: usize = ((Self::PREVIEW + Self::TAIL) / Self::SPACING).ceil() as usize;

    fn new(opened: f64, at: f64, center: DVec2, half: f64, right: bool) -> Self {
        Self {
            opened,
            at,
            center,
            half,
            right,
            edged: false,
            crossed: false,
            knock: None,
        }
    }

    // The cloth hangs from the inner pole to a metre outside it. Allow for
    // the width of a body, and let a skier in the air pass over.
    fn knocked(&self, s: &Snapshot, hill: &Slope, now: f64) -> Option<Knock> {
        let off = s.com.x - self.center.x;
        let out = off.abs() - self.half;
        let over = s.com.y - hill.height(s.com.x, s.com.z);
        ((-0.35..1.35).contains(&out) && over < 2.8).then(|| Knock {
            at: now,
            pole: self.center + DVec2::X * off.signum() * self.half,
            side: off.signum(),
        })
    }
}

#[derive(Clone, Copy)]
struct Turn {
    at: f64,
    right: bool,
    // How many gates this turn has already passed.
    follow: u8,
}

// A left and a right gate share a beat. The rest of a side opens once the
// skier heads for it.
struct Split {
    times: [f64; 3],
    axes: [f64; 3],
    side: f64,
    next: usize,
}

impl Split {
    const HALF: f64 = 5.55;
    // From the glide line to the middle of each opening. The near poles
    // lead out, wider, and back in.
    const OUT: [f64; 3] = [7.4, 8.4, 7.4];

    fn gate(&self, i: usize, side: f64, z: f64, now: f64) -> Gate {
        let center = DVec2::new(self.axes[i] + side * Self::OUT[i], z);
        Gate::new(
            now,
            self.times[i],
            center,
            Self::HALF,
            (side < 0.) != (i == 2),
        )
    }
}

// Where the skier is and how they move, seen from above.
#[derive(Clone, Copy)]
struct At {
    now: f64,
    feet: DVec2,
    velocity: DVec2,
}

#[derive(Default)]
pub(super) struct Gates {
    next: usize,
    beat: usize,
    previous: Option<Turn>,
    fork_end: Option<f64>,
    // When the next split is due.
    due: f64,
    split: Option<Split>,
    drift: Drift,
    read: f64,
    // When the skis last came down onto open snow.
    landed: Option<f64>,
    // A beat that has no place for a gate yet, and when to look again.
    waiting: Option<Accent>,
    retry: Option<f64>,
    // The last jump that has a gate behind it, by its lip.
    beyond: f64,
    pub(super) open: Vec<Gate>,
}

impl Gates {
    #[cfg(test)]
    pub(super) fn ended_fork(&mut self, at: f64) {
        self.fork_end = Some(at);
        self.due = at + Gate::APART_SPLITS;
    }

    // Two sides of a split count as one.
    fn ahead(&self) -> usize {
        let mut times: Vec<_> = self
            .open
            .iter()
            .filter(|g| !g.crossed)
            .map(|g| g.at)
            .collect();
        times.dedup();
        times.len()
    }

    /// The skier is down. What stands on the snow stays there, and can still be earned
    /// once they are up again in time for it. The rest of a split does not open.
    pub(super) fn fallen(&mut self) {
        self.split = None;
    }

    // Merge the two clocks at the preview horizon. Keep the played
    // attack when it falls inside a beat's window. A detected metre
    // can fill in a dense mix, but cannot run on through a rest.
    fn cue(&mut self, chart: &Chart, until: f64) -> Option<Accent> {
        let attack = chart.accents.get(self.next);
        let next = attack.map_or(f64::INFINITY, |a| a.at);
        while let Some(&at) = chart.beats.get(self.beat) {
            if at >= next || at > until {
                break;
            }
            self.beat += 1;
            let e = chart.light(at);
            if next - at >= Gate::SPACING && e.presence > 0.6 && e.level > 0.12 {
                return Some(Accent {
                    at,
                    strength: e.level,
                    bright: e.bright,
                });
            }
        }
        let cue = attack.filter(|a| a.at <= until)?;
        self.next += 1;
        Some(*cue)
    }

    // The gates still ahead that the skier can make. One they have already
    // given up on does not hold the next back.
    fn coming(&self, now: f64, until: f64) -> Vec<Gate> {
        let mut gates: Vec<Gate> = Vec::new();
        for g in self.open.iter().filter(|g| !g.crossed && g.at < until) {
            // On a split, take the side the line leads to.
            if gates.last().is_some_and(|last| last.at == g.at) {
                continue;
            }
            gates.push(*g);
            if self.drift.through(now, &gates, 0., 1.).is_none() {
                gates.pop();
            }
        }
        gates
    }

    // Is there a gentle line through the gates still ahead and this one,
    // whether the skier cuts close to the poles or keeps well inside them?
    // Returns how far down the hill that line gets by the beat.
    fn reachable(&self, gate: &Gate, now: f64, wait: f64) -> Option<f64> {
        let mut gates = self.coming(now, gate.at);
        gates.push(*gate);
        let [close, inside] =
            [1., 0.3].map(|line| self.drift.through(now, &gates, wait, line).map(|d| d.z));
        Some((close? + inside?) / 2.)
    }

    // Is there time to look at both sides once any gate before is done?
    fn free(&self, at: At, cue: f64) -> bool {
        cue >= self.due.max(Gate::FIRST)
            && self
                .open
                .iter()
                .all(|g| g.crossed || cue - g.at >= Gate::ROOM)
            && self.ahead() < Gate::AHEAD
            && cue - at.now >= Gate::SPLIT[0]
    }

    // Offer a turn to either side of the glide line for a linked phrase.
    fn fork(&mut self, chart: &Chart, hill: &Slope, cue: f64, at: At, end: f64) -> bool {
        // Not while the skier sweeps across or holds a turn. By the time
        // they chose, one side would be gone or too late for its beat.
        if at.velocity.y < 28. || at.velocity.x.abs() > 6. || self.drift.hand.abs() > 2.5 {
            return false;
        }
        let mut look = Self {
            next: self.next,
            beat: self.beat,
            ..Default::default()
        };
        let mut times = [cue; 3];
        for i in 1..times.len() {
            let prev = times[i - 1];
            loop {
                let Some(next) = look.cue(chart, (prev + Gate::LINK).min(end - WINDOW)) else {
                    return false;
                };
                if next.at - prev + 1e-9 >= Gate::SPACING {
                    times[i] = next.at;
                    break;
                }
            }
        }
        // Centre it on the line of a skier who has not made up their mind.
        let coming = self.coming(at.now, cue);
        let (middle, from) = match coming.last() {
            Some(last) => match self.drift.through(at.now, &coming, 0., 1.) {
                Some(drift) => (drift, last.at),
                None => return false,
            },
            None => (self.drift.hold(Gate::CHOICE), at.now + Gate::CHOICE),
        };
        if middle.speed.abs() > 5. {
            return false;
        }
        let split = Split {
            times,
            axes: times.map(|t| middle.glide(t - from).x),
            side: 0.,
            next: 1,
        };
        let z = middle.glide(cue - from).z;
        let mut pair = [1., -1.].map(|side| split.gate(0, side, z, at.now));
        // A turn to either side takes some speed off that glide.
        let [Some(a), Some(b)] = pair.map(|g| self.reachable(&g, at.now, Gate::CHOICE)) else {
            return false;
        };
        for g in &mut pair {
            g.center.y = (a + b) / 2.;
        }
        if !pair
            .iter()
            .all(|g| open_snow(hill, at.feet, g.center, g.half))
        {
            return false;
        }
        self.open.extend(pair);
        self.fork_end = Some(times[2]);
        self.due = times[2] + Gate::APART_SPLITS;
        self.split = Some(split);
        self.previous = None;
        true
    }

    // Open the rest of a side as soon as the skier's line leads into it.
    fn choose(&mut self, hill: &Slope, at: At) {
        let At {
            now,
            feet,
            velocity,
        } = at;
        let Some(mut split) = self.split.take() else {
            return;
        };
        let left = split.times[0] - now;
        if split.side == 0. {
            if left <= 0. {
                // Straight down the middle. Carry on with single gates.
                self.fork_end = Some(split.times[0]);
                return;
            }
            let off = feet.x + velocity.x * left - split.axes[0];
            if (off.abs() - Split::OUT[0]).abs() < Split::HALF - 0.5 {
                split.side = off.signum();
            }
        }
        while split.side != 0. && split.next < split.times.len() {
            let i = split.next;
            let lead = split.times[i] - now;
            if lead < Gate::LATEST {
                self.fork_end = Some(split.times[i - 1]);
                return;
            }
            // Too far ahead to tell where the skier will be on that beat.
            if lead > Gate::PREVIEW {
                break;
            }
            let coming = self.coming(now, split.times[i]);
            let from = self.drift.through(now, &coming, 0., 1.);
            let start = coming.last().map_or(now, |g| g.at);
            let z = from.unwrap_or(self.drift).glide(split.times[i] - start).z;
            let gate = split.gate(i, split.side, z, now);
            if self.open.len() >= Gate::CAPACITY
                || self.reachable(&gate, now, Gate::NOTICE).is_none()
                || !open_snow(hill, feet, gate.center, gate.half)
            {
                break;
            }
            self.open.push(gate);
            split.next += 1;
        }
        if split.next < split.times.len() {
            self.split = Some(split);
        }
    }

    // Somebody in the air cannot look for a gate and steer to it. Set the one
    // behind the landing while they come straight at the lip. It stays there,
    // also if they turn away from the jump after all.
    fn land(&mut self, chart: &Chart, hill: &Slope, at: At, end: f64) {
        let Some(f) = hill.flights.iter().find(|f| f.lip > at.feet.y) else {
            return;
        };
        let pace = at.velocity.y;
        let lip = (f.lip - at.feet.y) / pace;
        let over = at.feet.x + at.velocity.x * lip;
        if f.lip <= self.beyond
            || !(Gate::BEFORE[0]..Gate::BEFORE[1]).contains(&lip)
            || at.velocity.x.abs() > 5.
            || self.drift.hand.abs() > 2.5
            || f.kicker(over) < 0.5
            || self.open.iter().any(|g| g.center.y > f.lip)
            || self.open.len() >= Gate::CAPACITY
        {
            return;
        }
        // Air and landing take more from a fast skier than from a slow one.
        let [usual, past, farther] = Gate::LONG;
        let [most, less, big] = Gate::KEPT;
        let kept = (most - less * (pace - usual) - big * f.size).clamp(0.88, 1.);
        let long = (past + farther * (pace - usual)).max(-10.);
        let down = at.now + lip + (f.catch + long - f.lip) / (pace * kept);
        let mut look = Self {
            next: self.next,
            beat: self.beat,
            ..Default::default()
        };
        while let Some(cue) = look.cue(chart, (down + Gate::AFTER[1]).min(end - WINDOW)) {
            if cue.at < down + Gate::AFTER[0] {
                continue;
            }
            let time = cue.at - at.now;
            let line = at.feet + DVec2::new(at.velocity.x, pace * kept) * time;
            let right = self.previous.is_some_and(|last| !last.right);
            // Wider than others and close to the line, for a flight that drifts.
            let half = 7.2 - 0.8 * f64::from(cue.strength);
            let side = if right { -1. } else { 1. };
            let center = DVec2::new(line.x + side * (half + 0.3), line.y);
            let clear = f.catch + 30.;
            if center.y < clear || !open_snow(hill, DVec2::new(line.x, clear), center, half) {
                continue;
            }
            self.open
                .push(Gate::new(at.now, cue.at, center, half, right));
            self.previous = Some(Turn {
                at: cue.at,
                right,
                follow: 0,
            });
            (self.next, self.beat) = (look.next, look.beat);
            (self.waiting, self.retry) = (None, None);
            break;
        }
        // One look at each jump. A gate must not come and go with the line.
        self.beyond = f.lip;
    }

    // Turn the other way if there is time and clear snow for it, or else
    // the same way again. Leave the beat empty if a gentle line has room
    // for neither. Going straight on from the gate before never scores.
    fn place(&self, hill: &Slope, cue: Accent, at: At, gap: f64) -> Option<(Turn, Gate)> {
        // Glide on from the last gate the skier can make, or from here.
        let coming = self.coming(at.now, cue.at);
        let (from, start) = match coming.last() {
            Some(last) => (self.drift.through(at.now, &coming, 0., 1.)?, last.at),
            None => (self.drift, at.now),
        };
        let end = from.glide(cue.at - start);
        let axis = DVec2::new(end.x, end.z);
        // All the extra width lies beyond the glide line.
        let half = 6.1 - 0.8 * f64::from(cue.strength) + if gap < 1.6 { 0.8 } else { 0. };
        let reach = if gap < Gate::LINK {
            0.35 + 0.37 * f64::from(cue.bright)
        } else {
            1.2 + f64::from(cue.bright)
        };
        let other = self.previous.is_some_and(|last| !last.right);
        [other, !other].into_iter().find_map(|right| {
            let follow = match self.previous {
                Some(last) if last.right == right => last.follow + 1,
                _ => 0,
            };
            let side = if right { -1. } else { 1. };
            let center = axis + DVec2::X * (side * (half + reach));
            let mut gate = Gate::new(at.now, cue.at, center, half, right);
            // Put it where that line is on the beat.
            gate.center.y = self.reachable(&gate, at.now, Gate::NOTICE)?;
            let center = gate.center;
            // With time to turn, hold out for the other side for a while.
            let patient = gap < Gate::LINK || cue.at - at.now < Gate::PATIENT;
            (follow <= Gate::FOLLOW
                && (follow == 0 || patient)
                && self
                    .open
                    .iter()
                    .all(|g| (center.y - g.center.y).abs() > Gate::APART)
                && open_snow(hill, at.feet, center, half))
            .then_some((
                Turn {
                    at: cue.at,
                    right,
                    follow,
                },
                gate,
            ))
        })
    }
}

/// Up to this share of a jump's height, its flank is snow for a gate like any
/// other. Between two big jumps side by side there would be no room without it.
const FLANK: f64 = 0.3;

// Reserve the path to both panels, including the metre of cloth
// outside each scoring pole. A feature only claims its own side.
pub(super) fn open_snow(hill: &Slope, feet: DVec2, center: DVec2, half: f64) -> bool {
    let z = center.y;
    let low = feet.x.min(center.x - half - 1.);
    let high = feet.x.max(center.x + half + 1.);
    if hill.crosses_drift(low, high, z) {
        return false;
    }
    // Where the skier is on the way there, with some room to each side. Only what
    // lies on that line, or at the gate itself, is in the way.
    let way = |from: f64, to: f64| {
        let [a, b] = [from, to].map(|q| {
            let u = ((q - feet.y) / (z - feet.y).max(1.)).clamp(0., 1.);
            let x = feet.x + u * (center.x - feet.x);
            let room = 3. + u * (half - 2.);
            [x - room, x + room]
        });
        [a[0].min(b[0]), a[1].max(b[1])]
    };
    // At speed the skier can still be beside a feature even when the
    // gate is past its 30 m runout. Reserve the whole way to the gate.
    let start = feet.y.min(z - 30.);
    let jump = hill.flights.partition_point(|f| f.catch < start);
    if let Some(f) = hill.flights.get(jump)
        && f.lip - z < 32.
    {
        let [low, high] = way(f.lip - 32., f.catch + 30.);
        if f.kicker(f.near(0.5 * (low + high)).clamp(low, high)) > FLANK {
            return false;
        }
    }
    let rail = hill.forks.partition_point(|f| f.end < start);
    for f in hill.forks[rail..].iter().take_while(|f| f.lip - z < 27.) {
        let [low, high] = way(f.lip - 27., f.end + 30.);
        // The side hit extends out from the box on one side. On the
        // other, allow for the largest bend over the whole approach.
        let middle = 0.5 * (low + high);
        let axis = hill.arc.near(middle, z);
        let bend = hill.arc.width.abs() * hill.arc.frequency * (z - feet.y);
        // `side` points away from the side hit.
        let [near, far] = [crate::fork::LIP_HALF + bend, crate::fork::SIDE[1] + bend];
        let [from, to] = if f.side > 0. {
            [axis - far, axis + near]
        } else {
            [axis - near, axis + far]
        };
        if low <= to && high >= from {
            return false;
        }
    }
    true
}

// Is there likely to be room for both sides of a split and what follows?
fn wide_snow(hill: &Slope, feet: DVec2, velocity: DVec2, lead: f64) -> bool {
    let half = Split::OUT[1] + Split::HALF;
    [lead, lead + 2. * Gate::LINK]
        .into_iter()
        .all(|t| open_snow(hill, feet, feet + velocity * t, half))
}

/// Where a skier goes on to from a gate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Onward {
    /// When this became known.
    pub since: f64,
    pub right: bool,
}

/// To which side of this gate the next one lies. None if it is nearly straight
/// ahead, if there is a choice, or if it came too late to read before this one.
fn onward(open: &[Gate], gate: &Gate) -> Option<Onward> {
    const READ: f64 = 0.8;
    const STRAIGHT: f64 = 3.;
    let after = || open.iter().filter(|g| g.at > gate.at + 0.01);
    let next = after().min_by(|a, b| a.at.total_cmp(&b.at))?;
    if after().filter(|g| (g.at - next.at).abs() < 0.01).count() > 1 || gate.at - next.opened < READ
    {
        return None;
    }
    let across = next.center.x - gate.center.x;
    (across.abs() >= STRAIGHT).then_some(Onward {
        since: next.opened.max(gate.opened),
        right: across < 0.,
    })
}

impl Line {
    pub fn gates(&self) -> &[Gate] {
        &self.gates.open
    }

    pub fn onward(&self, gate: &Gate) -> Option<Onward> {
        onward(&self.gates.open, gate)
    }

    /// Called after each solver tick on the generated ridge only.
    pub fn read_gates(&mut self, s: &Snapshot, hill: &Slope) {
        let now = self.time;
        let feet = (s.skis[0].pose.p.xz() + s.skis[1].pose.p.xz()) * 0.5;
        let gates = &mut self.gates;
        // The opening stays visible just past the bindings. Even a miss
        // consumes the crossing, so traversing back cannot earn it later.
        gates
            .open
            .retain(|g| now < g.at + Gate::TAIL && feet.y < g.center.y + 7.);
        let mut scored = None;
        for gate in gates.open.iter_mut().filter(|g| !g.crossed) {
            // A light edge can line up the next pair without sweeping
            // far enough for its own carve award.
            let pressure = self.carves.pressure;
            gate.edged |=
                now >= gate.opened && pressure.abs() > 0.1 && (pressure > 0.) == gate.right;
            if feet.y < gate.center.y {
                continue;
            }
            gate.crossed = true;
            gate.knock = gate.knocked(s, hill, now);
            self.knock = gate.knock.or(self.knock);
            if gate.edged
                && s.velocity.z > 0.
                && s.mode == SkierMode::Skiing
                && !s.grind.on
                && (now - gate.at).abs() <= WINDOW
                && s.skis.iter().any(|k| k.load > 20.)
                && s.skis
                    .iter()
                    .all(|k| (k.pose.p.x - gate.center.x).abs() < gate.half)
            {
                scored = Some(now - gate.at);
            }
        }
        if let Some(offset) = scored {
            self.link(Move::Gate, feet, None, 0.);
            // A beat between attacks has its own timing verdict.
            if let Some(link) = &mut self.last {
                link.offset = offset;
            }
            self.last_gate = self.last;
        }
        let gates = &mut self.gates;
        gates
            .drift
            .read(feet, s.velocity.xz(), s.control.stick, now - gates.read);
        gates.read = now;
        if s.mode != SkierMode::Skiing || s.grind.on || s.skis.iter().all(|k| k.load < 20.) {
            gates.landed = Some(now);
        }
        if gates.landed.is_some_and(|at| now - at < Gate::SETTLE) || s.velocity.z < 12. {
            return;
        }
        let at = At {
            now,
            feet,
            velocity: s.velocity.xz(),
        };
        gates.choose(hill, at);
        gates.land(&self.chart, hill, at, self.duration);
        if gates.retry.is_some_and(|at| now < at) {
            return;
        }
        let far = now + Gate::SPLIT[1];
        let horizon = if gates.free(at, far) {
            far
        } else {
            now + Gate::PREVIEW
        };
        let mut tried = gates.waiting.map(|cue| cue.at);
        while gates.ahead() < Gate::AHEAD
            && let Some(cue) = gates
                .waiting
                .take()
                .or_else(|| gates.cue(&self.chart, horizon))
        {
            let lead = cue.at - now;
            let tried = tried.take().is_some_and(|at| at == cue.at);
            if lead < Gate::LATEST
                || cue.at + WINDOW > self.duration
                || gates.open.len() >= Gate::CAPACITY
                || gates
                    .fork_end
                    .is_some_and(|end| cue.at < end + Gate::SPACING)
            {
                continue;
            }
            let gap = gates
                .previous
                .map_or(f64::INFINITY, |last| cue.at - last.at);
            if gap < Gate::SPACING {
                continue;
            }
            let due = gates.due.max(Gate::FIRST);
            if cue.at >= due {
                if !wide_snow(hill, feet, s.velocity.xz(), lead) {
                    gates.due = cue.at + Gate::SPACING;
                } else if cue.at > due + Gate::PAUSE {
                    gates.due = cue.at + Gate::AGAIN;
                } else if gates.free(at, cue.at) {
                    if !gates.fork(&self.chart, hill, cue.at, at, self.duration) {
                        gates.waiting = Some(cue);
                        gates.retry = Some(now + Gate::RETRY);
                    }
                    break;
                } else if !tried {
                    continue;
                }
                // It had its chance to become a split. Show a single gate.
            }
            let place = gates.place(hill, cue, at, gap);
            let Some((turn, gate)) = place.filter(|_| lead <= Gate::PREVIEW) else {
                gates.waiting = Some(cue);
                gates.retry = Some(now + Gate::RETRY);
                break;
            };
            gates.open.push(gate);
            gates.previous = Some(turn);
            debug_assert!(gates.open.len() <= Gate::CAPACITY);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Song;

    const SPEED: f64 = 35.;

    // A silent song has no jumps and no boxes, so only the skier sets the limits.
    fn hill() -> Slope {
        let song = Song {
            rate: 8000,
            frames: vec![[0; 2]; 12 * 8000],
        };
        Slope::new(&mut Chart::read(&song), 12., 7)
    }

    fn at(across: f64) -> (Gates, At) {
        let at = At {
            now: 2.,
            feet: DVec2::new(-180., 200.),
            velocity: DVec2::new(across, SPEED),
        };
        let mut gates = Gates::default();
        gates.drift.read(at.feet, at.velocity, 0., 0.);
        (gates, at)
    }

    fn cue(at: f64) -> Accent {
        Accent {
            at,
            strength: 0.72,
            bright: 0.4,
        }
    }

    #[test]
    fn a_gate_never_asks_for_more_than_an_easy_turn() {
        let hill = hill();
        for across in [-12., -6., 0., 6., 12.] {
            let mut placed = 0;
            for lead in [0.6, 1., 1.3, 1.7, 2., 2.4] {
                let (gates, at) = at(across);
                let Some((_, gate)) = gates.place(&hill, cue(at.now + lead), at, f64::INFINITY)
                else {
                    assert!(lead < 2., "no room in {lead} s at {across} m/s");
                    continue;
                };
                placed += 1;
                // Glide for half a second, then an even push to the near pole.
                let glide = at.feet.x + across * lead;
                let side = if gate.right { -1. } else { 1. };
                let push = (gate.center.x - glide) * side - gate.half;
                assert!(push > 0., "straight on would do at {across}, {lead}");
                let ease = 2. * push / (lead - Gate::NOTICE).powi(2);
                assert!(ease < 5.5, "{ease:.1} m/s² at {across} m/s, {lead} s");
            }
            assert!(placed >= 2);
        }
    }

    #[test]
    fn the_next_gate_counts_on_the_one_before() {
        let hill = hill();
        let (mut gates, at) = at(0.);
        let (turn, first) = gates
            .place(&hill, cue(at.now + 1.6), at, f64::INFINITY)
            .unwrap();
        gates.open.push(first);
        gates.previous = Some(turn);
        // The same skier could make it with nothing in between.
        let next = first.at + 0.8;
        let (_, second) = gates.place(&hill, cue(next), at, 0.8).unwrap();
        assert!(gates.reachable(&second, at.now, Gate::NOTICE).is_some());
        assert!(second.center.y - first.center.y > Gate::APART);
        // Nobody gets from the far side of one gate to here.
        let far = DVec2::X * if first.right { 24. } else { -24. };
        let jump = Gate::new(at.now, next, second.center + far, second.half, !first.right);
        assert!(gates.reachable(&jump, at.now, Gate::NOTICE).is_none());
    }

    #[test]
    fn both_sides_of_a_split_wait_a_second_for_a_choice() {
        let hill = hill();
        let mut chart = Chart::read(&Song {
            rate: 8000,
            frames: vec![[0; 2]; 12 * 8000],
        });
        chart.beats.clear();
        chart.accents = [5., 6., 7.].map(cue).into();
        let (mut gates, at) = at(1.5);
        assert!(gates.fork(&chart, &hill, 5., at, 12.));
        let [a, b] = gates.open[..] else {
            panic!("only the first pair may show");
        };
        assert_eq!((a.at, a.center.y), (b.at, b.center.y));
        assert_ne!(a.right, b.right);
        for g in [a, b] {
            let mut lone = Gates {
                drift: gates.drift,
                ..Default::default()
            };
            assert!(lone.reachable(&g, at.now, 1.).is_some());
            // The middle between them is neither.
            lone.drift.speed = 0.;
            assert!((g.center.x - (at.feet.x + 1.5 * 3.)).abs() > g.half);
        }
    }
}

#[test]
fn an_arrow_points_to_the_next_gate_or_not_at_all() {
    let gate = |opened, at, x| Gate::new(opened, at, DVec2::new(x, 30. * at), 6., true);
    let first = gate(0., 2., 0.);
    let way = |others: &[Gate]| {
        let mut open = vec![first];
        open.extend(others);
        onward(&open, &first).map(|o| o.right)
    };
    assert_eq!(way(&[gate(1., 3., -9.)]), Some(true));
    assert_eq!(way(&[gate(1., 3., 9.), gate(1., 4., -9.)]), Some(false));
    assert_eq!(way(&[]), None);
    assert_eq!(way(&[gate(1., 3., 2.)]), None, "nearly straight ahead");
    assert_eq!(way(&[gate(1.5, 3., 9.)]), None, "too late to read");
    assert_eq!(
        way(&[gate(1., 3., 7.), gate(1., 3., -7.)]),
        None,
        "a choice"
    );
}
