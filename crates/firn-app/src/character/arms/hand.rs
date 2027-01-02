//! Takes a hand to where it wants to be, past the snow, the legs and a branch.
use glam::DVec3;

use super::{Arm, Grip, Swing};
use crate::character::clear::{self, Thick};

/// Where a hand ends up, in the world.
pub(super) struct Placed {
    pub hand: DVec3,
    /// The snow under the place it wanted.
    pub snow: DVec3,
}

pub(super) fn place(arm: &Arm, target: DVec3, swing: &mut Swing, grip: &mut Grip) -> Placed {
    let Arm {
        f,
        now,
        chest,
        sign,
        side_idx,
        uphill,
        ..
    } = *arm;
    let (tune, dt, scale, holds) = (f.tune, f.dt, f.skel.scale, arm.holds());
    // The branch already drives a spring. A second lag would
    // bring the glove in only after the tree had gone by.
    let guard = arm.cues.guard.glove(side_idx, sign) * f.skel.scale * (1. - f.flight.aloft);
    // Keep it above the snow when leaning low into a turn.
    let raw_world = chest.point(target + guard);
    let snow_y = (f.ground)(raw_world.x, raw_world.z);
    let clamped_local = if raw_world.y < snow_y + tune.hands.snow || uphill > 0. {
        // Lifting straight up a steep face straightens the arm.
        // Move the uphill wrist away from the snow instead, with
        // enough room for the glove and the end of the handle.
        let depth = snow_y - raw_world.y;
        let lift = DVec3::Y * (depth + tune.hands.snow).max(0.);
        let away = now.snow_up * (depth * now.snow_up.y + tune.hands.hill * scale).max(0.);
        let lifted = raw_world + lift.lerp(away, uphill);
        chest.inverse().point(lifted) - guard
    } else {
        target
    };

    // Critically damped spring smoothing in Spine3 local frame.
    let quick = if now.stroke > 0. { 2. } else { 1. + holds };
    swing
        .hand
        .step(clamped_local, tune.hand_spring_omega * quick, 1.0, dt);
    let hand = chest.point(swing.hand.pos + guard);
    let hand = beside_thigh(arm, hand);
    let hand = round_legs(arm, hand, grip);
    let hand = outside_boot(arm, hand);
    Placed {
        // Once it is on a ski it stays there.
        hand: arm.grab.map_or(hand, |grab| hand.lerp(grab.spot, holds)),
        snow: raw_world.with_y(snow_y),
    }
}

/// On a bank the knee can come up past an open glove. Leave
/// room for the fingers beyond the wrist as the leg bends.
fn beside_thigh(arm: &Arm, hand: DVec3) -> DVec3 {
    let (thick, loose) = (arm.f.tune.thick, arm.shares.loose);
    if loose <= 0. {
        return hand;
    }
    let leg = Thick {
        thick: thick.thigh * arm.room.size,
        ..arm.room.body[2 + arm.side_idx]
    };
    let palm = hand - arm.chest.q * DVec3::Y * (thick.palm * arm.f.skel.scale);
    hand + (clear::hand(palm, &[leg], arm.outwards) - palm) * loose
}

/// A pole handle projects beyond the glove. If the shin
/// is tucked beside it, move the grip too. Rotating the
/// shaft alone cannot clear an intersection at its pivot.
fn round_legs(arm: &Arm, hand: DVec3, grip: &mut Grip) -> DVec3 {
    let (chest, aloft) = (arm.chest.q, arm.f.flight.aloft);
    if aloft <= 0.001 {
        grip.detour = DVec3::ZERO;
        return hand;
    }
    let free = clear::air_hand(
        hand,
        &arm.room.body,
        &arm.room.cuffs,
        arm.outwards,
        chest * grip.detour * (1. - arm.holds()),
        1.8 * arm.f.skel.scale * arm.f.dt,
    );
    let target = hand.lerp(free, aloft);
    grip.detour = chest.conjugate() * (target - hand);
    target
}

/// A hard stop rotates the shoulders across the skis. Place
/// the loaded hand outside the shin before setting its pole
/// down, so the shaft can still reach the snow beside the boot.
fn outside_boot(arm: &Arm, hand: DVec3) -> DVec3 {
    let across_boot = (arm.room.ankles[arm.side_idx] - hand).dot(arm.outside);
    hand + arm.outside * (across_boot + arm.f.tune.thick.boot * arm.room.size).max(0.) * arm.drag
}
