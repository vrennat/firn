//! Sample the bent and twisted running edge for the skin and for landing spray.
use firn_sim::{
    math::smoothstep,
    ski::{SkiPreset, SkiShape},
    snapshot::{SKI_NODES, SkiNode, SkiSnap},
};
use glam::{DQuat, DVec3};

use super::{skeleton::RigidTransform, springs::DampedSpring3};

/// Angle of the spring-loaded jaw at the back of the binding, radians.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Heel(f64);

impl Heel {
    pub fn turn(
        &mut self,
        ski: RigidTransform,
        boot: RigidTransform,
        attached: bool,
        rise: f64,
        dt: f64,
    ) -> DQuat {
        // Spring open in about two frames at 60 Hz. Once the ski is
        // back on the snow the last 3 cm of heel travel close the jaw.
        self.0 = if attached {
            0.
        } else if rise < firn_sim::crash::Ragdoll::SKI_RETURN[1] {
            (self.0 + 32. * dt).min(1.)
        } else {
            let lug = DVec3::new(0., -0.10, -0.109);
            let plate = ski.point(firn_sim::skier::ANKLE + lug);
            smoothstep(0., 0.03, boot.point(lug).distance(plate))
        };
        DQuat::from_rotation_x(-self.0)
    }
}

/// Two skis can have the same length and different tails. Only infer a
/// missing identity for older snapshots when the length is unambiguous.
pub fn preset(ski: &SkiSnap) -> Option<SkiPreset> {
    if let Some(preset) = ski.preset {
        return Some(preset);
    }
    let length = ski.nodes[SKI_NODES - 1].s - ski.nodes[0].s;
    let mut matches = SkiPreset::ALL
        .into_iter()
        .filter(|p| (SkiShape::preset(*p).length - length).abs() < 0.01);
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

/// Base height and twist about the ski at a distance from the binding.
pub fn sample(nodes: &[SkiNode; SKI_NODES], q: f64) -> (f64, f64) {
    if q <= nodes[0].s {
        return (nodes[0].height, nodes[0].twist);
    }
    if q >= nodes[SKI_NODES - 1].s {
        return (nodes[SKI_NODES - 1].height, nodes[SKI_NODES - 1].twist);
    }
    for i in 0..(SKI_NODES - 1) {
        let a = nodes[i];
        let b = nodes[i + 1];
        if q <= b.s {
            let t = ((q - a.s) / (b.s - a.s).max(1e-6)).clamp(0.0, 1.0);
            return (
                a.height + (b.height - a.height) * t,
                a.twist + (b.twist - a.twist) * t,
            );
        }
    }
    (nodes[SKI_NODES - 1].height, nodes[SKI_NODES - 1].twist)
}

/// One section in the frame of the boot. Only the flex carries momentum,
/// never the binding or the trajectory of a released ski.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Flex {
    spring: Option<DampedSpring3>,
    unloading: Option<DVec3>,
}

impl Flex {
    pub fn section(
        &mut self,
        nodes: &[SkiNode; SKI_NODES],
        s: f64,
        dt: f64,
        unloading: bool,
    ) -> RigidTransform {
        if s == 0. {
            return RigidTransform::IDENTITY;
        }
        let (h, tw) = sample(nodes, s);
        let lo = (s - 0.04).max(nodes[0].s);
        let hi = (s + 0.04).min(nodes[SKI_NODES - 1].s);
        let slope = (sample(nodes, hi).0 - sample(nodes, lo).0) / (hi - lo).max(1e-4);
        let target = DVec3::new(h, -slope.atan(), tw);
        let spring = self
            .spring
            .get_or_insert_with(|| DampedSpring3::new(target));
        // The fall already eases the beam back to rest. Carry the change
        // directly so the spring only settles the offset at handoff.
        if unloading && let Some(last) = self.unloading {
            spring.pos += target - last;
        }
        self.unloading = unloading.then_some(target);
        // A bump pushing up on the base needs a quicker response than
        // chatter or the ski unwinding as the binding releases.
        let push = smoothstep(0.02, 0.10, h - spring.pos.x);
        spring.step(target, 54. + 24. * push, 1., dt);
        let [height, pitch, twist] = spring.pos.to_array();
        RigidTransform::new(
            DVec3::new(0., height, s),
            DQuat::from_rotation_x(pitch) * DQuat::from_rotation_z(twist),
        )
    }
}
