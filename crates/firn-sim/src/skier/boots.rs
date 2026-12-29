//! Ski and boot contact when one ski gets knocked inward faster than the legs
//! can react. The skis themselves can still cross above one another.
use crate::{
    math::{Pose, closest, cos, sin},
    ski::{Body, Ski},
};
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
            capsules(left, right, a, b, ra + rb, dt);
        }
    }
}

fn capsules(left: &mut Body, right: &mut Body, a: [DVec3; 2], b: [DVec3; 2], width: f64, dt: f64) {
    let (s, t) = closest(a, b);
    let p = a[0].lerp(a[1], s);
    let q = b[0].lerp(b[1], t);
    let gap = p.distance(q) - width;
    if gap <= 0.02 {
        let n = (p - q).normalize_or(left.pose.left());
        resist(left, right, (p + q) * 0.5, n, gap, dt);
    }
}

/// Check the inside edges where the shovels and tails flare. When one boot
/// leads, the wider end of the trailing ski meets the other ski farther in.
/// A raised ski can still cross over its neighbour.
pub(super) fn edges(feet: &mut [Body; 2], skis: &[Ski; 2], dt: f64) {
    let [left, right] = feet;
    let (a, b) = (left.pose, right.pose);
    let forward = a.forward() + b.forward();
    if forward.length_squared() < 3.0 {
        return;
    }
    let along = forward.normalize();
    let Some(side) = (a.left() + b.left()).reject_from(along).try_normalize() else {
        return;
    };
    let offset = a.p - b.p;
    let shape = &skis[0].shape;
    let stagger = offset.dot(along) / a.forward().dot(along);
    let up = along.cross(side);
    // On a staggered touchdown the heel piece can meet the other toe
    // while the shells and both ends of the skis are still clear.
    if offset.length_squared() < 0.60 * 0.60 {
        let binding = |pose: Pose| [-0.18, 0.18].map(|z| pose.point(DVec3::new(0., 0.08, z)));
        capsules(left, right, binding(a), binding(b), 0.18, dt);
    }
    for z in [shape.wide_tip, -shape.wide_tail] {
        let [l, r] = if z * stagger > 0. {
            [z - stagger, z]
        } else {
            [z, z + stagger]
        };
        if l * r < 0. {
            continue;
        }
        let delta = offset + a.forward() * l - b.forward() * r;
        if !(0.0..=0.21).contains(&delta.dot(side)) {
            continue;
        }
        let edge = |i: usize, pose: Pose, z: f64, sign: f64| {
            let (height, twist) = skis[i].deflection(z);
            let width = sign * skis[i].shape.half_width(z);
            pose.point(DVec3::new(
                width * cos(twist),
                height + width * sin(twist),
                z,
            ))
        };
        let p = edge(0, a, l, -1.);
        let q = edge(1, b, r, 1.);
        // Allow for the curved shoulder beyond the widest station. Only
        // block a crossing when the two sidewalls overlap in height.
        let gap = (p - q).dot(side) - 0.012;
        if gap < 0.02 && (p - q).dot(up).abs() < 0.032 {
            resist(left, right, (p + q) * 0.5, side, gap, dt);
        }
    }
}

/// While one leg supports the body, the other shin can pass above
/// its boot but cannot trade places with it. Check the stance across
/// the snow, since rolling a ski changes which way its sidewall points.
pub(super) fn stance(feet: &mut [Body; 2], across: DVec3, dt: f64) {
    let [left, right] = feet;
    let a = left.pose.point(super::ANKLE);
    let b = right.pose.point(super::ANKLE);
    let gap = (b - a).dot(across) - 0.16;
    if gap < 0.02 {
        resist(left, right, (a + b) * 0.5, -across, gap, dt);
    }
}

fn resist(left: &mut Body, right: &mut Body, at: DVec3, n: DVec3, gap: f64, dt: f64) {
    let closing = (right.velocity_at(at) - left.velocity_at(at)).dot(n);
    // Remove only the part of the closing speed that would
    // carry one ski through the other on the next tick.
    let stop = closing - gap.max(0.) / dt;
    if stop <= 0. {
        return;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ski::SkiShape, skier::Skier};

    #[test]
    fn a_staggered_landing_cannot_drive_a_binding_into_the_other_boot() {
        let shape = SkiShape::preset(Default::default());
        let skier = Skier::new(&shape, Default::default(), &Default::default());
        let mut feet = skier.feet;
        for (foot, sign) in feet.iter_mut().zip([1., -1.]) {
            foot.pose = Pose::new(DVec3::new(0.078, 0.04, 0.115) * sign, glam::DQuat::IDENTITY);
            foot.velocity = DVec3::new(-2. * sign, 0., 15.);
        }
        contact(&mut feet, 0.001);
        let before = feet;
        edges(&mut feet, &skier.skis, 0.001);
        let energy = |pair: &[Body; 2]| pair[0].kinetic() + pair[1].kinetic();
        assert!(energy(&feet) < energy(&before) - 1.);
        assert!((feet[0].velocity + feet[1].velocity).distance(30. * DVec3::Z) < 1e-8);
    }

    #[test]
    fn a_shovel_can_pass_over_but_not_through_its_neighbour() {
        let shape = SkiShape::preset(Default::default());
        let skier = Skier::new(&shape, Default::default(), &Default::default());
        let mut feet = skier.feet;
        let z = shape.wide_tip;
        let y = skier.skis[0].deflection(z).0;
        // A closing wedge with both inside edges touching at the origin.
        for (foot, sign) in feet.iter_mut().zip([1., -1.]) {
            let q = glam::DQuat::from_rotation_y(-0.13 * sign);
            let rim = DVec3::new(-sign * shape.half_width(z), y, z);
            foot.pose = Pose::new(-(q * rim), q);
            foot.velocity = DVec3::new(-2. * sign, 0., 22.);
        }
        let before = feet;
        edges(&mut feet, &skier.skis, 0.001);
        let [l, r] = feet.map(|foot| foot.velocity_at(DVec3::ZERO).x);
        assert!(l >= r - 1e-8, "shovels still closing at {} m/s", r - l);
        feet = before;
        feet[0].pose.p.y += 0.055;
        let raised = feet;
        edges(&mut feet, &skier.skis, 0.001);
        assert_eq!(feet, raised);
    }

    #[test]
    fn a_high_step_cannot_pull_the_ankles_past_one_another() {
        let shape = SkiShape::preset(Default::default());
        let skier = Skier::new(&shape, Default::default(), &Default::default());
        let mut feet = skier.feet;
        for (foot, sign) in feet.iter_mut().zip([1., -1.]) {
            foot.pose = Pose::new(DVec3::new(0.08, 0.125, 0.1) * sign, glam::DQuat::IDENTITY);
            foot.velocity = DVec3::new(-2. * sign, 0., 15.);
            foot.spin = DVec3::ZERO;
        }
        let before = feet;
        contact(&mut feet, 0.001);
        edges(&mut feet, &skier.skis, 0.001);
        assert_eq!(feet, before);
        stance(&mut feet, -DVec3::X, 0.001);
        let [l, r] = feet;
        let at = super::super::ANKLE;
        assert!((l.velocity_at(at).x - r.velocity_at(at).x).abs() < 1e-8);
        assert!((l.velocity + r.velocity).distance(30. * DVec3::Z) < 1e-8);
        assert!(l.kinetic() + r.kinetic() < before[0].kinetic() + before[1].kinetic());
        let apart = before.map(|mut f| {
            f.velocity.x *= -1.;
            f
        });
        feet = apart;
        stance(&mut feet, -DVec3::X, 0.001);
        assert_eq!(feet, apart);
    }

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
