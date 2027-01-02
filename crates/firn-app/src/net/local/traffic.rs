//! Follow the timetable at display rate until jackets meet. Only the
//! skier hit leaves the timetable, and only on this machine.
use super::laps::Laps;
use super::{
    Fitting, GameSession, Hill, LocalSkiers, Partner, Piste, Ride, Shown, Skier, Snapshot, Spawn,
    contact,
};
use firn_sim::{
    math::{Pose, look_rotation, smoothstep, sqrt},
    ski::{SkiPreset, SkiShape},
    skier::ANKLE,
    snapshot::{SKI_NODES, SkierMode},
};
use glam::{DQuat, DVec2, DVec3, Vec3Swizzles};

#[derive(Clone, Copy)]
struct Line {
    look: usize,
    lane: f64,
    speed: f64,
    width: f64,
    period: f64,
}

const fn line(look: usize, lane: f64, speed: f64, width: f64, period: f64) -> Line {
    Line {
        look,
        lane,
        speed,
        width,
        period,
    }
}

// Each look travels with its own cabin party, speed and turn shape.
const LINES: [Line; 8] = [
    line(4, -10., 11., 2.7, 3.9),
    line(7, 12., 21., 2.1, 3.2),
    line(8, 7., 13., 3.4, 4.4),
    line(3, -4., 16., 4.1, 4.8),
    line(9, -12., 23., 2.4, 3.5),
    line(2, 8., 8., 2.6, 4.9),
    line(1, -7., 14., 3.1, 4.1),
    line(6, 4., 19., 4.8, 4.6),
];

pub(super) struct Space(pub DVec2, pub f64);

fn give_room(player: &Snapshot) -> bool {
    player.mode == SkierMode::Crashed
        || (player.mode == SkierMode::Skiing && player.velocity.xz().length_squared() < 2. * 2.)
}

// A sliding player can overtake someone below them. Stopping there
// would strand that skier directly in the path of the fall.
fn catching(skier: &Snapshot, player: &Snapshot) -> bool {
    let to = (player.com - skier.com).xz();
    let forward = skier.velocity.xz().normalize_or_zero();
    let lead = to.dot(forward);
    lead > 0.
        && lead < 2.2 * skier.velocity.xz().length()
        && to.dot(forward.perp()).abs() < 4.
        && (skier.velocity - player.velocity).xz().dot(forward) > 0.
}

// One choice of side for the whole pass, even as the scheduled line
// carves back across the player. Only the local picture moves.
#[derive(Default)]
struct Detour {
    side: f64,
    offset: f64,
    lateral: f64,
    slower: f64,
    delay: f64,
}

impl Detour {
    // Slow the departure clock only when catching someone downhill.
    // Preserve the turn phase and take the same time off the drawn speed.
    fn pace(&mut self, speed: f64, dt: f64, closing: bool) -> f64 {
        let old = self.slower;
        if closing {
            self.slower = (old + 3. * dt).min(speed - 1.5);
        } else {
            self.slower = (old - 2. * dt).max(0.);
        }
        self.delay += 0.5 * (old + self.slower) * dt / speed;
        1. - self.slower / speed
    }

    fn steer(&mut self, relative: DVec2, forward: DVec2, dt: f64, resting: bool) -> f64 {
        let along = relative.dot(forward);
        let across = relative.dot(forward.perp());
        let mut goal = 0.;
        if resting
            && (along < 0. || self.side != 0.)
            && (-34. ..26.).contains(&along)
            && across.abs() < 10.
        {
            if self.side == 0. {
                self.side = across.signum();
            }
            let room = (3.6 - across * self.side).max(0.);
            let reach = if along < 0. { 34. } else { 26. };
            goal = self.side * room * smoothstep(reach, 5., along.abs());
        } else {
            self.side = 0.;
        }
        let error = goal - self.offset;
        let target = (error * 12.).clamp(-5., 5.);
        self.lateral += (target - self.lateral).clamp(-8. * dt, 8. * dt);
        self.offset += self.lateral * dt;
        self.lateral
    }
}

pub(super) struct Passer {
    pub visible: bool,
    line: Line,
    partner: Partner,
    pose: Snapshot,
    departure: Option<f64>,
    retired: Option<f64>,
    meeting: contact::Crossing,
    rider: Option<Box<Skier>>,
    detour: Detour,
    phase: f64,
    fade: f64,
    last: Option<u64>,
}

impl Passer {
    pub fn group(mode: LocalSkiers, shared: bool, park: bool, laps: Option<&Laps>) -> Vec<Self> {
        let lines = match mode {
            LocalSkiers::Quiet => &LINES[..2],
            LocalSkiers::Mixed if !shared => &LINES[..5],
            LocalSkiers::Mixed | LocalSkiers::Busy => &LINES[..],
            LocalSkiers::Learner if park => &LINES[5..6],
            LocalSkiers::Cruiser if park => &LINES[6..7],
            LocalSkiers::Racer if park => &LINES[7..8],
            _ => &[],
        };
        lines
            .iter()
            .copied()
            .map(|mut line| {
                if park {
                    // Slower, smaller turns in the lanes beside the features.
                    line.speed = 8. + (line.speed - 8.) * 0.5;
                    line.width *= 0.6;
                }
                Self::new(line, laps.map_or(line.look, |l| l.jacket(line.look)))
            })
            .collect()
    }

    // The chutes open onto narrower groomed lanes on Horseshoe.
    pub fn narrow_line(&mut self) {
        self.line.lane *= 0.5;
        self.line.width *= 0.6;
    }

    fn new(line: Line, jacket: usize) -> Self {
        let partner =
            Partner::with_animator(crate::character::Animator::traffic_outfits()[jacket].clone());
        let mut pose = Snapshot::default();
        let skis = if line.speed > 16. {
            SkiPreset::Carver
        } else {
            SkiPreset::AllMountain
        };
        let shape = SkiShape::preset(skis);
        for ski in &mut pose.skis {
            ski.attached = true;
            ski.preset = Some(skis);
            ski.hardness = 0.7;
            for (i, node) in ski.nodes.iter_mut().enumerate() {
                node.s = shape.tail() + shape.length * i as f64 / (SKI_NODES - 1) as f64;
                node.height = shape.base(node.s);
            }
        }
        Self {
            visible: true,
            line,
            partner,
            pose,
            departure: None,
            retired: None,
            meeting: contact::Crossing::default(),
            rider: None,
            detour: Detour::default(),
            phase: line.look as f64 * 2.4,
            fade: 0.,
            last: None,
        }
    }

    pub(super) fn settle_budget(&mut self) -> &mut usize {
        self.partner.animator.settle_budget()
    }

    pub fn snapshot(&self) -> (f64, &Snapshot) {
        (
            self.fade,
            self.rider.as_ref().map_or(&self.pose, |r| r.sim.snapshot()),
        )
    }

    pub fn yield_slot(&mut self) {
        self.fade = 0.;
        self.last = None;
        self.meeting = contact::Crossing::default();
        if self.rider.take().is_some() {
            // Don't show a second copy still following the old line.
            self.retired = self.departure;
        }
    }

    pub fn meet(&mut self, ride: &mut Ride, piste: &Piste, clock: u64, jumped: bool) {
        let (fade, s) = self.snapshot();
        let near = self.visible
            && fade > 0.5
            && !jumped
            && (self.rider.is_some() || !give_room(ride.snapshot()))
            && s.com.distance_squared(ride.snapshot().com) < 12. * 12.;
        let body = near.then(|| contact::Body::at(s, 0.));
        if let Some(hit) = self.meeting.step(ride.snapshot(), ride.start().0, body)
            && ride.sim().is_some()
            && ride.bump(hit)
        {
            let rider = self.rider.get_or_insert_with(|| {
                let s = &self.pose;
                let base = (s.skis[0].pose.p + s.skis[1].pose.p) * 0.5;
                let spawn = Spawn {
                    x: base.x,
                    z: base.z,
                    heading: s.velocity,
                    speed: s.velocity.length(),
                };
                let at = piste.nearest(base.xz(), None);
                Box::new(Skier::new(
                    &ride.hill,
                    ride.sim().unwrap(),
                    piste.passing(at, s),
                    at,
                    spawn,
                    clock,
                ))
            });
            rider.bump = Some(hit.opposite());
        }
    }

    pub fn step(
        &mut self,
        game: &GameSession,
        piste: &Piste,
        terrace: bool,
        at: usize,
        clock: u64,
        time: f64,
        wanted: bool,
        occupied: &[Space],
        fitting: Fitting,
    ) {
        let hill = &game.ride.hill;
        let last = self.last.replace(clock);
        let dt = clock.saturating_sub(last.unwrap_or(clock)) as f64 * 0.001;
        if let Some(rider) = &mut self.rider {
            let player = game.ride.snapshot();
            // The player's bump goes on tape. The local skier's tracks do not.
            rider.ski(clock, piste, hill, &[player.into()], false);
            let s = rider.sim.snapshot();
            let view = &game.last_view;
            let distance = player.com.distance(s.com);
            self.fade = smoothstep(150., 115., distance);
            if !self.visible
                || self.fade <= 0.
                || (distance > 35. && (s.com - view.eye).dot(view.direction) < -4.)
            {
                self.yield_slot();
                return;
            }
            self.partner
                .animator
                .dress_in_traffic(fitting, s.skis[0].preset.unwrap_or_default());
            self.partner.wind(game.ride.air(), view.eye);
            self.partner
                .local(s, &mut rider.events, clock as f64 * 0.001, &**hill);
            return;
        }
        let line = self.line;
        let start = if terrace { -40. } else { 0. };
        let here = at as f64;
        let Some(laps) = piste.traffic_laps() else {
            self.fade = 0.;
            return;
        };
        let end = piste.left(0) as f64;
        let in_view =
            |along: f64| (start..end).contains(&along) && (-50. ..=146.).contains(&(along - here));
        // On the public mountain a late arrival must see the same
        // departure as somebody who has been watching the whole time.
        if game.lobby.shared
            || !self
                .departure
                .is_some_and(|t| in_view((time - t - self.detour.delay) * line.speed))
        {
            let departure = laps
                .passing(line.look, line.speed, time, here + 48.)
                .filter(|d| in_view(d.along))
                .map(|d| d.start);
            if self.departure != departure {
                self.fade = 0.;
                self.departure = departure;
                self.detour = Detour::default();
            }
        }
        let Some(departure) = self.departure else {
            return;
        };
        if self.retired == Some(departure) {
            return;
        }
        let player = game.ride.snapshot();
        let resting = give_room(player);
        let closing = resting && wanted && self.fade > 0. && catching(&self.pose, player);
        let pace = self.detour.pace(line.speed, dt, closing);
        let age = time - departure - self.detour.delay;
        let along = age * line.speed;
        let gap = along - here;
        self.phase = line.look as f64 * 2.4 + std::f64::consts::TAU * age / line.period;
        if self.fade == 0. {
            if !wanted {
                return;
            }
            // Reset cloth and pole plants after crossing the hidden seam.
            self.partner.clear();
        }

        let turn = line.width * self.phase.sin();
        let line_at = piste.line(along, line.lane, turn);
        // The skier's body can lean a metre away from the ski line.
        let room = if piste.park { 1. } else { 0. };
        let clear = |s: f64, point: DVec2| {
            if !hill.bounds().contains(point.x, point.y)
                || (!(terrace && s < 12.)
                    && hill.world().is_some_and(|w| !w.groomed(point.x, point.y)))
                || !piste.clearance(hill, point, room)
            {
                return false;
            }
            let mut free = true;
            hill.obstacles(point.x, point.y, 3., &mut |_| free = false);
            free
        };
        let forward = (piste.line(along + 2., line.lane, turn)
            - piste.line(along - 2., line.lane, turn))
        .normalize_or(DVec2::Y);
        let relative = line_at - player.com.xz();
        let steering = self.detour.steer(relative, forward, dt, resting);
        let p = line_at + forward.perp() * self.detour.offset;
        if !clear(along, p) {
            self.fade = 0.;
            return;
        }
        let ahead = along + line.speed * 0.55;
        let next_turn =
            line.width * (self.phase + std::f64::consts::TAU * 0.55 / line.period).sin();
        let open = wanted && clear(ahead, piste.line(ahead, line.lane, next_turn));
        let target = if open { 1. } else { 0. };
        self.fade += (target - self.fade).clamp(-dt / 0.42, dt / 0.75);
        self.fade = self
            .fade
            .min(smoothstep(-50., -24., gap))
            .min(smoothstep(146., 105., gap))
            .min(smoothstep(
                150.,
                115.,
                p.distance(game.ride.snapshot().com.xz()),
            ))
            .min(smoothstep(0., 15., end - along));
        // Only resolve overlaps between background skiers. Never hide a
        // skier near the player or between the player and the camera.
        for &Space(other, presence) in occupied {
            let gap = p.distance_squared(other);
            if gap < 9. {
                let clear = smoothstep(1.25, 3., sqrt(gap));
                self.fade = self.fade.min(clear + (1. - presence) * (1. - clear));
            }
        }
        if self.fade <= 0. {
            return;
        }

        let sideways = line.width * std::f64::consts::TAU / line.period * self.phase.cos();
        let velocity =
            forward * (line.speed * pace) + forward.perp() * (sideways * pace + steering);
        self.carve(hill, p, velocity, clock);
        let partner = &mut self.partner;
        partner
            .animator
            .dress_in_traffic(fitting, self.pose.skis[0].preset.unwrap_or_default());
        partner.wind(game.ride.air(), game.last_view.eye);
        partner.local(&self.pose, &mut Vec::new(), clock as f64 * 0.001, &**hill);
    }

    // As in DemoSim, roll the skis farther than the torso. Match the
    // lean to lateral acceleration and put each boot on its own surface.
    fn carve(&mut self, hill: &Hill, p: DVec2, velocity: DVec2, clock: u64) {
        let surface = hill.surface(p.x, p.y);
        let n = surface.normal();
        let flat = DVec3::new(velocity.x, 0., velocity.y);
        let tangent = flat - DVec3::Y * (flat.dot(n) / n.y.max(0.1));
        let base = Pose::new(
            DVec3::new(p.x, surface.height, p.y),
            look_rotation(tangent, n),
        );
        let omega = std::f64::consts::TAU / self.line.period;
        let edge = (-self.phase.sin() * self.line.width * omega * omega / 9.81).atan();
        let lean = base.q * DQuat::from_rotation_z(0.76 * edge);
        let tuck = smoothstep(14., 24., self.line.speed) * (1. - edge.abs());
        let height = 0.88 - 0.12 * tuck - 0.06 * edge.abs();
        let s = &mut self.pose;
        s.tick = clock;
        s.time = clock as f64 * 0.001;
        s.velocity = tangent;
        s.com = base.p + lean * DVec3::Y * (height + 0.12);
        s.pelvis = Pose::new(base.p + lean * DVec3::new(0., height, -0.10), lean);
        s.upper = Pose::new(
            base.p + lean * DVec3::new(0., height + 0.39, 0.06 + 0.1 * tuck),
            base.q
                * DQuat::from_rotation_z(0.34 * edge)
                * DQuat::from_rotation_x(0.35 + 0.3 * tuck),
        );
        s.control.edge_target = edge;
        s.control.tuck = tuck;
        s.control.leg_extension = [0.6 + 0.3 * edge, 0.6 - 0.3 * edge];
        for (i, side) in [1., -1.].into_iter().enumerate() {
            let ski = &mut s.skis[i];
            let mut foot = base.point(DVec3::X * (side * 0.17));
            foot.y = hill.height(foot.x, foot.z);
            ski.pose = Pose::new(foot, base.q * DQuat::from_rotation_z(edge));
            ski.edge_angle = edge;
            ski.load = 420. * (1. + side * edge);
            s.boots[i] = Pose::new(ski.pose.point(ANKLE), ski.pose.q);
        }
    }

    pub fn shown(&self, eye: DVec3, own: DVec3) -> Shown {
        if self.visible
            && self.fade > 0.
            && let Some(mut shown) = self.partner.shown(eye, own)
        {
            shown.fade *= self.fade as f32;
            return shown;
        }
        self.partner.animator.shown(Default::default(), 0., false)
    }
}

#[test]
fn a_fall_needs_room_even_while_sliding() {
    let mut player = Snapshot {
        velocity: DVec3::Z * 12.,
        ..Default::default()
    };
    assert!(!give_room(&player));
    player.mode = SkierMode::Crashed;
    assert!(give_room(&player));
    let mut pass = Detour::default();
    for k in -120..=120 {
        let crossing = DVec2::new(0.1, k as f64 * 0.25);
        pass.steer(crossing, DVec2::Y, 0.016, give_room(&player));
        assert!((crossing + DVec2::Y.perp() * pass.offset).length() > 3.);
    }
    assert!(pass.offset.abs() < 0.01);
}

#[test]
fn a_sliding_player_cannot_stop_the_skier_ahead() {
    let skier = Snapshot {
        velocity: DVec3::Z * 21.,
        ..Default::default()
    };
    let mut player = Snapshot {
        com: DVec3::NEG_Z * 1.8,
        velocity: DVec3::Z * 25.,
        mode: SkierMode::Crashed,
        ..Default::default()
    };
    let mut pass = Detour::default();
    for _ in 0..45 {
        pass.steer(DVec2::new(0.1, 1.8), DVec2::Y, 0.004, true);
        assert_eq!(pass.pace(21., 0.004, catching(&skier, &player)), 1.);
    }
    assert_eq!(pass.offset, 0.);
    assert_eq!(pass.delay, 0.);
    player.com = DVec3::Z * 12.;
    assert!(!catching(&skier, &player));
    player.velocity = DVec3::ZERO;
    let mut speed = 21.;
    for frame in 0..500 {
        if frame == 200 {
            player.com = DVec3::X * 6.;
        }
        let next = 21. * pass.pace(21., 0.004, catching(&skier, &player));
        assert!((next - speed).abs() <= 3. * 0.004 + 1e-10);
        speed = next;
    }
    assert!(pass.delay > 0.);
    assert_eq!(speed, 21.);
}
