//! From the hips to the boots: which way the knees point, how far they bend, and
//! the bindings that hold the boots to the skis.
use firn_sim::crash::Ragdoll;
use firn_sim::math::smoothstep;
use firn_sim::ski::{SkiPreset, SkiShape};
use firn_sim::snapshot::{RagdollBone, SkierMode};
use glam::{DQuat, DVec3};

use super::{
    clear,
    contact::Gather,
    hips::{Seat, sockets},
    ik::solve_two_bone,
    joints::{follow_shin, hinge_bend_angle, hip_allows, relative, socket},
    reading::{Frame, Reading},
    skeleton::{BONE_COUNT, Bone, RigidTransform},
    trunk::Trunk,
    tumble::Tumble,
};

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Legs {
    /// Starts again with another body and with another run.
    body: Gather,
    /// How each boot was turned in its binding. Starts again with another run.
    run: [Option<DQuat>; 2],
}

/// The bones of one leg.
struct Leg {
    thigh: Bone,
    shank: Bone,
    boot: Bone,
    fallen: [RagdollBone; 2],
}

const LEGS: [Leg; 2] = [
    Leg {
        thigh: Bone::ThighL,
        shank: Bone::ShankL,
        boot: Bone::BootL,
        fallen: [RagdollBone::ThighL, RagdollBone::ShankL],
    },
    Leg {
        thigh: Bone::ThighR,
        shank: Bone::ShankR,
        boot: Bone::BootR,
        fallen: [RagdollBone::ThighR, RagdollBone::ShankR],
    },
];

impl Legs {
    pub fn new_body(&mut self) {
        self.body = Gather::default();
    }

    /// Where the boots go before the hips are fitted to them.
    pub fn feet(&mut self, f: &Frame, trunk: &Trunk, skis: SkiPreset) -> [RigidTransform; 2] {
        let s = f.s;
        let mut boots = s.boots.each_ref().map(|b| RigidTransform::new(b.p, b.q));
        self.body.ankles(s, &mut boots);
        trunk.steer(s, &mut boots, self.run);

        // A tail-first landing can roll the skis onto the opposite edges
        // while the crash solver is fitting the ankles. Limit that turn
        // at the binding target, before aiming either knee. The whole
        // attached ski follows the cuff, with no change to its pivot.
        let rate = if let Some(turn) = trunk.turn_rate(s.rise) {
            Some(turn)
        } else if f.flight.aloft > 0.1 && s.mode != SkierMode::Airborne {
            Some(15.)
        } else {
            None
        };
        for (i, boot) in boots.iter_mut().enumerate() {
            if s.skis[i].attached
                && let Some(rate) = rate
                && let Some(last) = self.run[i]
            {
                let angle = last.angle_between(boot.q);
                let turn = rate * f.dt;
                if angle > turn {
                    boot.q = last.slerp(boot.q, turn / angle);
                }
            }
        }

        trunk.snow.feet(s, &mut boots, skis);
        boots
    }

    pub fn bend(
        &mut self,
        f: &Frame,
        now: &Reading,
        seat: &Seat,
        edges: [f64; 2],
        tumble: &Tumble,
        trunk: &mut Trunk,
        world: &mut [RigidTransform; BONE_COUNT],
    ) {
        for (side_idx, sign) in [(0usize, 1.0f64), (1usize, -1.0f64)] {
            let knee_pole = knee(f, now, seat, side_idx, sign, edges[side_idx], tumble);
            let knee_pole = in_cuff(f, now, seat, side_idx, knee_pole);
            let loose = fit(f, now, seat, side_idx, knee_pole, tumble, trunk, world);
            trunk
                .snow
                .free_foot(world, side_idx, loose, f.skel.limits, f.dt);
            let bound = f.s.skis[side_idx].attached;
            self.run[side_idx] = bound.then_some(seat.boots[side_idx].q);
        }
    }
}

/// Which way the knee of one leg points.
fn knee(
    f: &Frame,
    now: &Reading,
    seat: &Seat,
    side_idx: usize,
    sign: f64,
    edge: f64,
    tumble: &Tumble,
) -> DVec3 {
    let (tune, flight) = (f.tune, f.flight);
    let pelvis_q = seat.pelvis.q;
    let pelvis_fwd = pelvis_q * DVec3::Z;
    let hip_p = seat.pelvis.point(sockets(f.skel)[side_idx]);
    let boot_tf = seat.boots[side_idx];
    let up = seat.stood.q * DVec3::Y;

    // Knees track cleanly over boots and drive into the turn (+edge = right = -X).
    let boot_fwd = boot_tf.q * DVec3::Z;
    let boot_left = boot_tf.q * DVec3::X;
    let turn_drive = (-edge * tune.knee_turn_drive).clamp(-tune.knee.most, tune.knee.most);
    let turn_drive = turn_drive * (1. - flight.aloft);
    let natural_out = sign * tune.knee.out;
    // In the air the whole leg turns with the ski.
    let square = tune.knee.square * (1. - flight.aloft);
    let knee_pole =
        (boot_fwd * (1. - square) + pelvis_fwd * square + boot_left * (turn_drive + natural_out))
            .normalize_or_zero();
    // A tipped ski can point straight along (or back through)
    // the leg. Keep a forward knee plane as its projection fades.
    let across = pelvis_q * DVec3::X;
    let leg = (boot_tf.p - hip_p).normalize_or(-up);
    let hinge = leg.cross(across).normalize_or(pelvis_fwd);
    let steer = smoothstep(tune.knee.steer[0], tune.knee.steer[1], hinge.dot(knee_pole));
    let knee_pole = (hinge + across * natural_out).lerp(knee_pole, steer);

    // In a fall the knee points where the fall has bent it.
    let bent = tumble.rag[LEGS[side_idx].fallen[0] as usize].q * DVec3::Z;
    knee_pole.lerp(bent, now.fall).normalize_or(boot_fwd)
}

/// Turns the knee back over the ski where the shin would tip sideways out of the cuff.
/// The deeper a leg is bent the farther a small turn of the knee takes the shin.
fn in_cuff(f: &Frame, now: &Reading, seat: &Seat, side_idx: usize, pole: DVec3) -> DVec3 {
    // Lets go softly: the knee is not to jump as the skis leave the snow.
    let firm = smoothstep(0., 1., (1. - f.flight.aloft) * (1. - now.fall));
    if firm <= 0. || !f.s.skis[side_idx].attached {
        return pole;
    }
    let skel = f.skel;
    let hip = seat.pelvis.point(sockets(skel)[side_idx]);
    let boot = seat.boots[side_idx];
    let tip = |pole: DVec3| {
        let (a, b) = (skel.thigh_len, skel.shank_len);
        let leg = solve_two_bone(hip, boot.p, pole, a, b, 1., true);
        let knee = hip - leg.upper_q * DVec3::Y * a;
        let shin = boot.q.conjugate() * (knee - boot.p);
        shin.x.atan2(shin.y.max(0.01))
    };
    let [free, play] = f.tune.knee.cuff;
    let wanted = tip(pole);
    let excess = wanted.abs() - free;
    if excess <= 0. {
        return pole;
    }
    let most = free + play * (excess / play).tanh();
    // With the hips far inside, the outer knee has to go a little past straight ahead.
    let ahead = boot.q * DVec3::new(-0.4 * wanted.signum(), 0., 1.).normalize();
    let to = |share: f64| pole.lerp(ahead, share).normalize_or(ahead);
    // Hips farther out still tip the shin all the same. Then that is as near as it gets.
    let (mut low, mut high) = (0., 1.);
    for _ in 0..10 {
        let middle = (low + high) * 0.5;
        if tip(to(middle)) * wanted.signum() > most {
            low = middle;
        } else {
            high = middle;
        }
    }
    to(high * firm)
}

/// Bends one leg between hip and boot. Gives back how freely the foot hangs.
fn fit(
    f: &Frame,
    now: &Reading,
    seat: &Seat,
    side_idx: usize,
    knee_pole: DVec3,
    tumble: &Tumble,
    trunk: &Trunk,
    world: &mut [RigidTransform; BONE_COUNT],
) -> f64 {
    let (s, tune, skel, flight, lim) = (f.s, f.tune, f.skel, f.flight, f.skel.limits);
    let bones = &LEGS[side_idx];
    let [thigh, shank] = bones.fallen;
    let (rag, fall, pelvis_q) = (&tumble.rag, now.fall, seat.pelvis.q);
    let hip_p = seat.pelvis.point(sockets(skel)[side_idx]);
    let boot_tf = seat.boots[side_idx];
    let sol = solve_two_bone(
        hip_p,
        boot_tf.p,
        knee_pole,
        skel.thigh_len,
        skel.shank_len,
        1.0,
        true,
    );

    let loose = if s.skis[side_idx].attached {
        0.
    } else {
        fall * (1. - Ragdoll::lining_up(s.rise))
    };
    let hip = (pelvis_q.conjugate() * sol.upper_q)
        .slerp(relative(rag, RagdollBone::Pelvis, thigh), loose);
    let upper = pelvis_q * socket(hip, true, lim);
    let folded = hinge_bend_angle(rag[thigh as usize].q, rag[shank as usize].q);
    let knee = (sol.bend_angle + loose * (folded - sol.bend_angle))
        .clamp(lim.knee_flex.0, lim.knee_flex.1);
    let mut lower = upper * DQuat::from_rotation_x(knee);
    let mid = hip_p - upper * DVec3::Y * skel.thigh_len;
    if s.mode == SkierMode::Crashed {
        let pull = if s.skis[side_idx].attached {
            trunk.fold(side_idx, lower, s.rise)
        } else if loose > 0. {
            let foot = mid - lower * DVec3::Y * skel.shank_len;
            // Without a supporting ski the feet are free to
            // trail during the roll. Bring them in to stand up.
            trunk.draw_in(
                foot - seat.stood.p,
                lower,
                s.rise,
                s.skis[1 - side_idx].attached,
            ) * loose
        } else {
            0.
        };
        if pull > 0. {
            lower = upper * DQuat::from_rotation_x((knee + pull).min(lim.knee_flex.1));
        }
    }
    let ankle = mid - lower * DVec3::Y * skel.shank_len;
    world[bones.thigh.idx()] = RigidTransform::new(hip_p, upper);
    world[bones.shank.idx()] = RigidTransform::new(mid, lower);
    // Reachable targets lock exactly. For contradictory inputs keep
    // the leg connected instead of stretching the mesh to a stray ski.
    // After flexion is limited, let a free ski follow the shin at
    // the limit of the boot cuff. The snow dictates pitch on landing.
    let shin = (boot_tf.q.conjugate() * lower) * DVec3::Y;
    let boot_q = follow_shin(boot_tf.q, shin, tune.flight.ankle[0], flight.hanging());
    world[bones.boot.idx()] = RigidTransform::new(ankle, boot_q.slerp(lower, loose));
    loose
}

/// Keeps the fitted legs and boots off each other and the uphill knee off the slope.
pub(super) fn clear(
    f: &Frame,
    now: &Reading,
    skis: SkiPreset,
    world: &mut [RigidTransform; BONE_COUNT],
) {
    let (s, on_snow, across) = (f.s, now.on_snow, now.across);
    let bound = s.skis.iter().all(|ski| ski.attached);
    if now.skiing && bound {
        let shape = SkiShape::preset(skis);
        let bones = [Bone::BootL, Bone::BootR];
        let mut feet = bones.map(|b| world[b.idx()]);
        clear::shovels(
            &mut feet,
            now.snow_up,
            shape.tip(),
            2. * shape.half_width(shape.wide_tip),
        );
        for (bone, foot) in bones.into_iter().zip(feet) {
            world[bone.idx()] = foot;
        }
    }
    clear::knees(world, f.skel.limits);
    let traverse = on_snow
        * (1. - now.blend)
        * (1. - smoothstep(1.5, 6., now.speed))
        * smoothstep(0.2, 0.5, across.y.abs());
    if traverse > 0. && bound {
        clear_uphill_knee(world, f, now.snow_up, across.y > 0., traverse);
    }
}

/// Nearly stopped across a steep face, the uphill knee can fold into
/// the bank. Swivel the bent leg about the solved hip and ankle so the
/// binding, knee flexion and downhill leg stay where they were.
fn clear_uphill_knee(
    world: &mut [RigidTransform; BONE_COUNT],
    f: &Frame,
    up: DVec3,
    left: bool,
    weight: f64,
) {
    let (thigh, shin, boot, other) = if left {
        (Bone::ThighL, Bone::ShankL, Bone::BootL, Bone::ShankR)
    } else {
        (Bone::ThighR, Bone::ShankR, Bone::BootR, Bone::ShankL)
    };
    let knee = world[shin.idx()].p;
    let scale = f.skel.scale;
    let lift = 0.10 * scale - (knee.y - (f.ground)(knee.x, knee.z)) * up.y;
    if lift <= 0. {
        return;
    }
    let hip = world[thigh.idx()];
    let Some(axis) = (world[boot.idx()].p - hip.p).try_normalize() else {
        return;
    };
    let reach = knee - hip.p;
    // Height gained per radian. Ease off when the leg is straight
    // or the knee is near the top of its arc.
    let gain = axis.cross(reach).dot(up);
    let turn = lift * gain / (gain * gain + (0.05 * scale).powi(2));
    let mut angle = turn.clamp(-0.36, 0.36) * weight;
    let pelvis = world[Bone::Pelvis.idx()].q;
    let out = pelvis * if left { DVec3::X } else { DVec3::NEG_X };
    let width = world[Bone::ThighL.idx()]
        .p
        .distance(world[Bone::ThighR.idx()].p);
    let swivel = |a| DQuat::from_axis_angle(axis, a);
    let fits = |a| {
        let rot = swivel(a);
        let step = rot * reach - reach;
        step.dot(up) >= 0.
            && (knee + step - world[other.idx()].p).dot(out) >= width
            && hip_allows(pelvis.conjugate() * rot * hip.q, f.skel.limits)
    };
    if !fits(angle) {
        // Stop at the socket or the space reserved by clear::knees.
        let mut end = angle;
        angle = 0.;
        for _ in 0..10 {
            let test = (angle + end) * 0.5;
            if fits(test) {
                angle = test;
            } else {
                end = test;
            }
        }
    }
    let rot = swivel(angle);
    world[thigh.idx()].q = rot * hip.q;
    world[shin.idx()].p = hip.p + rot * reach;
    world[shin.idx()].q = rot * world[shin.idx()].q;
}
