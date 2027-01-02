//! The pole in a glove: how it trails, what it goes round, and how it touches the
//! snow in a stride, a plant, a fall and a get-up.
use firn_sim::crash::Ragdoll;
use firn_sim::math::smoothstep;
use firn_sim::snapshot::SkierMode;
use glam::{DQuat, DVec3};

use super::{Arm, Grip, Swing, sleeve::Sleeve};
use crate::character::{
    clear::{self, Thick},
    look::Part,
    people,
    plant::{self, Hold},
    reading::Reading,
    skeleton::{BONE_COUNT, RigidTransform, limb_frame},
    slide,
    springs::substep_spring,
    trunk::{Pole, Trunk},
};

/// How fast a pole turns while it is folded under an arm, rad/s.
const FOLDED: f64 = 2.5;

/// A pole where it is held.
struct Held {
    grip: DVec3,
    dir: DVec3,
    /// In a fist, and not swinging from its strap.
    firm: bool,
}

pub(super) fn hold(
    arm: &Arm,
    sleeve: &Sleeve,
    swing: &mut Swing,
    grip: &mut Grip,
    trunk: &mut Trunk,
    world: &mut [RigidTransform; BONE_COUNT],
) {
    let (f, side_idx) = (arm.f, arm.side_idx);
    let (s, tune, length) = (f.s, f.tune, f.skel.pole_len);
    let travel = heading(arm);
    let wanted = trail(arm, travel, swing.hand.vel);
    let wanted = guide(arm, sleeve, wanted);
    substep_spring(
        &mut swing.shaft,
        fold(arm, sleeve, wanted),
        tune.pole_swing_omega,
        tune.pole_swing_zeta,
        f.dt,
    );
    let trail = clear_body(arm, sleeve, swing.shaft.pos);
    let trail = settle(sleeve.lower * grip.held, trail, arm.shares.carry, f.dt);

    let sink = crate::poles::sink(arm.now.hardness, arm.now.speed);
    let held = if s.rise > 0. {
        get_up(arm, sleeve.grip, trail, sink, grip)
    } else if s.mode == SkierMode::Crashed && arm.now.fall > 0. {
        fall(arm, sleeve, sink, grip)
    } else {
        ride(arm, sleeve.grip, travel, trail, sink, grip)
    };
    // During a hard edge change the wrist speed limit can leave
    // the previous shaft inside the jacket as the torso moves.
    let dir = if arm.shares.carry > 0.5 {
        let jacket = &arm.room.shaft[..2];
        clear::pole(held.grip, held.dir, length, jacket, arm.outwards)
    } else {
        held.dir
    };
    // The next plant starts at the visible basket, even after a fall.
    let radius = people::basket_radius(f.look.part(Part::Poles).style);
    let pole = Pole {
        radius,
        grip: held.grip,
        dir,
        previous: grip.axis,
        length,
        swings: s.mode == SkierMode::Crashed && s.rise <= 0. && !held.firm,
    };
    let dir = trunk.pole(
        side_idx,
        pole,
        arm.room.in_fall(),
        arm.outwards,
        f.ground,
        f.dt,
    );
    if held.firm {
        let way = (held.grip + dir * length - sleeve.wrist).normalize_or(dir);
        grip.strap.hold(sleeve.wrist, way, length, s.velocity);
    }
    grip.axis = Some(dir);
    // The swing itself goes on as if the rail were not there, so that the pole
    // comes back to it without a jolt.
    let dir = if s.mode == SkierMode::Crashed {
        grip.lifted = None;
        dir
    } else {
        slide::clear_pole(
            held.grip,
            dir,
            length,
            radius,
            f.rails,
            &arm.room.shaft,
            arm.outwards,
            f.ground,
            &mut grip.lifted,
            f.dt,
        )
    };
    grip.held = (sleeve.lower.conjugate() * dir).normalize_or(DVec3::NEG_Z);
    let pole_fwd = if f.look.part(Part::Poles).style == people::RACE_POLE {
        arm.sign * dir.cross(bow(arm, dir))
    } else {
        sleeve.hand.q * DVec3::Z
    };
    world[arm.limb.pole.idx()] = RigidTransform::new(held.grip, limb_frame(dir, pole_fwd));
    // Where the wrist gives up the fingers follow the pole, the grip rolls in them.
    let turn = DQuat::from_rotation_arc(sleeve.hand.q * DVec3::NEG_Z, dir)
        .to_scaled_axis()
        .clamp_length_max(tune.wrist.fingers);
    world[arm.limb.fist.idx()] =
        RigidTransform::new(held.grip, DQuat::from_scaled_axis(turn) * sleeve.hand.q);
}

/// Which way a race pole is bent. Beside the thigh it goes out round the leg, however
/// the wrist turns. Folded under the arm it goes down and in, away from the sleeve.
fn bow(arm: &Arm, dir: DVec3) -> DVec3 {
    DQuat::from_axis_angle(dir, arm.sign * 2.24 * arm.shares.carry) * arm.outwards
}

/// Near rest a ski can point across the direction of a slip.
/// Let the shaft pick up the trail as the skier gets moving.
fn heading(arm: &Arm) -> DVec3 {
    let (s, poles, speed) = (arm.f.s, arm.f.tune.poles, arm.now.speed);
    let ski_fwd = s.boots[arm.side_idx].forward();
    ski_fwd.lerp(
        s.velocity.normalize_or(ski_fwd),
        smoothstep(poles.path[0], poles.path[1], speed),
    )
}

/// Which way a pole hangs from the hand and trails the skier. `hand` is how fast the
/// hand moves, seen from the chest.
fn trail(arm: &Arm, travel_fwd: DVec3, hand: DVec3) -> DVec3 {
    let Arm {
        f,
        chest,
        sign,
        lead,
        uphill,
        outwards: trail_out,
        ..
    } = *arm;
    let (flight, poles, pelvis_q) = (f.flight, f.tune.poles, arm.cues.hips);
    let Reading {
        speed,
        tuck,
        snow_up,
        across,
        ..
    } = *arm.now;
    let trail_back = -travel_fwd;
    let speed_sweep = (speed / poles.sweep).clamp(0.0, 1.0);
    // The shafts trail along the path. In a spin or a flip they go with the body:
    // held to the path, they are swept once round the skier with every turn.
    let around = flight.aloft * flight.turning();
    let trail_back = trail_back.lerp(pelvis_q * DVec3::NEG_Z, around);
    let desired_trail_dir = if tuck > 0.15 {
        let [down, back, aside] = poles.fold;
        let natural = (DVec3::NEG_Y * (down + poles.fold_fast[0] * speed_sweep)
            + trail_back * (back + poles.fold_fast[1] * speed_sweep)
            + trail_out * aside)
            .normalize();
        let [down, back, aside] = poles.tuck;
        let tucked = (trail_back * back + DVec3::NEG_Y * down + trail_out * aside
            - snow_up * (poles.tuck_worn * arm.shares.helmet))
            .normalize();
        natural.lerp(tucked, tuck).normalize()
    } else {
        let inertia = -arm.cues.push * poles.inertia;
        let [down, back, aside] = poles.carry;
        (DVec3::NEG_Y * (down + poles.carry_fast[0] * speed_sweep + lead)
            + trail_back * (back + poles.carry_fast[1] * speed_sweep - lead)
            + trail_out * (aside + poles.sway * lead)
            + inertia)
            .normalize_or(DVec3::NEG_Y)
    };
    // They lag a little behind a hand on the move.
    let lag = chest.q * hand * -poles.lag;
    let body =
        (pelvis_q * about(pelvis_q, chest.q) * flight.pole(sign) + lag).normalize_or(DVec3::NEG_Y);
    // Open the trail while the elbows fold under the grips, then
    // bring the baskets back in as the skier settles into the tuck.
    // In switch the trailing shaft must also clear the skating boot.
    let fan = poles.fan[0] * tuck * (1. - tuck) + poles.fan[1] * arm.cues.turned.open;
    let trail = (desired_trail_dir + trail_out * fan).normalize_or(desired_trail_dir);
    // Let the uphill basket settle beside the back of the ski.
    // A vertical pole would have to pass through the bent leg.
    let trail = if uphill > 0. {
        let beside = (-travel_fwd - sign * across * poles.uphill[0] - snow_up * poles.uphill[1])
            .normalize_or(trail);
        trail.lerp(beside, uphill).normalize_or(trail)
    } else {
        trail
    };
    trail
        .lerp(body, flight.aloft * (1. - tuck))
        .normalize_or(body)
}

/// How far the poles turn with a chest that is wound up over the hips. The hands go round
/// with it, one of them to the middle of the body, where its pole would hang between the
/// legs and have to swing up round a thigh to get out.
fn about(hips: DQuat, chest: DQuat) -> DQuat {
    let ahead = hips.conjugate() * (chest * DVec3::Z);
    let yaw = ahead.x.atan2(ahead.z);
    // A chest bent double has no heading to follow.
    let level = smoothstep(0.2, 0.5, ahead.with_y(0.).length());
    DQuat::from_rotation_y(yaw * smoothstep(0.2, 0.6, yaw.abs()) * level)
}

/// In helmet view the hands reach ahead. On a steep descent the
/// trailing shaft can fold back along the sleeve and out of the
/// fingers. Guide the free swing before the spring and plant.
fn guide(arm: &Arm, sleeve: &Sleeve, trail: DVec3) -> DVec3 {
    let (f, now, poles, speed) = (arm.f, arm.now, arm.f.tune.poles, arm.now.speed);
    let open = arm.cues.turned.open;
    let guide = f.worn * (1. - now.fall) * (1. - open) * (1. - now.tuck) * arm.shares.in_hand;
    let guide = guide.max(0.5 * arm.air_reach);
    if guide <= 0. || speed <= poles.path[1] {
        return trail;
    }
    let travel = smoothstep(poles.path[1], poles.sweep, speed);
    let aimed = plant::sweep(sleeve.lower * DVec3::NEG_Z, trail, f.tune.wrist.fingers);
    trail.lerp(aimed, guide * travel).normalize_or(trail)
}

/// Aim through the space below the moving shoulder. On the way
/// in or out, swing the basket below the elbow before folding it.
/// Takes a direction in the world and gives back one from the chest.
fn fold(arm: &Arm, sleeve: &Sleeve, trail: DVec3) -> DVec3 {
    let (f, chest, hold) = (arm.f, arm.chest, arm.f.tune.carry);
    let (carry, air_reach) = (arm.shares.carry, arm.air_reach);
    let trail = chest.q.conjugate() * trail;
    let trail = if carry > 0. {
        let worn = DVec3::new(hold.aside, -hold.lower, 0.) * f.worn;
        let below = arm.out(hold.under + worn);
        let under = chest.q.conjugate() * (sleeve.shoulder - sleeve.grip) + below * arm.room.size;
        trail
            .lerp(under.normalize_or(trail), carry)
            .lerp(arm.out(hold.swing), 4. * carry * (1. - carry))
    } else {
        trail
    };
    // Let a hanging shaft swing back with the reaching arm
    // while keeping its lateral bearing.
    if air_reach > 0. {
        let level = trail.with_y(trail.y.max(0.)).normalize_or(trail);
        trail.lerp(level, air_reach)
    } else {
        trail
    }
}

/// Folded between the sleeve and the jacket, the way out of both can change from one
/// side of the arm to the other and back within a few frames. Turn slowly there, so
/// that the shaft is not flung round the elbow meanwhile. `last` is how it lay along
/// the arm in the last frame.
fn settle(last: DVec3, trail: DVec3, carry: f64, dt: f64) -> DVec3 {
    let folded = smoothstep(0.6, 0.9, carry);
    if folded <= 0. {
        return trail;
    }
    let rate = plant::SWING + (FOLDED - plant::SWING) * folded;
    plant::sweep(last, trail, rate * dt)
}

/// Keeps a trailing shaft out of the legs, the jacket and the sleeve.
/// `hanging` is where it hangs, seen from the chest.
fn clear_body(arm: &Arm, sleeve: &Sleeve, hanging: DVec3) -> DVec3 {
    let Arm {
        f,
        chest,
        outside,
        outwards,
        padding,
        support,
        tuck_grip,
        ..
    } = *arm;
    let (tune, flight, poles, carry) = (f.tune, f.flight, f.tune.poles, arm.shares.carry);
    let (room, shaft, grip_p) = (arm.room.size, &arm.room.shaft, sleeve.grip);
    let skel = f.skel;
    let trail_world_dir = (chest.q * hanging).normalize_or_zero();
    let trail_world_dir = if trail_world_dir.length_squared() < 1e-6 {
        DVec3::NEG_Y
    } else {
        trail_world_dir
    };

    // The tips trail the direction of travel. While pivoting
    // through switch that would sweep one pole across both
    // knees. Carry it around the outside hip instead.
    // With the grip under the shoulder, the shaft can trail
    // almost straight back. Keep the full gap through switch.
    let margin = poles.outside * (1. - 0.75 * carry);
    let inward = (margin - trail_world_dir.dot(outside)).max(0.);
    let carried = trail_world_dir + outside * inward * (1. - flight.aloft);
    // In helmet view the reaching hand can send the downhill basket
    // ahead of the skis in a skid. Trail it beside the tails instead.
    let now = arm.now;
    let carried = if f.worn > 0. && now.skiing && now.stroke == 0. {
        let across = arm.sign * now.across;
        let slide = f.worn
            * smoothstep(0.35, 0.75, across.dot(now.travel))
            * smoothstep(7., 15., now.speed)
            * (1. - now.backing)
            * (1. - carry);
        if slide > 0. {
            let beside = (-now.forward + across * poles.outside - now.snow_up * 0.55).normalize();
            carried.normalize_or(trail_world_dir).lerp(beside, slide)
        } else {
            carried
        }
    } else {
        carried
    };
    let trail_world_dir = clear::pole(
        grip_p,
        carried.normalize_or(trail_world_dir),
        skel.pole_len,
        shaft,
        outwards,
    );
    let thick = tuck_grip.max(support) * room;
    if thick > 0. {
        clear::pole(
            grip_p,
            trail_world_dir,
            skel.pole_len,
            &[
                Thick {
                    from: sleeve.shoulder,
                    to: sleeve.elbow,
                    thick: (tune.thick.sleeve[0] + padding) * thick,
                },
                Thick {
                    from: sleeve.elbow,
                    to: sleeve.wrist,
                    thick: tune.thick.sleeve[1] * thick,
                },
            ],
            outwards,
        )
    } else {
        trail_world_dir
    }
}

/// The poles take weight as the skier gets up.
/// The strap swings freely until the skier starts to brace.
fn get_up(arm: &Arm, grip_p: DVec3, trail: DVec3, sink: f64, grip: &mut Grip) -> Held {
    let (f, s, chest, snow_up) = (arm.f, arm.f.s, arm.chest, arm.now.snow_up);
    let (length, dt, strap) = (f.skel.pole_len, f.dt, &mut grip.strap);
    let last = grip.axis.unwrap_or(trail);
    let release = smoothstep(0.70, 0.96, s.rise);
    let regrip = smoothstep(0.46, 0.82, s.rise);
    let away = (grip_p - chest.p).lerp(trail, regrip);
    // Transfer weight to the boots and pick the basket up a
    // few centimetres while swinging it round to the new stance.
    let on_feet = Ragdoll::ON_FEET;
    let unload = smoothstep(on_feet[0], on_feet[1], s.rise);
    let skim = 0.052 * unload - sink.min(0.022);
    let floor = |x, z| (f.ground)(x, z) + skim * (1. - release) - sink * release;
    let load = smoothstep(0.09, 0.29, s.rise) * (1. - unload);
    let (pin, slide) = strap.brace(grip_p, length, &floor, load);
    // Load the grip only as the pole points down. On an
    // upturned pole the same slide buries the cap by the glove.
    let slide = slide * (1. - smoothstep(-0.35, 0.05, last.dot(snow_up)));
    let aim = away.normalize_or(last).lerp(pin, load);
    let mut dir = plant::brace(
        grip_p,
        last,
        &mut grip.turning,
        aim,
        length + slide,
        &floor,
        s.rise,
        dt,
    );
    // Let a swinging basket run on while the hand takes
    // hold. A pole overhead must not dive straight to its
    // planting speed on the first frame of the rise.
    let catch = smoothstep(0., 0.18, s.rise);
    if catch < 1. {
        let free = strap.swing(grip_p, length, chest.p, &floor, dt);
        let free = plant::sweep(last, free, 10. * dt);
        dir = free.lerp(dir, catch).normalize_or(dir);
    }
    // Follow the trail around the hand until the skier is
    // up. Blending straight to a free pole on a steep slope
    // can swing the tip through the hill to the other side.
    let dir = plant::clear_snow(grip_p, dir, DVec3::Y, length + slide, &floor);
    let dir = plant::sweep(last, dir, 14. * dt);
    Held {
        grip: grip_p + dir * slide,
        dir,
        firm: catch >= 1.,
    }
}

/// The basket already has momentum at impact. Let the strap
/// take it straight away instead of continuing to steer it
/// toward a plant until the shoulders have rolled over.
fn fall(arm: &Arm, sleeve: &Sleeve, sink: f64, grip: &mut Grip) -> Held {
    let (f, limb) = (arm.f, arm.limb);
    let handle = sleeve.hand.point(f.skel.local_offset(limb.hand, limb.pole));
    let grip_p = sleeve.grip.lerp(handle, arm.now.fall);
    let floor = |x, z| (f.ground)(x, z) - sink.min(0.022);
    // From the wrist. The handle turns with the hand, and the hand with the pole.
    let length = f.skel.pole_len;
    let way = (grip.strap).swing(sleeve.wrist, length, arm.chest.p, &floor, f.dt);
    let target = (sleeve.wrist + way * length - grip_p).normalize_or(way);
    let dir = (grip.axis).map_or(target, |last| plant::sweep(last, target, 10. * f.dt));
    Held {
        grip: grip_p,
        dir,
        firm: false,
    }
}

/// Carried clear of the snow on the move, dragged where the
/// skier leans on one, and set down to stand.
fn ride(
    arm: &Arm,
    grip_p: DVec3,
    travel_fwd: DVec3,
    trail: DVec3,
    sink: f64,
    grip: &mut Grip,
) -> Held {
    let (f, tune, sign, aside, drag) = (arm.f, arm.f.tune, arm.sign, arm.aside, arm.drag);
    let Reading {
        skiing,
        speed,
        fall,
        stroke,
        across,
        snow_up,
        ..
    } = *arm.now;
    let moving = if skiing {
        // On a sliding get-up the baskets are still on the snow
        // when steering resumes. Lift them with the skiing stance.
        smoothstep(1., 2.5, speed) * (1. - fall)
    } else {
        0.
    };
    // Both tips stay in the snow behind the hands through a push.
    let pushing = smoothstep(0., 0.18, stroke) * (1. - smoothstep(1., 1.42, stroke));
    let beside = (sign * across - travel_fwd * 0.5)
        .lerp(sign * across * (0.15 + aside) - travel_fwd, pushing);
    let (grip_p, pole_dir) = grip.plant.swing(
        grip_p,
        Hold {
            previous: grip.axis,
            trail,
            lift: tune.pole_carry * moving,
            drag: drag.max(pushing),
            beside,
            rising: if skiing { fall } else { 0. },
        },
        snow_up,
        sign * across + travel_fwd * 0.18,
        f.skel.pole_len,
        &|x, z| (f.ground)(x, z) - sink,
        tune,
        f.dt,
    );
    Held {
        grip: grip_p,
        dir: pole_dir,
        firm: true,
    }
}

#[test]
fn a_folded_pole_is_not_flung_round_the_elbow() {
    let (under, round) = (DVec3::NEG_Z, DVec3::X);
    for hz in [30, 60, 240] {
        let dt = 1. / f64::from(hz);
        let mut pole = under;
        let mut most = 0_f64;
        for frame in 0..hz {
            // For a fifth of a second the other side of the arm looks nearer.
            let out = frame < hz / 5;
            pole = settle(pole, if out { round } else { under }, 0.95, dt);
            most = most.max(pole.angle_between(under));
        }
        assert!(most < 0.55, "{most} rad out at {hz} Hz");
        assert!(pole.distance(under) < 1e-6, "not back at {hz} Hz");
    }
    // In a free hand the wrist sets the pace.
    assert_eq!(settle(under, round, 0.5, 1. / 60.), round);
}
