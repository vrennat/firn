//! What the parts of the body are told in every frame.
use firn_sim::grind::Rail;
use firn_sim::math::smoothstep;
use firn_sim::snapshot::{SkierMode, Snapshot};
use glam::{DQuat, DVec3};

use super::{
    CharacterTuning, flight::Flight, look::Look, motion::Motion, skeleton::Skeleton, slide,
    tumble::Tumble,
};
use crate::fall::normal;

/// The run and the skier in it. No part of the body changes any of this.
pub(super) struct Frame<'a> {
    pub s: &'a Snapshot,
    pub tune: &'a CharacterTuning,
    pub skel: &'a Skeleton,
    pub look: &'a Look,
    pub flight: &'a Flight,
    pub ground: &'a dyn Fn(f64, f64) -> f64,
    pub rails: &'a [Rail],
    /// Where the eyes are told to look.
    pub look_ahead: Option<DVec3>,
    /// How far the view is from a camera on the skier, 0 to 1.
    pub worn: f64,
    /// Poles in the hands.
    pub equipped: bool,
    pub dt: f64,
}

/// What the snapshot says about the way a skier stands. Shares are 0 to 1, sides
/// are -1 to 1, and everything points where the skier is, not the simulation's axes.
#[derive(Clone, Copy, Debug)]
pub(super) struct Reading {
    pub skiing: bool,
    pub speed: f64,
    /// Share of the pose that the fall has, of the crouch at a pin, and of both.
    pub fall: f64,
    pub rise: f64,
    pub blend: f64,
    pub falling: bool,
    /// Down out of the wind, on the snow.
    pub tuck: f64,
    pub effort: f64,
    /// Seconds into a push with the poles, and how hard they press.
    pub stroke: f64,
    pub press: f64,

    /// Up from the slope, across it to the left and along the skis.
    pub snow_up: DVec3,
    pub across: DVec3,
    pub forward: DVec3,
    /// From between the boots to the hips.
    pub stance: DVec3,
    /// Share of the weight on snow, without a rail.
    pub on_snow: f64,
    pub hardness: f64,
    pub powder: f64,

    /// Mean edge angle of the skis, rad.
    pub edge: f64,
    /// How deep the skier is in a turn, to the right, and off balance.
    pub turn: f64,
    pub balance: f64,
    /// The side that is lower in the air.
    pub tip: f64,

    /// Direction of travel, in the world and from the hips.
    pub travel: DVec3,
    pub path: DVec3,
    /// Speed over the slope the way the skis point, m/s.
    pub along: f64,
    /// Tails first.
    pub backing: f64,

    /// Chatter of the skis in the body, sideways and up, m.
    pub shake: [f64; 2],
    /// Chest out and in, 1 to -1.
    pub breath: f64,
}

impl Reading {
    pub fn new(f: &Frame, motion: &Motion, tumble: &Tumble) -> Self {
        let (s, tune, flight) = (f.s, f.tune, f.flight);
        let skiing = s.mode == SkierMode::Skiing;
        let speed = s.velocity.length();
        // Holding on to go fast tucks a skier on the snow. A trick in the air has its
        // own way to be small.
        let tuck = s.control.tuck.clamp(0.0, 1.0) * (1. - flight.turning());
        let stroke = if f.equipped { s.control.stroke } else { 0. };
        let hardness = 0.5 * (s.skis[0].hardness + s.skis[1].hardness);
        let avg_sink = 0.5 * (s.skis[0].sinkage + s.skis[1].sinkage);
        let [left, right] = motion.edges();
        let edge = 0.5 * (left + right);

        // Undo ski roll to measure inclination relative to the slope, even
        // when traversing. The render contract only publishes wanted edge,
        // so reserve the last part of that angle for knee angulation.
        // A loose ski can be anywhere, including on its back. With both
        // boots free, take the slope directly from the snow under the body.
        let snow_up = s
            .skis
            .iter()
            .filter(|ski| ski.attached)
            .map(|ski| ski.pose.q * DQuat::from_rotation_z(-ski.edge_angle) * DVec3::Y)
            .sum::<DVec3>()
            .try_normalize()
            .unwrap_or_else(|| normal(f.ground, s.pelvis.p));
        let across = snow_up
            .cross(s.pelvis.forward())
            .normalize_or(s.pelvis.left());
        let stance = s.pelvis.p - (s.boots[0].p + s.boots[1].p) * 0.5;
        let lean = (-stance.dot(across)).atan2(stance.dot(snow_up));
        let balance = ((lean - tune.turn.balance[0] * s.control.edge_target)
            / tune.turn.balance[1])
            .clamp(-1., 1.);
        let turn = (tune.turn.depth[0] * edge + tune.turn.depth[1] * lean).clamp(-1., 1.);
        // Edges and lean over the snow say nothing in the air. There a skier
        // falls to the side that is lower.
        let tip = -s.pelvis.left().y.clamp(-1., 1.) * flight.fight;
        let balance = balance + (tip - balance) * flight.aloft;
        let turn = turn * (1. - flight.aloft);
        let powder = ((tune.turn.soft[0] - hardness) / tune.turn.soft[1])
            .clamp(0.0, 1.0)
            .max(((avg_sink - tune.turn.deep[0]) / tune.turn.deep[1]).clamp(0.0, 1.0));
        let forward = across.cross(snow_up);
        let along = s.velocity.dot(forward);
        let travel = s.velocity.normalize_or_zero();
        let path = s.pelvis.q.normalize().conjugate() * travel;
        let switch = tune.stance;
        let backing = smoothstep(switch.switch[0], switch.switch[1], -path.z)
            * smoothstep(switch.switch_from[0], switch.switch_from[1], -along);
        Self {
            skiing,
            speed,
            fall: tumble.fall(),
            rise: tumble.rise(),
            blend: tumble.blend(),
            falling: tumble.going(),
            tuck,
            effort: s.control.effort.clamp(0.0, 1.0),
            stroke,
            press: smoothstep(0., 0.48, stroke) * (1. - smoothstep(0.55, 1.18, stroke)),
            snow_up,
            across,
            forward,
            stance,
            on_snow: if skiing {
                (1. - flight.aloft) * slide::upright(&s.grind)
            } else {
                0.
            },
            hardness,
            powder,
            edge,
            turn,
            balance,
            tip,
            travel,
            path,
            along,
            backing,
            shake: chatter(f, speed, powder),
            breath: motion.breath(),
        }
    }
}

/// Small shake from the snow, sideways and up, m. The boots never have it.
fn chatter(f: &Frame, speed: f64, powder: f64) -> [f64; 2] {
    let (s, buzz, t) = (f.s, f.tune.buzz, f.s.time);
    let load = (s.skis[0].load + s.skis[1].load).max(0.0);
    let amp = if s.mode == SkierMode::Skiing {
        f.tune.micro_shake_scale
            * (load / buzz.load[0]).clamp(0.0, buzz.load[1])
            * (speed / buzz.speed[0]).clamp(0.0, buzz.speed[1])
            * (1.0 - buzz.powder * powder)
    } else {
        0.0
    };
    [
        amp * buzz.sizes[2] * (t * buzz.waves[2]).cos(),
        amp * ((t * buzz.waves[0]).sin() * buzz.sizes[0]
            + (t * buzz.waves[1]).sin() * buzz.sizes[1]),
    ]
}
