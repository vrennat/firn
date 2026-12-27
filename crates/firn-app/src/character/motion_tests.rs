//! Interactions between the physics and the rig, sampled at display rate.
use super::{AnimView, Animator, Bone, CharacterTuning, SKI_BONES};
use crate::ride::Ride;
use firn_sim::{
    crash::trial::between,
    input::{Buttons, InputFrame},
    sim::{Sim, Spawn},
    skier::{ANKLE, Grab},
    snapshot::{SimEvent, SkierMode},
    terrain::Terrain,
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

/// Closest ski centre to the trunk, and peak hip acceleration
/// while standing up. Measured on the drawn skeleton.
fn tree_recovery(speed: f64, across: f64, ahead: f64, radius: f64, hz: i32) -> (f64, f64) {
    use crate::ride::Hill;
    use firn_sim::{
        terrain::{Obstacle, ObstacleKind},
        test_hill::TestHill,
    };

    let dt = 1. / f64::from(hz);
    let mut ride = Ride::real_test_hill(
        Lane::Groomed,
        Default::default(),
        Default::default(),
        Default::default(),
    );
    let x = Lane::Groomed.centre();
    let z = 60. + ahead;
    let trunk = DVec3::new(x + across, ride.hill.height(x + across, z), z);
    ride.hill = Hill::Fixture(TestHill::with_only(Obstacle {
        kind: ObstacleKind::Tree,
        position: trunk,
        radius,
        height: 9.5,
        variant: 1,
    }));
    ride.restart(Some(Spawn {
        x,
        z: 60.,
        speed,
        heading: DVec3::Z,
    }));
    let mut anim = Animator::new(&Default::default());
    let mut hit = None;
    let mut nearest = f64::INFINITY;
    let mut previous = None;
    let mut velocity = DVec3::ZERO;
    let mut peak = 0_f64;
    let mut back = false;
    for _ in 0..3 * hz {
        let s = ride.advance_driven(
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
        );
        let pose = anim.on_hill(&s, &*ride.hill, dt);
        if s.events.contains(&SimEvent::BackUp) {
            back = true;
            break;
        }
        let skel = anim.skeleton();
        let hip = skel.world_bone_position(Bone::Pelvis, pose.origin, &pose.bones);
        if let Some(last) = previous.replace(hip) {
            let next = (hip - last) / dt;
            if s.rise > 0. {
                peak = peak.max((next - velocity).length() / dt);
            }
            velocity = next;
        }
        if s.rise > 0. {
            for side in 0..2 {
                if !s.skis[side].attached {
                    continue;
                }
                let at =
                    |i| skel.world_bone_position(Bone::ski_bone(side, i), pose.origin, &pose.bones);
                let base = (at(SKI_BONES / 2) - trunk).with_y(0.);
                for end in [0, SKI_BONES - 1] {
                    let to = (at(end) - trunk).with_y(0.) - base;
                    let k = (-base.dot(to) / to.length_squared().max(1e-9)).clamp(0., 1. / 0.92);
                    nearest = nearest.min((base + to * k).length());
                }
            }
        }
    }
    assert!(back && nearest.is_finite());
    (nearest, peak)
}

#[test]
fn the_hips_settle_as_the_skis_clear_a_glancing_hit() {
    for hz in [30, 60, 120] {
        let (_, change) = tree_recovery(8., 0.12, 9., 0.34, hz);
        // Letting go the instant the tips clear the tree throws the
        // hips back at over 75 m/s² during an otherwise quiet rise.
        assert!(change < 55., "{hz} Hz, hips picked up {change} m/s²");
    }
}

#[test]
fn the_skis_swing_clear_of_the_trunk_when_getting_up() {
    for (speed, across, ahead) in [(13., 0., 14.), (0.9, 0.15, 1.6)] {
        for hz in [30, 60, 120] {
            let (nearest, _) = tree_recovery(speed, across, ahead, 0.22, hz);
            assert!(
                nearest > 0.28,
                "{speed} m/s, {hz} Hz, trunk to ski centre {nearest} m"
            );
        }
    }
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
            } else if (0.22..0.48).contains(&s.rise) {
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
