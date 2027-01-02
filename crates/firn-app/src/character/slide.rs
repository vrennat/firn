//! What changes in the drawn skier on a rail: low, arms out for balance, eyes on
//! the far end. Where hips, chest and boots are comes from the simulation.

use firn_sim::grind::{GrindSnap, Rail, Style};
use firn_sim::math::{fabs, smoothstep};
use firn_sim::snapshot::{SkierMode, Snapshot};
use glam::DVec3;

use super::CharacterTuning;
use super::clear::{self, Thick};
use super::skeleton::{BONE_COUNT, Bone, RigidTransform};

/// Both boots missed on the same side, but the fitted leg can still
/// swing a shovel through the steel. Pivot the boot about the ankle
/// before fitting the binding. Leave rail stances and the run alone.
pub(super) fn beside(s: &Snapshot, rails: &[Rail], world: &mut [RigidTransform; BONE_COUNT]) {
    if s.mode == SkierMode::Crashed || s.grind.on || s.grind.stance > 0. {
        return;
    }
    for rail in rails {
        if rail.plan.style != Style::Tube {
            continue;
        }
        let (centre, radius) = rail.ball();
        if centre.distance_squared(s.pelvis.p) > (radius + 2.).powi(2) {
            continue;
        }
        let along = rail.nearest(s.pelvis.p, None);
        let frame = rail.at(along);
        let sign = (s.pelvis.p - frame.p).dot(frame.left).signum();
        let out = frame.left * sign;
        if s.boots
            .iter()
            .any(|p| (p.p - frame.p).dot(out) < rail.half())
        {
            continue;
        }
        let boots = [Bone::BootL.idx(), Bone::BootR.idx()];
        let mut turns = [0.; 2];
        for (i, ski) in s.skis.iter().enumerate() {
            let boot = world[boots[i]];
            if !ski.attached || ski.preset.is_none() || (boot.p - frame.p).dot(out) > 1.6 {
                continue;
            }
            let mut turn = 0_f64;
            for node in &ski.nodes {
                let p = boot.point(DVec3::new(0., node.height, node.s) - firn_sim::skier::ANKLE);
                let at = rail.nearest(p, Some(along));
                if !(0.0..=rail.length()).contains(&at) {
                    continue;
                }
                let f = rail.at(at);
                let side = sign * f.left;
                let depth = (f.p - p).dot(f.up);
                let low = smoothstep(-0.06, 0.02, depth);
                // Leave room for the shovel. Below the tube follow the
                // slope of the braces between posts, so the ski does not
                // flick in and out at every post as the skier goes by.
                let brace = 0.9 * (depth - 2. * rail.half());
                let room = rail.half().max(brace) + 0.085;
                let reach = (p - boot.p).reject_from_normalized(f.up);
                let inward = -reach.dot(side);
                let allowed = (boot.p - f.p).dot(side) - room;
                if low == 0. || inward <= allowed.max(0.) {
                    continue;
                }
                // Solve for the change in heading at this distance from
                // the ankle. Either the tip or the tail can come first.
                let angle = |d: f64| (d / reach.length()).clamp(-1., 1.).asin();
                let away = reach.cross(side).dot(f.up).signum();
                let correction = (angle(inward) - angle(allowed)) * away * low;
                if correction.abs() > turn.abs() {
                    turn = correction;
                }
            }
            turns[i] = turn.clamp(-0.55, 0.55);
        }
        if turns == [0.; 2] {
            continue;
        }
        let rotate = |angle| glam::DQuat::from_axis_angle(frame.up, angle);
        // When one shovel swings towards the other, share the turn before
        // the edges meet. Keep both ankles planted and a wide stance free.
        if s.skis
            .iter()
            .all(|ski| ski.attached && ski.preset.is_some())
        {
            let near = usize::from(turns[1].abs() > turns[0].abs());
            let far = 1 - near;
            let pair = boots.map(|b| world[b]);
            let across = (pair[1].p - pair[0].p).normalize_or_zero();
            let mut gap = f64::INFINITY;
            for j in [0, firn_sim::snapshot::SKI_NODES - 1] {
                let [a, b] = [0, 1].map(|i: usize| {
                    let node = &s.skis[i].nodes[j];
                    let end = DVec3::new(0., node.height, node.s) - firn_sim::skier::ANKLE;
                    pair[i].p + rotate(turns[i]) * (pair[i].q * end)
                });
                gap = gap.min((b - a).dot(across));
            }
            turns[far] += (turns[near] - turns[far]) * smoothstep(0.21, 0.15, gap);
        }
        for (idx, turn) in boots.into_iter().zip(turns) {
            if turn != 0. {
                world[idx].q = rotate(turn) * world[idx].q;
            }
        }
    }
}

/// A ski can miss the tube and still swing through it in the flight pose.
/// Ease out only the extra movement into the steel. Keep following the
/// simulation as the legs settle after touchdown.
pub(super) fn clear_tubes(s: &Snapshot, drawn: &mut Snapshot, rails: &[Rail]) {
    if s.mode == SkierMode::Crashed || s.grind.on || s.grind.stance > 0. || s.trick.grab.is_some() {
        return;
    }
    for (i, ski) in s.skis.iter().enumerate() {
        if !ski.attached || ski.preset.is_none() {
            continue;
        }
        let pose = drawn.skis[i].pose;
        let mut keep = 1.0_f64;
        for rail in rails {
            if rail.plan.style != Style::Tube {
                continue;
            }
            let (centre, radius) = rail.ball();
            if centre.distance_squared(pose.p) > (radius + 1.5).powi(2) {
                continue;
            }
            for node in &ski.nodes {
                let local = DVec3::new(0., node.height, node.s);
                let p = pose.point(local);
                let (axis, r) = rail.near(p);
                let d = p.distance(axis);
                let closer = ski.pose.point(local).distance(axis) - d;
                // Nodes run down the centre. Leave room for the shovel
                // and blend over the last handspan beside the tube.
                let near = smoothstep(0.20, 0.08, d - r);
                keep = keep.min(1. - near * smoothstep(0., 0.01, closer));
            }
        }
        if keep < 1. {
            drawn.boots[i] = s.boots[i].mix(&drawn.boots[i], keep);
            drawn.skis[i].pose = ski.pose.mix(&pose, keep);
        }
    }
}

/// Lifts a pole over the rails and keeps it out of the `legs` while it does. The snow
/// counts as banked up to a rail from both sides, so that the basket rises as it comes
/// near and is above the rail when it gets there.
#[allow(clippy::too_many_arguments)]
pub(super) fn clear_pole(
    grip: DVec3,
    way: DVec3,
    length: f64,
    basket: f64,
    rails: &[Rail],
    legs: &[Thick],
    outwards: DVec3,
    ground: &dyn Fn(f64, f64) -> f64,
    lifted: &mut Option<DVec3>,
    dt: f64,
) -> DVec3 {
    let near = |rail: &&Rail| {
        let (centre, radius) = rail.ball();
        centre.distance_squared(grip) < (radius + length + 0.5).powi(2)
    };
    let swung = way;
    let mut way = way;
    for rail in rails.iter().filter(near) {
        for _ in 0..3 {
            let lifted = lift_over(grip, way, length, basket, rail, outwards);
            if lifted == way {
                break;
            }
            way = clear::pole(grip, lifted, length, legs, outwards);
        }
        way = super::plant::clear_snow(grip, way, DVec3::Y, length, ground);
        way = lift_over(grip, way, length, basket, rail, outwards);
    }
    // At the speed of a wrist, on the way up and on the way back.
    if let Some(last) = *lifted {
        let clear = way;
        way = super::plant::sweep(last, way, 17. * dt);
        // A basket dragged out of the snow can swing into the side of
        // the deck. Check the steel after that movement too.
        way = super::plant::clear_snow(grip, way, DVec3::Y, length, ground);
        // A spin can bring a rail round faster than that. Steel does not give way, so
        // the pole turns on until it is out of it.
        for rail in rails.iter().filter(near) {
            way = out_of(grip, way, clear, length, rail);
        }
    }
    *lifted = (way != swung || rails.iter().any(|rail| near(&rail))).then_some(way);
    way
}

/// Turns a pole that is in a rail out of it, up or towards the way that is `clear`, and
/// no further than it has to. The basket may brush the rail.
fn out_of(grip: DVec3, way: DVec3, clear: DVec3, length: f64, rail: &Rail) -> DVec3 {
    let free = |way: DVec3| {
        (4..=24).all(|k| {
            let p = grip + way * length * f64::from(k) / 24.;
            let (axis, radius) = rail.near(p);
            p.distance(axis) >= radius + 0.012
        })
    };
    if free(way) {
        return way;
    }
    // On to the clear way may lead right through the rail. Up on the side where the
    // pole already is can be much shorter.
    let up = (way.with_y(0.).normalize_or(DVec3::NEG_Z) + DVec3::Y * 0.4).normalize();
    // With the glove passing the side of a box the basket can still be
    // below its top. Going round the edge takes less wrist movement
    // than hauling the whole shaft up through the deck.
    let frame = rail.at(rail.nearest(grip, None));
    let out = frame.left * (grip - frame.p).dot(frame.left).signum();
    [clear, up, out]
        .into_iter()
        .filter(|&to| free(to))
        .map(|to| {
            let turn = way.angle_between(to);
            let (mut low, mut high) = (0., turn);
            for _ in 0..10 {
                let mid = 0.5 * (low + high);
                if free(super::plant::sweep(way, to, mid)) {
                    high = mid;
                } else {
                    low = mid;
                }
            }
            (high, super::plant::sweep(way, to, high))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(way, |(_, out)| out)
}

/// The lowest way for a pole that passes above a rail, turned straight up.
fn lift_over(
    grip: DVec3,
    way: DVec3,
    length: f64,
    basket: f64,
    rail: &Rail,
    outwards: DVec3,
) -> DVec3 {
    const BANK: f64 = 1.;
    // How far the lowest part is above the bank, m.
    let room = |way: DVec3| {
        (2..=12)
            .map(|k| {
                let share = f64::from(k) / 12.;
                let p = grip + way * length * share;
                let (axis, radius) = rail.near(p);
                let wide = radius + 0.012 + basket * smoothstep(0.80, 0.92, share);
                let beside = (p - axis).with_y(0.).length();
                p.y - axis.y - wide + BANK * (beside - wide).max(0.)
            })
            .fold(f64::MAX, f64::min)
    };
    if room(way) >= 0. {
        return way;
    }
    let flat = (way + outwards * 0.5).with_y(0.).normalize_or(DVec3::NEG_Z);
    // A hand low beside a rail has to hold the pole steeper to get over it.
    // One under a rail has nothing to lift over.
    let steeper = [0.4, 1., 3.].map(|up| (flat + DVec3::Y * up).normalize());
    let Some(mut high) = steeper.into_iter().find(|&way| room(way) >= 0.) else {
        return way;
    };
    let mut low = way;
    for _ in 0..12 {
        let mid = (low + high).normalize_or(high);
        if room(mid) < 0. {
            low = mid;
        } else {
            high = mid;
        }
    }
    high
}

/// How far the skier has taken up the stance for a rail, 0 to 1.
pub fn share(grind: &GrindSnap) -> f64 {
    smoothstep(0.0, 1.0, grind.stance)
}

/// Where to look: past the end of the rail, down to where the landing is.
pub fn gaze(grind: &GrindSnap, ahead: DVec3, head: DVec3) -> DVec3 {
    let way = (grind.end - head) * DVec3::new(1.0, 0.0, 1.0);
    // Close to the end the eyes are already on the snow beyond, and nobody looks back at an
    // end that lies behind.
    let near = if way.dot(ahead) < 0.0 {
        1.0
    } else {
        smoothstep(6.0, 1.5, way.length())
    };
    let end = grind.end + ahead.normalize_or_zero() * 3.0;
    ahead.lerp(end - head, share(grind) * (1.0 - near))
}

/// Which shoulder to look back over, +1 for the left one. `way` is where the skier
/// goes, seen from the hips. Turning on a rail they pass it from one to the other as
/// soon as the end is clearly on that side.
pub fn over(grind: &GrindSnap, shoulder: f64, way: DVec3) -> f64 {
    if grind.stance > 0.5 && shoulder * way.x < -0.25 {
        -shoulder
    } else {
        shoulder
    }
}

/// Where a hand goes, seen from the chest. `sign` is +1 for the left one, `effort` is
/// the work to stay up, 0 to 1.
pub fn hand(
    grind: &GrindSnap,
    tune: &CharacterTuning,
    sign: f64,
    usual: DVec3,
    effort: f64,
) -> DVec3 {
    let [out, up, fore] = tune.slide_hand;
    let across = smoothstep(0.3, 0.93, fabs(grind.yaw.sin()));
    // The arm on the side the rail runs to points along it, the other one trails
    // a little higher.
    let leads = sign * grind.yaw.sin() < 0.0;
    let turned = if leads {
        DVec3::new(0.02, -0.05, 0.10)
    } else {
        DVec3::new(0.0, 0.09, -0.13)
    };
    let sway = grind.sway.clamp(-1.0, 1.0);
    let falling = (sign * sway).max(0.0);
    let away = (-sign * sway).max(0.0);
    // Both arms come out and up for it, the high one well before the body is far over.
    let soon = effort * smoothstep(0., 0.25, away);
    let mut spot = DVec3::new(
        out + turned.x * across + 0.06 * falling + 0.07 * effort,
        up + turned.y * across - 0.16 * falling + 0.24 * away + 0.08 * effort + 0.14 * soon,
        fore + turned.z * across,
    );
    // A straight glide on a box leaves the elbows low and bent.
    // Lead with the outside hand in a lean. A sideways slide or a
    // near fall still calls for the full reach.
    if grind.matter == firn_sim::grind::Matter::Plastic {
        let rest = (1. - across) * (1. - smoothstep(0.55, 0.97, fabs(sway)));
        let lead = sign * sway * smoothstep(0.30, 0.78, fabs(sway));
        spot += DVec3::new(-0.108, -0.12, 0.085 - 0.09 * lead) * rest;
    }
    usual.lerp(DVec3::new(sign * spot.x, spot.y, spot.z), share(grind))
}

/// Elbows nearly straight and a little back.
pub fn elbow(grind: &GrindSnap, sign: f64, usual: DVec3) -> DVec3 {
    usual.lerp(DVec3::new(sign * 0.12, -0.70, -0.62), share(grind))
}

/// How much of the relaxed upright stance is left.
pub fn upright(grind: &GrindSnap) -> f64 {
    1.0 - share(grind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character::{AnimView, Animator, Bone};
    use firn_sim::terrain::Terrain;
    use firn_world::rails::trial::{Entry, Flick, Trick, attempt};
    use firn_world::{HOME, Mountain, World, mountain};
    use std::sync::Arc;

    #[test]
    fn a_missed_tube_leaves_room_for_the_shovel_through_a_grab_and_touchdown() {
        use firn_sim::skier::{ANKLE, Grab};
        use glam::DQuat;
        let hill = World::build(mountain(HOME).unwrap()).unwrap();
        let bar = hill
            .rails()
            .iter()
            .find(|r| r.plan.name == "Signal")
            .unwrap();
        let f = bar.at(5.);
        for sign in [-1., 1.] {
            for (mode, grab, depth) in [
                (SkierMode::Airborne, Some(Grab::TruckDriver), bar.half()),
                (SkierMode::Skiing, None, 0.4),
            ] {
                let out = f.left * sign;
                let mut s = Snapshot {
                    mode,
                    ..Default::default()
                };
                s.trick.grab = grab;
                s.pelvis.p = f.p + out * 0.75 + f.up * 0.7;
                let mut world = [RigidTransform::IDENTITY; BONE_COUNT];
                let q = DQuat::from_rotation_arc(DVec3::Z, f.along * 0.6 - out * 0.8);
                for (i, bone) in [Bone::BootL, Bone::BootR].into_iter().enumerate() {
                    let p = f.p + out * (0.60 + 0.55 * i as f64) - f.up * depth + q * ANKLE;
                    s.boots[i].p = p;
                    world[bone.idx()] = RigidTransform::new(p, q);
                    let ski = &mut s.skis[i];
                    ski.preset = Some(Default::default());
                    ski.attached = true;
                    ski.nodes.last_mut().unwrap().s = 0.85;
                }
                let tip = |b: RigidTransform| (b.point(0.85 * DVec3::Z - ANKLE) - f.p).dot(out);
                let near = Bone::BootL.idx();
                let before = world;
                assert!(tip(world[near]) < 0.);
                beside(&s, hill.rails(), &mut world);
                assert!(tip(world[near]) > bar.half() + 0.05);
                assert_eq!(world[near].p, before[near].p);
                assert_eq!(world[Bone::BootR.idx()].q, q);

                // With the boots a ski stance apart, that same swing
                // must leave 43 mm between two 17 cm shovels.
                let far = Bone::BootR.idx();
                let mut close = before;
                close[far].p = close[near].p + out * 0.32;
                let mut pair = s.clone();
                pair.boots[1].p = close[far].p;
                beside(&pair, hill.rails(), &mut close);
                let point = |i: usize, z: f64| close[i].point(z * DVec3::Z - ANKLE);
                let along = (point(near, 0.85) - point(near, 0.)).normalize();
                let gap = (point(far, 0.85) - point(near, 0.)).reject_from_normalized(along);
                assert!(gap.length() >= 0.17 + 0.043, "ski centres {gap:?}");
                assert!(tip(close[near]) > bar.half() + 0.05);
                for riding in [true, false] {
                    s.grind.on = riding;
                    if !riding {
                        s.boots[1].p = f.p - out * 0.5;
                    }
                    let mut held = before;
                    beside(&s, hill.rails(), &mut held);
                    assert_eq!(held[near].q, q);
                }
            }
        }
    }

    #[test]
    fn only_the_free_ski_swinging_into_a_tube_loses_its_extra_travel() {
        use firn_sim::skier::Grab;

        let hill = World::build(mountain(HOME).unwrap()).unwrap();
        let bar = hill
            .rails()
            .iter()
            .find(|r| r.plan.name == "Signal")
            .unwrap();
        let f = bar.at(5.);
        let mut s = Snapshot {
            mode: SkierMode::Airborne,
            ..Default::default()
        };
        for (i, gap) in [0.11, 0.26].into_iter().enumerate() {
            let ski = &mut s.skis[i];
            ski.preset = Some(Default::default());
            ski.attached = true;
            ski.pose.p = f.p - f.up * bar.half() + f.left * (bar.half() + gap);
            s.boots[i].p = ski.pose.p + f.up * 0.10;
        }
        let swing = |s: &Snapshot, by| {
            let mut drawn = s.clone();
            for i in 0..2 {
                drawn.boots[i].p += f.left * by;
                drawn.skis[i].pose.p += f.left * by;
            }
            let before = drawn.clone();
            clear_tubes(s, &mut drawn, hill.rails());
            (before, drawn)
        };
        let (mut expected, drawn) = swing(&s, -0.05);
        expected.boots[0] = s.boots[0];
        expected.skis[0] = s.skis[0];
        assert_eq!(drawn, expected);
        let (before, away) = swing(&s, 0.02);
        assert_eq!(away, before);
        s.trick.grab = Some(Grab::Mute);
        let (before, held) = swing(&s, -0.05);
        assert_eq!(held, before);
        s.trick.grab = None;
        s.grind.on = true;
        let (before, sliding) = swing(&s, -0.05);
        assert_eq!(sliding, before);
    }

    #[test]
    fn beside_a_rail_the_arms_and_eyes_are_as_ever() {
        let grind = GrindSnap::default();
        let (usual, tune) = (DVec3::new(0.3, -0.4, 0.5), CharacterTuning::default());
        for sign in [-1.0, 1.0] {
            assert_eq!(hand(&grind, &tune, sign, usual, 3.0), usual);
            assert_eq!(elbow(&grind, sign, usual), usual);
        }
        assert_eq!(gaze(&grind, DVec3::Z, usual), DVec3::Z);
        assert_eq!(upright(&grind), 1.0);
    }

    /// Out over the end of a box with a spin, to both sides. The end is behind the skier by
    /// the time the skis have come into line, and the stance for the rail is back.
    #[test]
    fn behind_a_rail_the_head_stays_up_until_the_snow() {
        let world = World::build(mountain(HOME).unwrap()).unwrap();
        let index = (world.rails().iter())
            .position(|r| r.plan.name == "Loading Dock")
            .unwrap();
        for side in [-1.0, 1.0] {
            let entry = Entry {
                trick: Trick::Pop(Flick {
                    late: true,
                    ..Flick::over(-0.5, 0.2)
                }),
                side,
                ..Entry::default()
            };
            let mut anim = Animator::new(&CharacterTuning::default());
            let (mut tick, mut seen, mut most) = (0, 0, 0.0_f64);
            let told = attempt(&world, index, &entry, |sim, _| {
                tick += 1;
                if tick % 16 != 0 {
                    return;
                }
                let snap = sim.snapshot();
                let view = AnimView {
                    look_ahead: None,
                    ground: &|x, z| world.surface(x, z).height,
                    dt: 0.016,
                };
                let pose = anim.update(snap, &view);
                let past = (snap.com - snap.grind.end).dot(snap.velocity.normalize());
                if snap.grind.stance > 0.0 && past > 3.0 {
                    seen += 1;
                    let q = (anim.skeleton()).world_bone_rotation(Bone::Head, &pose.bones);
                    most = most.max((q * DVec3::Y).angle_between(DVec3::Y).to_degrees());
                }
            });
            assert!(told.fell.is_none() && seen > 12, "{side}: {seen} {told:?}");
            assert!(most < 40.0, "{side}: the head hangs {most:.0} degrees");
        }
    }

    #[test]
    fn a_straight_box_leaves_room_to_reach_for_balance() {
        use firn_sim::grind::Matter;
        let tune = CharacterTuning::default();
        let grip = |matter, yaw, sway, sign| {
            let g = GrindSnap {
                on: true,
                stance: 1.,
                matter,
                yaw,
                sway,
                ..Default::default()
            };
            hand(&g, &tune, sign, DVec3::ZERO, 0.)
        };
        for side in [-1., 1.] {
            let quiet = grip(Matter::Plastic, 0., 0., side);
            let wide = grip(Matter::Plastic, 0., side, side);
            assert!(quiet.x.abs() + 0.12 < wide.x.abs(), "{quiet:?} vs {wide:?}");
            assert!(quiet.y < -0.14 && quiet.z > 0.24, "{quiet:?}");
            let inside = grip(Matter::Plastic, 0., 0.68 * side, side);
            let outside = grip(Matter::Plastic, 0., 0.68 * side, -side);
            assert!(outside.z > inside.z + 0.05);
            assert_eq!(wide, grip(Matter::Steel, 0., side, side));
            let across = std::f64::consts::FRAC_PI_2;
            assert_eq!(
                grip(Matter::Plastic, across, 0., side),
                grip(Matter::Steel, across, 0., side)
            );
        }
    }

    /// A groomed slope to the south with a narrow box and a thin rail on it. Nobody turns
    /// off either of them, so the skier settles in the stance for each.
    fn garden() -> World {
        const SIDE: usize = 41;
        const TEXT: &str = r#"(
            name: "Garden", about: "Two rails on an even slope",
            size: 320, heights: (1642, 1673), seed: 31,
            trees: (full: 1960, none: 2160, density: 0),
            relief: (detail: 0, rock: 0),
            drops: [
                (name: "Box", note: "Straight on", at: (100, 20), line: [(100, 300)],
                 run: Some((width: 30, bank: 0, even: 20, groomed: true))),
                (name: "Rail", note: "Across", at: (220, 20), line: [(220, 300)],
                 run: Some((width: 30, bank: 0, even: 20, groomed: true))),
            ],
            rails: [
                (at: (100, 150), rail: (name: "Flat box", style: Box, width: 0.6, height: 0.35, legs: [(long: 10)])),
                (at: (220, 150), rail: (name: "Down rail", style: Tube, width: 0.09, height: 0.8, legs: [(long: 14, up: -2.5)])),
            ],
        )"#;
        let height = |k: usize| ((SIDE - 1 - k / SIDE) * 65535 / (SIDE - 1)) as u16;
        let heights: Vec<u8> = (0..SIDE * SIDE)
            .flat_map(|k| height(k).to_le_bytes())
            .collect();
        let garden = Mountain::parse("garden", TEXT, &heights).unwrap();
        let mut garden = World::build(&Arc::new(garden)).unwrap();
        garden.apply_conditions(&firn_sim::weather::presets()[0], &Default::default());
        garden
    }

    /// The drawn skier on a box, skis straight, and on a thin rail, skis across.
    #[test]
    fn on_a_rail_the_skier_is_low_with_arms_out_and_looks_to_the_end() {
        let world = garden();
        for (name, across) in [("Flat box", false), ("Down rail", true)] {
            let index = (world.rails().iter())
                .position(|r| r.plan.name == name)
                .unwrap();
            let mut anim = Animator::new(&CharacterTuning::default());
            let (mut tick, mut seen, mut on) = (0, 0, 0);
            // Ask for the crosswise pose. A straight approach now stays
            // straight on a bar as well as on a box.
            let entry = Entry {
                trick: if across {
                    Trick::Hold(0.19)
                } else {
                    Trick::Glide
                },
                ..Entry::default()
            };
            let told = attempt(&world, index, &entry, |sim, _| {
                tick += 1;
                if tick % 16 != 0 {
                    return;
                }
                let snap = sim.snapshot();
                let view = AnimView {
                    look_ahead: None,
                    ground: &|x, z| world.surface(x, z).height,
                    dt: 0.016,
                };
                let pose = anim.update(snap, &view);
                let grind = &snap.grind;
                // Settled on it, with the end still some way off. The first touch can
                // bounce, with the legs still long.
                on = if grind.on { on + 1 } else { 0 };
                let left = (grind.end - snap.com).length();
                let yaw = fabs(grind.yaw).to_degrees();
                if on < 7 || grind.stance < 1.0 || left < 2.5 || across != (yaw > 80.0) {
                    return;
                }
                seen += 1;
                let skel = anim.skeleton();
                let at = |b| skel.world_bone_position(b, pose.origin, &pose.bones);
                let way = snap.velocity.normalize();
                let left = DVec3::Y.cross(way).normalize();
                let boots = (at(Bone::BootL) + at(Bone::BootR)) * 0.5;
                let chest = at(Bone::Spine3);
                let lean = (chest - boots).dot(left);
                assert!(fabs(lean) < 0.22, "{name}: chest {lean} m beside the feet");
                for (hip, knee, foot) in [
                    (Bone::ThighL, Bone::ShankL, Bone::BootL),
                    (Bone::ThighR, Bone::ShankR, Bone::BootR),
                ] {
                    let bend = (at(knee) - at(hip)).angle_between(at(foot) - at(knee));
                    let bend = bend.to_degrees();
                    assert!((25.0..125.0).contains(&bend), "{name}: knee at {bend}");
                }
                // Both hands well out from the body and from each other.
                let [a, b] = [at(Bone::HandL), at(Bone::HandR)];
                let hips = at(Bone::Pelvis);
                assert!((a - b).length() > 0.95, "{name}: {}", (a - b).length());
                let low = a.y.min(b.y) - hips.y;
                assert!(low > -0.12, "{name}: a hand hangs {low} m from the hips");
                let eyes = skel.world_bone_rotation(Bone::Head, &pose.bones) * DVec3::Z;
                let off = eyes.angle_between(grind.end - at(Bone::Head)).to_degrees();
                assert!(off < 40.0, "{name}: looks {off} degrees beside the end");
            });
            assert!(seen > 8, "{name}: {seen} {told:?}");
        }
    }

    /// The deepest that the shafts reach into a rail, m, and the fastest turn, rad/s,
    /// over many ways to ride it and to leave it.
    fn poles(world: &World, name: &str) -> (f64, f64, usize) {
        let index = (world.rails().iter())
            .position(|r| r.plan.name == name)
            .unwrap();
        let rail = &world.rails()[index];
        let mut all = vec![];
        for trick in Trick::all() {
            for (side, aside) in [(-1., -0.3), (1., 0.3)] {
                all.push(Entry {
                    trick,
                    side,
                    aside,
                    ..Entry::default()
                });
            }
        }
        let (mut deep, mut fast, mut near) = (0_f64, 0_f64, 0);
        for entry in all {
            let mut anim = Animator::new(&CharacterTuning::default());
            let mut last = [None; 2];
            let mut tick = 0;
            attempt(world, index, &entry, |sim, _| {
                tick += 1;
                let s = sim.snapshot();
                if tick % 8 != 0 || s.mode == SkierMode::Crashed {
                    return;
                }
                let pose = anim.on_hill(s, world, 0.008);
                let skel = anim.skeleton();
                for (i, bone) in [Bone::PoleL, Bone::PoleR].into_iter().enumerate() {
                    let grip = skel.world_bone_position(bone, pose.origin, &pose.bones);
                    let way = skel.world_bone_rotation(bone, &pose.bones) * DVec3::NEG_Y;
                    let turn = last[i]
                        .replace(way)
                        .map_or(0., |was: DVec3| was.angle_between(way));
                    for k in 3..=24 {
                        let p = grip + way * skel.pole_len * f64::from(k) / 24.;
                        let past = rail.nearest(p, None);
                        if !(0. ..=rail.length()).contains(&past) {
                            continue;
                        }
                        let (axis, r) = rail.near(p);
                        let gap = p.distance(axis) - r;
                        if gap < 0.3 {
                            near += 1;
                            fast = fast.max(turn / 0.008);
                        }
                        if -gap > deep {
                            deep = -gap;
                        }
                    }
                }
            });
        }
        (deep, fast, near)
    }

    #[test]
    fn poles_go_round_a_rail() {
        let hill = World::build(mountain(HOME).unwrap()).unwrap();
        let garden = garden();
        std::thread::scope(|scope| {
            // At the speed of a wrist, or faster where a held spin swings the pole at
            // the rail.
            for (world, name, most) in [
                (&hill, "Switch", 17.1),
                (&garden, "Down rail", 17.1),
                (&hill, "Low Bridge", 17.1),
                (&hill, "Farm Stile", 17.1),
                (&hill, "Loading Dock", 50.),
                (&hill, "Market Steps", 33.),
            ] {
                scope.spawn(move || {
                    let (deep, fast, near) = poles(world, name);
                    assert!(near > 300, "{name}: {near}");
                    // The basket may brush it when the skier spins off the end.
                    assert!(deep < 0.03, "{name}: {deep} m");
                    assert!(fast < most, "{name}: {fast} rad/s");
                });
            }
        });
    }
}
