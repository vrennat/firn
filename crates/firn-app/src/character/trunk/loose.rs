//! A released ski inherits the last visible turn at the cuff. It can
//! then twist free of the trees without steering the skier.
use firn_sim::{
    crash::Ragdoll,
    math::{Pose, smoothstep},
    ski::SkiShape,
    terrain::{ObstacleKind, Terrain},
};
use glam::{DQuat, DVec3};

use super::{Trunk, closest};
use crate::character::{skeleton::RigidTransform, springs::DampedSpring3};

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Released {
    shift: DampedSpring3,
    turn: DampedSpring3,
}

impl Trunk {
    /// Keep the difference from the simulated ski, in world space. On
    /// release the simulation still supplies the motion of the loose ski.
    pub fn bound(&mut self, side: usize, ski: Pose, shown: RigidTransform) {
        let offset = if self.tree.is_some() {
            shown.p - ski.p
        } else {
            DVec3::ZERO
        };
        self.loose[side] = Released {
            shift: DampedSpring3::new(offset),
            turn: DampedSpring3::new((shown.q * ski.q.conjugate()).to_scaled_axis()),
        };
    }

    pub fn loose(&self, side: usize, rise: f64, ski: &mut RigidTransform) {
        let [away, here] = Ragdoll::SKI_RETURN;
        let Released { shift, turn } = self.loose[side];
        ski.p += shift.pos + self.slide * smoothstep(away, here, rise);
        ski.q = DQuat::from_scaled_axis(turn.pos) * ski.q;
    }

    pub(super) fn dropped(
        &mut self,
        side: usize,
        ski: Pose,
        rise: f64,
        shape: &SkiShape,
        hill: &dyn Terrain,
        dt: f64,
    ) {
        if rise >= Ragdoll::SKI_RETURN[0] {
            // The ski is out of sight. The return starts at the boot.
            self.loose[side] = Released::default();
            return;
        }
        let Released { shift, turn } = &mut self.loose[side];
        turn.step(DVec3::ZERO, 16., 1., dt);
        shift.step(DVec3::ZERO, 22., 1., dt);
        let at = ski.p + shift.pos;
        let rotation = DQuat::from_scaled_axis(turn.pos);
        let forward = rotation * ski.forward();
        let up = self.snow.up;
        let mut slip = DVec3::ZERO;
        let mut yaw = 0.;
        // When opposite ends meet two trunks, sliding off one can
        // bury the other. Allow the ski to swivel about its middle.
        let limit = 8. * dt;
        // The open heel sticks out past the edge of a ski on its side.
        const ROOM: f64 = 0.113;
        hill.obstacles(at.x, at.z, shape.tip() + ROOM, &mut |tree| {
            if tree.kind != ObstacleKind::Tree
                || !tree.is_whole()
                || at.y >= tree.position.y + tree.height
            {
                return;
            }
            // Opposite ends can catch on different trees. Use each
            // contact to turn the ski, then slide the remaining distance.
            let base = (at - tree.position).with_y(0.) + slip;
            let way = DQuat::from_axis_angle(up, yaw) * forward;
            let near = closest(shape, base, way);
            let depth = tree.radius + ROOM - near.length();
            if depth > 0. {
                let out = near.normalize_or(base.normalize_or_zero());
                let lever = (near - base).cross(out).dot(up);
                let change = depth * lever / (lever * lever + 0.23);
                let next = (yaw + change).clamp(-limit, limit);
                slip += out * (depth - (next - yaw) * lever);
                yaw = next;
            }
        });
        if yaw != 0. {
            turn.pos = (DQuat::from_axis_angle(up, yaw) * rotation).to_scaled_axis();
        }
        if let Some(out) = slip.try_normalize() {
            let depth = slip.length();
            if rise == 0. {
                slip = slip.clamp_length_max(12. * dt);
            }
            let climb = hill.height(at.x + slip.x, at.z + slip.z) - hill.height(at.x, at.z);
            shift.pos += slip.with_y(climb.clamp(-depth, depth));
            shift.vel -= out * shift.vel.dot(out).min(0.);
        }
        // The tip can be on a different part of a roller from the boot.
        // Check both steel edges, even when no trunk has moved the ski.
        if self.snow.firm > 0. {
            let base = ski.p + shift.pos;
            let q = DQuat::from_scaled_axis(turn.pos) * ski.q;
            let mut need = 0.0_f64;
            for z in [
                shape.tail(),
                0.5 * (shape.tail() - shape.wide_tail),
                -shape.wide_tail,
                -0.5 * (shape.wide_tail + shape.rise_from_tail),
                -shape.rise_from_tail,
                -0.5 * shape.rise_from_tail,
                0.,
                0.5 * shape.rise_from_tip,
                shape.rise_from_tip,
                0.5 * (shape.wide_tip + shape.rise_from_tip),
                shape.wide_tip,
                0.5 * (shape.tip() + shape.wide_tip),
                shape.tip(),
            ] {
                let middle = base + q * DVec3::new(0., shape.base(z), z);
                let side = q * DVec3::X * shape.half_width(z);
                for p in [middle - side, middle + side] {
                    need = need.max(hill.height(p.x, p.z) - p.y - 0.003);
                }
            }
            shift.pos.y += need.min(0.095) * self.snow.firm;
        }
    }
}

#[test]
fn a_released_ski_rests_on_its_running_edge_without_a_tree() {
    use firn_sim::{ski::SkiPreset, snow::SnowPreset, test_hill::Plane};
    let hill = Plane::preset(0., SnowPreset::FirmGroomed);
    for kind in [SkiPreset::AllMountain, SkiPreset::Powder, SkiPreset::Carver] {
        let shape = SkiShape::preset(kind);
        let ski = Pose::new(DVec3::Y * 0.007, DQuat::from_rotation_z(0.62));
        let mut trunk = Trunk::default();
        trunk.snow.up = DVec3::Y;
        let mut gap = |firm: f64| {
            trunk.snow.firm = firm;
            trunk.dropped(0, ski, 0., &shape, &hill, 1. / 120.);
            let start = ski.p.y + trunk.loose[0].shift.pos.y;
            (0..101)
                .map(|i| {
                    let z = shape.tail() + shape.length * f64::from(i) / 100.;
                    start + (ski.q * DVec3::new(-shape.half_width(z), shape.base(z), z)).y
                })
                .fold(f64::INFINITY, f64::min)
        };
        assert!(gap(0.) < -0.018);
        let edge = gap(1.);
        assert!((-0.009..0.001).contains(&edge), "{kind:?} gap {edge:.4}");
        for _ in 0..40 {
            assert!((gap(1.) - edge).abs() < 0.0001);
        }
    }
}
