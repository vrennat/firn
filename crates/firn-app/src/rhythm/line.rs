//! Read the skier after physics. The line has no write access to the
//! simulation, replay, progression, snow, camera or run clock.
use super::chart::{Accent, Chart};
use super::player::LEAD;
use super::slalom::{Side, Trace};
use super::slope::Bends;
use firn_sim::{
    grind::Exit,
    skier::{Landed, Trick},
    snapshot::{SimEvent, SkierMode, Snapshot},
};
use glam::{DVec2, Vec3Swizzles};

mod rotations;

pub(super) const WINDOW: f64 = 0.18;
pub(super) const PREVIEW: f64 = 2.4;
// Sim only confirms departure after 120 ms clear of the snow. Judge the lip.
const TAKEOFF_DELAY: f64 = 0.12;
const RAIL_BONUS: usize = 150;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Move {
    Gate(Side),
    Carve,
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
            Self::Carve => 100,
            Self::Gate(_) | Self::Launch | Self::Grind => 200,
            Self::Slide | Self::Land | Self::Spin => 300,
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
pub(super) struct Link {
    pub at: f64,
    pub offset: f64,
    pub action: Move,
    // A slide with a measured turn keeps the ordinary rail effects.
    pub rail_spin: Option<u16>,
    pub points: usize,
    pub point: DVec2,
}

/// Physical snow contact is independent of the timing verdict. Even
/// between scoring beats the skier should feel how hard they came down.
#[derive(Clone, Copy, Debug)]
pub(super) struct Impact {
    pub at: f64,
    pub point: DVec2,
    pub strength: f32,
}

pub(super) struct Line {
    pub chart: Chart,
    pub time: f64,
    pub duration: f64,
    pub direction: DVec2,
    pub speed: f64,
    pub chain: usize,
    pub best: usize,
    pub hits: usize,
    pub gates_hit: usize,
    pub gates_total: usize,
    pub score: usize,
    pub last: Option<Link>,
    pub impact: Option<Impact>,
    rail_bonus: Option<Link>,
    turns: rotations::Turns,
    next: usize,
    last_gate_hit: Option<usize>,
    right: Option<bool>,
    trace: Trace,
    in_flight: bool,
    grabbed_at: Option<f64>,
}

impl Line {
    pub fn new(chart: Chart, duration: f64) -> Self {
        Self {
            gates_total: chart.accents.iter().filter(|a| a.gate.is_some()).count(),
            gates_hit: 0,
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
            impact: None,
            rail_bonus: None,
            turns: Default::default(),
            next: 0,
            last_gate_hit: None,
            right: None,
            trace: Trace::default(),
            in_flight: false,
            grabbed_at: None,
        }
    }

    // A between-beat spin is visible without replacing a pending landing
    // verdict or a link that can still be upgraded by the dismount.
    pub fn latest_award(&self) -> Option<Link> {
        self.rail_bonus
            .filter(|bonus| self.last.is_none_or(|last| bonus.at > last.at))
            .or(self.last)
    }

    pub fn upcoming(&self) -> impl Iterator<Item = Accent> + '_ {
        self.chart.accents[self.next..]
            .iter()
            .copied()
            .skip_while(|a| a.at < self.time - WINDOW)
            .take_while(|a| a.at <= self.time + PREVIEW)
    }

    /// Don't leave an old “On beat” in the score strip after a miss.
    pub fn missed_gate(&self) -> Option<Side> {
        let index = self.next.checked_sub(1)?;
        let cue = self.chart.accents.get(index)?;
        if self.time - cue.at > 0.72 || self.last_gate_hit == Some(index) {
            return None;
        }
        cue.gate
    }

    /// Hold the verdict from the actual crossing, including the last
    /// few milliseconds of the late window. Never show a spent post twice.
    pub fn gate_cue(&self) -> Option<(f64, Side, bool)> {
        if let Some(link) = self.last
            && let Move::Gate(side) = link.action
        {
            let dt = link.at - link.offset - self.time;
            if self.time - link.at < 0.14 || dt > -0.10 {
                return Some((dt, side, true));
            }
        }
        self.upcoming()
            .take_while(|a| a.at <= self.time + 1.12)
            .find_map(|a| Some((a.at - self.time, a.gate?, false)))
    }

    pub fn lined_up(&self, across: f64, side: Side, until_gate: f64) -> bool {
        self.trace
            .lined_up(self.time + until_gate.max(0.), across, side)
    }

    pub fn multiplier(&self) -> usize {
        1 + (self.chain.saturating_sub(1) / 3).min(5)
    }

    fn follow(&mut self, dt: f64, s: &Snapshot) {
        let velocity = s.velocity.xz();
        let heading = velocity.normalize_or(s.pelvis.forward().xz().normalize_or(DVec2::Y));
        // Turn the wave with the line of travel, not with a spinning body.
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

    fn edge(&mut self, s: &Snapshot) -> bool {
        if s.mode != SkierMode::Skiing || s.grind.on || s.control.stick.abs() < 0.08 {
            return false;
        }
        let [l, r] = s.skis;
        let load = l.load + r.load;
        let angle = (l.load * l.edge_angle + r.load * r.edge_angle) / load.max(1.);
        if load < 90. || angle.abs() < 0.075 || angle * s.control.edge_target <= 0. {
            return false;
        }
        let right = angle > 0.;
        self.right.replace(right) != Some(right)
    }

    pub fn step(&mut self, now: f64, s: &Snapshot) {
        self.riding(now, s, None);
    }

    pub fn riding(&mut self, now: f64, s: &Snapshot, steering: Option<(f64, Bends)>) {
        let dt = (now - self.time).clamp(0., 0.1);
        self.time = self.time.max(now);
        if self.impact.is_some_and(|hit| self.time - hit.at >= 0.8) {
            self.impact = None;
        }
        let lift = s.events.contains(&SimEvent::Takeoff);
        // Sim::notice counts the unloaded frames before confirming air.
        // Keep the cue available to that verdict only. All other actions
        // still use the normal timing window.
        let off_snow = !s.grind.on && s.skis.iter().all(|ski| ski.load <= 20.);
        let wait = if lift || off_snow || s.mode == SkierMode::Airborne {
            TAKEOFF_DELAY
        } else {
            0.
        };
        while self
            .chart
            .accents
            .get(self.next)
            .is_some_and(|a| self.time > a.at + WINDOW + if a.gate.is_none() { wait } else { 0. })
        {
            self.chain = 0;
            self.next += 1;
        }

        if s.mode == SkierMode::Crashed
            || s.events.iter().any(|e| {
                matches!(
                    e,
                    SimEvent::Restart
                        | SimEvent::Crash { .. }
                        | SimEvent::Trick {
                            landed: Landed::Bail,
                            ..
                        }
                )
            })
        {
            self.right = None;
            self.trace = Trace::default();
            if s.events.contains(&SimEvent::Restart) {
                self.impact = None;
            }
            self.last = None;
            self.rail_bonus = None;
            self.turns = Default::default();
            self.chain = 0;
            // The ridge is still drawn on a bail or a restart. A zero
            // projection axis paints a single contour over the entire slope.
            self.direction = DVec2::ZERO;
            self.follow(0., s);
            self.grabbed_at = None;
            self.in_flight = false;
            return;
        }
        self.follow(dt, s);
        if s.velocity.length_squared() < 9. {
            self.impact = None;
            self.turns = Default::default();
            self.trace = Trace::default();
            self.in_flight = false;
            self.grabbed_at = None;
            self.right = None;
            return;
        }

        // A player may be opening up for the landing on this very beat.
        // Accept a grab released a few frames early, only in the same air.
        if s.mode != SkierMode::Airborne || lift {
            self.grabbed_at = None;
        }
        if s.mode == SkierMode::Airborne && s.trick.grab.is_some() {
            self.grabbed_at = Some(self.time);
        }
        // Automatic steering can set a real edge. Only the player
        // can claim the turn for it.
        let carve = steering.is_none_or(|(x, _)| x.abs() > 0.08) && self.edge(s);
        let point = (s.skis[0].pose.p.xz() + s.skis[1].pose.p.xz()) * 0.5;
        let pass = if let Some((stick, arc)) = steering
            && s.mode == SkierMode::Skiing
            && !s.grind.on
        {
            let across = arc.x(point.y) - point.x;
            self.trace.pass(
                self.time,
                DVec2::new(across, point.y),
                stick,
                self.chart.accents.get(self.next).copied(),
            )
        } else {
            self.trace.interrupt(steering.map_or(0., |(x, _)| x));
            None
        };
        let trick = s.events.iter().find_map(|e| match *e {
            SimEvent::Trick {
                trick,
                landed: Landed::Clean,
            } => Some(trick),
            _ => None,
        });
        let speed = s.events.iter().find_map(|e| match *e {
            SimEvent::Landing { speed } => Some(speed),
            _ => None,
        });
        let landing = speed.is_some();
        let pop = s.events.iter().any(|e| {
            matches!(
                e,
                SimEvent::RailOff {
                    exit: Exit::Pop,
                    ..
                }
            )
        });
        let rail = s
            .events
            .iter()
            .any(|e| matches!(e, SimEvent::RailOn { .. }));
        // Low hops touch down at 1–2 m/s along the normal, with the
        // big gaps reaching 5–7. Ignore a skimming ski and the box.
        if steering.is_some()
            && let Some(speed) = speed
            && speed > 0.65
            && !rail
            && !s.grind.on
        {
            self.impact = Some(Impact {
                at: self.time,
                point,
                strength: ((speed - 0.65) / 6.0).clamp(0., 1.) as f32,
            });
        }
        // A display frame can contain both a dismount and a new contact.
        // Never bridge that gap, even when both snapshots show a grind.
        if rail
            || landing
            || lift
            || s.events
                .iter()
                .any(|e| matches!(e, SimEvent::RailOff { .. }))
        {
            self.turns = Default::default();
        }
        let rail_spin = self.turns.read(self.time, &s.grind);
        let spin_bonus = if rail_spin.is_some() { RAIL_BONUS } else { 0 };
        // Firn normally judges the trick a few tenths after contact. Upgrade
        // that landing in place. The verdict never consumes another accent.
        if !landing
            && let Some(t) = trick
            && let Some(link) = self.last.as_mut()
            && link.action == Move::Land
            && self.time - link.at < 1.2
        {
            link.action = Move::Trick(t);
            let extra = link.action.base() - Move::Land.base();
            self.score += extra;
            link.points += extra;
        }
        // A ski can touch down one tick before locking onto the box.
        // A hop of up to 240 ms (120 to confirm air, 120 to settle)
        // is one move. Skip the landing bonus and let the grind claim it.
        let short_hop = self
            .last
            .is_some_and(|old| old.action == Move::Launch && self.time - old.at <= TAKEOFF_DELAY);
        let bank = self.in_flight && landing && !short_hop;
        if landing || rail {
            self.in_flight = false;
        }
        // A rail can still be under the skis on the beat and release a
        // few frames later. The pop gets priority over holding that slide.
        // Likewise a loaded edge just before a jump. Upgrade in place.
        if let Some(old) = self.last {
            let upgrade = match old.action {
                Move::Slide | Move::Grind if pop => Some((Move::Pop, 0.)),
                Move::Slide | Move::Grind if rail_spin.is_some() && old.rail_spin.is_none() => {
                    Some((Move::Slide, 0.))
                }
                Move::Carve if rail => Some((Move::Grind, 0.)),
                Move::Launch if rail && short_hop => Some((Move::Grind, -TAKEOFF_DELAY)),
                Move::Carve if lift => Some((Move::Launch, TAKEOFF_DELAY)),
                _ => None,
            };
            if let Some((action, delay)) = upgrade {
                let offset = old.offset + (self.time - old.at) - delay;
                if offset.abs() <= WINDOW {
                    // A pop after a linked spin can bank a landing, but
                    // cannot downgrade the spin or spend the beat twice.
                    self.in_flight = matches!(action, Move::Launch | Move::Pop);
                    if old.rail_spin.is_some() {
                        return;
                    }
                    let points = (action.base() + spin_bonus) * self.multiplier();
                    self.score += points - old.points;
                    self.last = Some(Link {
                        at: self.time,
                        action,
                        rail_spin,
                        point,
                        points,
                        offset,
                    });
                    return;
                }
            }
        }
        let target = self.chart.accents.get(self.next);
        let offset = target.map_or(f64::INFINITY, |a| self.time - a.at);
        let gate = target.and_then(|a| a.gate);
        // Posts need an intentional turn on loaded skis. Neither
        // automatic steering, carrying an edge nor a previous jump
        // can claim one. A linked landing can still pay its bonus.
        let action = if rail_spin.is_some() {
            if gate.is_some() || offset.abs() > WINDOW {
                self.score += RAIL_BONUS;
                self.rail_bonus = Some(Link {
                    at: self.time,
                    offset: f64::INFINITY,
                    action: Move::Slide,
                    rail_spin,
                    points: RAIL_BONUS,
                    point,
                });
                return;
            }
            Move::Slide
        } else if let Some(side) = gate
            && !bank
        {
            if pass != Some(side) || off_snow {
                return;
            }
            Move::Gate(side)
        } else if pop {
            Move::Pop
        } else if rail && !bank {
            // A hop onto a box earns a grind. Bank a full flight as a
            // landing so the next pop can still claim its own accent.
            Move::Grind
        } else if landing {
            trick.map_or(Move::Land, Move::Trick)
        } else if lift && (offset - TAKEOFF_DELAY).abs() <= WINDOW {
            Move::Launch
        } else if carve {
            Move::Carve
        } else if offset >= 0. && s.grind.on && s.grind.speed.abs() > 2. {
            if s.grind.yaw.sin().abs() > 0.5 {
                Move::Slide
            } else {
                Move::Grind
            }
        } else if offset >= 0. && self.grabbed_at.is_some_and(|at| self.time - at < 0.08) {
            Move::Grab
        } else if offset >= 0. && s.mode == SkierMode::Airborne && s.trick.on {
            Move::Spin
        } else {
            return;
        };
        let offset = if action == Move::Launch {
            offset - TAKEOFF_DELAY
        } else {
            offset
        };
        let timed = offset.abs() <= WINDOW && (gate.is_none() || matches!(action, Move::Gate(_)));
        // Carry a linked launch or grab to its actual touchdown, even
        // between accents. No second beat or multiplier for the bonus.
        if !timed && !bank {
            return;
        }
        if timed {
            self.next += 1;
            self.hits += 1;
            if gate.is_some() {
                self.last_gate_hit = Some(self.next - 1);
                self.gates_hit += 1;
            }
            self.chain += 1;
            self.best = self.best.max(self.chain);
            self.in_flight |= matches!(action, Move::Launch | Move::Pop | Move::Spin | Move::Grab);
        }
        let multiplier = if timed { self.multiplier() } else { 1 };
        let points = if matches!(action, Move::Trick(_)) {
            Move::Land.base() * multiplier + (action.base() - Move::Land.base())
        } else {
            (action.base() + spin_bonus) * multiplier
        } + if bank && timed { 200 * multiplier } else { 0 };
        self.score += points;
        self.last = Some(Link {
            at: self.time,
            offset,
            action,
            rail_spin,
            points,
            point,
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::rhythm::decode::Song;
    use glam::DVec3;

    fn line() -> Line {
        let mut song = Song {
            rate: 8_000,
            frames: vec![[0; 2]; 32_000],
        };
        for i in 1..4 {
            song.frames[i * 8000] = [24000; 2];
        }
        Line::new(Chart::read(&song), 4.)
    }

    fn turn(right: bool) -> Snapshot {
        let mut s = Snapshot {
            velocity: DVec3::Z * 10.,
            ..Default::default()
        };
        s.control.edge_target = if right { 0.3 } else { -0.3 };
        s.control.stick = s.control.edge_target;
        for ski in &mut s.skis {
            ski.edge_angle = s.control.edge_target;
            ski.load = 360.;
        }
        s
    }

    #[test]
    fn a_landing_between_beats_lights_the_snow_in_proportion_to_contact_speed() {
        let mut run = line();
        let land = |run: &mut Line, time, speed| {
            let mut s = turn(true);
            s.events.push(SimEvent::Landing { speed });
            cross(run, time, 0., 0., s);
        };
        land(&mut run, 0.2, 0.15);
        assert!(run.impact.is_none());
        land(&mut run, 0.42, 2.);
        let low = run.impact.unwrap();
        assert!(low.strength > 0.);
        cross(&mut run, 0.46, 0., 0., turn(true));
        assert_eq!(low.point, run.impact.unwrap().point);
        assert_eq!(run.score, 0);
        land(&mut run, 0.57, 6.);
        assert!(run.impact.unwrap().strength > low.strength * 3.);
        land(&mut run, 0.64, 25.);
        assert_eq!(run.impact.unwrap().strength, 1.);
        cross(&mut run, 1.5, 0., 0., turn(true));
        assert!(run.impact.is_none());
        land(&mut run, 1.6, 6.);
        assert!(run.impact.is_some());
        let mut restart = turn(true);
        restart.events.push(SimEvent::Restart);
        run.step(1.7, &restart);
        assert!(run.impact.is_none());
    }

    fn cross(run: &mut Line, time: f64, x: f64, stick: f64, mut s: Snapshot) {
        // A bend means neither a fixed world X nor the skier's body
        // position tells us which side the two bindings passed on.
        let arc = Bends {
            width: 15.,
            frequency: 0.013,
        };
        let z = crate::rhythm::slalom::plane(time);
        for ski in &mut s.skis {
            ski.pose.p = DVec3::new(arc.x(z) - x, 0., z);
        }
        run.riding(time, &s, Some((stick, arc)));
    }

    #[test]
    fn hold_line_requires_a_live_traverse_into_the_opening() {
        let mut run = line();
        cross(&mut run, 0.3, -2.2, 0., turn(false));
        assert!(!run.lined_up(-2.2, Side::Left, 0.), "automatic steering");
        cross(&mut run, 0.4, -0.9, -1., turn(false));
        assert!(run.lined_up(-2.2, Side::Left, 0.));
        assert!(!run.lined_up(2.2, Side::Right, 0.));
        run.time = 1.7;
        assert!(
            !run.lined_up(-2.2, Side::Left, 0.2),
            "expires before the gate"
        );
        run.time = 1.81;
        assert!(!run.lined_up(-2.2, Side::Left, 0.), "held too long");
    }

    #[test]
    fn nudging_the_same_edge_preserves_distance_without_refreshing_the_clock() {
        for side in [Side::Left, Side::Right] {
            let dir = side.sign();
            for (start_time, finish, hits) in [(0.2, 1.85, 1), (-0.6, 1.85, 0), (-0.6, 2.2, 1)] {
                let mut run = line();
                run.chart.accents[0].gate = Some(side);
                for (t, x, steer) in [
                    (start_time, 0., 1.),
                    (0.54, 1.1, 0.),
                    (0.6, 1.2, 1.),
                    (0.999, finish, 0.),
                    (1., finish, 0.),
                ] {
                    cross(&mut run, t, dir * x, dir * steer, turn(dir > 0.));
                }
                assert_eq!(run.gates_hit, hits, "{side:?} {start_time} to {finish}");
                assert!(!run.lined_up(dir * finish, side, 0.), "spent gate");
            }
        }
    }

    #[test]
    fn weave_between_posts_on_the_snow_and_recover_after_a_miss() {
        let mut run = line();
        for (a, side) in run
            .chart
            .accents
            .iter_mut()
            .zip([Side::Left, Side::Right, Side::Left])
        {
            a.gate = Some(side);
        }
        cross(&mut run, 0.6, 0., -1., turn(false));
        cross(&mut run, 0.999, -2.4, 0., turn(false));
        assert_eq!(run.hits, 0, "early steering alone");
        cross(&mut run, 1., -2.4, 0., turn(false));
        assert_eq!(run.last.unwrap().action, Move::Gate(Side::Left));
        cross(&mut run, 1.35, -2., 1., turn(true));
        cross(&mut run, 1.999, 0.6, 1., turn(true));
        cross(&mut run, 2., 0.6, 1., turn(true));
        cross(&mut run, 2.03, 2., 1., turn(true));
        cross(&mut run, 2.21, 2., -1., turn(false));
        assert_eq!(
            (run.hits, run.chain),
            (1, 0),
            "late correction after crossing"
        );
        assert_eq!(run.missed_gate(), Some(Side::Right));
        cross(&mut run, 2.999, -3., -1., turn(false));
        cross(&mut run, 3., -3., -1., turn(false));
        assert_eq!((run.gates_hit, run.chain, run.score), (2, 1, 400));
        assert_eq!(run.missed_gate(), None);
    }

    #[test]
    fn a_late_crossing_gets_time_to_show_its_verdict() {
        let mut run = line();
        run.chart.accents[0].gate = Some(Side::Left);
        cross(&mut run, 0.6, 0., -1., turn(false));
        cross(&mut run, 0.99, -2.4, 0., turn(false));
        cross(&mut run, 1.16, -2.4, 0., turn(false));
        assert_eq!(run.hits, 1);
        run.time = 1.28;
        let (dt, side, hit) = run.gate_cue().unwrap();
        assert!(hit && dt < -WINDOW && side == Side::Left);
        run.time = 1.32;
        assert!(run.gate_cue().is_none());
    }

    #[test]
    fn only_an_intentional_crossing_in_the_opening_counts() {
        use crate::rhythm::slalom::{INNER, OUTER};
        for (x, stick, expect) in [
            (0., 1., 0),
            (-2.5, 1., 0),
            (2.5, -1., 0),
            (2.5, 0., 0),
            (INNER - 0.01, 1., 0),
            (OUTER + 0.01, 1., 0),
            (INNER + 0.01, 1., 1),
            (OUTER - 0.01, 1., 1),
        ] {
            let mut run = line();
            run.chart.accents[0].gate = Some(Side::Right);
            cross(&mut run, 0.5, 0., stick, turn(true));
            cross(&mut run, 0.999, x, 0., turn(true));
            cross(&mut run, 1.001, x, stick, turn(true));
            assert_eq!(run.hits, expect, "{x} {stick}");
        }
    }

    #[test]
    fn camping_in_one_lane_or_flying_through_does_not_count() {
        for i in 0..5 {
            let mut run = line();
            run.chart.accents[0].gate = Some(Side::Left);
            cross(
                &mut run,
                0.65,
                if i == 0 { -2. } else { 0. },
                -1.,
                turn(false),
            );
            cross(&mut run, 0.999, -2., -1., turn(false));
            let mut s = turn(false);
            match i {
                1 => s.mode = SkierMode::Airborne,
                2 => s.grind.on = true,
                3 => s.skis.iter_mut().for_each(|ski| ski.load = 0.),
                4 => s.events.push(SimEvent::Restart),
                _ => {}
            }
            cross(&mut run, 1., -2., -1., s);
            assert_eq!(run.gates_hit, 0, "case {i}");
        }
    }

    #[test]
    fn allow_a_wide_exit_from_a_box_but_require_an_actual_traverse() {
        for (start, end, hit) in [(0.8, 1.4, 0), (0.8, 1.65, 1), (1.6, 2.6, 0)] {
            let mut run = line();
            run.chart.accents[0].gate = Some(Side::Right);
            cross(&mut run, 0.4, start, 1., turn(true));
            cross(&mut run, 0.999, end, 1., turn(true));
            cross(&mut run, 1., end, 1., turn(true));
            assert_eq!(run.gates_hit, hit);
        }
    }

    #[test]
    fn the_skis_can_change_edges_a_little_after_the_stick() {
        for side in [Side::Left, Side::Right] {
            let dir = side.sign();
            for (at, expected) in [(0.49, 1), (0.74, 0)] {
                let mut run = line();
                run.chart.accents[0].gate = Some(side);
                // The previous carve overlaps this push but expires before the post.
                for (time, x, steer) in [
                    (-0.66, 0.12, 0.42),
                    (0.11, 3.22, 0.),
                    (0.29, 1.47, 0.94),
                    (at, 0.51, 0.94),
                    (0.999, 2.48, 0.94),
                    (1., 2.52, 0.94),
                ] {
                    cross(&mut run, time, dir * x, dir * steer, turn(dir > 0.));
                }
                assert_eq!(run.gates_hit, expected, "{side:?} reversal at {at}");
            }
        }
    }

    #[test]
    fn a_held_turn_cannot_rearm_when_the_course_recentres_the_skier() {
        let mut run = line();
        run.chart.accents[0].gate = Some(Side::Right);
        cross(&mut run, -0.65, 0., 1., turn(true));
        cross(&mut run, 0.1, 1.6, 1., turn(true));
        cross(&mut run, 0.5, 0., 1., turn(true));
        cross(&mut run, 0.999, 2., 1., turn(true));
        cross(&mut run, 1., 2., 1., turn(true));
        assert_eq!(run.gates_hit, 0);
    }

    #[test]
    fn a_landing_bonus_cannot_collect_a_post() {
        let mut run = line();
        run.chart.accents[0].gate = Some(Side::Right);
        cross(&mut run, 0.99, 0., 0., turn(true));
        run.in_flight = true;
        let mut touching = turn(false);
        touching.events.push(SimEvent::Landing { speed: 4. });
        cross(&mut run, 1., 0., 0., touching);
        assert_eq!((run.hits, run.score), (0, Move::Land.base()));
        cross(&mut run, 1.07, 2., 1., turn(true));
        assert_eq!(run.gates_hit, 0);
    }

    #[test]
    fn stable_edges_never_farm_a_chain_and_a_miss_does_not_end_the_run() {
        let mut run = line();
        run.step(0.94, &turn(true));
        assert_eq!(run.chain, 1);
        run.step(1.08, &turn(false));
        run.step(2.01, &turn(false));
        assert_eq!(run.hits, 1);
        run.step(2.2, &turn(false));
        assert_eq!(run.chain, 0);
        let mut down = turn(false);
        down.events.push(SimEvent::Landing { speed: 3. });
        run.step(3.12, &down);
        let link = run.last.unwrap();
        assert!(link.action == Move::Land && (link.offset - 0.12).abs() < 1e-6);
        assert_eq!(run.hits, 2);
        assert_eq!(run.best, 1);
        assert_eq!(run.upcoming().count(), 0);
    }

    #[test]
    fn an_offbeat_rail_landing_never_claims_the_next_pop() {
        let mut run = line();
        let mut s = turn(false);
        s.mode = SkierMode::Airborne;
        s.events.push(SimEvent::Takeoff);
        run.step(1.12, &s);
        assert_eq!(run.hits, 1);
        s.mode = SkierMode::Skiing;
        s.grind.on = true;
        s.grind.speed = 10.;
        s.events = vec![
            SimEvent::Landing { speed: 1. },
            SimEvent::RailOn {
                matter: firn_sim::grind::Matter::Plastic,
                speed: 1.,
            },
        ];
        run.step(1.75, &s);
        assert_eq!(run.hits, 1);
        s.grind.on = false;
        s.mode = SkierMode::Airborne;
        s.events = vec![SimEvent::RailOff {
            matter: firn_sim::grind::Matter::Plastic,
            exit: Exit::Pop,
        }];
        run.step(2., &s);
        assert_eq!(run.last.unwrap().action, Move::Pop);
        assert_eq!((run.hits, run.chain), (2, 2));
        assert_eq!(
            run.score,
            Move::Launch.base() + Move::Land.base() + Move::Pop.base()
        );
    }

    #[test]
    fn a_bail_keeps_a_valid_axis_for_the_snow_pattern() {
        let mut run = line();
        let mut s = turn(true);
        run.step(1., &s);
        s.events = vec![SimEvent::Trick {
            trick: Trick::default(),
            landed: Landed::Bail,
        }];
        run.step(1.02, &s);
        assert!(run.direction.is_normalized());
        assert_eq!(run.chain, 0);
    }

    #[test]
    fn a_short_hop_onto_the_box_is_one_grind() {
        for (parts, carve) in [(1, false), (2, false), (3, false), (1, true), (3, true)] {
            let mut run = line();
            let mut s = turn(false);
            if carve {
                run.step(0.89, &s);
                assert_eq!(run.last.unwrap().action, Move::Carve);
            }
            s.mode = SkierMode::Airborne;
            s.events = vec![SimEvent::Takeoff];
            if parts > 1 {
                run.step(1.05, &s);
                s.events.clear();
            }
            s.mode = SkierMode::Skiing;
            s.events.push(SimEvent::Landing { speed: 0.65 });
            if parts == 3 {
                run.step(1.059, &s);
                s.events.clear();
            }
            s.grind.on = true;
            s.events.push(SimEvent::RailOn {
                matter: firn_sim::grind::Matter::Plastic,
                speed: 0.65,
            });
            run.step(1.06, &s);
            let link = run.last.unwrap();
            assert_eq!((run.score, run.hits, run.chain), (200, 1, 1));
            assert_eq!(link.action, Move::Grind);
            assert!((link.offset - 0.06).abs() < 1e-6);
            assert!(!run.in_flight);
        }
    }

    #[test]
    fn box_grades_the_actual_turn_not_the_stick_press() {
        use crate::rhythm::Stage;
        use firn_sim::input::{Buttons, InputFrame};

        // A short push settles across the box. Release and push again
        // while steering is live to finish switch, between the accents.
        for (sign, again) in [(1., false), (-1., true), (1., true)] {
            let (mut stage, mut run) = Stage::course(line().chart, 4.);
            let mut contact_frames = 0;
            for frame in 1..=210 {
                let mut steer = 0.;
                if stage.snap.grind.on {
                    contact_frames += 1;
                    if contact_frames <= 6 || again && (11..=13).contains(&contact_frames) {
                        steer = sign;
                    }
                }
                let input = InputFrame::from_axes(steer, 0., 0., 0., Buttons::default());
                stage.advance(&mut run, frame as f64 / 60. - LEAD, input, false);
                if contact_frames == 47 {
                    let angle = stage.snap.grind.yaw.to_degrees().abs();
                    let target = if again { 180. } else { 90. };
                    assert!((angle - target).abs() < 2., "yaw={angle}");
                    let award = run.latest_award().unwrap();
                    assert_eq!(award.rail_spin, again.then_some(180));
                    assert_eq!(run.score, if again { 350 } else { 200 });
                    assert_eq!((run.hits, run.chain), (1, 1));
                }
            }
            assert!(contact_frames > 47);
            assert_eq!(run.latest_award().unwrap().rail_spin, None);
            assert_eq!(run.score, if again { 550 } else { 500 });
            assert_eq!((run.hits, run.chain), (2, 2));
        }
    }

    fn half_turn(run: &mut Line, start: f64) {
        let mut s = turn(true);
        s.grind.on = true;
        s.grind.speed = 24.;
        for tick in 0..=30 {
            s.grind.yaw = -std::f64::consts::PI * f64::from(tick) / 30.;
            run.step(f64::from(tick) / 60. + start, &s);
        }
    }

    #[test]
    fn a_rail_rotation_links_once_or_earns_a_trick_between_beats() {
        for (start, timed) in [(0.02, false), (0.39, true), (0.53, true), (0.62, true)] {
            let mut run = line();
            run.chain = 3;
            half_turn(&mut run, start);
            let award = run.latest_award().unwrap();
            assert_eq!(award.rail_spin, Some(180));
            assert_eq!(award.offset.abs() <= WINDOW, timed);
            assert_eq!(run.score, if timed { 900 } else { 150 });
            assert_eq!(run.hits, usize::from(timed));
            assert_eq!(run.chain, 3 + run.hits);
            assert!(!run.in_flight);
        }
    }

    #[test]
    fn snapshots_on_either_side_of_a_reentry_cannot_share_rotation() {
        use firn_sim::grind::Matter;
        for interruption in [
            vec![SimEvent::Restart],
            vec![SimEvent::Crash { energy: 15. }],
            vec![
                SimEvent::RailOff {
                    matter: Matter::Steel,
                    exit: Exit::End,
                },
                SimEvent::RailOn {
                    matter: Matter::Plastic,
                    speed: 1.,
                },
            ],
        ] {
            let mut run = line();
            let mut s = turn(true);
            s.grind.on = true;
            s.grind.speed = 10.;
            for tick in 0..=30 {
                if tick == 15 {
                    s.events.clone_from(&interruption);
                }
                s.grind.yaw = f64::from(tick * 6).to_radians();
                run.step(f64::from(tick) / 60., &s);
                s.events.clear();
            }
            assert_eq!(run.score, 0);
            assert!(run.latest_award().is_none());
        }
    }

    #[test]
    fn a_rail_rotation_does_not_claim_a_gate_or_replace_a_pending_landing() {
        let mut run = line();
        run.chart.accents[0].gate = Some(Side::Left);
        run.in_flight = true;
        let mut s = turn(false);
        s.events = vec![SimEvent::Landing { speed: 4. }];
        run.step(0.48, &s);
        half_turn(&mut run, 0.5);
        assert_eq!(run.latest_award().unwrap().rail_spin, Some(180));
        assert!(run.latest_award().unwrap().offset.abs() > WINDOW);
        assert_eq!(run.score, 300 + 150);
        s.events = vec![SimEvent::Trick {
            trick: Trick {
                spins: 1,
                ..Default::default()
            },
            landed: Landed::Clean,
        }];
        run.step(1.03, &s);
        assert_eq!(run.score, 600 + 150);
        assert_eq!((run.gates_hit, run.hits, run.chain), (0, 0, 0));
    }

    #[test]
    fn a_pop_after_a_linked_rotation_can_still_bank_one_landing() {
        let mut run = line();
        half_turn(&mut run, 0.59);
        let mut s = turn(true);
        s.mode = SkierMode::Airborne;
        s.events.push(SimEvent::RailOff {
            matter: firn_sim::grind::Matter::Plastic,
            exit: Exit::Pop,
        });
        run.step(1.12, &s);
        assert_eq!(run.score, 450);
        assert!(run.in_flight);
        s.mode = SkierMode::Skiing;
        s.events = vec![SimEvent::Landing { speed: 3. }];
        run.step(1.57, &s);
        run.step(1.58, &s);
        assert_eq!((run.score, run.hits, run.chain), (750, 1, 1));
    }

    #[test]
    fn rail_slide_pop_and_flight_bank_once_per_accent() {
        let mut run = line();
        let mut s = turn(false);
        s.grind.on = true;
        s.grind.speed = 9.;
        s.grind.yaw = 1.4;
        run.step(0.9, &s);
        assert_eq!(run.hits, 0);
        for i in 0..40 {
            run.step(1. + f64::from(i) * 0.01, &s);
        }
        assert_eq!(run.last.unwrap().action, Move::Slide);
        assert_eq!(run.score, 300);
        s.grind.on = false;
        s.mode = SkierMode::Airborne;
        s.events.push(SimEvent::RailOff {
            matter: firn_sim::grind::Matter::Steel,
            exit: Exit::Pop,
        });
        run.step(1.99, &s);
        assert_eq!(run.last.unwrap().action, Move::Pop);
        s.events.clear();
        s.trick.on = true;
        run.step(3., &s);
        assert_eq!(run.last.unwrap().action, Move::Spin);
        s.mode = SkierMode::Skiing;
        s.events.push(SimEvent::Landing { speed: 5. });
        s.events.push(SimEvent::Trick {
            trick: Trick {
                spins: 2,
                ..Default::default()
            },
            landed: Landed::Clean,
        });
        run.step(3.65, &s);
        assert_eq!(run.last.unwrap().points, 700);
        assert_eq!(run.score, 1700);
        assert_eq!(run.hits, 3);
        run.step(3.66, &s);
        assert_eq!(run.score, 1700);
    }

    #[test]
    fn popping_just_after_a_slide_upgrades_the_same_beat() {
        let mut run = line();
        let mut s = turn(true);
        s.grind.on = true;
        s.grind.yaw = 1.4;
        s.grind.speed = 13.;
        run.step(1., &s);
        assert_eq!(run.last.unwrap().action, Move::Slide);
        s.grind.on = false;
        s.events.push(SimEvent::RailOff {
            matter: firn_sim::grind::Matter::Plastic,
            exit: Exit::Pop,
        });
        run.step(1.033, &s);
        run.step(1.04, &s);
        assert_eq!(run.last.unwrap().action, Move::Pop);
        assert!((run.last.unwrap().offset - 0.033).abs() < 1e-5);
        assert_eq!((run.score, run.hits, run.chain), (400, 1, 1));
        s.events = vec![SimEvent::Landing { speed: 3. }];
        run.step(1.65, &s);
        assert_eq!((run.score, run.hits, run.chain), (700, 1, 1));
    }

    #[test]
    fn lip_beats_the_edge_and_bonus_uses_no_multiplier() {
        let mut run = line();
        run.chain = 3;
        run.step(1., &turn(true));
        assert_eq!((run.multiplier(), run.score), (2, 200));
        let mut s = turn(false);
        s.mode = SkierMode::Airborne;
        s.events.push(SimEvent::Takeoff);
        run.step(1.20, &s);
        assert_eq!(run.last.unwrap().action, Move::Launch);
        assert_eq!((run.score, run.hits), (400, 1));
        s.mode = SkierMode::Skiing;
        s.events = vec![SimEvent::Landing { speed: 3. }];
        run.step(1.73, &s);
        assert_eq!((run.score, run.hits), (700, 1));
    }

    #[test]
    fn a_delayed_trick_verdict_cannot_take_the_next_beat() {
        let mut run = line();
        let mut s = turn(true);
        s.events.push(SimEvent::Landing { speed: 4. });
        run.step(1., &s);
        let touchdown = run.last.unwrap();
        assert_eq!(touchdown.action, Move::Land);
        let trick = Trick {
            flips: -1,
            ..Default::default()
        };
        s.events = vec![SimEvent::Trick {
            trick,
            landed: Landed::Clean,
        }];
        run.step(1.85, &s);
        run.step(1.90, &s);
        assert_eq!(run.score, 750);
        assert_eq!(run.last.unwrap().at, touchdown.at);
        assert_eq!(run.last.unwrap().action, Move::Trick(trick));
        assert_eq!(run.hits, 1);
        run.step(1.98, &turn(false));
        assert_eq!(run.hits, 2);
    }

    #[test]
    fn launch_uses_the_lip_and_a_bail_cancels_the_bonus() {
        let mut run = line();
        let mut s = turn(false);
        // At the lip and for 120 ms afterwards, Sim still reports skiing
        // with the skis unloaded. The 180 ms window ends during this time.
        for ski in &mut s.skis {
            ski.load = 0.;
        }
        run.step(1.14, &s);
        run.step(1.20, &s);
        run.step(1.24, &s);
        s.mode = SkierMode::Airborne;
        s.events.push(SimEvent::Takeoff);
        run.step(1.26, &s);
        let link = run.last.unwrap();
        assert_eq!(link.action, Move::Launch);
        assert!((link.offset - 0.14).abs() < 0.001);
        s.events = vec![SimEvent::Trick {
            trick: Trick::default(),
            landed: Landed::Bail,
        }];
        run.step(1.55, &s);
        s.mode = SkierMode::Skiing;
        s.events = vec![SimEvent::Landing { speed: 5. }];
        run.step(1.65, &s);
        assert_eq!((run.chain, run.hits, run.score), (0, 1, 200));
    }

    #[test]
    fn confirmation_grace_does_not_extend_the_window_for_other_actions() {
        let mut run = line();
        let mut s = turn(false);
        for ski in &mut s.skis {
            ski.load = 0.;
        }
        run.step(1.20, &s);
        assert_eq!(run.upcoming().next().unwrap().at, 2.);
        s.events.push(SimEvent::Landing { speed: 3. });
        run.step(1.24, &s);
        assert_eq!(run.hits, 0);
        s.events = vec![SimEvent::Takeoff];
        run.step(1.32, &s);
        assert_eq!(run.hits, 0);
        run.step(2.12, &s);
        assert_eq!(run.hits, 1);
        s.velocity = DVec3::ZERO;
        s.events = vec![SimEvent::Landing { speed: 2. }];
        run.step(2.45, &s);
        s.velocity = DVec3::Z * 15.;
        run.step(2.62, &s);
        assert_eq!(run.score, Move::Launch.base());
    }

    #[test]
    fn empty_pressure_stationary_air_and_crash_do_not_count() {
        let mut run = line();
        for mut s in [turn(true), turn(false)] {
            s.velocity = DVec3::ZERO;
            run.step(0.93, &s);
            s.velocity = DVec3::Z * 8.;
            s.mode = SkierMode::Airborne;
            run.step(0.95, &s);
            s.mode = SkierMode::Skiing;
            for ski in &mut s.skis {
                ski.load = 0.;
            }
            run.step(0.96, &s);
        }
        assert_eq!(run.hits, 0);
        run.step(1.0, &turn(true));
        run.step(2.0, &turn(false));
        assert_eq!(run.chain, 2);
        let mut fall = turn(true);
        fall.mode = SkierMode::Crashed;
        fall.events.push(SimEvent::Landing { speed: 9. });
        run.step(3., &fall);
        assert_eq!(run.chain, 0);
        assert_eq!(run.best, 2);
        assert!(run.last.is_none());
    }
}
