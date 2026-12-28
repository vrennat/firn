//! Interactions between the physics and the rig, sampled at display rate.
use super::{AnimView, Animator, Bone, CharacterTuning, SKI_BONES};
use crate::ride::Ride;
use firn_sim::{
    crash::trial::between,
    input::{Buttons, InputFrame},
    sim::{Setup, Sim, Spawn},
    ski::SkiPreset,
    skier::{ANKLE, Grab},
    snapshot::{SimEvent, SkierMode, Snapshot},
    terrain::{Obstacle, ObstacleKind, Terrain},
    test_hill::Lane,
};
use firn_world::{
    World,
    park::{
        Track,
        stunt::{Robot, Stunt, attempt},
    },
};
use glam::DVec3;
use std::sync::LazyLock;

const DT: f64 = 1. / 60.;

static PARK: LazyLock<World> = LazyLock::new(|| {
    let mut park = World::build(firn_world::mountain("park").unwrap()).unwrap();
    park.apply_conditions(&firn_sim::weather::presets()[0], &Default::default());
    park
});

fn jump(name: &str) -> (&'static Track, usize) {
    PARK.park()
        .unwrap()
        .tracks()
        .iter()
        .find_map(|track| {
            let i = track.features().iter().position(|f| f.name == name)?;
            Some((track, i))
        })
        .unwrap_or_else(|| panic!("missing jump {name}"))
}

#[test]
fn held_grabs_keep_knees_in_order_and_bindings_closed_through_touchdown() {
    let park = &*PARK;
    let view = AnimView {
        dt: DT,
        look_ahead: None,
        ground: &|x, z| park.height(x, z),
    };
    for (feature, grab, hold, spin) in [
        ("Large table", Grab::TruckDriver, 99., 0.),
        ("Extra large table", Grab::TruckDriver, 1.35, 0.),
        ("Extra large table", Grab::Mute, 1.20, -1.),
    ] {
        let (track, index) = jump(feature);
        let trick = Stunt {
            pop: true,
            pace: 1.,
            push: 0.05,
            until: 0.75,
            spin,
            grab: Some((grab, hold)),
            ..Default::default()
        };
        let mut anim = Animator::new(&CharacterTuning::default());
        let mut frames = 0;
        let mut held = 0;
        let mut landed = 0;
        let told = attempt(park, track, index, &trick, |s| {
            if s.time < frames as f64 * DT {
                return;
            }
            frames += 1;
            let pose = anim.update(s, &view);
            let skel = anim.skeleton();
            let p = |b| skel.world_bone_position(b, pose.origin, &pose.bones);
            let q = |b| skel.world_bone_rotation(b, &pose.bones);
            let left = q(Bone::Pelvis) * DVec3::X;
            let knees = (p(Bone::ShankL) - p(Bone::ShankR)).dot(left);
            assert!(knees > 0.06, "{grab:?} frame {frames}, knees {knees}");
            let skiing = held > 0 && s.mode == SkierMode::Skiing;
            for (i, boot) in [Bone::BootL, Bone::BootR].into_iter().enumerate() {
                let binding = Bone::ski_bone(i, SKI_BONES / 2);
                let gap = p(boot).distance(p(binding) + q(binding) * ANKLE);
                assert!(
                    s.skis[i].attached && gap < 0.003,
                    "{grab:?} frame {frames}, boot {i} missed by {gap}"
                );
                if skiing {
                    // Legs caught out by the snow are still on their way, for 0.1 s.
                    let late = (1. - landed as f64 * DT / 0.1).max(0.);
                    let drift = p(boot).distance(s.boots[i].p);
                    assert!(
                        drift < 0.01 + 0.05 * late,
                        "{grab:?} frame {frames}, boot {i} moved by {drift} on snow"
                    );
                }
            }
            landed += usize::from(skiing);
            if s.trick.grab == Some(grab) {
                held += 1;
                if grab == Grab::Mute {
                    // The right hand takes the inside edge of the left ski.
                    let arm = [
                        p(Bone::ForearmR),
                        p(Bone::HandR).lerp(p(Bone::ForearmR), 0.3),
                    ];
                    for seg in 1..SKI_BONES {
                        let ski = [seg - 1, seg].map(|j| p(Bone::ski_bone(0, j)));
                        assert!(between(arm, ski) > 0.11, "sleeve through ski at {frames}");
                    }
                }
            }
        });
        assert!(
            !told.fell && held > 30 && landed > 25,
            "{grab:?} {told:?}, {held} held, {landed} landed"
        );
    }
}

#[test]
fn switching_from_safety_to_mute_releases_the_first_boot() {
    let park = &*PARK;
    let view = AnimView {
        dt: DT,
        look_ahead: None,
        ground: &|x, z| park.height(x, z),
    };
    let trick = Stunt {
        pop: true,
        pace: 1.3,
        push: 0.05,
        ..Default::default()
    };
    let (track, index) = jump("Big air");
    let mut robot = Robot::new(track, index, trick);
    let mut sim = Sim::new(park, robot.spawn(track, index), Default::default());
    let mut anim = Animator::new(&CharacterTuning::default());
    let mut takeoff = None;
    let (mut safety, mut mute) = (0, 0);
    for frame in 1..200 {
        while sim.snapshot().time < frame as f64 * DT {
            let s = sim.snapshot();
            let mut input = robot.drive(s);
            if s.mode == SkierMode::Airborne {
                let t = s.time - *takeoff.get_or_insert(s.time);
                let stick = |lo, hi| -f64::from((lo..hi).contains(&t));
                input = InputFrame::default().with_body(stick(0.15, 0.81), stick(0.84, 1.44));
            }
            sim.step(park, &input);
        }
        let s = sim.snapshot();
        let pose = anim.update(s, &view);
        safety += usize::from(s.trick.grab == Some(Grab::Safety));
        if s.trick.grab != Some(Grab::Mute) {
            continue;
        }
        mute += 1;
        if mute > 24 {
            let skel = anim.skeleton();
            let p = |b| skel.world_bone_position(b, pose.origin, &pose.bones);
            let up = skel.world_bone_rotation(Bone::Pelvis, &pose.bones) * DVec3::Y;
            let lift = (p(Bone::BootL) - p(Bone::BootR)).dot(up);
            let gap = p(Bone::HandR).distance(p(Bone::BootR));
            assert!(
                lift > 0.06 && gap > 0.23,
                "frame {frame}, lift {lift}, gap {gap}"
            );
        }
    }
    assert!(safety > 24 && mute > 30, "{safety} safety, {mute} mute");
}

#[test]
fn knees_do_not_cross_as_a_failed_backflip_goes_into_a_fall() {
    let park = &*PARK;
    let view = AnimView {
        dt: DT,
        look_ahead: None,
        ground: &|x, z| park.height(x, z),
    };
    let trick = Stunt {
        pop: true,
        pace: 1.,
        push: 0.05,
        until: 1.38,
        flip: -1.,
        ..Default::default()
    };
    let (track, index) = jump("Large table");
    let mut robot = Robot::new(track, index, trick);
    let mut sim = Sim::new(park, robot.spawn(track, index), Default::default());
    let mut anim = Animator::new(&CharacterTuning::default());
    let mut down = 0;
    for frame in 1..240 {
        while sim.snapshot().time < frame as f64 * DT {
            let input = robot.drive(sim.snapshot());
            sim.step(park, &input);
        }
        let s = sim.snapshot();
        let pose = anim.update(s, &view);
        let skel = anim.skeleton();
        let p = |b| skel.world_bone_position(b, pose.origin, &pose.bones);
        let left = skel.world_bone_rotation(Bone::Pelvis, &pose.bones) * DVec3::X;
        let gap = (p(Bone::ShankL) - p(Bone::ShankR)).dot(left);
        assert!(gap > 0.12, "knees {gap} m apart on frame {frame}");
        down += usize::from(s.mode == SkierMode::Crashed);
    }
    assert!(down > 20, "did not fall");
}

#[test]
fn the_helmet_clears_both_knees_in_a_front_flip() {
    let park = &*PARK;
    let view = AnimView {
        dt: DT,
        look_ahead: None,
        ground: &|x, z| park.height(x, z),
    };
    let trick = Stunt {
        pop: true,
        pace: 1.,
        push: 0.05,
        until: 1.2,
        flip: 1.,
        ..Default::default()
    };
    let mut anim = Animator::new(&CharacterTuning::default());
    let (mut frames, mut inverted) = (0, 0);
    let (track, index) = jump("Large table");
    attempt(park, track, index, &trick, |s| {
        if s.time < frames as f64 * DT {
            return;
        }
        frames += 1;
        let pose = anim.update(s, &view);
        if s.mode != SkierMode::Airborne {
            return;
        }
        let skel = anim.skeleton();
        let p = |b| skel.world_bone_position(b, pose.origin, &pose.bones);
        let q = skel.world_bone_rotation(Bone::Head, &pose.bones);
        let head = p(Bone::Head) + q * DVec3::new(0., 0.092, 0.023);
        inverted += usize::from(s.pelvis.up().y < 0.);
        for knee in [Bone::ShankL, Bone::ShankR] {
            let gap = p(knee).distance(head);
            assert!(gap > 0.22, "helmet to knee {gap} m at frame {frames}");
        }
    });
    assert!(inverted > 10);
}

#[test]
fn dragging_a_pole_in_a_hard_stop_keeps_the_shaft_outside_the_shin() {
    for (sign, pole, knee, boot) in [
        (1., Bone::PoleL, Bone::ShankL, Bone::BootL),
        (-1., Bone::PoleR, Bone::ShankR, Bone::BootR),
    ] {
        let mut ride = Ride::real_test_hill(
            Lane::Groomed,
            Default::default(),
            Default::default(),
            Default::default(),
        );
        ride.restart(Some(Spawn {
            x: Lane::Groomed.centre(),
            z: 478.,
            speed: 12.,
            heading: DVec3::Z,
        }));
        let mut anim = Animator::new(&CharacterTuning::default());
        let mut dragging = 0;
        for frame in 0..160 {
            let s = ride.advance_driven(
                DT,
                |r| {
                    let t = r.snapshot().time;
                    let brake = f64::from((0.45..2.3).contains(&t));
                    let steer = sign * f64::from((0.55..2.3).contains(&t));
                    InputFrame::from_axes(steer, 0., 0., brake, Buttons::default())
                },
                |_| {},
            );
            let pose = anim.update(
                &s,
                &AnimView {
                    dt: DT,
                    look_ahead: None,
                    ground: &|x, z| ride.hill.height(x, z),
                },
            );
            assert_ne!(s.mode, SkierMode::Crashed);
            dragging += usize::from(-s.control.pole * sign > 0.5);
            let skel = anim.skeleton();
            let p = |b| skel.world_bone_position(b, pose.origin, &pose.bones);
            let q = skel.world_bone_rotation(pole, &pose.bones);
            let tip = p(pole) - q * DVec3::Y * skel.pole_len;
            let gap = between([p(pole), tip], [p(knee), p(boot)]);
            assert!(gap > 0.105, "{pole:?} shaft {gap} m from shin at {frame}");
        }
        assert!(dragging > 10, "{pole:?} dragged for {dragging} frames");
    }
}

#[derive(Debug)]
struct Recovery {
    ski: f64,
    body: f64,
    tumble: f64,
    tip_turn: f64,
    shaft: f64,
    limbs: f64,
    hip_accel: f64,
    wrist_speed: f64,
    released: f64,
    release_sweep: f64,
    latched: f64,
    toe_in: [bool; 2],
    closed: [Option<f64>; 2],
}

/// Clearances on the drawn skeleton, from the first move to get up
/// through the first part of the turn away from the tree.
fn tree_recovery(speed: f64, across: f64, radius: f64, hz: i32) -> Recovery {
    recover_on(
        Lane::Groomed,
        SkiPreset::AllMountain,
        60.,
        speed,
        across,
        radius,
        hz,
    )
}

fn trees_on_slope(
    lane: Lane,
    ski: SkiPreset,
    start: f64,
    speed: f64,
    offsets: &[(f64, f64, f64)],
) -> (Ride, Vec<Obstacle>) {
    use crate::ride::Hill;
    use firn_sim::test_hill::TestHill;

    let mut ride = Ride::real_test_hill(
        lane,
        Setup {
            ski,
            ..Default::default()
        },
        Default::default(),
        Default::default(),
    );
    let x = lane.centre();
    let z = start + if speed < 1. { 1.6 } else { speed + 1. };
    let trees: Vec<_> = offsets
        .iter()
        .enumerate()
        .map(|(i, &(dx, dz, radius))| {
            let (x, z) = (x + dx, z + dz);
            Obstacle {
                kind: ObstacleKind::Tree,
                position: DVec3::new(x, ride.hill.height(x, z), z),
                radius,
                height: 9.5,
                variant: i as u32 + 1,
            }
        })
        .collect();
    ride.hill = Hill::Fixture(TestHill::with_obstacles(trees.clone()).into());
    ride.restart(Some(Spawn {
        x,
        z: start,
        speed,
        heading: DVec3::Z,
    }));
    (ride, trees)
}

fn get_up(ride: &mut Ride, dt: f64, hit: &mut Option<f64>) -> Snapshot {
    ride.advance_driven(
        dt,
        |ride| {
            let s = ride.snapshot();
            let mut input = InputFrame::default();
            if s.mode == SkierMode::Crashed
                && (0.6..0.75).contains(&(s.time - *hit.get_or_insert(s.time)))
            {
                input.buttons = Buttons::POLE_PUSH;
            }
            input
        },
        |_| {},
    )
}

fn recover_on(
    lane: Lane,
    ski: SkiPreset,
    start: f64,
    speed: f64,
    across: f64,
    radius: f64,
    hz: i32,
) -> Recovery {
    let (ride, trees) = trees_on_slope(lane, ski, start, speed, &[(across, 0., radius)]);
    measure_recovery(ride, &trees, hz)
}

fn measure_recovery(mut ride: Ride, trees: &[Obstacle], hz: i32) -> Recovery {
    let dt = 1. / f64::from(hz);
    let mut anim = Animator::new(&Default::default());
    let mut hit = None;
    let mut result = Recovery {
        ski: f64::INFINITY,
        body: f64::INFINITY,
        tumble: f64::INFINITY,
        tip_turn: 0.,
        shaft: f64::INFINITY,
        limbs: f64::INFINITY,
        hip_accel: 0.,
        wrist_speed: 0.,
        released: 0.,
        release_sweep: 0.,
        latched: 0.,
        toe_in: [false; 2],
        closed: [None; 2],
    };
    let mut bindings: [Option<(DVec3, DVec3, bool)>; 2] = [None; 2];
    let mut tips = [None; 2];
    let mut wrists = [None; 2];
    let mut previous = None;
    let mut velocity = DVec3::ZERO;
    let mut back = None;
    for _ in 0..5 * hz {
        let s = get_up(&mut ride, dt, &mut hit);
        let pose = anim.on_hill(&s, &*ride.hill, dt);
        if s.events.contains(&SimEvent::BackUp) {
            back = Some(s.time);
        }
        if back.is_some_and(|time| s.time - time > 0.9) {
            break;
        }
        let skel = anim.skeleton();
        let at = |b| skel.world_bone_position(b, pose.origin, &pose.bones);
        let hip = at(Bone::Pelvis);
        if let Some(last) = previous.replace(hip) {
            let next = (hip - last) / dt;
            if s.rise > 0. {
                result.hip_accel = result.hip_accel.max((next - velocity).length() / dt);
            }
            velocity = next;
        }
        let room = |base: DVec3, end: DVec3| {
            let span = (end - base).with_y(0.);
            trees
                .iter()
                .map(|tree| {
                    let delta = (base - tree.position).with_y(0.);
                    let along = (-delta.dot(span) / span.length_squared().max(1e-9)).clamp(0., 1.);
                    (delta + along * span).length() - tree.radius
                })
                .fold(f64::INFINITY, f64::min)
        };
        if s.rise > 0. || back.is_some() {
            let chest = at(Bone::Spine3);
            result.body = result
                .body
                .min(room(hip, chest) - 0.21)
                .min(room(chest, at(Bone::Head)) - 0.16);
        }
        for (side, (pole, shoulder, elbow, hand, thigh, knee, foot)) in [
            (
                Bone::PoleL,
                Bone::UpperArmL,
                Bone::ForearmL,
                Bone::HandL,
                Bone::ThighL,
                Bone::ShankL,
                Bone::BootL,
            ),
            (
                Bone::PoleR,
                Bone::UpperArmR,
                Bone::ForearmR,
                Bone::HandR,
                Bone::ThighR,
                Bone::ShankR,
                Bone::BootR,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let ski = |i| at(Bone::ski_bone(side, i));
            let mid = ski(SKI_BONES / 2);
            let tip = ski(SKI_BONES - 1) - mid;
            let last_tip = tips[side].replace(tip);
            let attached = s.skis[side].attached;
            if let Some(last) = wrists[side].replace(at(hand))
                && (s.rise > 0. || back.is_some())
            {
                result.wrist_speed = result.wrist_speed.max(at(hand).distance(last) / dt);
            }
            if let Some((old, step, on)) = bindings[side] {
                let clicks = s
                    .events
                    .iter()
                    .filter(|e| **e == SimEvent::BindingLatch { ski: side })
                    .count();
                assert_eq!(clicks, usize::from(!on && attached), "{side} at {}", s.time);
                let next: DVec3 = mid - old;
                if on != attached {
                    let jolt = next.distance(step);
                    if attached {
                        result.latched = result.latched.max(jolt);
                        result.closed[side] = Some(s.time);
                    } else {
                        result.released = result.released.max(jolt);
                        result.release_sweep =
                            result.release_sweep.max(tip.distance(last_tip.unwrap()));
                    }
                }
                bindings[side] = Some((mid, next, attached));
            } else {
                bindings[side] = Some((mid, DVec3::ZERO, attached));
            }
            // The outermost bones sit 92% of the way along each half.
            let space = || {
                let end = |i| room(mid, mid + (ski(i) - mid) / 0.92);
                end(0).min(end(SKI_BONES - 1))
            };
            if s.rise <= 0. && back.is_none() {
                if attached && hit.is_some_and(|t| s.time - t >= 0.2) {
                    result.tumble = result.tumble.min(space());
                }
                continue;
            }
            let axis = skel.world_bone_rotation(pole, &pose.bones) * DVec3::NEG_Y;
            result.shaft = result
                .shaft
                .min(room(at(pole), at(pole) + axis * skel.pole_len));
            result.limbs = result
                .limbs
                .min(room(at(shoulder), at(elbow)))
                .min(room(at(elbow), at(hand)))
                .min(room(at(thigh), at(knee)))
                .min(room(at(knee), at(foot)));
            if attached {
                if let Some(old) = last_tip {
                    result.tip_turn = result.tip_turn.max(tip.angle_between(old));
                }
            } else if pose.retrieving[side] == 0. && s.rise > 0. {
                // The sole is 10 cm below the ankle. Check both lugs in
                // the binding's frame, even when the ski is on edge.
                let q = skel.world_bone_rotation(foot, &pose.bones);
                let frame =
                    skel.world_bone_rotation(Bone::ski_bone(side, SKI_BONES / 2), &pose.bones);
                let gap = |z| {
                    let lug = DVec3::new(0., -0.10, z);
                    frame.conjugate() * (at(foot) + q * lug - mid) - ANKLE - lug
                };
                result.toe_in[side] |= gap(0.195).length() < 0.008 && gap(-0.109).y > 0.04;
            }
            if pose.retrieving[side] < 1. {
                result.ski = result.ski.min(space());
            }
        }
    }
    assert!(back.is_some() && result.ski.is_finite());
    result
}

#[test]
fn clearing_one_fir_leaves_room_for_the_next() {
    // In the tight gap a shove away from the first trunk put a leg,
    // shoulder and both skis through the second. In the wider gap only
    // the basket reached it, after the hands were already clear.
    for (lane, ski, speed, offset, dx, dz) in [
        (Lane::Ice, SkiPreset::Float, 4.5, -0.19, 1.638, 0.1988),
        (
            Lane::Groomed,
            SkiPreset::AllMountain,
            17.,
            0.095,
            -1.6068,
            -0.3749,
        ),
        (
            Lane::Groomed,
            SkiPreset::AllMountain,
            4.5,
            -0.19,
            2.0717,
            -1.2116,
        ),
    ] {
        for hz in [30, 60, 120, 240] {
            let (ride, trees) = trees_on_slope(
                lane,
                ski,
                60.,
                speed,
                &[(offset, 0., 0.275), (offset + dx, dz, 0.31)],
            );
            let r = measure_recovery(ride, &trees, hz);
            assert!(
                r.body > 0. && r.limbs > 0.08,
                "{lane:?} {speed} {hz} Hz {r:?}"
            );
            assert!(
                r.ski > 0.06 && r.shaft > 0.014,
                "{lane:?} {speed} {hz} Hz {r:?}"
            );
            // Switching trunks must not throw the hips back across the gap.
            assert!(r.hip_accel < 140., "{lane:?} {speed} {hz} Hz {r:?}");
        }
    }
}

#[test]
fn both_ends_of_the_skis_follow_the_skier_through_a_narrow_gap() {
    // The first two passes leave a tail behind the second trunk. In the
    // third the skier has to get an arm clear while missing a ski. The
    // last two catch the cuff and a tip swinging head-on past the bark.
    for (lane, ski, start, speed, offset, dx, dz) in [
        (
            Lane::Ice,
            SkiPreset::Float,
            60.,
            4.5,
            0.095,
            -1.6068,
            -0.3749,
        ),
        (
            Lane::Ice,
            SkiPreset::Carver,
            210.,
            4.5,
            0.095,
            -1.6068,
            -0.3749,
        ),
        (
            Lane::Ice,
            SkiPreset::Carver,
            210.,
            17.,
            0.095,
            -1.3421,
            0.9598,
        ),
        (
            Lane::Ice,
            SkiPreset::Carver,
            210.,
            4.5,
            -0.19,
            1.638,
            0.1988,
        ),
        (
            Lane::Groomed,
            SkiPreset::AllMountain,
            60.,
            1.65,
            -0.19,
            1.4243,
            -0.833,
        ),
    ] {
        for hz in [30, 60, 120] {
            let (ride, trees) = trees_on_slope(
                lane,
                ski,
                start,
                speed,
                &[(offset, 0., 0.275), (offset + dx, dz, 0.31)],
            );
            let r = measure_recovery(ride, &trees, hz);
            assert!(
                r.ski > 0.06 && r.body > 0. && r.limbs > 0.08 && r.shaft > 0.014,
                "{ski:?} {speed} m/s, offset {offset} at {hz} Hz {r:?}"
            );
        }
    }
}

// Joint centres alone miss the helmet, knuckles, boot soles and pole baskets.
fn dressed_clearance(
    mut ride: Ride,
    trees: &[Obstacle],
    mesh: &crate::mesh::SkinMesh,
    body: super::look::Body,
    hz: i32,
) -> (f64, f64, bool) {
    use super::draw::Rig;
    use glam::Vec3;

    let mut anim = Animator::new(&Default::default());
    anim.fit(body);
    let mut hit = None;
    let mut snow = f64::INFINITY;
    let mut bark = f64::INFINITY;
    let mut released = false;
    let dt = 1. / f64::from(hz);
    for _ in 0..5 * hz {
        let s = get_up(&mut ride, dt, &mut hit);
        let pose = anim.on_hill(&s, &*ride.hill, dt);
        if s.events.contains(&SimEvent::BackUp) {
            assert!(bark.is_finite(), "missed the rise at {hz} Hz");
            return (snow, bark, released);
        }
        if s.rise <= 0. {
            continue;
        }
        released |= s.skis.iter().any(|ski| !ski.attached);
        let rig = Rig::new(&pose);
        for v in &mesh.vertices {
            // Ignore the skipped part of the trip to collect a ski.
            let ski = v.slot[3] as usize;
            if ski != 0 && pose.retrieving[ski - 1] >= 0.5 {
                continue;
            }
            let (p, _) = rig.moved(
                v.joints,
                v.weights,
                Vec3::from_array(v.position),
                Vec3::ZERO,
            );
            let p = pose.origin + p.as_dvec3();
            snow = snow.min(p.y - ride.hill.height(p.x, p.z));
            for tree in trees {
                bark = bark.min((p - tree.position).with_y(0.).length() - tree.radius);
            }
        }
    }
    panic!("did not get up at {hz} Hz");
}

#[test]
fn the_dressed_skier_gets_up_on_firm_snow_between_the_trunks() {
    use super::{Look, people};

    let mut closet = people::Closet::default();
    for (lane, ski, start, speed, offset, dx, dz) in [
        (
            Lane::Groomed,
            SkiPreset::AllMountain,
            60.,
            17.,
            0.,
            -2.3372,
            -0.5453,
        ),
        (Lane::Ice, SkiPreset::Float, 60., 17., 0., -1.3421, 0.9598),
        (
            Lane::Ice,
            SkiPreset::Carver,
            210.,
            4.5,
            0.095,
            -1.6068,
            -0.3749,
        ),
    ] {
        let mesh = people::build(&Look::default(), ski, people::Detail::Near, &mut closet);
        for hz in [30, 60, 120] {
            let (ride, trees) = trees_on_slope(
                lane,
                ski,
                start,
                speed,
                &[(offset, 0., 0.275), (offset + dx, dz, 0.31)],
            );
            let (snow, bark, released) =
                dressed_clearance(ride, &trees, &mesh, Default::default(), hz);
            assert!(!released, "{ski:?} at {hz} Hz");
            // A ski edge or the spike can dig in a little. Also catch a
            // correction that lifts the whole skier above the snow.
            assert!(
                (-0.03..0.01).contains(&snow),
                "{ski:?} at {hz} Hz, snow gap {snow} m"
            );
            assert!(bark >= 0., "{ski:?} at {hz} Hz, trunk gap {bark} m");
        }
    }
}

#[test]
fn a_sideways_slide_turns_the_helmet_clear_of_the_second_tree() {
    use super::{Look, people};

    // Keep both lines on ice. The first holds both skis, while the
    // second lets a boot swing free as the helmet passes the trunk.
    let mut closet = people::Closet::default();
    let ski = SkiPreset::Compact;
    for height in [8, 0, 15] {
        let mut look = Look::default();
        look.body.height = height;
        let mesh = people::build(&look, ski, people::Detail::Near, &mut closet);
        for (speed, offset, free) in [(15., -0.04, false), (15.24651, 0.10014, true)] {
            for hz in [60, 30, 120] {
                let (ride, trees) = trees_on_slope(
                    Lane::Ice,
                    ski,
                    124.,
                    speed,
                    &[(offset, 0., 0.24895), (offset - 1.26693, 1.3886, 0.31)],
                );
                let (_, bark, released) = dressed_clearance(ride, &trees, &mesh, look.body, hz);
                assert_eq!(released, free, "{speed} m/s, height {height} at {hz} Hz");
                assert!(
                    bark >= 0.,
                    "{speed} m/s, height {height} at {hz} Hz, trunk gap {bark} m"
                );
            }
        }
    }
}

#[test]
fn the_skis_and_shoulders_take_only_the_turn_the_gap_needs() {
    use super::{Look, people};

    // Both skis stay on. In the narrow gap a second turn at the cuff
    // swung the tip around the wrong side of the trunk. In the wider
    // gaps too much shoulder rotation sent the helmet into the bark.
    let look = Look::default();
    let mut closet = people::Closet::default();
    for (lane, ski, start, speed, offset, radius, dx, dz) in [
        (
            Lane::Groomed,
            SkiPreset::Carver,
            166.,
            8.09848,
            0.08145,
            0.32685,
            -1.48613,
            -0.70916,
        ),
        (
            Lane::Ice,
            SkiPreset::AllMountain,
            181.,
            3.56807,
            -0.20008,
            0.24292,
            1.66268,
            1.30342,
        ),
        (
            Lane::Ice,
            SkiPreset::AllMountain,
            76.,
            6.25112,
            -0.09073,
            0.17824,
            1.68932,
            1.03586,
        ),
        // The skier has already slipped beyond a thin tree. Continuing
        // to aim for the gap would bring the hip back through that trunk.
        (
            Lane::Groomed,
            SkiPreset::AllMountain,
            201.,
            3.31034,
            0.21356,
            0.16379,
            0.8746,
            -1.48041,
        ),
    ] {
        let mesh = people::build(&look, ski, people::Detail::Near, &mut closet);
        for hz in [60, 30, 120] {
            let (ride, trees) = trees_on_slope(
                lane,
                ski,
                start,
                speed,
                &[(offset, 0., radius), (offset + dx, dz, 0.31)],
            );
            let (_, bark, released) = dressed_clearance(ride, &trees, &mesh, look.body, hz);
            assert!(!released);
            assert!(
                bark >= 0.,
                "{ski:?} at {speed} m/s, {hz} Hz, trunk gap {bark} m"
            );
        }
    }
}

#[test]
fn a_loose_ski_and_the_free_leg_fit_through_a_tight_turn() {
    use super::{Look, people};

    // The loose ski can wedge at both ends. With one ski planted, the
    // turning hip can also swing the free knee and boot into the far tree.
    let mut closet = people::Closet::default();
    for (lane, ski, start, speed, [radius, dx, east, south], free) in [
        (
            Lane::Crust,
            SkiPreset::Compact,
            56.,
            10.27987,
            [0.31542, -0.11105, 1.43448, -0.56414],
            true,
        ),
        // Both skis stay on here. The outside of the bent knee leads.
        (
            Lane::Ice,
            SkiPreset::Powder,
            56.,
            12.20802,
            [0.14692, 0.01845, -1.23597, -1.28824],
            false,
        ),
        (
            Lane::Crust,
            SkiPreset::Carver,
            100.,
            18.17957,
            [0.15687, -0.09753, 1.56035, 0.27526],
            true,
        ),
        (
            Lane::Crust,
            SkiPreset::Powder,
            56.,
            13.68216,
            [0.15935, 0.01339, -1.06241, -1.24979],
            true,
        ),
        // On the glancing line both bindings hold. Three centimetres
        // closer to the centre the free leg is still swinging at the rise.
        (
            Lane::Ice,
            SkiPreset::AllMountain,
            198.,
            15.02182,
            [0.224, 0.08482, -1.38326, 0.61449],
            false,
        ),
        (
            Lane::Ice,
            SkiPreset::AllMountain,
            198.,
            15.02182,
            [0.224, 0.05482, -1.38326, 0.61449],
            true,
        ),
    ] {
        let mesh = people::build(&Look::default(), ski, people::Detail::Near, &mut closet);
        for hz in [30, 60, 120] {
            let (ride, trees) = trees_on_slope(
                lane,
                ski,
                start,
                speed,
                &[(dx, 0., radius), (dx + east, south, 0.31)],
            );
            let (_, bark, released) =
                dressed_clearance(ride, &trees, &mesh, Default::default(), hz);
            assert_eq!(released, free, "{lane:?} {ski:?} at {dx} m, {hz} Hz");
            assert!(
                bark >= 0.,
                "{lane:?} {ski:?} at {dx} m, {hz} Hz, trunk gap {bark} m"
            );
        }
    }
}

#[test]
fn a_tall_skiers_basket_can_reach_beyond_the_fallen_skier() {
    use super::{Look, look::Body, people};

    // The boots are still close to the first tree. The shifted torso
    // carries a pole tip to a second tree outside their search radius.
    let mut look = Look::default();
    look.body.height = Body::STEPS - 1;
    let ski = SkiPreset::Float;
    let mesh = people::build(&look, ski, people::Detail::Near, &mut Default::default());
    let (ride, trees) = trees_on_slope(
        Lane::Crust,
        ski,
        116.,
        9.25082,
        &[(-0.03291, 0., 0.32893), (3.01354 - 0.03291, -2.15739, 0.31)],
    );
    let (_, bark, released) = dressed_clearance(ride, &trees, &mesh, look.body, 60);
    assert!(!released);
    assert!(bark >= 0., "trunk gap {bark} m");
}

#[test]
fn the_pack_glove_and_free_boot_clear_the_tree_during_the_rise() {
    use super::{Look, look::Body, people};

    let mut look = Look::default();
    let normal = look.body.height;
    let tall = Body::STEPS - 1;
    let mut closet = people::Closet::default();
    for (lane, ski, height, start, speed, [radius, offset, dx, dz], free) in [
        // The ankle clears the first trunk but the toe of the free
        // boot can still catch it as the hips turn on the other ski.
        (
            Lane::Ice,
            SkiPreset::Carver,
            normal,
            210.,
            4.5,
            [0.275, -0.19, 1.638, 0.1988],
            true,
        ),
        // Same opening as the slower two-ski turn. Here the right boot
        // comes free and the pack still has to pass the second trunk.
        (
            Lane::Ice,
            SkiPreset::AllMountain,
            normal,
            181.,
            4.06807,
            [0.24292, -0.20008, 1.66268, 1.30342],
            true,
        ),
        (
            Lane::Ice,
            SkiPreset::AllMountain,
            normal,
            181.,
            5.06807,
            [0.24292, -0.20008, 1.66268, 1.30342],
            true,
        ),
        // The pack slides sideways with both skis still on.
        (
            Lane::Crust,
            SkiPreset::Float,
            normal,
            141.,
            5.16643,
            [0.24989, -0.03784, 1.09033, -1.09876],
            false,
        ),
        // Both skis come off. Include the glove holding the pole.
        (
            Lane::Crust,
            SkiPreset::Float,
            normal,
            141.,
            10.12601,
            [0.20063, 0.22754, -1.48069, 1.25498],
            true,
        ),
        (
            Lane::Powder,
            SkiPreset::Carver,
            tall,
            141.,
            18.31043,
            [0.29064, 0.20560, -1.42183, 1.01559],
            true,
        ),
        // Folding both knees on impact can trap the outside boot.
        (
            Lane::Crust,
            SkiPreset::AllMountain,
            normal,
            181.,
            18.0017,
            [0.1556, -0.02348, 1.23299, -0.95201],
            true,
        ),
        (
            Lane::Crust,
            SkiPreset::Powder,
            tall,
            198.,
            15.66812,
            [0.25925, 0.1703, -1.36327, 1.06026],
            true,
        ),
        // One ski releases just as the hips slide past the opening.
        (
            Lane::Powder,
            SkiPreset::Powder,
            0,
            124.,
            18.69732,
            [0.14416, -0.09959, -1.81651, -1.20694],
            true,
        ),
        // Both come loose and the right shin sweeps across the trunk.
        (
            Lane::Groomed,
            SkiPreset::Carver,
            tall,
            176.,
            13.64374,
            [0.23064, 0.13643, -1.69054, 0.48603],
            true,
        ),
        // The second trunk is still in reach of the swinging pole
        // when a shorter skier brings both legs in to stand up.
        (
            Lane::Ice,
            SkiPreset::Powder,
            0,
            129.,
            18.92209,
            [0.1518, -0.01896, 0.63186, -1.29236],
            false,
        ),
        (
            Lane::Ice,
            SkiPreset::Powder,
            0,
            129.,
            18.92209,
            [0.1518, -0.00896, 0.63186, -1.29236],
            true,
        ),
        // A planted basket swings out as the grip comes down.
        (
            Lane::Crust,
            SkiPreset::Float,
            0,
            69.,
            4.06469,
            [0.26393, 0.21866, -2.02089, -0.08272],
            false,
        ),
        // The knee and the bottom of the pack pass opposite trunks.
        (
            Lane::Groomed,
            SkiPreset::Compact,
            tall,
            166.,
            17.34839,
            [0.27292, -0.07997, 1.49084, 0.26161],
            true,
        ),
        // A shoulder can lead the skis through a wider opening.
        (
            Lane::Ice,
            SkiPreset::Float,
            normal,
            213.,
            4.96571,
            [0.22626, 0.1262, -1.72178, 1.03766],
            false,
        ),
        (
            Lane::Ice,
            SkiPreset::Float,
            normal,
            213.,
            4.96571,
            [0.22626, 0.2012, -1.72178, 1.03766],
            true,
        ),
    ] {
        look.body.height = height;
        let mesh = people::build(&look, ski, people::Detail::Near, &mut closet);
        for hz in [60, 30, 120] {
            let (ride, trees) = trees_on_slope(
                lane,
                ski,
                start,
                speed,
                &[(offset, 0., radius), (offset + dx, dz, 0.31)],
            );
            let (_, bark, released) = dressed_clearance(ride, &trees, &mesh, look.body, hz);
            assert_eq!(
                released, free,
                "{ski:?} at {speed} m/s, {offset} m, {hz} Hz"
            );
            assert!(bark >= 0., "{speed} m/s, {hz} Hz, trunk gap {bark} m");
        }
    }
}

#[test]
fn short_skis_leave_room_for_the_skier_between_two_trunks() {
    use super::{Look, look::Body, people};

    let mut look = Look::default();
    let mut closet = people::Closet::default();
    let ski = SkiPreset::UltraCompact;
    for height in [0, look.body.height, Body::STEPS - 1] {
        look.body.height = height;
        let mesh = people::build(&look, ski, people::Detail::Near, &mut closet);
        for (lane, start, speed, [radius, offset, dx, dz], lost) in [
            (
                Lane::Powder,
                213.,
                7.01893,
                [0.27646, -0.20884, 1.29306, 0.71809],
                false,
            ),
            (
                Lane::Powder,
                61.,
                11.25250,
                [0.15239, 0.01772, 1.46661, -1.70371],
                false,
            ),
            (
                Lane::Ice,
                213.,
                6.79888,
                [0.30640, -0.22084, 1.32533, 0.67927],
                true,
            ),
        ] {
            let fall = || {
                trees_on_slope(
                    lane,
                    ski,
                    start,
                    speed,
                    &[(offset, 0., radius), (offset + dx, dz, 0.31)],
                )
            };
            for hz in [30, 60, 120] {
                let (ride, trees) = fall();
                let (_, bark, released) = dressed_clearance(ride, &trees, &mesh, look.body, hz);
                assert_eq!(released, lost);
                assert!(
                    bark >= 0.,
                    "{speed} m/s, {hz} Hz, height {height}, gap {bark} m"
                );
            }
            if height == Body::default().height {
                // A long-ski correction used to reverse the slide by over
                // half a metre in a single frame on a 90 cm pair.
                let (ride, trees) = fall();
                let r = measure_recovery(ride, &trees, 60);
                assert!(r.hip_accel < 300., "{speed} m/s {r:?}");
            }
        }
    }
}

#[test]
fn a_fast_sweep_at_either_end_of_a_ski_does_not_kick_the_hips_sideways() {
    use super::{Look, people};

    let look = Look::default();
    let mut closet = people::Closet::default();
    for (lane, ski, start, speed, [radius, offset, dx, dz]) in [
        (
            Lane::Powder,
            SkiPreset::Float,
            141.,
            3.20357,
            [0.14233, 0.20318, 0.52191, -1.33890],
        ),
        (
            Lane::Groomed,
            SkiPreset::Powder,
            141.,
            14.56413,
            [0.22083, 0.18663, -1.70019, 2.99435],
        ),
        (
            Lane::Groomed,
            SkiPreset::Float,
            213.,
            10.1227,
            [0.34657, 0.20818, -1.55936, 1.4056],
        ),
        (
            Lane::Ice,
            SkiPreset::Float,
            61.,
            12.39026,
            [0.31822, -0.10296, 0.96301, -1.27546],
        ),
        (
            Lane::Groomed,
            SkiPreset::Compact,
            76.,
            5.37527,
            [0.17023, -0.19039, -1.26606, -1.801],
        ),
    ] {
        let mesh = people::build(&look, ski, people::Detail::Near, &mut closet);
        let fall = || {
            trees_on_slope(
                lane,
                ski,
                start,
                speed,
                &[(offset, 0., radius), (offset + dx, dz, 0.31)],
            )
        };
        for hz in [60, 30, 120] {
            let (ride, trees) = fall();
            let (_, bark, _) = dressed_clearance(ride, &trees, &mesh, look.body, hz);
            assert!(bark >= 0., "{speed} m/s, {hz} Hz, trunk gap {bark} m");
        }
        let (ride, trees) = fall();
        let r = measure_recovery(ride, &trees, 60);
        assert!(r.hip_accel < 300., "{speed} m/s {r:?}");
    }
}

#[test]
fn a_bracing_hand_stays_clear_at_the_shoulder_stop() {
    // The socket clipped the first turn short. In the second fall the
    // moving arm carried the handle through the tree while slowing down.
    for (lane, start, speed, offset, radius, dx, dz) in [
        (
            Lane::Groomed,
            203.,
            19.50673,
            -0.16619,
            0.35019,
            2.7681,
            2.3795,
        ),
        (
            Lane::Crust,
            89.,
            17.2751,
            -0.13616,
            0.30447,
            1.86537,
            1.12308,
        ),
    ] {
        for hz in [30, 60, 120] {
            let (ride, trees) = trees_on_slope(
                lane,
                SkiPreset::AllMountain,
                start,
                speed,
                &[(offset, 0., radius), (offset + dx, dz, 0.31)],
            );
            let r = measure_recovery(ride, &trees, hz);
            assert!(
                r.limbs > 0.08 && r.shaft > 0.014,
                "{speed} m/s, {hz} Hz {r:?}"
            );
            assert!(r.wrist_speed < 12., "{speed} m/s, {hz} Hz {r:?}");
        }
    }
}

#[test]
fn a_splayed_tip_comes_back_before_it_swings_past_the_bark() {
    // Both boots stayed in. The long shovel changed sides of the trunk
    // between frames and the correction jerked the whole skier forward.
    for hz in [30, 60, 120] {
        let (ride, trees) = trees_on_slope(
            Lane::Crust,
            SkiPreset::Powder,
            203.,
            3.2877,
            &[(0.11677, 0., 0.21727), (0.11677 - 0.08313, 1.83325, 0.31)],
        );
        let r = measure_recovery(ride, &trees, hz);
        assert!(r.ski > 0.06 && r.body > 0., "{hz} Hz {r:?}");
        if hz == 60 {
            assert!(r.hip_accel < 300., "{hz} Hz {r:?}");
        }
    }
}

#[test]
fn the_hips_keep_moving_when_a_tail_clears_the_bark() {
    // With room at both knees, changing the stop at one tip reversed
    // the hip correction twice in three frames. One skier lost a ski.
    for (lane, ski, start, speed, offset, radius, dx, dz) in [
        (
            Lane::Groomed,
            SkiPreset::Compact,
            116.,
            11.70743,
            0.10355,
            0.20997,
            -0.87303,
            2.16958,
        ),
        (
            Lane::Crust,
            SkiPreset::Powder,
            69.,
            11.53105,
            0.01308,
            0.14206,
            1.2163,
            -2.28241,
        ),
    ] {
        let (ride, trees) = trees_on_slope(
            lane,
            ski,
            start,
            speed,
            &[(offset, 0., radius), (offset + dx, dz, 0.31)],
        );
        let r = measure_recovery(ride, &trees, 60);
        assert!(r.ski > 0.06 && r.body > 0., "{ski:?} {r:?}");
        assert!(r.hip_accel < 300., "{ski:?} {r:?}");
    }
}

#[test]
fn the_hands_finish_their_swing_when_the_last_tree_falls_behind() {
    // The skier slides out of reach mid-swing, sometimes while still
    // getting up. Dropping the arm correction moved a wrist 78 cm in 1/60 s.
    for (lane, ski, start, speed) in [
        (Lane::Groomed, SkiPreset::AllMountain, 60., 17.),
        (Lane::Ice, SkiPreset::Carver, 210., 9.5),
    ] {
        for hz in [30, 60, 120] {
            let (ride, trees) = trees_on_slope(
                lane,
                ski,
                start,
                speed,
                &[(-0.19, 0., 0.275), (3.6319, 0.4639, 0.31)],
            );
            let r = measure_recovery(ride, &trees, hz);
            assert!(r.wrist_speed < 12., "{ski:?} at {hz} Hz {r:?}");
        }
    }
}

#[test]
fn the_hips_settle_as_the_skis_clear_a_glancing_hit() {
    for hz in [30, 60, 120, 240] {
        let change = tree_recovery(8., 0.12, 0.34, hz).hip_accel;
        // Letting go the instant the tips clear the tree throws the
        // hips back at over 75 m/s² during an otherwise quiet rise.
        assert!(change < 55., "{hz} Hz, hips picked up {change} m/s²");
    }
}

#[test]
fn the_skis_swing_clear_of_the_trunk_when_getting_up() {
    for (speed, across, radius) in [
        (13., 0., 0.22),
        (0.9, 0.15, 0.22),
        (13., -0.12, 0.34),
        (13., 0.12, 0.22),
        (8., 0.12, 0.22),
        (0.9, 0., 0.16),
    ] {
        for hz in [30, 60, 120] {
            let r = tree_recovery(speed, across, radius, hz);
            assert!(r.ski > 0.06, "{speed} m/s, {hz} Hz, {r:?}");
        }
    }
}

#[test]
fn both_poles_and_the_near_sleeve_pass_beside_the_trunk() {
    for (speed, across, radius) in [(8., 0., 0.34), (0.9, -0.12, 0.16), (0.9, 0.12, 0.16)] {
        for hz in [30, 60, 120] {
            let r = tree_recovery(speed, across, radius, hz);
            assert!(
                r.shaft > 0.014 && r.limbs > 0.08,
                "{speed} m/s, {hz} Hz, {r:?}"
            );
        }
    }
}

#[test]
fn a_swinging_pole_passes_outside_the_folded_knees_and_skis() {
    for hz in [30, 60, 120] {
        check_folded_knees(hz);
    }
}

fn check_folded_knees(hz: i32) {
    let dt = 1. / f64::from(hz);
    let (mut ride, _) = trees_on_slope(
        Lane::Groomed,
        SkiPreset::AllMountain,
        60.,
        18.7063,
        &[(0.0865, 0., 0.3031), (-1.4706, 1.3255, 0.31)],
    );
    let mut anim = Animator::new(&Default::default());
    let mut hit = None;
    let mut frames = 0;
    let mut last = [None; 2];
    for _ in 0..4 * hz {
        let s = get_up(&mut ride, dt, &mut hit);
        let pose = anim.on_hill(&s, &*ride.hill, dt);
        if s.rise <= 0. {
            continue;
        }
        frames += 1;
        let skel = anim.skeleton();
        let at = |b| skel.world_bone_position(b, pose.origin, &pose.bones);
        for (i, pole) in [Bone::PoleL, Bone::PoleR].into_iter().enumerate() {
            let dir = skel.world_bone_rotation(pole, &pose.bones) * DVec3::NEG_Y;
            let fist = [Bone::FistL, Bone::FistR][i];
            assert!(at(pole).distance(at(fist)) < 0.0001);
            if let Some(old) = last[i].replace(dir) {
                assert!(dir.angle_between(old) < 12. * dt, "{pole:?} at {hz} Hz");
            }
            let shaft = [at(pole), at(pole) + dir * skel.pole_len];
            assert!(between(shaft, [at(Bone::Pelvis), at(Bone::Spine3)]) > 0.17);
            for (side, (knee, boot)) in [(Bone::ShankL, Bone::BootL), (Bone::ShankR, Bone::BootR)]
                .into_iter()
                .enumerate()
            {
                let gap = between(shaft, [at(knee), at(boot)]);
                assert!(
                    gap > 0.085,
                    "{pole:?} to {knee:?} at {hz} Hz, {} s, gap {gap} m",
                    s.time
                );
                if s.skis[side].attached {
                    let ski = |i| at(Bone::ski_bone(side, i));
                    let mid = ski(SKI_BONES / 2);
                    let ends = [0, SKI_BONES - 1].map(|i| mid + (ski(i) - mid) / 0.92);
                    assert!(between(shaft, ends) > 0.05, "{pole:?} at {}", s.time);
                }
            }
        }
    }
    assert!(frames > hz / 2);
}

// A centre hit that overloads both bindings before the skier gets up.
// Share the impact so the toe, heel and retrieval checks cover the same fall.
fn both_skis_off() -> (Ride, Vec<Obstacle>) {
    trees_on_slope(
        Lane::Groomed,
        SkiPreset::AllMountain,
        60.,
        18.,
        &[(0., 0., 0.34)],
    )
}

#[test]
fn a_released_ski_leaves_and_returns_at_the_boot() {
    let (ride, trees) = both_skis_off();
    for r in [
        tree_recovery(18., 0.12, 0.16, 60),
        tree_recovery(12., 0., 0.20, 60),
        measure_recovery(ride, &trees, 60),
    ] {
        assert!(r.limbs > 0.08, "{r:?}");
        assert!(r.released > 0. && r.released < 0.18, "{r:?}");
        assert!(r.latched > 0. && r.latched < 0.025, "{r:?}");
    }
}

#[test]
fn a_ski_keeps_its_turn_when_the_heel_releases_beside_a_tree() {
    // The binding can follow the boot perfectly while the tip jumps a
    // metre. Measure its sweep about the binding on the release frame.
    for (lane, ski, speed, radius, x, dx, dz) in [
        (
            Lane::Crust,
            SkiPreset::Powder,
            18.16441,
            0.16957,
            0.01106,
            -1.14805,
            -1.71579,
        ),
        (
            Lane::Ice,
            SkiPreset::AllMountain,
            18.52149,
            0.22292,
            -0.16899,
            1.59233,
            -1.33937,
        ),
    ] {
        let (ride, trees) = trees_on_slope(
            lane,
            ski,
            145.,
            speed,
            &[(x, 0., radius), (x + dx, dz, 0.31)],
        );
        let r = measure_recovery(ride, &trees, 60);
        assert!(
            r.release_sweep > 0. && r.release_sweep < 0.30,
            "{lane:?} {r:?}"
        );
    }
}

#[test]
fn each_heel_clamp_closes_with_its_own_boot() {
    let (mut ride, _) = both_skis_off();
    let mut anim = Animator::new(&Default::default());
    let mut hit = None;
    let mut open = [false; 2];
    let mut closing = [false; 2];
    for _ in 0..240 {
        let s = get_up(&mut ride, DT, &mut hit);
        let pose = anim.on_hill(&s, &*ride.hill, DT);
        let skel = anim.skeleton();
        let q = |b| skel.world_bone_rotation(b, &pose.bones);
        let at = |b| skel.world_bone_position(b, pose.origin, &pose.bones);
        for (i, (heel, boot)) in [(Bone::HeelL, Bone::BootL), (Bone::HeelR, Bone::BootR)]
            .into_iter()
            .enumerate()
        {
            let ski = Bone::ski_bone(i, SKI_BONES / 2);
            let turn = (q(ski).conjugate() * q(heel)).to_scaled_axis();
            let pivot = at(ski) + q(ski) * skel.local_offset(ski, heel);
            assert!(at(heel).distance(pivot) < 0.0001);
            if s.skis[i].attached {
                assert!(turn.length() < 0.0001, "open jaw under a latched boot");
            } else if s.rise > 0. && pose.retrieving[i] == 0. {
                let lug = DVec3::new(0., -0.10, -0.109);
                let gap = (at(boot) + q(boot) * lug).distance(at(ski) + q(ski) * (ANKLE + lug));
                if gap > 0.04 {
                    assert!(turn.x < -0.95, "blocked heel at {gap}");
                    open[i] = true;
                } else if (-0.95..-0.05).contains(&turn.x) {
                    closing[i] = open[i];
                }
            }
        }
        if s.events.contains(&SimEvent::BackUp) {
            assert_eq!(closing, [true; 2]);
            return;
        }
    }
    panic!("did not get back up");
}

#[test]
fn the_toe_finds_the_binding_before_each_heel_steps_down() {
    for hz in [30, 60, 120] {
        let (ride, trees) = both_skis_off();
        let both = measure_recovery(ride, &trees, hz);
        assert_eq!(both.toe_in, [true; 2], "{hz} Hz, {both:?}");
        let [left, right] = both.closed.map(Option::unwrap);
        assert!(
            (0.07..0.2).contains(&(left - right).abs()),
            "{hz} Hz, {both:?}"
        );
        // A centred blow can keep both boots or release just one. A
        // retained binding must stay shut while the other boot steps in.
        for (speed, offset, radius, lost) in [
            (13., 0., 0.16, [false, false]),
            (12., 0., 0.20, [true, false]),
            (8., -0.24, 0.34, [false, true]),
            (8., 0.24, 0.34, [true, false]),
        ] {
            let r = tree_recovery(speed, offset, radius, hz);
            assert_eq!(r.toe_in, lost, "{speed} m/s, {hz} Hz, {r:?}");
            assert_eq!(r.closed.map(|time| time.is_some()), lost, "{hz} Hz, {r:?}");
        }
    }
}

#[test]
fn the_cuff_keeps_turning_after_the_hips_clear_the_tree() {
    let r = recover_on(Lane::Ice, SkiPreset::Carver, 60., 16., -0.135, 0.375, 60);
    // A turn of 0.47 radians in a frame swung the tip through 40 cm.
    assert!(r.tip_turn > 0. && r.tip_turn < 0.26, "{r:?}");
}

#[test]
fn a_dropped_ski_can_stay_by_the_trunk_while_the_skier_slides_away() {
    let r = tree_recovery(18., 0.24, 0.34, 60);
    assert!(r.released > 0. && r.ski > 0.06, "{r:?}");
}

#[test]
fn a_wide_tip_can_swing_past_a_sapling_during_the_tumble() {
    // At speed a more glancing blow sheds the near ski before the
    // tip swings past. Also exercise the wider line at a slower pace.
    for offset in [-0.17, 0.17] {
        let r = recover_on(Lane::Groomed, SkiPreset::Float, 60., 10., offset, 0.115, 60);
        assert_eq!(r.toe_in, [offset > 0., offset < 0.], "{r:?}");
        assert!(r.tumble > 0.06 && r.ski > 0.06, "{offset} m {r:?}");
    }
    for (speed, across) in [(10., 0.10), (4., 0.17)] {
        for offset in [-across, across] {
            let r = recover_on(
                Lane::Groomed,
                SkiPreset::Float,
                60.,
                speed,
                offset,
                0.115,
                60,
            );
            assert!(
                (0.06..0.24).contains(&r.tumble),
                "{speed} m/s {offset} m {r:?}"
            );
        }
    }
}

#[test]
fn the_long_ends_clear_the_bark_even_when_the_tree_is_between_the_skis() {
    for (lane, ski, speed, offset, radius) in [
        (Lane::Groomed, SkiPreset::Float, 20., 0.05, 0.115),
        (Lane::Powder, SkiPreset::Powder, 3.5, -0.03, 0.145),
        (Lane::Ice, SkiPreset::Float, 1.65, 0.315, 0.435),
    ] {
        let r = recover_on(lane, ski, 60., speed, offset, radius, 60);
        assert!(r.ski > 0.06, "{ski:?}, {r:?}");
    }
}

#[test]
fn moving_a_ski_during_the_skip_cannot_steer_the_body() {
    let (mut ride, trees) = both_skis_off();
    let trunk = trees[0].position;
    let mut original = Animator::new(&Default::default());
    let mut changed = original.clone();
    let mut hit = None;
    let mut moved = 0;
    for _ in 0..240 {
        let mut s = get_up(&mut ride, DT, &mut hit);
        let a = original.on_hill(&s, &*ride.hill, DT);
        let hidden = a.retrieving == [1.; 2];
        if hidden {
            for ski in &mut s.skis {
                ski.pose.p = trunk + DVec3::X * 0.05;
                ski.pose.q = glam::DQuat::IDENTITY;
            }
        }
        let b = changed.on_hill(&s, &*ride.hill, DT);
        if hidden {
            assert_ne!(a.bones[Bone::SkiL3.idx()], b.bones[Bone::SkiL3.idx()]);
            moved += 1;
        }
        assert_eq!(a.origin, b.origin);
        for bone in [
            Bone::Pelvis,
            Bone::BootL,
            Bone::BootR,
            Bone::PoleL,
            Bone::PoleR,
        ] {
            assert_eq!(
                a.bones[bone.idx()],
                b.bones[bone.idx()],
                "{bone:?}, rise {}",
                s.rise
            );
        }
        if s.events.contains(&SimEvent::BackUp) {
            assert!(moved > 8);
            return;
        }
    }
    panic!("did not get back up");
}

#[test]
fn fetching_a_ski_does_not_pull_the_skier_sideways() {
    let r = recover_on(
        Lane::Groomed,
        SkiPreset::Powder,
        88.,
        17.3,
        0.095,
        0.315,
        60,
    );
    assert!(
        r.released > 0. && r.latched > 0. && r.latched < 0.02,
        "{r:?}"
    );
    // The hidden ski crossed the trunk, kicking the hips 26 cm in one frame.
    assert!(r.hip_accel / 60_f64.powi(2) < 0.05, "{r:?}");
}

#[test]
fn getting_up_while_sliding_keeps_the_skis_with_the_feet() {
    check_get_up(1.36, true);
}

#[test]
fn getting_up_after_both_bindings_release_is_continuous() {
    check_get_up(0., false);
}

/// The centre hit ejects both skis. A glancing hit leaves us sliding
/// across the piste on attached skis when we start getting back up.
fn check_get_up(offset: f64, sliding: bool) {
    let mut ride = Ride::real_test_hill(
        Lane::Groomed,
        Default::default(),
        Default::default(),
        Default::default(),
    );
    ride.restart(Some(Spawn {
        x: -8. + 5. * (4. * 2.4_f64).sin() + offset,
        z: 72.,
        speed: 12.,
        heading: DVec3::Z,
    }));
    let mut anim = Animator::new(&CharacterTuning::default());
    let mut hit = None;
    let mut last: Option<[glam::DQuat; 2]> = None;
    let mut last_poles: Option<[DVec3; 2]> = None;
    let mut rising = false;
    let mut back = None;
    let mut released = [false; 2];
    let mut fetching = 0;
    for frame in 0..320 {
        let s = ride.advance_driven(
            DT,
            |r| {
                let s = r.snapshot();
                let mut input = InputFrame::default();
                if s.mode == SkierMode::Crashed
                    && (0.6..0.75).contains(&(s.time - *hit.get_or_insert(s.time)))
                {
                    input.buttons = Buttons::POLE_PUSH;
                }
                input
            },
            |_| {},
        );
        let pose = anim.update(
            &s,
            &AnimView {
                dt: DT,
                look_ahead: None,
                ground: &|x, z| ride.hill.height(x, z),
            },
        );
        let skel = anim.skeleton();
        let skis = [Bone::SkiL3, Bone::SkiR3].map(|b| skel.world_bone_rotation(b, &pose.bones));
        let poles = [Bone::PoleL, Bone::PoleR]
            .map(|b| skel.world_bone_rotation(b, &pose.bones) * DVec3::NEG_Y);
        if s.mode == SkierMode::Crashed {
            for (off, ski) in released.iter_mut().zip(&s.skis) {
                *off |= !ski.attached;
            }
        }
        for (i, ski) in s.skis.iter().enumerate() {
            if ski.attached || s.rise == 0. {
                assert_eq!(pose.retrieving[i], 0.);
            } else if (0.22..0.4).contains(&s.rise) {
                assert_eq!(pose.retrieving[i], 1., "visible retrieval at {frame}");
                fetching += 1;
            }
        }
        if s.events.contains(&SimEvent::BackUp) {
            assert_eq!(released, [!sliding; 2]);
            assert_eq!(fetching > 0, !sliding);
            assert_eq!(s.velocity.length() > 1., sliding);
            back = Some(frame);
        }
        if (s.rise > 0. || back.is_some())
            && let Some(old) = last_poles
        {
            for (i, way) in poles.iter().enumerate() {
                let turn = way.angle_between(old[i]);
                // Taking hold of the swinging straps and resuming a glide
                // must not throw the baskets up or down in a single frame.
                if !rising && s.rise > 0. || s.events.contains(&SimEvent::BackUp) {
                    assert!(turn < 0.08, "pole {i} turned {turn} rad at {frame}");
                }
                assert!(
                    turn < DT * 15.1,
                    "pole {i} jumped {:.1} degrees on frame {frame}",
                    turn.to_degrees()
                );
            }
        }
        last_poles = Some(poles);
        rising = s.rise > 0.;
        if (s.rise > 0. || back.is_some())
            && let Some(previous) = last
        {
            for (i, (old, now)) in skis.into_iter().zip(previous).enumerate() {
                let turn = old.angle_between(now);
                assert!(
                    turn < 0.45,
                    "ski {i} jumped {:.1} degrees on frame {frame}",
                    turn.to_degrees()
                );
                if back.is_some() {
                    let foot = [Bone::BootL, Bone::BootR][i];
                    let ankle = skel.world_bone_position(foot, pose.origin, &pose.bones);
                    assert!(ankle.distance(s.boots[i].p) < 0.015, "foot {i} at {frame}");
                }
            }
        }
        last = Some(skis);
        if back.is_some_and(|f| frame - f > 30) {
            return;
        }
    }
    panic!("did not get back up");
}

#[test]
fn the_last_step_up_preserves_height_and_knee_bend_on_a_traverse() {
    use firn_sim::crash::trial::{Cause, cases};
    let case = cases()
        .into_iter()
        .find(|c| c.cause == Cause::Release && c.slope > 24.)
        .unwrap();
    let ground = case.ground();
    let mut sim = Sim::new(&ground, Spawn::default(), Default::default());
    sim.falls.get_up = true;
    sim.topple(&case.start);
    let view = AnimView {
        dt: DT,
        look_ahead: None,
        ground: &|x, z| ground.height(x, z),
    };
    let mut skiers = [3, 5, 8, 12].map(|height| {
        let mut anim = Animator::new(&CharacterTuning::default());
        anim.requested.body.height = height;
        (anim, None)
    });
    let mut tick = 0;
    for frame in 1..=360 {
        let mut up = false;
        while tick < (frame * 1000 + 30) / 60 {
            sim.step(&ground, &InputFrame::default());
            tick += 1;
            up |= sim.snapshot().events.contains(&SimEvent::BackUp);
        }
        for (anim, previous) in &mut skiers {
            let pose = anim.update(sim.snapshot(), &view);
            let pos = |b| {
                anim.skeleton()
                    .world_bone_position(b, pose.origin, &pose.bones)
            };
            let knee = |a, b, c| (pos(b) - pos(a)).angle_between(pos(c) - pos(b));
            let knees = [
                knee(Bone::ThighL, Bone::ShankL, Bone::BootL),
                knee(Bone::ThighR, Bone::ShankR, Bone::BootR),
            ];
            let head = pos(Bone::Head) - sim.snapshot().pelvis.p;
            if up {
                let (last, bends): (DVec3, [f64; 2]) = previous.unwrap();
                assert!(head.distance(last) < 0.02, "{last} to {head}");
                for (a, b) in knees.into_iter().zip(bends) {
                    assert!((a - b).abs() < 0.14, "{a} to {b}");
                }
            }
            *previous = Some((head, knees));
        }
        if up {
            return;
        }
    }
    panic!("did not get up");
}
