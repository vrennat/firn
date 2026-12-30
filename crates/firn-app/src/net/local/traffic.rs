//! Background skiers follow the groomer at display rate. Only the three
//! original practice partners need a Sim. These poses never enter Ride.
use super::{Fitting, GameSession, Hill, LocalSkiers, Partner, Piste, Shown, Snapshot, presets};
use firn_sim::{
    math::{Pose, look_rotation, smoothstep, sqrt},
    ski::{SkiPreset, SkiShape},
    skier::ANKLE,
    snapshot::SKI_NODES,
};
use glam::{DQuat, DVec2, DVec3, Vec3Swizzles};

#[derive(Clone, Copy)]
struct Line {
    look: usize,
    lead: f64,
    lane: f64,
    speed: f64,
    width: f64,
    period: f64,
}

const fn line(look: usize, lead: f64, lane: f64, speed: f64, width: f64, period: f64) -> Line {
    Line {
        look,
        lead,
        lane,
        speed,
        width,
        period,
    }
}

// Stagger the passes. A slower pair set off ahead, with faster skiers
// coming through the terrace behind the player on opposite shoulders.
const LINES: [Line; 8] = [
    line(4, 36., -10., 11., 2.7, 3.9),
    line(7, -14., 12., 21., 2.1, 3.2),
    line(8, 53., 7., 13., 3.4, 4.4),
    line(3, 82., -4., 16., 4.1, 4.8),
    line(9, -33., -12., 23., 2.4, 3.5),
    line(2, 23., 8., 8., 2.6, 4.9),
    line(1, 14., -7., 14., 3.1, 4.1),
    line(6, 64., 4., 19., 4.8, 4.6),
];

pub(super) struct Passer {
    line: Line,
    partner: Partner,
    pose: Snapshot,
    along: f64,
    phase: f64,
    fade: f64,
    last: Option<u64>,
}

impl Passer {
    pub fn group(mode: LocalSkiers, shared: bool) -> Vec<Self> {
        let lines = match (mode, shared) {
            (LocalSkiers::Mixed, false) => &LINES[..5],
            (LocalSkiers::Mixed, true) => &LINES[..],
            (LocalSkiers::Learner, true) => &LINES[5..6],
            (LocalSkiers::Cruiser, true) => &LINES[6..7],
            (LocalSkiers::Racer, true) => &LINES[7..8],
            _ => &[],
        };
        lines.iter().copied().map(Self::new).collect()
    }

    fn new(line: Line) -> Self {
        let mut partner = Partner::default();
        partner.wear(presets()[line.look].look);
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
            line,
            partner,
            pose,
            along: 0.,
            phase: line.look as f64 * 2.4,
            fade: 0.,
            last: None,
        }
    }

    pub fn snapshot(&self) -> (f64, &Snapshot) {
        (self.fade, &self.pose)
    }

    pub fn yield_slot(&mut self) {
        self.fade = 0.;
        self.last = None;
    }

    pub fn step(
        &mut self,
        game: &GameSession,
        piste: &Piste,
        terrace: bool,
        at: usize,
        clock: u64,
        wanted: bool,
        occupied: &[DVec2],
        fitting: Fitting,
    ) {
        let hill = &game.ride.hill;
        let last = self.last.replace(clock);
        let dt = clock.saturating_sub(last.unwrap_or(clock)) as f64 * 0.001;
        let line = self.line;
        let start = if terrace { -40. } else { 0. };
        let here = at as f64;
        if last.is_none() {
            self.along = (here + line.lead).max(start);
        } else {
            self.along += line.speed * dt;
            self.phase += std::f64::consts::TAU * dt / line.period;
        }

        // Recycle only beyond the fade. At rest the next arrival always
        // comes from uphill. On a fast descent replenish the view ahead.
        let end = piste.left(0) as f64;
        let gap = self.along - here;
        if !(-50. ..=146.).contains(&gap) || self.along > end {
            self.along = if gap < -50. && here + 130. < end {
                here + 126. + line.lane
            } else {
                (here - 40.).max(start)
            };
            self.fade = 0.;
            return;
        }
        if self.fade == 0. {
            if !wanted {
                return;
            }
            // Reset cloth and pole plants after crossing the hidden seam.
            self.partner.clear();
        }

        let lane = line.lane + line.width * self.phase.sin();
        let p = piste.line(self.along, lane);
        let clear = |s: f64, point: DVec2| {
            if !hill.bounds().contains(point.x, point.y)
                || (!(terrace && s < 12.)
                    && hill.world().is_some_and(|w| !w.groomed(point.x, point.y)))
                || !piste.available(hill, point)
            {
                return false;
            }
            let mut free = true;
            hill.obstacles(point.x, point.y, 3., &mut |_| free = false);
            free
        };
        if !clear(self.along, p) {
            self.fade = 0.;
            return;
        }
        let ahead = self.along + line.speed * 0.55;
        let next_lane = line.lane
            + line.width * (self.phase + std::f64::consts::TAU * 0.55 / line.period).sin();
        let open = wanted && clear(ahead, piste.line(ahead, next_lane));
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
            .min(smoothstep(0., 15., end - self.along));
        // Beyond the fade radius a neighbour cannot change the result.
        for &other in occupied {
            let gap = p.distance_squared(other);
            if gap < 6. * 6. {
                self.fade = self.fade.min(smoothstep(2.5, 6., sqrt(gap)));
            }
        }
        if self.fade <= 0. {
            return;
        }

        let forward = (piste.line(self.along + 2., lane) - piste.line(self.along - 2., lane))
            .normalize_or(DVec2::Y);
        let sideways = line.width * std::f64::consts::TAU / line.period * self.phase.cos();
        let velocity = forward * line.speed + forward.perp() * sideways;
        self.carve(hill, p, velocity, clock);
        let partner = &mut self.partner;
        partner.animator.fitting = fitting;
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
        if self.fade > 0.
            && let Some(mut shown) = self.partner.shown(eye, own)
        {
            shown.fade *= self.fade as f32;
            return shown;
        }
        self.partner.animator.shown(Default::default(), 0., false)
    }
}
