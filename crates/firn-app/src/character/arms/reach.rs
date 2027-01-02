//! Where a hand wants to be, seen from the chest.
//!
//! Everything that moves a hand is one step in [`STEPS`]. A new reason to move it is
//! another step, and a correction belongs in the step that asks for the place.
use core::f64::consts::PI;

use firn_sim::grind::GrindSnap;
use firn_sim::math::smoothstep;
use glam::DVec3;

use super::Arm;
use crate::character::{reading::Reading, slide};

/// Moves a hand out of the way of a lens that looks back past its shoulder:
/// in, down and ahead of the chest, m.
const PAST_LENS: DVec3 = DVec3::new(-0.08, -0.10, 0.12);

/// Takes the place that the steps before it have settled on, and gives back its own.
type Step = fn(&Arm, DVec3) -> DVec3;

/// From [`home`], in this order. Later steps have the last word.
const STEPS: [Step; 28] = [
    rest,
    relax,
    stay_off_slope,
    lag,
    land,
    powder,
    carve,
    glance,
    drive,
    look_back,
    flail,
    not_too_high,
    fly,
    hang,
    trail,
    grind,
    below_eyes,
    past_lens,
    shake,
    tuck,
    plant,
    stride,
    push,
    clear_thigh,
    gesture,
    breathe,
    fit_size,
    grab,
];

pub(super) fn target(arm: &Arm) -> DVec3 {
    STEPS.iter().fold(home(arm), |p, step| step(arm, p))
}

/// Keep the elbows bent when a bank, soft snow and a balance
/// correction all ask the same arm to reach out at once.
fn home(arm: &Arm) -> DVec3 {
    let (sign, hands, lead) = (arm.sign, arm.f.tune.hands, arm.lead);
    let (balance, drag) = (arm.now.balance, arm.drag);
    let reach = (-sign * balance).max(0.);
    DVec3::new(
        sign * (hands.home.x + hands.reach * (reach + drag)),
        hands.home.y + hands.balance * sign * balance,
        hands.home.z + lead,
    )
}

/// Over the pole tips with soft elbows when standing. Release into the
/// downhill stance as we push off.
fn rest(arm: &Arm, mut p: DVec3) -> DVec3 {
    let (sign, hands, rest) = (arm.sign, arm.f.tune.hands, arm.rest);
    p += DVec3::new(
        sign * hands.rest.x,
        hands.rest.y + sign * hands.uneven[0],
        hands.rest.z + sign * hands.uneven[1],
    ) * rest;
    p
}

/// Empty hands at ease between two turns are not level either.
fn relax(arm: &Arm, mut p: DVec3) -> DVec3 {
    let (sign, hands, relaxed) = (arm.sign, arm.f.tune.hands, arm.cues.turned.relaxed);
    p.y += sign * hands.uneven[0] * relaxed;
    p.z += sign * hands.uneven[1] * relaxed;
    p
}

/// Off the slope above a skier on a steep traverse.
fn stay_off_slope(arm: &Arm, mut p: DVec3) -> DVec3 {
    p += arm.out(arm.f.tune.hands.uphill) * arm.uphill;
    p
}

/// Behind the hips over a bump.
fn lag(arm: &Arm, mut p: DVec3) -> DVec3 {
    p.y += arm.shares.bump;
    p
}

/// Down with the chest after a landing.
fn land(arm: &Arm, mut p: DVec3) -> DVec3 {
    let hands = arm.f.tune.hands;
    let land_arm = (arm.cues.landing / hands.land_full).clamp(0.0, 1.0);
    if land_arm > 0.01 {
        p += arm.out(hands.land) * land_arm;
    }
    p
}

/// Wider and higher for balance in deep snow.
fn powder(arm: &Arm, mut p: DVec3) -> DVec3 {
    p += arm.out(arm.f.tune.hands.powder) * arm.now.powder;
    p
}

/// Open the elbows a little and let the outside hand lead.
fn carve(arm: &Arm, mut p: DVec3) -> DVec3 {
    let (hands, turn) = (arm.f.tune.hands, arm.now.turn);
    if arm.sign * turn < 0. {
        p += arm.out(hands.outside) * arm.shares.carve;
    } else {
        p += arm.out(hands.inside) * arm.shares.carve;
    }
    p
}

/// Get ready for the next turn with the glance of the head.
fn glance(arm: &Arm, mut p: DVec3) -> DVec3 {
    let (sign, hands) = (arm.sign, arm.f.tune.hands);
    p.z += (arm.cues.glance * sign * hands.glance[0]).clamp(hands.glance[1], hands.glance[2]);
    p
}

/// The head looks into the turn, but the outside grip still
/// leads. As the skis bite, let the high elbows settle and
/// leave the hands room to separate before the next plant.
fn drive(arm: &Arm, mut p: DVec3) -> DVec3 {
    if !arm.f.equipped {
        return p;
    }
    let hands = arm.f.tune.hands;
    let drive = (arm.now.turn / hands.carve.max(0.01)).clamp(-1., 1.) * arm.sign;
    let carving = arm.shares.carve
        * arm.now.on_snow
        * (1. - arm.cues.turned.open)
        * (1. - arm.drag)
        * smoothstep(12., 24., arm.now.speed);
    p.z += hands.lead * (drive - 0.32) * carving;
    p.y -= (0.03 + 0.018 * drive) * carving;
    p
}

/// In switch let the leading glove follow the look over
/// the shoulder while the other one stays out for balance.
fn look_back(arm: &Arm, mut p: DVec3) -> DVec3 {
    let (sign, hands, turned) = (arm.sign, arm.f.tune.hands, arm.cues.turned);
    let (open, switch) = (turned.open, turned.switch);
    let look = turned.turn * sign;
    p.z -= hands.look[0] * look;
    p.x += sign * hands.look[1] * look.max(0.);
    // Carry the leading glove low by the hip and the other
    // higher, with room for either arm to swing into a stride.
    p += DVec3::new(
        sign * hands.open.x * open,
        sign * hands.open.y * switch,
        hands.open.z * open,
    );
    p
}

/// Fighting for balance on the snow.
fn flail(arm: &Arm, mut p: DVec3) -> DVec3 {
    let (sign, hands, side_idx) = (arm.sign, arm.f.tune.hands, arm.side_idx);
    let (t, flail) = (arm.f.s.time, arm.shares.flail);
    if flail > 0.01 {
        let swing = hands.flail_swing;
        let phase = t * hands.flail_pace[0]
            + if side_idx == 0 {
                0.0
            } else {
                hands.flail_pace[1]
            };
        p += DVec3::new(
            sign * (hands.flail[0] * flail + swing.x * flail * phase.sin()),
            hands.flail[1] * flail + swing.y * flail * (phase * hands.flail_up).cos(),
            swing.z * flail * phase.cos(),
        );
    }
    p
}

/// Edge, counterbalance and recovery all ask for a raised
/// glove. Spend one shared shoulder reach on those requests.
fn not_too_high(arm: &Arm, mut p: DVec3) -> DVec3 {
    p.y = p.y.min(arm.f.tune.hands.top);
    p
}

/// The stances of a flight, and of the crouch before and after one.
fn fly(arm: &Arm, p: DVec3) -> DVec3 {
    let f = arm.f;
    f.flight
        .hand(&f.tune.flight, arm.side_idx, p, arm.now.tip, f.s.time)
}

/// Hang empty hands beside the thighs. Open them for balance
/// at speed and let the outside hand lead through a turn.
fn hang(arm: &Arm, mut p: DVec3) -> DVec3 {
    if arm.f.equipped {
        return p;
    }
    let (sign, rest) = (arm.sign, arm.rest);
    let (speed, turn, balance) = (arm.now.speed, arm.now.turn, arm.now.balance);
    let empty = arm.f.tune.empty;
    let pace = smoothstep(empty.pace[0], empty.pace[1], speed);
    let beside = DVec3::new(
        sign * (empty.fast[0] * pace + empty.beside.x + empty.turn[0] * (sign * turn).max(0.)),
        empty.beside.y
            + empty.fast[1] * pace
            + empty.rest[0] * rest
            + empty.balance * sign * balance,
        empty.beside.z + empty.rest[1] * rest + empty.turn[1] * sign * turn,
    );
    let switched = arm.out(empty.open);
    p += beside * arm.shares.free + switched * arm.cues.turned.open;
    p
}

/// Start opening the trailing arm as soon as the skis touch in switch.
/// Waiting for the chest to turn traps the glove between the knees.
fn trail(arm: &Arm, mut p: DVec3) -> DVec3 {
    if !arm.now.skiing {
        return p;
    }
    let (sign, empty) = (arm.sign, arm.f.tune.empty);
    let trail = (-sign * arm.cues.turned.over).max(0.)
        * smoothstep(empty.trail_from[0], empty.trail_from[1], arm.now.speed);
    let width = empty.trail.x + empty.trail_air * arm.f.flight.aloft;
    p += DVec3::new(sign * width, empty.trail.y, empty.trail.z) * trail;
    p
}

/// Out over a rail.
fn grind(arm: &Arm, p: DVec3) -> DVec3 {
    let lean = arm.cues.offset.lean;
    let grind = GrindSnap {
        sway: lean.sway,
        ..arm.f.s.grind
    };
    slide::hand(&grind, arm.f.tune, arm.sign, p, lean.effort)
}

/// Carry the grips low in the helmet view. Lifting them to
/// eye level can put the snow beyond the reach of the pole.
fn below_eyes(arm: &Arm, mut p: DVec3) -> DVec3 {
    let hands = arm.f.tune.hands;
    let lift = arm
        .out(hands.worn)
        .lerp(arm.out(hands.worn_air), arm.f.flight.aloft);
    p += lift * arm.f.worn;
    p
}

/// Looking back past a shoulder in helmet view, the arm on that
/// side hangs in front of the lens, which cuts the sleeve open.
/// Carry it ahead of the chest and leave the glove in sight.
fn past_lens(arm: &Arm, mut p: DVec3) -> DVec3 {
    p += arm.out(PAST_LENS) * arm.past;
    p
}

/// Shake off a big landing.
fn shake(arm: &Arm, mut p: DVec3) -> DVec3 {
    let (sign, tune, shaken) = (arm.sign, arm.f.tune, arm.cues.shaken);
    if shaken.abs() > 1e-5 {
        p += DVec3::new(sign * shaken, -shaken.abs() * tune.shake.hands[1], 0.0);
    }
    p
}

/// Bring the hands together below the chin with the elbows
/// underneath them, even when the chest points downhill.
fn tuck(arm: &Arm, mut p: DVec3) -> DVec3 {
    let (f, shares) = (arm.f, arm.shares);
    let (tune, hands, hold) = (f.tune, f.tune.hands, f.tune.carry);
    let (tuck, speed, drag, padding) = (arm.now.tuck, arm.now.speed, arm.drag, arm.padding);
    let (carry, loose) = (shares.carry, shares.loose);
    if tuck > 0.01 || carry > 0. {
        let low = p.y;
        let tuck_target = arm.out(hands.tuck).lerp(arm.out(hands.tuck_worn), f.worn);
        p = p.lerp(tuck_target, tuck);
        // At a glide the grips can meet beneath the chin. At
        // speed give the shafts room past the ribs so the baskets
        // trail the skis instead of pointing out to either side.
        let race = hold.hands[0];
        let close = (hands.tuck.x + tune.thick.palm * 0.5).min(race.x);
        let spread = smoothstep(0.25 * tune.poles.sweep, tune.poles.sweep, speed);
        let chase = race.with_x(close + (race.x - close) * spread);
        let pocket = arm.out(chase.lerp(hold.hands[1], f.worn));
        p = p.lerp(pocket, carry);
        p += arm.out(DVec3::new(padding, 0., padding));
        p += arm.out(DVec3::new(0.12, -0.20, 0.14)) * arm.air_reach;
        p.z += 0.22 * shares.powder_release * spread * (1. - drag);
        p += arm.out(DVec3::splat(0.15)) * (shares.landing_release * spread * (1. - drag));
        // Leave space for the thumbs and carry the empty gloves
        // past the knees, with the forearms just outside them.
        p += arm.out(tune.empty.tuck) * shares.tucked;
        // Empty hands start beside the hips. Swing them up and over
        // the knees so a half tuck doesn't fold the elbows behind
        // the ribs. The arc meets both poses at their usual reach.
        p += DVec3::new(0., tune.empty.tuck_way[0], tune.empty.tuck_way[1]) * (loose * tuck);
        // A shallow compression in a turn should bring empty gloves
        // forward before they lift towards the chin.
        p.y -= (p.y - low) * loose * (1. - f.flight.aloft);
    }
    p
}

/// Swing forward for a plant.
fn plant(arm: &Arm, mut p: DVec3) -> DVec3 {
    p += arm.out(arm.f.tune.hands.flick) * arm.flick;
    p
}

/// Empty hands, and those of a skier going backwards, swing with the skating step.
fn stride(arm: &Arm, mut p: DVec3) -> DVec3 {
    let (s, hands) = (arm.f.s, arm.f.tune.hands);
    let (side_idx, across, forward) = (arm.side_idx, arm.now.across, arm.now.forward);
    if arm.now.skiing && arm.now.stroke == 0. {
        let backwards = s.velocity.dot(forward) < -0.5;
        if !arm.f.equipped || backwards {
            // The opposite hand follows the leading boot. Use the
            // real separation, including in a replay or a remote pose.
            let span = s.boots[1 - side_idx].p - s.boots[side_idx].p;
            let stride = span
                .dot(forward)
                .clamp(-hands.stride_most, hands.stride_most)
                * smoothstep(
                    hands.stride_width[0],
                    hands.stride_width[1],
                    span.dot(across).abs(),
                );
            p += DVec3::new(
                0.,
                hands.stride[0],
                hands.stride[1] + hands.stride[2] * arm.cues.turned.open,
            ) * stride
                * (1. - arm.now.tuck);
        }
    }
    p
}

/// Pushing off: both hands reach, drive back past the hips and
/// swing forward again. The pole stays outside a leg that skates.
fn push(arm: &Arm, mut p: DVec3) -> DVec3 {
    let (chest, sign, hands, aside) = (arm.chest, arm.sign, arm.f.tune.hands, arm.aside);
    let Reading {
        stroke,
        across,
        snow_up,
        forward,
        ..
    } = *arm.now;
    if stroke > 0. {
        // Reach and press along the slope. In the frame of a
        // bent chest the hands would drive up behind the back.
        let stroke_point = |p: DVec3| {
            chest.q.conjugate()
                * (across * (sign * (p.x + 0.5 * aside)) + snow_up * p.y + forward * p.z)
        };
        // Leave room for a planted shaft to angle back as the
        // skier loads it, even with a high chest at rest.
        let reach = stroke_point(hands.push_from);
        // As the hill takes over, finish the stroke closer to the hip.
        // Keep the reach to the snow and the lateral clearance of the step.
        let mut follow = hands.push_to;
        if arm.now.skiing {
            let descent = -forward.y * arm.now.along.max(0.);
            follow.z *= 1. - 0.20 * smoothstep(1.6, 3.0, descent);
        }
        let finish = stroke_point(follow);
        p = if stroke <= 1. {
            let u = smoothstep(0.10, 0.96, stroke);
            let dip = stroke_point(DVec3::new(0., -hands.push_dip * (u * PI).sin(), 0.));
            p.lerp(reach.lerp(finish, u) + dip, smoothstep(0., 0.14, stroke))
        } else {
            finish.lerp(p, smoothstep(1., 1.84, stroke))
        };
    }
    p
}

/// Judge clearance in the chest frame. Braking can bring the
/// hip under a shoulder and trap an empty glove behind the thigh.
fn clear_thigh(arm: &Arm, mut p: DVec3) -> DVec3 {
    if arm.shares.free <= 0. {
        return p;
    }
    let (sign, empty, shares) = (arm.sign, arm.f.tune.empty, arm.shares);
    let scale = arm.f.skel.scale;
    let leg = arm.room.body[2 + arm.side_idx];
    let chest = arm.chest.inverse();
    let hip = chest.point(leg.from).x * sign / scale;
    let knee = chest.point(leg.to).y / scale;
    let inside = smoothstep(0.12, 0.22, hip) * smoothstep(-0.67, -0.44, knee);
    p += arm.out(empty.thigh) * (shares.loose * inside);
    // In a deep tuck lift the forearm over the rising knee.
    let high = smoothstep(0.08, 0.21, knee);
    p += DVec3::new(sign, 1., -1.) * (empty.knee * shares.tucked * high);
    p
}

/// Brush the snow off, or throw up the hands.
fn gesture(arm: &Arm, p: DVec3) -> DVec3 {
    let (place, firm) = arm.cues.gesture[arm.side_idx];
    p.lerp(place, firm)
}

/// Breath and a little shake.
fn breathe(arm: &Arm, mut p: DVec3) -> DVec3 {
    let (now, hands) = (arm.now, arm.f.tune.hands);
    p.y += now.breath * hands.breath + now.shake[1] * hands.buzz;
    p
}

/// Arms of this skier's length, around this skier's belly.
fn fit_size(arm: &Arm, mut p: DVec3) -> DVec3 {
    let (sign, hands, skel) = (arm.sign, arm.f.tune.hands, arm.f.skel);
    p.x += sign * hands.girth * skel.girth.max(0.);
    p *= skel.scale;
    p
}

/// A hand on a ski.
fn grab(arm: &Arm, p: DVec3) -> DVec3 {
    arm.grab.map_or(p, |grab| {
        p.lerp(arm.chest.inverse().point(grab.spot), grab.firm)
    })
}
