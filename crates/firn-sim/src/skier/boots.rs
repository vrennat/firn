//! Boot contact when one ski gets knocked inward faster than the legs
//! can react. The skis themselves can still cross above one another.
use crate::{math::closest, ski::Body};
use glam::DVec3;

/// Centre lines and radii of shell and cuff in the ski frame, metres.
/// The cuff includes the lower shin and gaiter. When the outer ski
/// unloads, its inside edge can otherwise cut across the other shin.
const PARTS: [([DVec3; 2], f64); 2] = [
    (
        [DVec3::new(0., 0.10, -0.093), DVec3::new(0., 0.10, 0.115)],
        0.062,
    ),
    (
        [DVec3::new(0., 0.14, -0.032), DVec3::new(0., 0.295, 0.)],
        0.091,
    ),
];

pub(super) fn contact(feet: &mut [Body; 2], dt: f64) {
    let [left, right] = feet;
    if left.com().distance_squared(right.com()) > 0.50 * 0.50 {
        return;
    }
    let parts = |foot: &Body| PARTS.map(|(line, r)| (line.map(|p| foot.pose.point(p)), r));
    let other = parts(right);
    for (a, ra) in parts(left) {
        for (b, rb) in other {
            let (s, t) = closest(a, b);
            let p = a[0].lerp(a[1], s);
            let q = b[0].lerp(b[1], t);
            let gap = p.distance(q) - (ra + rb);
            if gap > 0.02 {
                continue;
            }
            let n = (p - q).normalize_or(left.pose.left());
            let at = (p + q) * 0.5;
            let closing = (right.velocity_at(at) - left.velocity_at(at)).dot(n);
            // Remove only the part of the closing speed that would
            // carry the boots through one another on the next tick.
            let stop = closing - gap.max(0.) / dt;
            if stop <= 0. {
                continue;
            }
            // Two equal and opposite impulses through one world point.
            let response = |foot: &Body| {
                let arm = (at - foot.com()).cross(n);
                let q = foot.pose.q;
                let spin = q * ((q.conjugate() * arm) / foot.inertia);
                (spin, 1. / foot.mass + spin.dot(arm))
            };
            let (l, u) = response(left);
            let (r, v) = response(right);
            let impulse = stop / (u + v);
            left.velocity += n * (impulse / left.mass);
            left.spin += l * impulse;
            right.velocity -= n * (impulse / right.mass);
            right.spin -= r * impulse;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ski::SkiShape, skier::Skier};

    #[test]
    fn closing_boot_contact_dissipates_energy_and_conserves_momentum() {
        let shape = SkiShape::preset(Default::default());
        let mut feet = Skier::new(&shape, Default::default(), &Default::default()).feet;
        for (foot, sign) in feet.iter_mut().zip([1., -1.]) {
            foot.pose.p.x = sign * 0.060;
            foot.velocity = DVec3::new(-1.5 * sign, -3., 22.);
        }
        let momentum = |feet: &[Body; 2]| {
            let mut linear = DVec3::ZERO;
            let mut angular = DVec3::ZERO;
            for foot in feet {
                let mv = foot.mass * foot.velocity;
                let q = foot.pose.q;
                linear += mv;
                angular += foot.com().cross(mv) + q * (foot.inertia * (q.conjugate() * foot.spin));
            }
            [linear, angular]
        };
        let before = momentum(&feet);
        let energy = feet[0].kinetic() + feet[1].kinetic();
        contact(&mut feet, 0.001);
        for (was, now) in before.into_iter().zip(momentum(&feet)) {
            assert!(was.distance(now) < 1e-8);
        }
        assert!(feet[0].kinetic() + feet[1].kinetic() < energy - 1.);
        let separating = feet.map(|mut f| {
            f.spin = DVec3::ZERO;
            f.velocity = f.pose.p * 10.;
            f
        });
        feet = separating;
        contact(&mut feet, 0.001);
        assert_eq!(feet, separating);
    }
}
