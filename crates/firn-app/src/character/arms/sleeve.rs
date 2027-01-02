//! The collarbone, the elbow and the wrist behind a hand.
use firn_sim::math::{G, PI, TAU, smoothstep};
use glam::{DQuat, DVec3};

use super::{Arm, Grip, Swing, hand::Placed};
use crate::character::{
    ik::solve_two_bone,
    joints::{hinge_bend_angle, relative, socket},
    look::Part,
    people,
    skeleton::{BONE_COUNT, Bone, RigidTransform},
    slide,
    trunk::{FreeArm, Resting, Trunk},
};
use firn_sim::snapshot::RagdollBone;

/// A fitted arm.
pub(super) struct Sleeve {
    pub shoulder: DVec3,
    pub elbow: DVec3,
    pub wrist: DVec3,
    /// How the forearm is turned.
    pub lower: DQuat,
    pub hand: RigidTransform,
    /// The handle in the fist.
    pub grip: DVec3,
}

/// `flare` is how far the elbows are spread, and `brace` the forearm that already
/// carries weight underneath the skier.
pub(super) fn fit(
    arm: &Arm,
    placed: &Placed,
    swing: &mut Swing,
    grip: &Grip,
    flare: f64,
    brace: Option<([DVec3; 2], f64)>,
    trunk: &mut Trunk,
    world: &mut [RigidTransform; BONE_COUNT],
) -> Sleeve {
    let (f, now, limb, side_idx) = (arm.f, arm.now, arm.limb, arm.side_idx);
    let (skel, tune, fall, lim) = (f.skel, f.tune, now.fall, f.skel.limits);
    let (rag, [upper_arm, fore, hand]) = (arm.cues.rag, limb.fallen);
    let clav_tf = collar(arm, placed.hand, swing.hand.pos);
    world[limb.collar.idx()] = clav_tf;
    let shoulder_p = clav_tf.point(skel.local_offset(limb.collar, limb.upper));

    let arm_sol = solve_two_bone(
        shoulder_p,
        placed.hand,
        elbow(arm, flare),
        skel.upper_arm_len,
        skel.forearm_len,
        tune.arm_soft_ratio,
        false,
    );
    let shoulder = (clav_tf.q.conjugate() * arm_sol.upper_q)
        .slerp(relative(rag, RagdollBone::Chest, upper_arm), fall);
    let upper = clav_tf.q * socket(shoulder, false, lim);
    let folded = hinge_bend_angle(rag[upper_arm as usize].q, rag[fore as usize].q);
    let flex = (arm_sol.bend_angle + fall * (folded - arm_sol.bend_angle))
        .clamp(lim.elbow_flex.0, lim.elbow_flex.1);
    let first_grip = f.equipped && now.skiing && grip.axis.is_none();
    let lower = upper * DQuat::from_rotation_x(-flex);
    let wanted = if f.equipped {
        gripping_wrist(arm, swing, grip, lower, first_grip)
    } else {
        empty_wrist(arm, swing, lower)
    };
    swing.wrist = if first_grip {
        wanted
    } else {
        let secs = tune.wrist.secs * (1. + tune.carry.lag * arm.shares.carry);
        let follow = 1. - (-f.dt / secs).exp();
        swing.wrist.slerp(wanted, follow).normalize()
    };
    // A glove round a handle goes with the pole in a fall too.
    let wrist_q = if f.equipped {
        swing.wrist
    } else {
        swing.wrist.slerp(relative(rag, fore, hand), fall)
    };
    let joint = RigidTransform::new(shoulder_p, clav_tf.q);
    let (upper, hinge) = if f.equipped {
        trunk.sleeve(side_idx, joint, upper, flex, skel, f.dt)
    } else {
        let free = FreeArm {
            joint,
            upper,
            flex,
            wrist: wrist_q,
            elbow_room: people::sleeve_room(f.look.part(Part::Jacket).style),
            brace,
        };
        let slope = now.skiing.then(|| {
            (
                placed.snow,
                now.snow_up,
                1. - crate::poles::give(now.hardness),
            )
        });
        trunk.free_arm(side_idx, free, skel, slope, f.dt)
    };
    let resting = Resting {
        hand: rag[hand as usize].p,
        fall,
        last: swing.laid,
        dt: f.dt,
    };
    let (upper, laid) = trunk.lay_hand(side_idx, joint, [upper, hinge, wrist_q], &resting, skel);
    swing.laid = laid;
    let lower = upper * hinge;
    let mid = shoulder_p - upper * DVec3::Y * skel.upper_arm_len;
    let wrist = mid - lower * DVec3::Y * skel.forearm_len;
    let hand = RigidTransform::new(wrist, lower * wrist_q);
    world[limb.upper.idx()] = RigidTransform::new(shoulder_p, upper);
    world[limb.fore.idx()] = RigidTransform::new(mid, lower);
    world[limb.hand.idx()] = hand;
    Sleeve {
        shoulder: shoulder_p,
        elbow: mid,
        wrist,
        lower,
        hand,
        grip: hand.point(skel.local_offset(limb.hand, limb.pole)),
    }
}

/// Clavicle subtle shrug/protraction following arm target.
fn collar(arm: &Arm, hand: DVec3, target_rel: DVec3) -> RigidTransform {
    let (chest, sign, skel, holds) = (arm.chest, arm.sign, arm.f.skel, arm.holds());
    let collar = arm.f.tune.collar;
    let clav_p = chest.point(skel.local_offset(Bone::Spine3, arm.limb.collar));
    let follow = |at: f64, k: [f64; 4]| ((at - k[0]) * k[1]).clamp(k[2], k[3]);
    let clav_raise = follow(target_rel.y, collar.raise);
    let clav_protract = follow(target_rel.z, collar.ahead);
    let clav_local_q =
        DQuat::from_rotation_z(sign * clav_raise) * DQuat::from_rotation_y(-sign * clav_protract);
    // Reach from the shoulder for a distant edge. Swing the
    // collarbone toward the grip before pulling a knee higher
    // or straightening the elbow against its stop.
    let shoulder_offset = skel.local_offset(arm.limb.collar, arm.limb.upper);
    let clav_local_q = if holds > 0. {
        let across = clav_local_q * shoulder_offset;
        let to_hand = chest.q.conjugate() * (hand - clav_p) - across;
        let reach = skel.upper_arm_len + skel.forearm_len;
        let need = (to_hand.length() - collar.reach[0] * reach) / across.length();
        let axis = across.normalize().cross(to_hand.normalize_or_zero());
        DQuat::from_scaled_axis(axis * need.clamp(0., collar.reach[1]) * holds) * clav_local_q
    } else {
        clav_local_q
    };
    RigidTransform::new(
        clav_p,
        chest.q * clav_local_q.slerp(DQuat::IDENTITY, arm.now.fall),
    )
}

/// Which way the elbow points: backward and outward in athletic stance, in and
/// down in a tuck.
fn elbow(arm: &Arm, flare: f64) -> DVec3 {
    let Arm {
        f,
        chest,
        sign,
        past,
        padding,
        uphill,
        ..
    } = *arm;
    let (s, tune, flight, tuck) = (f.s, f.tune, f.flight, arm.now.tuck);
    let (carry, free, holds) = (arm.shares.carry, arm.shares.free, arm.holds());
    let (hold, room) = (tune.carry, arm.room.size);
    let elbow_local_pole = DVec3::new(
        sign * (tune.elbow.home.x
            + tune.elbow.carve * arm.shares.carve
            + tune.elbow.flail * flare.max(flight.fight)
            + tune.flight.grabs.elbow * holds),
        tune.elbow.home.y,
        tune.elbow.home.z,
    )
    // On approach drop the elbow under the glove so the wrist
    // can come forward without folding across the jacket.
    .lerp(arm.out(tune.elbow.approach), flight.approach())
    // In a tuck chest-forward points toward the snow. Keep elbows
    // outside the ribs as the hands come together under the chin.
    .lerp(
        arm.out(tune.elbow.tuck + DVec3::X * (tune.elbow.tuck_free * free)),
        tuck,
    )
    .lerp(arm.out(hold.elbows[0].lerp(hold.elbows[1], f.worn)), carry)
    .lerp(DVec3::Z, past);
    // Fan the elbow out by about one layer of padding so the
    // shaft can trail back without tipping down into the snow.
    let elbow_local_pole = elbow_local_pole + DVec3::X * (sign * 16. * padding * room);
    let elbow_local_pole = slide::elbow(&s.grind, sign, elbow_local_pole).normalize();
    // Keep the elbow under the uphill grip, close to the ribs.
    chest.q * elbow_local_pole.lerp(arm.out(tune.elbow.uphill), uphill)
}

/// The wrist around the handle of a pole. `first` is without a pole to follow.
fn gripping_wrist(arm: &Arm, swing: &mut Swing, grip: &Grip, lower: DQuat, first: bool) -> DQuat {
    let Arm {
        f,
        chest,
        sign,
        uphill,
        support,
        tuck_grip,
        ..
    } = *arm;
    let (tune, hold, tuck) = (f.tune, f.tune.carry, arm.now.tuck);
    let (carry, open, switch) = (
        arm.shares.carry,
        arm.cues.turned.open,
        arm.cues.turned.switch,
    );
    // Straighten the wrist first, then roll the forearm
    // inwards to lay the shaft alongside the sleeve. Bending
    // the wrist alone leaves the handle across the fingers.
    let bend = tune.wrist.rest * (1. - tuck_grip) * (1. - support) * (1. - open);
    let [hill, low, worn, back] = tune.wrist.roll;
    let roll = sign
        * (hill * uphill
            + low * smoothstep(0., tune.wrist.roll_tuck, tuck)
            + worn * arm.shares.helmet)
        + switch * back;
    let rolled = sign * (hold.roll[0] + (hold.roll[1] - hold.roll[0]) * f.worn);
    let roll = roll + (rolled - roll) * carry;
    swing.roll = if arm.now.fall > 0. {
        rolling(swing.roll, grip.held, f.dt)
    } else {
        roll
    };
    let roll = roll + (swing.roll - roll) * arm.now.fall;
    let rest = DQuat::from_rotation_y(roll) * DQuat::from_rotation_x(bend);
    // Let the handle roll in the fingers before the wrist
    // folds back on the cuff as the elbows come together.
    let range = tune.wrist.range;
    let limit = range + (range.min(0.75) - range) * carry * f.worn;
    if first {
        // On the first frame there is no previous shaft to
        // follow. Start with the handle already in the glove.
        let trail = chest.q * swing.shaft.pos;
        let held = (lower.conjugate() * trail).normalize_or(grip.held);
        hold_pole(rest, held, limit)
    } else {
        hold_pole(rest, grip.held, limit)
    }
}

/// Rolls the forearm on from `roll` to lay its palm round a loose pole, rad. `pole` is its
/// direction in the frame of the forearm.
fn rolling(roll: f64, pole: DVec3, dt: f64) -> f64 {
    /// As far as a forearm rolls to either side, rad, and how fast, rad/s.
    const MOST: f64 = 1.5;
    const RATE: f64 = 10.;
    let way = (-pole.x).atan2(-pole.z);
    // The nearest way round, or the hand would flip when the pole passes behind it.
    let turn = (way - roll + PI).rem_euclid(TAU) - PI;
    // A pole along the arm does not say which way to roll.
    let step = RATE * dt * pole.x.hypot(pole.z);
    let goal = (roll + turn).clamp(-MOST, MOST);
    roll + (goal - roll).clamp(-step, step)
}

/// The wrist of an empty glove.
fn empty_wrist(arm: &Arm, swing: &Swing, lower: DQuat) -> DQuat {
    let (sign, scale, empty) = (arm.sign, arm.f.skel.scale, arm.f.tune.empty);
    let (loose, tucked) = (arm.shares.loose, arm.shares.tucked);
    // As the arms come forward, roll the palms toward the
    // snow and straighten the wrists in line with the sleeves.
    let roll = empty.roll[0] * loose + empty.roll[1] * tucked;
    let bend = empty.bend[0] * loose - empty.bend[1] * (1. - tucked);
    let rest = DQuat::from_rotation_y(-sign * roll) * DQuat::from_rotation_x(bend);
    // A loose glove hangs under gravity and trails a change
    // of direction. Bend about the wrist, keeping the palm
    // and fingers together. The sleeve is already sprung.
    let share = loose * (1. - arm.f.flight.aloft);
    let velocity = arm.chest.q * swing.hand.vel / scale;
    let pull = (DVec3::NEG_Y * G - arm.cues.push) * empty.hang[0] - velocity * empty.hang[1];
    let lag = (rest * DVec3::NEG_Y).cross(lower.conjugate() * pull);
    DQuat::from_scaled_axis(lag.clamp_length_max(empty.hang[2]) * share) * rest
}

/// Turn of the hand against the forearm that lays the pole into the fist,
/// where it runs from the thumb (+Z) to the little finger. `pole` is its
/// direction toward the tip in the frame of the forearm, and it turns by `most` rad.
fn hold_pole(rest: DQuat, pole: DVec3, most: f64) -> DQuat {
    let turn = DQuat::from_rotation_arc(rest * DVec3::NEG_Z, pole).to_scaled_axis();
    DQuat::from_scaled_axis(turn.clamp_length_max(most)) * rest
}
