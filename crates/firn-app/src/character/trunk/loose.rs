//! A released ski inherits the last visible turn at the cuff. It can
//! then twist free of the trees without steering the skier.
use firn_sim::{
    crash::Ragdoll,
    math::{Pose, smoothstep},
    ski::SkiShape,
    snapshot::Snapshot,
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

impl Released {
    // The thin contact rods can pass closer than the edges of the
    // shovels. Use their simulated separation to choose the side. A
    // last turn inherited from the boot can point across the other ski.
    fn clear_bound_ski(&mut self, ski: Pose, bound: Pose, shape: &SkiShape, dt: f64) {
        let [a, b] = [ski, bound]
            .map(|p| [shape.tail(), shape.tip()].map(|z| p.point(DVec3::new(0., 0.025, z))));
        let (t, u) = firn_sim::math::closest(a, b);
        let gap = a[0].lerp(a[1], t) - b[0].lerp(b[1], u);
        let room = 2. * shape.half_width(shape.wide_tip);
        if gap.length_squared() >= room * room {
            return;
        }
        let shift = &mut self.shift;
        let out = gap.normalize_or(shift.pos.normalize_or_zero());
        let need = room - (gap + shift.pos).dot(out);
        if need > 0. {
            // Bound the motion even on a crossing. Let a larger existing
            // offset from a tree settle at its usual rate.
            let limit = room.max(shift.pos.length());
            shift.pos = (shift.pos + out * need.min(8. * dt)).clamp_length_max(limit);
            shift.vel -= out * shift.vel.dot(out).min(0.);
        }
    }

    // In a fast tumble the thin ski can pass between the contact shapes
    // of the thigh and hip. Keep the visible ski outside the clothing,
    // giving way to the snow and to the solid posts checked afterwards.
    fn clear_skier(&mut self, s: &Snapshot, ski: Pose, shape: &SkiShape, up: DVec3, dt: f64) {
        use firn_sim::snapshot::RagdollBone::{ShankL, ShankR, ThighL, ThighR};

        // Leave the ski sliding underneath the hips on its own path.
        // Pushing it out from below can send it through the departing boot.
        let hip = s.pelvis.p;
        let height = (ski.p - hip).reject_from_normalized(ski.forward()).dot(up);
        let sliding = smoothstep(5., 12., s.velocity.length()) * smoothstep(-0.18, -0.08, height);
        if sliding == 0. || ski.p.distance_squared(s.pelvis.p) > 4. {
            return;
        }
        let ends = [shape.tail(), shape.tip()].map(|z| ski.point(DVec3::new(0., 0.025, z)));
        let [left, right] = [(ThighL, ShankL), (ThighR, ShankR)]
            .map(|(a, b)| 0.5 * (s.ragdoll[a as usize].p + s.ragdoll[b as usize].p));
        let shift = &mut self.shift;
        let start = shift.pos;
        let mut target = start;
        for (body, room) in [
            ([hip, s.upper.p], 0.32),
            ([s.boots[0].p, left], 0.22),
            ([left, hip], 0.235),
            ([s.boots[1].p, right], 0.22),
            ([right, hip], 0.235),
        ] {
            let (t, u) = firn_sim::math::closest(ends, body);
            let gap = ends[0].lerp(ends[1], t) - body[0].lerp(body[1], u) + target;
            if gap.length_squared() < room * room {
                let out = gap.normalize_or_zero();
                target = (target + out * (room - gap.length())).clamp_length_max(0.29);
                shift.vel -= out * shift.vel.dot(out).min(0.) * sliding;
            }
        }
        if target != start {
            // Don't drive a ski through the snow or lift it clear of a slide.
            let h = target.dot(up);
            target += up * (h.clamp(0., 0.075) - h);
            shift.pos += (target - start).clamp_length_max(6. * dt) * sliding;
        }
    }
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
        s: &Snapshot,
        shape: &SkiShape,
        hill: &dyn Terrain,
        dt: f64,
    ) {
        let ski = s.skis[side].pose;
        let rise = s.rise;
        if rise >= Ragdoll::SKI_RETURN[0] {
            // The ski is out of sight. The return starts at the boot.
            self.loose[side] = Released::default();
            return;
        }
        let loose = &mut self.loose[side];
        loose.turn.step(DVec3::ZERO, 16., 1., dt);
        loose.shift.step(DVec3::ZERO, 22., 1., dt);
        let other = &s.skis[1 - side];
        if rise == 0. {
            if other.attached {
                loose.clear_bound_ski(ski, other.pose, shape, dt);
            } else {
                loose.clear_skier(s, ski, shape, self.snow.up, dt);
            }
        }
        let Released { shift, turn } = loose;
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
                || (!tree.is_whole() && at.y + shape.tip() < tree.position.y)
                || at.y >= tree.position.y + tree.height
            {
                return;
            }
            // Opposite ends can catch on different trees. Use each
            // contact to turn the ski, then slide the remaining distance.
            let base = (at - tree.position).with_y(0.) + slip;
            let way = DQuat::from_axis_angle(up, yaw) * forward;
            let near = closest(shape, base, way);
            // The contact radius of a solid post already includes
            // clearance for a ski alongside the visible shaft.
            let extra = if tree.is_whole() { ROOM } else { 0. };
            let depth = tree.radius + extra - near.length();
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
fn a_second_release_clears_the_sliding_skier_but_leaves_a_resting_ski_alone() {
    use firn_sim::{ski::SkiPreset, snapshot::SkierMode, snow::SnowPreset, test_hill::Plane};

    let hill = Plane::preset(0., SnowPreset::FirmGroomed);
    let shape = SkiShape::preset(SkiPreset::AllMountain);
    for i in 0..2 {
        let side = if i == 0 { -1. } else { 1. };
        let test = |speed, rise, x: f64, y| {
            let mut s = Snapshot {
                mode: SkierMode::Crashed,
                velocity: DVec3::Z * speed,
                rise,
                ..Default::default()
            };
            s.pelvis.p = DVec3::Y;
            s.upper.p = s.pelvis.p - DVec3::Z * 0.5;
            s.skis[i].pose = Pose::new(DVec3::new(side * x, y, -0.3), DQuat::IDENTITY);
            s.skis[1 - i].pose.p = DVec3::Z * 4.;
            let mut trunk = Trunk::default();
            trunk.snow.up = DVec3::Y;
            for _ in 0..10 {
                let before = trunk.loose[i].shift.pos;
                trunk.dropped(i, &s, &shape, &hill, 1. / 120.);
                let after = trunk.loose[i].shift.pos;
                assert!(after.distance(before) < 0.051);
                assert!(after.y.abs() < 1e-8);
            }
            trunk.loose[i].shift.pos * side
        };
        assert!(test(24., 0., 0.12, 0.975).x > 0.17);
        assert_eq!(test(0., 0., 0.12, 0.975), DVec3::ZERO);
        assert_eq!(test(24., 0.08, 0.12, 0.975), DVec3::ZERO);
        assert_eq!(test(24., 0., 0.65, 0.975), DVec3::ZERO);
        assert_eq!(test(24., 0., 0.12, 0.74), DVec3::ZERO);
    }
}

#[test]
fn a_loose_ski_slips_past_the_other_shovel_without_moving_the_bound_ski() {
    use firn_sim::{ski::SkiPreset, snapshot::SkierMode, snow::SnowPreset, test_hill::Plane};

    let hill = Plane::preset(0., SnowPreset::FirmGroomed);
    for kind in SkiPreset::ALL {
        let shape = SkiShape::preset(kind);
        for i in 0..2 {
            let sign = if i == 0 { 1. } else { -1. };
            let mut s = Snapshot {
                mode: SkierMode::Crashed,
                ..Default::default()
            };
            let other = 1 - i;
            s.skis[other].attached = true;
            s.skis[other].pose = Pose::new(DVec3::Y, DQuat::IDENTITY);
            s.skis[i].attached = false;
            s.skis[i].pose = Pose::new(DVec3::new(sign * 0.06, 1., 0.), DQuat::IDENTITY);
            let mut trunk = Trunk::default();
            let dt = 1. / 240.;
            for _ in 0..6 {
                let previous = trunk.loose[i].shift.pos;
                trunk.prepare(&s, &hill, kind, dt);
                assert!(previous.distance(trunk.loose[i].shift.pos) <= 0.034);
            }
            let shift = trunk.loose[i].shift.pos;
            let width = 2. * shape.half_width(shape.wide_tip);
            assert!(0.06 + sign * shift.x > width - 0.002, "{kind:?} {shift:?}");
            assert_eq!(trunk.loose[other].shift.pos, DVec3::ZERO);
            s.skis[other].attached = false;
            for _ in 0..120 {
                trunk.prepare(&s, &hill, kind, dt);
            }
            assert!(trunk.loose[i].shift.pos.length() < 0.001);
        }
    }
}

#[test]
fn clearing_the_other_shovel_still_leaves_space_for_a_lift_post() {
    use firn_sim::{terrain::Obstacle, test_hill::TestHill};
    let shape = SkiShape::preset(Default::default());
    let mut s = Snapshot::default();
    s.skis[0].attached = false;
    s.skis[0].pose = Pose::new(DVec3::new(0.78, 1., 0.), DQuat::IDENTITY);
    s.skis[1].attached = true;
    s.skis[1].pose = Pose::new(DVec3::new(0.84, 1., 0.), DQuat::IDENTITY);
    let test = |height| {
        let hill = TestHill::with_only(Obstacle {
            kind: ObstacleKind::Tree,
            position: DVec3::ZERO,
            height,
            radius: 0.75,
            variant: Obstacle::PART,
        });
        let mut trunk = Trunk::default();
        trunk.snow.up = DVec3::Y;
        for _ in 0..8 {
            trunk.dropped(0, &s, &shape, &hill, 1. / 120.);
        }
        s.skis[0].pose.p.x + trunk.loose[0].shift.pos.x
    };
    assert!(test(0.3) < 0.74);
    assert!((test(50.) - 0.75).abs() < 1e-6);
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
            let mut s = Snapshot::default();
            s.skis[0].pose = ski;
            s.skis[1].attached = false;
            trunk.dropped(0, &s, &shape, &hill, 1. / 120.);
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
