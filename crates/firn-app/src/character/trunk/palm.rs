//! A hand that lies on the snow in the fall is drawn on the snow. The arm is
//! fitted to keep the glove and the handle out of it, which alone would leave
//! the hand hanging over it.
use firn_sim::math::smoothstep;
use glam::{DQuat, DVec3};

use super::Trunk;
use crate::character::{
    joints::socket,
    people::head_and_hand_scale,
    skeleton::{RigidTransform, Skeleton},
};

/// Size of the hand in the fall, m.
const HAND: f64 = 0.055;

/// The hand in the fall and how far the fall has taken over the pose.
pub struct Resting {
    pub hand: DVec3,
    pub fall: f64,
    /// The roll of the upper arm in the last frame, and the time since, s.
    pub last: f64,
    pub dt: f64,
}

/// How fast the upper arm rolls to lay the hand down, rad/s.
const RATE: f64 = 6.;

/// The parts of a glove that can meet the snow first, and their size.
pub(super) fn pads(side: usize, cuff: DVec3, palm: DQuat, scale: f64) -> [(DVec3, f64); 3] {
    let sign = if side == 0 { 1. } else { -1. };
    [
        (DVec3::new(-0.004 * sign, -0.136, -0.023), 0.028),
        (DVec3::new(-0.004 * sign, -0.136, 0.042), 0.028),
        (DVec3::new(-0.014 * sign, -0.102, 0.077), 0.017),
    ]
    .map(|(offset, radius)| (cuff + palm * offset * scale, radius * scale))
}

impl Trunk {
    /// Roll the upper arm about its own length until the glove meets the snow.
    /// The elbow stays where it is and keeps its bend. Also returns the roll.
    pub fn lay_hand(
        &self,
        side: usize,
        joint: RigidTransform,
        [upper, hinge, wrist]: [DQuat; 3],
        resting: &Resting,
        skeleton: &Skeleton,
    ) -> (DQuat, f64) {
        let over = self.snow.height(resting.hand) - HAND;
        let weight = self.snow.firm * resting.fall * (1. - smoothstep(0.01, 0.06, over));
        // Beside a tree the arm has to stay where it is clear of the bark.
        if weight <= 0. || self.tree.is_some() || self.guiding {
            return (upper, 0.);
        }
        let scale = f64::from(head_and_hand_scale(skeleton.scale as f32));
        let axis = upper * DVec3::NEG_Y;
        let elbow = joint.p + axis * skeleton.upper_arm_len;
        let lower = upper * hinge;
        let cuff = lower * DVec3::NEG_Y * skeleton.forearm_len;
        let [a, b, c] = pads(side, cuff, lower * wrist, scale);
        let points = [a, b, c, (cuff, 0.055 * skeleton.scale)];
        let height = self.snow.height(elbow);
        let lowest = |roll: f64| {
            let turn = DQuat::from_axis_angle(axis, roll);
            points
                .map(|(p, radius)| {
                    let p = turn * p;
                    (height + p.dot(self.snow.up) - radius, p)
                })
                .into_iter()
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .unwrap_or_default()
        };
        // From the last roll: an arm that reaches the snow on either side stays on one.
        let mut goal = resting.last;
        if lowest(0.).0 <= 0. {
            goal = 0.;
        } else {
            for _ in 0..4 {
                let (gap, arm) = lowest(goal);
                // An arm pointing straight down has nothing to swing.
                let lever = axis.cross(arm).dot(self.snow.up);
                goal = (goal - gap * lever / (lever * lever + 0.001)).clamp(-0.6, 0.6);
            }
        }
        let step = RATE * resting.dt;
        let roll = resting.last + (goal - resting.last).clamp(-step, step);
        let turned = DQuat::from_axis_angle(axis, roll * weight) * upper;
        let socket = socket(joint.q.conjugate() * turned, false, skeleton.limits);
        (joint.q * socket, roll)
    }
}
