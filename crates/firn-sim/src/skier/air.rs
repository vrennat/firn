//! Turning the whole skier in the air. Forces and torques of the hidden hand on
//! the parts together, which push nobody along: used over curved walls
//! ([`super::Ride`]) and for tricks ([`super::Tricks`]).

use glam::{DQuat, DVec3};

use super::Skier;
use crate::math::look_rotation;
use crate::ski::Body;

/// The turn from one attitude to another, rad, world axes.
pub(super) fn turned(from: DQuat, to: DQuat) -> DVec3 {
    let q = to * from.conjugate();
    let q = if q.w < 0.0 { -q } else { q };
    q.to_scaled_axis()
}

/// How the skier is turned now: up from the feet to the body, and along the skis.
/// `up` and `along` stand in where that says nothing.
pub(super) fn attitude(s: &Skier, up: DVec3, along: DVec3) -> DQuat {
    let skis = s.feet[0].pose.forward() + s.feet[1].pose.forward();
    let body = (s.upper.com() * s.upper.mass + s.pelvis.com() * s.pelvis.mass)
        / (s.upper.mass + s.pelvis.mass);
    let feet = (s.ankle(0) + s.ankle(1)) * 0.5;
    let up = (body - feet).normalize_or(up);
    look_rotation(skis.reject_from(up).normalize_or(along), up)
}

/// Force and torque that make one body go round with the skier at `spin`, rad/s.
/// `rest` is the middle and the velocity of the whole skier, `quick` how firmly it
/// follows, 1/s, `most` the hardest it is turned, rad/s², and `ease` 0 to 1.
pub(super) fn carry(
    body: &Body,
    spin: DVec3,
    rest: (DVec3, DVec3),
    [quick, most]: [f64; 2],
    ease: f64,
) -> (DVec3, DVec3) {
    let arm = body.com() - rest.0;
    let q = body.pose.q;
    let turn = ((spin - body.spin) * quick).clamp_length_max(most) * ease;
    let torque = q * (body.inertia * (q.conjugate() * turn));
    // Each part goes round the middle of the skier with the rest.
    let miss = spin.cross(arm) - (body.velocity - rest.1);
    let round =
        (miss.reject_from(arm.normalize_or(DVec3::Y)) * quick).clamp_length_max(most) * ease;
    (round * body.mass, torque)
}
