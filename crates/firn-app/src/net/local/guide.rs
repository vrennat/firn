//! Each skier picks a line and decides how much speed to carry into
//! the next turn. The same bindings, gravity and snow as the player
//! decide where the skis actually go.

use crate::{ride::Hill, settings::LocalSkiers};
use firn_sim::{
    input::{Buttons, InputFrame},
    pilot::{Pilot, Plan},
    sim::{Sim, Spawn},
    ski::SkiPreset,
    snapshot::{SkierMode, Snapshot},
    test_hill::{LENGTH, Lane},
};
use glam::{DVec2, DVec3, Vec3Swizzles};

// Give the skier time to come into view over a roll. Leave room for
// a faster one to pull away before releasing their simulation.
pub(super) const ARRIVAL: f64 = 280.;
pub(super) const DEPARTURE: f64 = 460.;

pub(super) struct Piste {
    pub park: bool,
    pub laps: Option<super::laps::Laps>,
    approach: Option<super::laps::Laps>,
    path: Vec<DVec2>,
    directions: Vec<DVec2>,
    takeoffs: Vec<Takeoff>,
    bypass: Option<(f64, f64)>,
}

struct Takeoff {
    lip: DVec2,
    forward: DVec2,
    length: f64,
    half_width: f64,
}

impl Takeoff {
    fn contains(&self, p: DVec2, room: f64) -> bool {
        let gap = self.lip - p;
        (-7. - room..=self.length + 5. + room).contains(&gap.dot(self.forward))
            && gap.dot(self.forward.perp()).abs() < self.half_width + 2.5 + room
    }
}

impl Piste {
    pub fn for_run(hill: &Hill, drop: usize) -> Option<Self> {
        let mut park = false;
        let path: Vec<_> = match hill.world() {
            Some(w) => {
                let m = w.mountain();
                let start = m.drops.get(drop)?;
                park = start.freestyle;
                if (!start.is_groomed() && !park) || m.courses.iter().any(|c| c.plan.drop == drop) {
                    return None;
                }
                std::iter::once(start.at)
                    .chain(m.route(drop))
                    .map(DVec2::from)
                    .collect()
            }
            None => (0..LENGTH as usize)
                .map(|z| DVec2::new(Lane::Groomed.centre(), z as f64))
                .collect(),
        };
        if path.len() < 60 {
            return None;
        }
        let directions = (0..path.len())
            .map(|k| {
                (path[(k + 8).min(path.len() - 1)] - path[k.saturating_sub(8)])
                    .normalize_or(DVec2::Y)
            })
            .collect();
        // Jumps can belong to a different line sharing this strip of
        // groomed snow. Calculate their approach once when joining.
        let mut takeoffs = Vec::new();
        let mut bypass = None;
        if let Some(w) = hill.world() {
            let m = w.mountain();
            for jump in m.jumps() {
                if park && jump.line == drop && jump.side == 0. {
                    let (width, last) = bypass.unwrap_or((0_f64, 0_f64));
                    bypass = Some((width.max(jump.width), last.max(jump.at as f64)));
                }
                let (lip, forward) = m.lip(jump);
                takeoffs.push(Takeoff {
                    lip: lip.into(),
                    forward: forward.into(),
                    length: jump.ramp,
                    half_width: jump.width,
                });
            }
        }
        let laps = hill
            .world()
            .and_then(|world| super::laps::Laps::new(world, path[0], *path.last()?));
        // A mid-mountain gate may be reached by skiing down from a
        // higher lift. Use those departures only for timetable traffic.
        let approach = hill
            .world()
            .filter(|w| laps.is_none() && !park && w.mountain().id == "horseshoe")
            .and_then(|w| super::laps::Laps::from_above(w, path[0], *path.last()?));
        Some(Self {
            park,
            approach,
            laps,
            path,
            directions,
            takeoffs,
            bypass,
        })
    }

    pub fn traffic_laps(&self) -> Option<&super::laps::Laps> {
        self.laps.as_ref().or(self.approach.as_ref())
    }

    pub fn nearest(&self, at: DVec2, last: Option<usize>) -> usize {
        // Search near the last turn. Hairpins can come back within a
        // few metres of the line the skier is still following.
        let range = last.map_or(0..self.path.len(), |k| {
            k.saturating_sub(6)..(k + 32).min(self.path.len())
        });
        range
            .map(|k| (k, self.path[k].distance_squared(at)))
            .min_by(|(_, a), (_, b)| a.total_cmp(b))
            .map_or(0, |(k, _)| k)
    }

    pub fn distance(&self, at: DVec2, k: usize) -> f64 {
        self.path[k].distance(at)
    }

    pub fn left(&self, k: usize) -> usize {
        self.path.len().saturating_sub(k + 1)
    }

    fn direction(&self, k: usize) -> DVec2 {
        self.directions[k]
    }

    fn offset(&self, k: usize, by: f64) -> DVec2 {
        self.path[k] + self.direction(k).perp() * by
    }

    /// Smooth the metre samples through a bend. The Bell House terrace
    /// continues straight uphill from the start of Bell Run.
    pub fn line(&self, metres: f64, lane: f64, turn: f64) -> DVec2 {
        // Keep passing skiers on the shoulders of Big Air through all
        // three landings. Leave six metres for the flags and the skier,
        // then bring the lanes back together beyond the last jump.
        let lane = if let Some((width, last)) = self.bypass
            && lane != 0.
        {
            let outside = (width + 6.).copysign(lane) + lane * 0.5;
            let merge = firn_sim::math::smoothstep(last + 205., last + 285., metres);
            outside + (lane - outside) * merge
        } else {
            lane
        } + turn;
        let sample = |at: f64| {
            if at < 0. {
                return self.offset(0, lane) + self.direction(0) * at;
            }
            let k = (at as usize).min(self.path.len() - 2);
            self.offset(k, lane)
                .lerp(self.offset(k + 1, lane), (at - k as f64).min(1.))
        };
        (sample(metres - 4.) + sample(metres) * 2. + sample(metres + 4.)) * 0.25
    }

    pub fn passing(&self, at: usize, s: &Snapshot) -> Style {
        Style {
            lane: (s.com.xz() - self.path[at]).dot(self.direction(at).perp()),
            skis: s.skis[0].preset.unwrap_or(CRUISER.skis),
            speed: s.velocity.length(),
            ..CRUISER
        }
    }

    pub fn available(&self, hill: &Hill, p: DVec2) -> bool {
        self.clearance(hill, p, 0.)
    }

    pub fn clearance(&self, hill: &Hill, p: DVec2, room: f64) -> bool {
        !self.takeoffs.iter().any(|jump| jump.contains(p, room))
            && !hill.rails().iter().any(|rail| {
                let (centre, radius) = rail.ball();
                if p.distance_squared(centre.xz()) >= (radius + 4. + room).powi(2) {
                    return false;
                }
                let ski = glam::DVec3::new(p.x, hill.height(p.x, p.y), p.y);
                let edge = rail.at(rail.nearest(ski, None));
                p.distance_squared(edge.p.xz()) < (3. + room + rail.plan.width * 0.5).powi(2)
            })
    }

    // A skier well uphill and losing ground can give their slot to the
    // next arrival. Keep a racer who can still catch up, even on a bend.
    pub fn passed(&self, at: usize, player: &Snapshot, other: &Snapshot) -> bool {
        let along = self.direction(at);
        player.mode == SkierMode::Skiing
            && (player.com - other.com).xz().dot(along) > 36.
            && player.velocity.xz().dot(along)
                > RACER.speed.max(other.velocity.xz().dot(along) + 3.)
    }

    // Do not come into existence on a tree, a rail or an unmarked bank.
    pub fn start(
        &self,
        hill: &Hill,
        from: usize,
        style: Style,
        first: bool,
        player: &Snapshot,
        mixed: bool,
        occupied: &[Option<DVec2>],
        scheduled: Option<usize>,
    ) -> Option<(usize, Spawn, Style)> {
        // Training partners can join on either shoulder. A passenger
        // from a lift is already on the piste and cannot skip ahead.
        let grid = first && style.delay == 0;
        let behind = scheduled.map_or_else(
            || {
                !grid
                    && style.speed > 17.
                    && (!mixed || player.velocity.xz().dot(self.direction(from)) < style.speed)
            },
            |k| k < from,
        );
        let solo = first && mixed && hill.world().is_some();
        let distant = mixed && hill.world().is_some() && !behind && !grid && player.tick > 50;
        let place = scheduled.unwrap_or_else(|| {
            if behind {
                from.saturating_sub(32)
            } else if grid {
                from + style.ahead + if solo { 55 } else { 0 }
            } else {
                from + style.join + if distant { ARRIVAL as usize - 60 } else { 0 }
            }
        });
        for add in [0, 5, 12, 20] {
            if scheduled.is_some() && add > 0 {
                break;
            }
            let k = if behind {
                place.saturating_sub(add)
            } else {
                place + add
            };
            if self.left(k) < 24 {
                break;
            }
            let f = self.direction(k);
            for shift in [style.lane, -style.lane, 0.] {
                let p = self.offset(k, shift);
                // A rider already underway at the hub needs the same
                // clearance whether we dropped here or skied in.
                let minimum = if distant {
                    ARRIVAL
                } else if solo || scheduled.is_some() && !behind {
                    45.
                } else if behind {
                    20.
                } else if grid {
                    7.
                } else {
                    95.
                };
                let distance = p.distance(player.com.xz());
                if distance < minimum
                    || occupied
                        .iter()
                        .flatten()
                        .any(|q| p.distance_squared(*q) < 10. * 10.)
                    || !hill.bounds().contains(p.x, p.y)
                    || hill.world().is_some_and(|w| !w.groomed(p.x, p.y))
                {
                    continue;
                }
                let mut clear = true;
                hill.obstacles(p.x, p.y, 3., &mut |_| clear = false);
                if !clear || !self.available(hill, p) {
                    continue;
                }
                let surface = hill.surface(p.x, p.y);
                if mixed && (player.com.y - surface.height).hypot(distance) > DEPARTURE - 10. {
                    continue;
                }
                // On a steep traverse, fill the empty place in Mixed with
                // an experienced skier. Never send a learner down it.
                let normal = surface.normal().y;
                let pilot = if normal >= style.max_pitch.to_radians().cos() {
                    style
                } else if scheduled.is_none()
                    && mixed
                    && !grid
                    && normal >= CRUISER.max_pitch.to_radians().cos()
                {
                    Style {
                        lane: style.lane,
                        look: style.look,
                        ..CRUISER
                    }
                } else {
                    continue;
                };
                return Some((
                    k,
                    Spawn {
                        x: p.x,
                        z: p.y,
                        heading: DVec3::new(f.x, 0., f.y),
                        speed: if scheduled.is_some() {
                            pilot.speed
                        } else {
                            pilot.launch
                        },
                    },
                    pilot,
                ));
            }
        }
        None
    }
}

/// Reaction time and how far ahead to aim change the shape of a turn;
/// the target speed alone cannot make a cautious skier.
#[derive(Clone, Copy, Debug)]
pub(super) struct Style {
    pub look: usize,
    pub skis: SkiPreset,
    pub delay: u64,
    ahead: usize,
    /// Metres ahead when joining a descent already in progress.
    join: usize,
    lane: f64,
    launch: f64,
    pub speed: f64,
    /// Steepest pitch this skier will start on, in degrees.
    max_pitch: f64,
    preview: usize,
    reaction: u64,
    caution: f64,
    drive: f64,
    weight: f64,
}

const LEARNER: Style = Style {
    look: 2,
    skis: SkiPreset::AllMountain,
    delay: 0,
    ahead: 25,
    join: 131,
    lane: 5.6,
    launch: 5.,
    speed: 9.0,
    max_pitch: 21.,
    preview: 23,
    reaction: 140,
    caution: 1.,
    drive: 0.,
    weight: 0.,
};
const CRUISER: Style = Style {
    look: 1,
    skis: SkiPreset::AllMountain,
    delay: 0,
    ahead: 12,
    join: 118,
    lane: -5.3,
    launch: 6.,
    speed: 14.5,
    max_pitch: 36.,
    preview: 36,
    reaction: 80,
    caution: 0.48,
    drive: 0.36,
    weight: 0.26,
};
const RACER: Style = Style {
    look: 6,
    skis: SkiPreset::Carver,
    delay: 2500,
    ahead: 5,
    join: 110,
    lane: 2.2,
    launch: 12.5,
    speed: 22.,
    max_pitch: 42.,
    preview: 47,
    reaction: 40,
    caution: 0.17,
    drive: 0.95,
    weight: 0.56,
};

pub(super) fn styles(mode: LocalSkiers) -> &'static [Style] {
    match mode {
        LocalSkiers::Off | LocalSkiers::Quiet => &[],
        LocalSkiers::Learner => &[LEARNER],
        LocalSkiers::Cruiser => &[CRUISER],
        LocalSkiers::Racer => &[Style {
            delay: 0,
            ahead: 14,
            ..RACER
        }],
        LocalSkiers::Mixed | LocalSkiers::Busy => &[
            Style {
                join: 98,
                ..LEARNER
            },
            CRUISER,
            RACER,
        ],
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Neighbour {
    pub(super) at: DVec2,
    velocity: DVec2,
    // Other local pilots can signal the line they intend to hold.
    aim: Option<f64>,
}

impl From<&Snapshot> for Neighbour {
    fn from(s: &Snapshot) -> Self {
        Self {
            at: s.com.xz(),
            velocity: s.velocity.xz(),
            aim: None,
        }
    }
}

pub(super) struct Guide {
    pub style: Style,
    pub position: usize,
    pilot: Pilot,
    pub(super) next: u64,
    held: InputFrame,
    pass: Option<f64>,
    clear_at: u64,
    last_progress: u64,
    farthest: usize,
}

impl Guide {
    pub fn new(style: Style, at: usize) -> Self {
        Self {
            style,
            position: at,
            pilot: Pilot::new(Plan::Glide, style.look as u64),
            next: 0,
            held: InputFrame::default(),
            pass: None,
            clear_at: 0,
            last_progress: 0,
            farthest: at,
        }
    }

    pub fn signal(&self, s: &Snapshot) -> Neighbour {
        Neighbour {
            aim: Some(self.pass.unwrap_or(self.style.lane)),
            ..s.into()
        }
    }

    /// Decide at the skier's reaction rate. They hold the same input
    /// between decisions, even when drawing the scene at a different rate.
    pub fn drive(
        &mut self,
        sim: &Sim,
        hill: &Hill,
        course: &Piste,
        others: &[Neighbour],
    ) -> InputFrame {
        let s = sim.snapshot();
        if s.tick < self.next {
            return self.held;
        }
        let style = self.style;
        self.next = s.tick + style.reaction;
        let here = s.com.xz();
        let k = course.nearest(here, Some(self.position));
        self.position = k;
        if k > self.farthest + 2 {
            self.last_progress = s.tick;
            self.farthest = k;
        }
        if sim.fall().is_some() {
            self.held = InputFrame::from_axes(0., 0., 0., 0., Buttons::POLE_PUSH);
            return self.held;
        }

        let along = course.direction(k);
        let across = along.perp();
        let aim = (k + style.preview).min(course.path.len() - 1);
        let bend = 1. - along.dot(course.direction(aim));
        let slope = hill.surface(here.x, here.y).normal().xz().length();
        let speed = s.velocity.length();
        let mut target = style.speed - (slope - 0.23).max(0.) * 7. * style.caution - 10. * bend;
        let off = (here - course.path[k]).dot(across);
        let (lane, slow) = self.pick_line(s, course, hill, others);
        target = (target - 6. * slow).max(5.);
        let to = course.offset(aim, lane);
        self.pilot.plan = Plan::Reach {
            x: to.x,
            z: to.y,
            speed: target,
        };
        let stick = self.pilot.drive(sim, &**hill);
        let braking = stick.slow().max(slow * 0.67);
        let go = if braking < 0.04 {
            (style.drive * ((target - speed) / 6.).clamp(0., 1.)).max(if speed < 2.5 {
                0.7
            } else {
                0.
            })
        } else {
            0.
        };
        // Predict where the skis will be after this edge change. When
        // close to another skier, ease out of the automatic linked turns
        // early enough to hold the passing line.
        let passing = self.pass.is_some();
        let time = if passing {
            0.92
        } else {
            0.8 + style.caution * 0.2
        };
        let far = (k + ((speed * time).round() as usize).max(5)).min(course.path.len() - 1);
        let miss = (course.offset(far, lane) - here - s.velocity.xz() * time).dot(across);
        let correction = (miss * 0.22).clamp(-0.92, 0.92);
        let control = if passing {
            1.
        } else {
            (0.27 + 0.11 * (off - lane).abs()).min(0.86)
        };
        let crowded = others
            .iter()
            .any(|n| here.distance_squared(n.at) < 15. * 15.);
        let limit = if crowded { 0. } else { 0.84 };
        let over = ((speed - target - 1.) / 4.).clamp(0., limit);
        let control = control * (1. - over);
        let steer = stick.steer() * (1. - control) + correction * control;
        self.held = InputFrame::from_axes(steer, stick.stance(), go, braking, stick.buttons)
            .with_pressure(-steer * style.weight);
        self.held
    }

    /// Pick a space wide enough for a turn as well as a body. Think in
    /// distance across the piste so a bend doesn't look like a pass.
    fn pick_line(
        &mut self,
        s: &Snapshot,
        course: &Piste,
        hill: &Hill,
        others: &[Neighbour],
    ) -> (f64, f64) {
        let k = self.position;
        let forward = course.direction(k);
        let right = forward.perp();
        let own = (s.com.xz() - course.path[k]).dot(right);
        let speed = s.velocity.xz().dot(forward);
        let mut slow = 0_f64;
        if s.tick > self.clear_at {
            self.pass = None;
        }
        let mut positions = [(0., false, false); 3];
        let mut count = 0;
        for other in others {
            let d = other.at - s.com.xz();
            let lead = d.dot(forward);
            let closing = speed - other.velocity.dot(forward);
            // Pay attention to an approaching skier on either side of us.
            // Keep our line during a pass even when the gap starts opening.
            if d.length_squared() > 34. * 34.
                || lead.abs() > 13. + closing.abs() * 2.9
                || lead.abs() > 7. && lead * closing < 0.
            {
                continue;
            }
            let j = course.nearest(
                other.at,
                Some(
                    k.saturating_add_signed(lead.round() as isize)
                        .min(course.path.len() - 1),
                ),
            );
            let across = course.direction(j).perp();
            let side = (other.at - course.path[j]).dot(across);
            let drift = (other.velocity.dot(across) * 0.3).clamp(-1.6, 1.6);
            let predict = side + drift;
            let place = if let Some(wants) = other.aim {
                let t = (lead.abs() / 12.).clamp(0., 0.72);
                predict * (1. - t) + wants * t
            } else {
                // A player midway through a linked turn can be on their
                // other edge by the time we meet. Leave room inside the
                // arc too, especially when the closing time is long.
                let seconds = (-lead).max(0.) / closing.abs().max(3.);
                predict * (1. - (seconds * 0.28).clamp(0., 0.66))
            };
            let alongside = (-2.5..5.5).contains(&lead) && (-2.5..6.).contains(&(lead - closing));
            positions[count] = (place, other.aim.is_none(), alongside);
            count += 1;
            if lead > 0. && (side - own).abs() < 4.2 {
                let caution = self.style.caution * (1. - lead / 26.);
                // Check speed even for the racer if the passing gap
                // closes during a turn.
                let urgent = ((4. + closing.max(0.) * 0.7 - lead) / 5.).clamp(0., 1.);
                slow = slow.max(caution.max(urgent));
            }
        }
        let world = hill.world();
        let ahead = (speed * 2.7).ceil().clamp(24., 60.) as usize;
        let open = |lane: f64| {
            let Some(w) = world else { return true };
            // The groomer passes under the cables. A groomed shoulder
            // can still have a tower or a station in the way.
            (0..=ahead).step_by(6).all(|n| {
                let j = (k + n).min(course.path.len() - 1);
                let edge = course.offset(j, lane + lane.signum() * 2.5);
                if !w.groomed(edge.x, edge.y) {
                    return false;
                }
                let p = course.offset(j, lane);
                let mut free = true;
                hill.obstacles(p.x, p.y, 4.5, &mut |_| free = false);
                free && course.available(hill, p)
            })
        };
        if count > 0 {
            let base = self.pass.unwrap_or(self.style.lane);
            // Once committed, the skis can take most of a turn to reach
            // that side. Do not reverse just as the two paths converge.
            let held = self.pass.map_or(own, |aim| own * 0.35 + aim * 0.65);
            let cost = |lane: f64| {
                // A cautious skier stays on their shoulder and lets a
                // faster one choose the open gap, avoiding double swerves.
                let mut cost = 0.92 * (lane - base).abs()
                    + 0.75 * (lane - own).abs()
                    + (0.18 + 2.0 * self.style.caution) * (lane - self.style.lane).abs();
                for &(side, player, _) in &positions[..count] {
                    // Stay on our side of an overtaking skier. Switching to
                    // a wider gap across their line can cut through them.
                    if (held - side).abs() > 0.5 && (side - lane) * (side - held) < 0. {
                        cost += if player { 172. } else { 60. };
                    }
                    let room = if player { 10. } else { 6.5 };
                    let margin = (room - (side - lane).abs()).max(0.);
                    cost += 1.4 * margin * margin;
                }
                cost
            };
            // Preserve the first lane at equal cost. Only probe the terrain
            // until a lane is open, then use that result for this decision.
            let mut lanes = [-12., -9., -6., -3., 0., 3., 6., 9., 12.].map(|x| (x, cost(x)));
            lanes.sort_by(|(_, a), (_, b)| a.total_cmp(b));
            self.pass = lanes.into_iter().map(|(x, _)| x).find(|&x| open(x));
            // A ramp can force two skiers onto the same side. When
            // riding abreast, yield before steering across the other
            // skier's arc, even with a slight head start.
            self.clear_at = s.tick + 900;
            if let Some(lane) = self.pass {
                for &(side, player, alongside) in &positions[..count] {
                    if player && alongside && (own - lane).abs() > 2. {
                        let room = if (side - own) * (side - lane) < 0. {
                            0.
                        } else {
                            (side - lane).abs()
                        };
                        slow = slow.max(((7. - room) / 4.).clamp(0., 1.));
                    }
                }
                return (lane, slow);
            }
        }
        let lane = self.pass.unwrap_or(self.style.lane);
        (if open(lane) { lane } else { 0. }, slow)
    }

    pub fn finished(&self, s: &Snapshot, course: &Piste) -> bool {
        course.left(self.position) < 6
            || s.tick.saturating_sub(self.last_progress) > 6500
            || course.distance(s.com.xz(), self.position) > 23.
    }
}

#[test]
fn groomers_avoid_the_park_at_crossings() {
    let mountain = firn_world::mountain(firn_world::HOME).unwrap();
    let world = firn_world::World::build(mountain).unwrap();
    let hill = Hill::Mountain(world.into());
    let road = Piste::for_run(&hill, 5).unwrap();
    let yard = mountain.jumps().iter().filter(|j| j.line == 7);
    assert!(yard.clone().count() > 1);
    for jump in yard {
        let (p, d) = mountain.lip(jump);
        let approach = DVec2::from(p) - DVec2::from(d) * (jump.ramp * 0.9);
        assert!(!road.available(&hill, approach));
        assert!(!road.available(&hill, p.into()));
    }
    assert!(!hill.rails().is_empty());
    for rail in hill.rails() {
        for s in [0., rail.length() * 0.5, rail.length()] {
            assert!(!road.available(&hill, rail.at(s).p.xz()));
        }
    }
    assert!(road.available(&hill, road.path[50]));
}
