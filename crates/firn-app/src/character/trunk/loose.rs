//! A released ski inherits the last visible turn at the cuff. It can
//! then twist free of the trees without steering the skier.
use firn_sim::{
    crash::Ragdoll,
    math::{Pose, smoothstep},
    ski::SkiShape,
    terrain::{ObstacleKind, Terrain},
};
use glam::{DQuat, DVec3};

use super::{Trunk, closest, snow::low_end};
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
        // As the last of the turn unwinds the low end can dig in, even
        // when the binding is above the snow. Let the ski ride up on it.
        if self.snow.firm > 0.
            && (shift.pos.length_squared() > 1e-6 || turn.pos.length_squared() > 1e-6)
        {
            let base = ski.p + shift.pos;
            let q = DQuat::from_scaled_axis(turn.pos) * ski.q;
            let n = q.conjugate() * up;
            let end = low_end(shape, n).dot(n);
            let height = (base.y - hill.height(base.x, base.z)) * up.y;
            let need = 0.05 * n.x.abs() - height - end - 0.010;
            shift.pos.y += need.clamp(0., 0.095) * self.snow.firm;
        }
    }
}
