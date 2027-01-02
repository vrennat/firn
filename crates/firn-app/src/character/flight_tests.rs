//! How the drawn skier moves from the lip to the snow.

use super::look::Body;
use super::pose_tests::on_snow;
use super::{AnimView, Animator, Bone, CharacterTuning, SKI_BONES, joints::hinge_bend_angle};
use crate::{mesh::SkinPose, runlog::Run};
use firn_sim::{
    sim::TICK,
    skier::{Grab, GrabHand, GrabTuning},
    snapshot::{SkierMode, Snapshot},
};
use glam::{DQuat, DVec3};

/// Frames a second, as a player sees them.
const DT: f64 = 1. / 60.;

/// One drawn frame, seen from the hips along the way he travels: left, up, ahead.
#[derive(Clone, Copy, Debug)]
pub(super) struct Frame {
    time: f64,
    aloft: bool,
    hands: [DVec3; 2],
    boots: [DVec3; 2],
    head: DVec3,
    knees: [f64; 2],
    /// Turned to the left, bent forward and leaning, rad.
    chest: DVec3,
    /// Turned to the left and tips up, rad.
    skis: [[f64; 2]; 2],
    /// Hips over the boots, m.
    stance: f64,
}

impl Frame {
    fn see(anim: &Animator, pose: &SkinPose, s: &Snapshot) -> Self {
        let skel = anim.skeleton();
        let way = s.velocity.with_y(0.).normalize_or(DVec3::Z);
        let turn = DQuat::from_rotation_y(way.x.atan2(way.z)).conjugate();
        let at = |b| skel.world_bone_position(b, pose.origin, &pose.bones);
        let rot = |b| turn * skel.world_bone_rotation(b, &pose.bones);
        let hips = at(Bone::Pelvis);
        let seen = |b| turn * (at(b) - hips);
        let bend = |a, b| hinge_bend_angle(rot(a), rot(b)).to_degrees();
        let chest = rot(Bone::Spine3);
        let (fore, left) = (chest * DVec3::Z, chest * DVec3::X);
        let boots = [seen(Bone::BootL), seen(Bone::BootR)];
        let ski = |side| {
            let way = rot(Bone::ski_bone(side, 3)) * DVec3::Z;
            [way.x.atan2(way.z), way.y.asin()]
        };
        Self {
            time: s.time,
            aloft: s.mode == SkierMode::Airborne,
            hands: [seen(Bone::HandL), seen(Bone::HandR)],
            boots,
            head: seen(Bone::Head),
            knees: [
                bend(Bone::ThighL, Bone::ShankL),
                bend(Bone::ThighR, Bone::ShankR),
            ],
            chest: DVec3::new(fore.x.atan2(fore.z), -fore.y.asin(), left.y.asin()),
            skis: [ski(0), ski(1)],
            stance: -(boots[0] + boots[1]).y * 0.5,
        }
    }
}

/// What a flight looks like in numbers.
#[derive(Debug)]
struct Seen {
    secs: f64,
    /// Mean speed of hands, boots and head around the hips, m/s.
    moves: [f64; 3],
    /// Range of the bend of both knees, degrees.
    knees: [f64; 2],
    /// Mean distance of one hand and one boot from the mirror image of the other, m.
    uneven: [f64; 2],
    /// Range of the turn of the chest and the skis, degrees.
    turns: [f64; 2],
    /// Longest time in which hands and boots stay within 4 cm, s.
    frozen: f64,
}

impl Seen {
    fn of(frames: &[Frame]) -> Self {
        let first = frames.iter().position(|f| f.aloft).unwrap_or(0);
        let last = frames.iter().rposition(|f| f.aloft).unwrap_or(0);
        let air = &frames[first..=last];
        let inner = &air[(air.len() / 8).min(10)..air.len() - (air.len() / 8).min(6)];
        let mean = |of: &dyn Fn(&Frame, &Frame) -> f64| {
            inner.windows(2).map(|w| of(&w[0], &w[1])).sum::<f64>() / (inner.len() - 1) as f64
        };
        let speed = |a: &[DVec3; 2], b: &[DVec3; 2]| {
            ((a[0] - b[0]).length() + (a[1] - b[1]).length()) * 0.5 / DT
        };
        let mirror = |p: [DVec3; 2]| (p[0] - p[1] * DVec3::new(-1., 1., 1.)).length();
        let range = |of: &dyn Fn(&Frame) -> f64| {
            let (lo, hi) = inner
                .iter()
                .map(of)
                .fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(v), h.max(v)));
            hi - lo
        };
        let parts = |f: &Frame| [f.hands[0], f.hands[1], f.boots[0], f.boots[1]];
        let mut frozen = 0;
        for i in 0..inner.len() {
            let from = parts(&inner[i]);
            let still = inner[i..].iter().take_while(|f| {
                let now = parts(f);
                (0..4).all(|k| (now[k] - from[k]).length() < 0.04)
            });
            frozen = frozen.max(still.count());
        }
        Self {
            secs: air.len() as f64 * DT,
            moves: [
                mean(&|a, b| speed(&a.hands, &b.hands)),
                mean(&|a, b| speed(&a.boots, &b.boots)),
                mean(&|a, b| (a.head - b.head).length() / DT),
            ],
            knees: [0, 1].map(|i| range(&move |f| f.knees[i])),
            uneven: [mean(&|a, _| mirror(a.hands)), mean(&|a, _| mirror(a.boots))],
            turns: [
                range(&|f| f.chest.x.to_degrees()),
                range(&|f| f.skis[0][0].to_degrees()),
            ],
            frozen: frozen as f64 * DT,
        }
    }
}

/// A plain drop onto flat ground from `height` metres at `speed`, from a second on
/// the snow before it. `touch` changes what the simulation reports in the air.
pub(super) fn drop_from(
    body: Body,
    height: f64,
    speed: f64,
    touch: impl Fn(f64, &mut Snapshot),
    mut see: impl FnMut(&Snapshot, &Animator, &SkinPose),
) -> Vec<Frame> {
    let mut anim = Animator::new(&CharacterTuning::default());
    anim.fit(body);
    let edge = -0.5 * speed * DT;
    let ground = |_: f64, z: f64| if z <= edge { height } else { 0. };
    let view = AnimView {
        look_ahead: None,
        ground: &ground,
        dt: DT,
    };
    let secs = (2. * height / 9.81).sqrt();
    let mut frames = vec![];
    for i in -60.. {
        let t = f64::from(i) * DT;
        if t > secs + 0.8 {
            return frames;
        }
        let air = (0. ..secs).contains(&t);
        let mut s = on_snow(0.);
        s.tick = 1000 + (i + 60) as u64 * 16;
        s.time = 1. + t;
        s.velocity = DVec3::new(0., if air { -9.81 * t } else { 0. }, speed);
        let up = if t < 0. {
            height
        } else if air {
            height - 4.905 * t * t
        } else {
            0.
        };
        let shift = DVec3::new(0., up, speed * t);
        s.com = s.pelvis.p + shift;
        s.pelvis.p += shift;
        s.upper.p += shift;
        s.boots.iter_mut().for_each(|b| b.p += shift);
        for ski in &mut s.skis {
            ski.pose.p += shift;
            ski.load = if air { 0. } else { 400. };
        }
        if air {
            s.mode = SkierMode::Airborne;
            touch(t, &mut s);
        }
        let pose = anim.update(&s, &view);
        see(&s, &anim, &pose);
        frames.push(Frame::see(&anim, &pose, &s));
    }
    frames
}

/// The same without a look at every frame.
fn fall(secs: f64, touch: impl Fn(f64, &mut Snapshot)) -> Vec<Frame> {
    drop_from(
        Body::default(),
        4.905 * secs * secs,
        15.,
        touch,
        |_, _, _| {},
    )
}

fn aloft(frames: &[Frame]) -> Vec<Frame> {
    frames.iter().filter(|f| f.aloft).copied().collect()
}

/// The frame at a share of the flight.
fn at(air: &[Frame], share: f64) -> &Frame {
    &air[((air.len() - 1) as f64 * share) as usize]
}

fn knee(f: &Frame) -> f64 {
    0.5 * (f.knees[0] + f.knees[1])
}

#[test]
fn a_jump_stretches_gathers_and_reaches_for_the_snow() {
    let frames = fall(1.4, |_, _| {});
    let air = aloft(&frames);
    let first = frames.iter().position(|f| f.aloft).unwrap();
    let low = frames[first - 20..first]
        .iter()
        .map(knee)
        .fold(0., f64::max);
    let rest = knee(&frames[10]);
    let [middle, last] = [0.50, 1.].map(|share| at(&air, share));
    let lip = air[..18].iter().min_by(|a, b| knee(a).total_cmp(&knee(b)));
    let lip = lip.unwrap();
    let bends = [rest, low, knee(lip), knee(middle), knee(last)];
    println!("knees at rest, before the lip, over it, gathered, reaching: {bends:.0?}");
    assert!(low > rest + 12., "gets low for the lip");
    assert!(knee(lip) < low - 12., "and stretches over it");
    assert!(knee(middle) > knee(lip) + 35., "knees come up");
    assert!(knee(last) < knee(middle) - 35., "legs reach for the snow");
    let ahead = |f: &Frame| 0.5 * (f.hands[0] + f.hands[1]).z;
    assert!(
        ahead(lip) > ahead(&frames[first - 4]) + 0.10,
        "arms come through"
    );
    assert!(middle.chest.y > lip.chest.y + 0.35, "chest over the knees");
    let wide = |f: &Frame| f.hands[0].x - f.hands[1].x;
    assert!(
        wide(last) > wide(middle) + 0.15,
        "arms open for the landing"
    );
    for side in 0..2 {
        assert!(middle.hands[side].z > 0.15, "hands in front");
        assert!(middle.hands[side].y < 0.25, "and low");
    }
}

#[test]
fn a_skier_tipped_down_a_steep_roll_does_not_straighten_up() {
    let tip = 0.35;
    let level = aloft(&fall(0.75, |_, _| {}));
    let tipped = aloft(&fall(0.75, |_, s| {
        let turn = DQuat::from_rotation_x(tip);
        for p in [&mut s.pelvis, &mut s.upper] {
            p.p = s.com + turn * (p.p - s.com);
            p.q = turn * p.q;
        }
    }));
    // Before the chest folds there is nothing for the tilt to take away.
    let more = (level.iter().zip(&tipped))
        .skip(3)
        .take(8)
        .map(|(a, b)| b.chest.y - a.chest.y)
        .fold(f64::MAX, f64::min);
    println!("of {tip} rad the chest keeps {more:.3}");
    assert!(
        more > 0.8 * tip,
        "the chest goes down the hill with the hips"
    );
}

#[test]
fn the_skier_braces_before_a_hard_landing() {
    // The faster skier lands gently. Only the slower one comes down hard
    // into the flat. The hands should already be up before contact.
    let grips = |secs: f64, speed| {
        let frames = aloft(&drop_from(
            Body::default(),
            4.905 * secs * secs,
            speed,
            |_, _| {},
            |_, _, _| {},
        ));
        let last = frames.len() - 1;
        [last - 8, last].map(|i| frames[i].hands)
    };
    let easy = grips(0.8, 34.);
    let hard = grips(1.4, 15.);
    for (ordinary, braced) in easy.into_iter().zip(hard) {
        for (low, high) in ordinary.into_iter().zip(braced) {
            assert!(high.y > low.y + 0.10, "normal {low:.3?}, hard {high:.3?}");
            assert!(high.z > 0.30, "grip in front: {high:.3?}");
        }
    }
}

/// Playtest, 2026-12-24: "getting airborne feels goofy". One stiff pose hung in the
/// picture for seconds, the same for a hop and for a cliff.
#[test]
fn nobody_freezes_in_the_air() {
    let still = [0.4, 0.8, 1.5, 3., 5.].map(|secs| {
        let frames = fall(secs, |_, _| {});
        let v = Seen::of(&frames);
        println!("{secs} s: {v:.2?}");
        if secs > 0.7 {
            assert!(
                v.frozen < 0.4,
                "{secs} s in the air, {:.2} s stiff",
                v.frozen
            );
            assert!(v.uneven[0] > 0.05, "arms like a mirror image");
        }
        // Slow enough to look meant, not shaken.
        let air = aloft(&frames);
        for w in air.windows(2) {
            for side in 0..2 {
                let speed = (w[1].hands[side] - w[0].hands[side]).length() / DT;
                assert!(speed < 3., "a hand at {speed:.1} m/s, {secs} s in the air");
            }
        }
        v
    });
    let [hop, small, jump, big, _] = &still;
    assert!(
        hop.knees[0] < 25.,
        "legs pump on a hop: {:.0}",
        hop.knees[0]
    );
    assert!(small.knees[0] > hop.knees[0] + 5. && jump.knees[0] > small.knees[0] + 10.);
    // With time to spare the body opens out in the middle and closes again.
    let long = aloft(&fall(3.2, |_, _| {}));
    let [gathered, open, closed] = [0.20, 0.50, 0.80].map(|share| knee(at(&long, share)));
    println!("{gathered:.0} {open:.0} {closed:.0} degrees");
    assert!(open < gathered - 15. && open < closed - 15.);
    assert!(big.turns[1] > 12., "skis stay as straight as rails");
}

#[test]
fn no_two_flights_are_the_same() {
    let hands = [0, 5000].map(|later| {
        let air = fall(3., |_, s| s.tick += later);
        at(&aloft(&air), 0.5).hands[0]
    });
    assert!((hands[0] - hands[1]).length() > 0.05, "{hands:?}");
}

#[test]
fn the_stick_turns_skis_and_shoulders_against_each_other() {
    let turned = |stick: f64| {
        let air = aloft(&fall(2., |_, s| s.control.stick = stick));
        let f = *at(&air, 0.55);
        let landed = air.last().unwrap().skis[0][0];
        [f.skis[0][0], f.chest.x, landed].map(f64::to_degrees)
    };
    let [none, right, left] = [0., 1., -1.].map(turned);
    println!("skis, chest, skis at the snow: {none:.0?}, right {right:.0?}, left {left:.0?}");
    for (sign, held) in [(-1., right), (1., left)] {
        assert!(
            sign * (held[0] - none[0]) > 20.,
            "skis to the side of the stick"
        );
        assert!(sign * (held[1] - none[1]) < -4., "shoulders the other way");
        assert!(held[2].abs() < 6., "straight again for the snow");
    }
}

const GRABS: [Grab; 4] = [Grab::Safety, Grab::Mute, Grab::Tail, Grab::TruckDriver];

/// How far the hands are from where they should hold a ski, at each time of a flight.
fn reached(grab: Grab, secs: f64, stick: f64) -> Vec<(f64, [f64; 2])> {
    reach_with(grab, secs, stick, |_| None)
}

fn reach_with(
    grab: Grab,
    secs: f64,
    stick: f64,
    hand: impl Fn(f64) -> Option<GrabHand>,
) -> Vec<(f64, [f64; 2])> {
    let grabs = CharacterTuning::default().flight.grabs;
    let (pose, left) = match grab {
        Grab::Safety => (grabs.safety, [true, false]),
        Grab::Mute => (grabs.mute, [false, true]),
        Grab::Tail => (grabs.tail, [true, false]),
        Grab::TruckDriver => (grabs.truck, [true, false]),
    };
    let [out, up, ahead] = pose.hold;
    let asked = |t: f64, s: &mut Snapshot| {
        s.control.stick = stick;
        grabbed(s, Some(grab), t, secs);
        s.trick.hand = hand(t);
    };
    let mut all = vec![];
    drop_from(
        Body::default(),
        4.905 * secs * secs,
        15.,
        asked,
        |s, anim, pose| {
            if s.mode != SkierMode::Airborne {
                return;
            }
            let skel = anim.skeleton();
            let at = |b| skel.world_bone_position(b, pose.origin, &pose.bones);
            let off = [0, 1].map(|side| {
                let (boot, sign) = if left[side] {
                    (Bone::BootL, 1.)
                } else {
                    (Bone::BootR, -1.)
                };
                let spot = DVec3::new(sign * out, up, ahead) * skel.scale;
                let spot = at(boot) + skel.world_bone_rotation(boot, &pose.bones) * spot;
                (at([Bone::HandL, Bone::HandR][side]) - spot).length()
            });
            all.push((s.time - 1., off));
        },
    );
    all
}

/// The hand is on the ski soon, stays there while the skier tweaks it, and lets go.
#[test]
fn the_glove_stays_on_the_short_tail_at_different_heights() {
    use firn_sim::ski::{SkiPreset, SkiShape};

    let preset = SkiPreset::UltraCompact;
    let shape = SkiShape::preset(preset);
    for height in [0, Body::default().height, Body::STEPS - 1] {
        let mut far = 0_f64;
        let mut held = 0;
        drop_from(
            Body {
                height,
                ..Default::default()
            },
            4.905 * 2.5 * 2.5,
            15.,
            |t, s| {
                for ski in &mut s.skis {
                    ski.preset = Some(preset);
                    let last = (ski.nodes.len() - 1) as f64;
                    for (i, node) in ski.nodes.iter_mut().enumerate() {
                        node.s = shape.tail() + shape.length * i as f64 / last;
                        node.height = shape.base(node.s);
                    }
                }
                grabbed(s, Some(Grab::Tail), t, 2.5);
            },
            |s, anim, pose| {
                if (0.9..1.8).contains(&(s.time - 1.)) {
                    assert_eq!(anim.skis(), preset);
                    let skel = anim.skeleton();
                    let at = |bone| skel.world_bone_position(bone, pose.origin, &pose.bones);
                    // The last joint is 3.6 cm in from the end on a 90 cm ski.
                    let tail = at(Bone::SkiR0);
                    far = far.max(at(Bone::HandR).distance(tail));
                    held += 1;
                }
            },
        );
        assert!(held >= 50);
        assert!(far < 0.11, "height {height} hand to tail {far} m");
    }
}

#[test]
fn a_short_safety_brings_the_edge_to_either_glove() {
    for (stick, side) in [(1., 1), (-1., 0)] {
        let all = reached(Grab::Safety, 2.5, stick);
        // The stick goes down 200 ms into the flight. A brief hold
        // needs several frames of contact before the hand opens.
        let held: Vec<_> = all
            .iter()
            .filter(|(t, _)| (0.45..=0.50).contains(t))
            .collect();
        assert!(held.len() >= 3);
        for (time, gap) in held {
            assert!(gap[side] < 0.075, "hand {side} at {time:.3}, {gap:.3?} m");
        }
    }
}

#[test]
fn rolling_a_safety_turns_both_skis_and_keeps_the_grabbing_hand() {
    for (stick, hand) in [(-1., 0), (1., 1)] {
        let jump = |side: f64| {
            aloft(&fall(2.5, |t, s| {
                s.control.stick = stick;
                grabbed(s, Some(Grab::Safety), t, 2.5);
                if s.trick.grab.is_some() {
                    s.control.draw = 1.;
                    if (0.55..1.35).contains(&t) {
                        s.control.side = side;
                        s.control.draw = 0.6;
                    }
                }
            }))
        };
        let plain = jump(0.);
        let held = at(&plain, 0.4);
        assert_eq!(at(&jump(0.55), 0.4).skis, held.skis);
        for side in [-0.8, 0.8] {
            let frames = jump(side);
            let pose = at(&frames, 0.4);
            for i in 0..2 {
                assert!(side * (pose.skis[i][0] - held.skis[i][0]) < -0.16);
            }
            assert!(side * (pose.chest.x - held.chest.x) > 0.02);
            let lead = |f: &Frame| f.boots[0].z - f.boots[1].z;
            assert!(side * (lead(pose) - lead(held)) > 0.06);
            assert!(pose.boots[0].distance(pose.boots[1]) > 0.24);
            assert!(pose.hands[hand].distance(pose.boots[hand]) < 0.40);
            assert!(pose.hands[1 - hand].distance(pose.boots[1 - hand]) > 0.60);
            // The thumb can roll back down without letting go.
            for fraction in [0.75, 0.99] {
                let (a, b) = (at(&frames, fraction), at(&plain, fraction));
                assert!((a.skis[0][0] - b.skis[0][0]).abs() < 0.02);
                assert!((lead(a) - lead(b)).abs() < 0.015);
            }
        }
    }
}

#[test]
fn a_safety_held_to_the_snow_unwinds_before_touchdown() {
    let last = |side| {
        let flight = fall(1.8, |t, s| {
            // Keep the glove on the ski through the last airborne frame.
            grabbed(s, Some(Grab::Safety), t, 2.3);
            s.control.stick = -1.;
            s.control.draw = f64::from(t < 0.6);
            if t >= 0.6 {
                s.control.side = side;
            }
        });
        *aloft(&flight).last().unwrap()
    };
    let plain = last(0.);
    for side in [-1., 1.] {
        let rolled = last(side);
        assert!((rolled.chest.x - plain.chest.x).abs() < 0.02);
        assert!((rolled.skis[1][0] - plain.skis[1][0]).abs() < 0.02);
    }
}

#[test]
fn a_tucked_spinning_flip_staggers_the_skis_without_a_grab() {
    for spin in [-3.8, 3.8] {
        let frames = fall(3., |t, s| {
            s.trick.on = true;
            s.trick.rate = [spin, -3.9];
            s.trick.turned = [spin * t, -3.9 * t];
            s.trick.tuck = 0.8;
        });
        let flight = aloft(&frames);
        let mid = at(&flight, 0.5);
        let lead = (mid.boots[0] - mid.boots[1]) * spin.signum();
        // When the boot cuff limits the bend, part of the lift goes
        // into fore-aft separation. Measure along that diagonal.
        assert!(lead.y - lead.z > 0.10, "{spin} {lead:.3?}");
        assert!(mid.hands[0].distance(mid.hands[1]) > 0.55);
    }
}

#[test]
fn every_grab_reaches_the_ski() {
    let mut wrong = false;
    for grab in GRABS {
        for (stick, hands) in [(1., [false, true]), (-1., [true, false])] {
            let hands = match grab {
                Grab::Safety => hands,
                Grab::Mute | Grab::Tail => [false, true],
                Grab::TruckDriver => [true, true],
            };
            let all = reached(grab, 2.5, stick);
            for side in [0, 1] {
                let far = |t: f64| all.iter().find(|a| a.0 >= t).unwrap().1[side];
                let on = [0.75, 0.9, 1.3, 1.9].map(far);
                println!("{grab:?}, stick {stick}, hand {side}: {on:.3?} m");
                if hands[side] {
                    wrong |= on.iter().any(|d| *d > 0.075);
                } else {
                    assert!(on[2] > 0.3, "{grab:?}: only one hand");
                }
            }
            let last = all.last().unwrap().1;
            assert!(last[0].min(last[1]) > 0.2, "{grab:?} still on at the snow");
        }
    }
    assert!(!wrong, "a hand misses its ski");
}

/// The legs hang free in the air. On the snow and at the touchdown they are where
/// the simulation has them, or the skis would jump.
#[test]
fn boots_are_back_in_place_for_the_snow() {
    let tries = GRABS.map(|grab| [0.4, 0.9, 2., 4.].map(|secs| (grab, secs)));
    for (grab, secs) in tries.concat() {
        let (mut most, mut landing) = (0_f64, None);
        let held = |t: f64, s: &mut Snapshot| {
            s.control.stick = 1.;
            grabbed(s, Some(grab), t, secs);
        };
        drop_from(
            Body::default(),
            4.905 * secs * secs,
            15.,
            held,
            |s, anim, pose| {
                let skel = anim.skeleton();
                let off = [Bone::BootL, Bone::BootR]
                    .into_iter()
                    .zip(&s.boots)
                    .map(|(bone, boot)| {
                        let p = skel.world_bone_position(bone, pose.origin, &pose.bones);
                        let q = skel.world_bone_rotation(bone, &pose.bones);
                        (p - boot.p).length() + 0.3 * q.angle_between(boot.q)
                    })
                    .fold(0., f64::max);
                if s.mode == SkierMode::Airborne {
                    most = most.max(off);
                    landing = Some(off);
                } else if s.time < 1. - DT {
                    assert!(off < 0.002, "on the snow {off:.3} m off");
                }
            },
        );
        let landing = landing.unwrap();
        println!("{grab:?} {secs} s: {most:.3} m off at most, {landing:.3} at the snow");
        assert!(
            landing < 0.045,
            "{grab:?} {secs} s: {landing:.3} m at the snow"
        );
        assert!(secs < 1. || most > 0.2, "the legs hardly move: {most:.3}");
    }
}

/// Everything a player can ask of a skier in the air: stick and grab.
pub(super) const ASKED: [(f64, Option<Grab>); 9] = [
    (0., None),
    (1., None),
    (-1., None),
    (0., Some(Grab::Safety)),
    (1., Some(Grab::Safety)),
    (-1., Some(Grab::Safety)),
    (0., Some(Grab::Mute)),
    (0., Some(Grab::Tail)),
    (0., Some(Grab::TruckDriver)),
];

/// A grab from soon after the lip until a player lets go in time. The body folds up for
/// it as in the simulation.
fn grabbed(s: &mut Snapshot, grab: Option<Grab>, t: f64, secs: f64) {
    let c = GrabTuning::default();
    let end = secs - 0.5_f64.min(0.4 * secs);
    let on = t > 0.2 && t < end && end - 0.2 > c.least;
    s.trick.grab = grab.filter(|_| on);
    let Some(grab) = grab.filter(|_| t > 0.2 && end - 0.2 > c.least) else {
        return;
    };
    let share = ((t.min(end) - 0.2) * c.quick).min(1.) - (t - end).max(0.) * c.quick;
    let share = share.max(0.);
    s.trick.tuck = share;
    let [legs, chest, hips] = c.shape[grab as usize];
    let hung = (s.pelvis.p.y - s.boots[0].p.y).max(legs);
    let up = DVec3::Y * ((hung - legs) * share);
    s.boots.iter_mut().for_each(|b| b.p += up);
    s.skis.iter_mut().for_each(|k| k.pose.p += up);
    s.pelvis.q *= DQuat::from_rotation_x(hips * share);
    let spine = s.pelvis.q * DVec3::Y;
    s.upper.p += (spine - DVec3::Y) * (s.upper.p - s.pelvis.p).length();
    s.upper.q *= DQuat::from_rotation_x(chest * share);
}

/// Poses of flights with all of it.
pub(super) fn poses(body: Body) -> Vec<SkinPose> {
    let mut poses = vec![];
    for (n, (stick, grab)) in ASKED.into_iter().enumerate() {
        let secs = [1.1, 2.6][n % 2];
        let mut frame = n;
        let asked = |t: f64, s: &mut Snapshot| {
            s.tick += 700 * n as u64;
            s.control.stick = stick;
            grabbed(s, grab, t, secs);
        };
        drop_from(body, 4.905 * secs * secs, 15., asked, |s, _, pose| {
            frame += 1;
            if s.mode == SkierMode::Airborne && frame % 11 == 0 {
                poses.push(pose.clone());
            }
        });
    }
    poses
}

#[test]
fn skis_hands_and_poles_keep_clear_of_each_other() {
    let skis: Vec<[Bone; SKI_BONES]> = (0..2)
        .map(|side| std::array::from_fn(|seg| Bone::ski_bone(side, seg)))
        .collect();
    let limbs = [
        ([Bone::Pelvis, Bone::Spine2], 0.15),
        ([Bone::Spine2, Bone::Neck], 0.15),
        ([Bone::ThighL, Bone::ShankL], 0.08),
        ([Bone::ThighR, Bone::ShankR], 0.08),
    ];
    // How far `p` is from the line between two bones, m.
    let beside = |p: DVec3, a: DVec3, b: DVec3| {
        let along = b - a;
        let share = ((p - a).dot(along) / along.length_squared()).clamp(0., 1.);
        (p - a - along * share).length()
    };
    // The least room each thing has, m, and where that was.
    let mut least: [(f64, String); 3] = std::array::from_fn(|_| (f64::MAX, String::new()));
    for (n, (stick, grab)) in ASKED.into_iter().enumerate() {
        for secs in [0.6, 1.2, 2.2, 3.5] {
            let asked = |t: f64, s: &mut Snapshot| {
                s.tick += 900 * n as u64;
                s.control.stick = stick;
                grabbed(s, grab, t, secs);
            };
            let height = 4.905 * secs * secs;
            drop_from(Body::default(), height, 15., asked, |s, anim, pose| {
                if s.mode != SkierMode::Airborne {
                    return;
                }
                let skel = anim.skeleton();
                let at = |b| skel.world_bone_position(b, pose.origin, &pose.bones);
                let rot = |b| skel.world_bone_rotation(b, &pose.bones);
                let mut note = |what: usize, gap: f64, name: String| {
                    if gap < least[what].0 {
                        let t = s.time - 1.;
                        least[what] = (
                            gap,
                            format!("{name}, stick {stick}, {grab:?}, {t:.2} of {secs} s"),
                        );
                    }
                };
                // One ski in the frame of the other: 10 cm wide, 3 cm thick.
                for a in skis[0] {
                    for b in skis[1] {
                        let p = rot(b).conjugate() * (at(a) - at(b));
                        if p.z.abs() < 0.15 {
                            let gap = (p.x.abs() - 0.10).max(p.y.abs() - 0.03);
                            note(0, gap, format!("{a:?} and {b:?}"));
                        }
                    }
                }
                for (hand, pole) in [(Bone::HandL, Bone::PoleL), (Bone::HandR, Bone::PoleR)] {
                    for ([a, b], thick) in limbs {
                        let gap = beside(at(hand), at(a), at(b)) - thick;
                        // On its way across to a mute grab it brushes the trousers.
                        let brush = if grab == Some(Grab::Mute) { 0.045 } else { 0. };
                        note(1, gap + brush, format!("{hand:?} and {a:?}"));
                        let (grip, way) = (at(pole), rot(pole) * DVec3::NEG_Y);
                        for k in 3..=10 {
                            let p = grip + way * (skel.pole_len * f64::from(k) / 10.);
                            let gap = beside(p, at(a), at(b)) - thick * 0.8;
                            note(2, gap, format!("{pole:?} and {a:?}"));
                        }
                    }
                }
            });
        }
    }
    for (gap, place) in &least {
        println!("{gap:.3} m between {place}");
    }
    for (gap, place) in least {
        // A pole may brush the trousers on the way to a ski.
        assert!(gap > -0.01, "{gap:.3} m between {place}");
    }
}

/// With the thumb on "go", as players jump: straight ahead, and two and a half turns. A
/// pole that kept to the path swept once round the skier with every turn, and one that
/// left it in a straight jump ran into the thighs of the tuck and swung out and forward.
#[test]
fn poles_lie_still_in_a_jump_with_go_held() {
    let secs = 2.4;
    for (rate, most) in [(0., 105.), (6.5_f64, 60.)] {
        let mut ways: [Vec<DVec3>; 2] = Default::default();
        let round = |t: f64, s: &mut Snapshot| {
            s.control.tuck = 1.;
            if rate == 0. {
                return;
            }
            let turn = DQuat::from_rotation_y(-rate * t);
            let com = s.com;
            let whole = [&mut s.pelvis, &mut s.upper]
                .into_iter()
                .chain(&mut s.boots);
            for pose in whole.chain(s.skis.iter_mut().map(|k| &mut k.pose)) {
                pose.p = com + turn * (pose.p - com);
                pose.q = turn * pose.q;
            }
            s.trick.on = true;
            s.trick.rate = [rate, 0.];
            s.trick.tuck = 0.6;
        };
        let high = 4.905 * secs * secs;
        drop_from(Body::default(), high, 20., round, |s, anim, pose| {
            // The first moment brings them there from the snow, the last one back.
            if s.mode == SkierMode::Airborne && (1.4..0.6 + secs).contains(&s.time) {
                let rot = |b| anim.skeleton().world_bone_rotation(b, &pose.bones);
                for (ways, pole) in ways.iter_mut().zip([Bone::PoleL, Bone::PoleR]) {
                    ways.push(rot(Bone::Spine3).conjugate() * (rot(pole) * DVec3::NEG_Y));
                }
            }
        });
        for ways in ways {
            let path: f64 = ways.windows(2).map(|w| w[0].angle_between(w[1])).sum();
            let pace = path.to_degrees() / (ways.len() as f64 * DT);
            println!("turning at {rate}: {pace:.0} degrees a second about the chest");
            assert!(pace < most, "a pole swings at {pace:.0} degrees a second");
            assert!(
                ways.iter().all(|w| w.z < -0.2),
                "and stays behind the hands"
            );
        }
    }
}

/// The hands go round with the chest, and one of them ends up before the middle of the hips.
#[test]
fn a_pole_does_not_hang_between_the_legs_when_the_chest_is_wound_up() {
    for sign in [-1., 1.] {
        let wound = |t: f64, s: &mut Snapshot| {
            let yaw = sign * (t / 0.15).clamp(0., 1.);
            s.upper.q = s.pelvis.q * DQuat::from_rotation_y(yaw);
        };
        // The pole of the hand that comes to the middle.
        let side = usize::from(sign > 0.);
        let (hand, pole) = [(Bone::HandL, Bone::PoleL), (Bone::HandR, Bone::PoleR)][side];
        let own = [1., -1.][side];
        let mut least = f64::MAX;
        let mut most: f64 = 0.;
        let mut began = None;
        drop_from(Body::default(), 4., 20., wound, |s, anim, pose| {
            if s.mode != SkierMode::Airborne {
                return;
            }
            let since = s.time - *began.get_or_insert(s.time);
            let skel = anim.skeleton();
            let at = |b| skel.world_bone_position(b, pose.origin, &pose.bones);
            let hips = skel.world_bone_rotation(Bone::Pelvis, &pose.bones);
            let tip =
                at(pole) - skel.world_bone_rotation(pole, &pose.bones) * DVec3::Y * skel.pole_len;
            let seen = |p: DVec3| own * (hips.conjugate() * (p - at(Bone::Pelvis))).x;
            if since > 0.35 {
                least = least.min(seen(tip));
                most = most.max(seen(at(hand)));
            }
        });
        assert!(most < 0.2, "the hand stayed {most:.2} m out");
        assert!(least > 0.35, "basket {least:.2} m from the middle");
    }
}

/// A ski boot lets the shin lean forward a little and hardly to the side.
#[test]
fn a_sideways_shin_does_not_whip_the_ski_across_the_body() {
    use super::joints::follow_shin;
    let limit = CharacterTuning::default().flight.ankle[0];
    for side in [-1., 1.] {
        let before = DVec3::new(side * 0.77, -0.636, -0.006).normalize();
        let after = DVec3::new(side * 0.744, -0.668, 0.012).normalize();
        let boot = DQuat::from_rotation_y(side * 0.7);
        for free in [0., 0.4, 0.994, 1.] {
            let a = follow_shin(boot, before, limit, free);
            let b = follow_shin(boot, after, limit, free);
            assert!(a.angle_between(b) < 0.06);
            if free == 0. {
                assert_eq!(a, boot);
            } else if free == 1. {
                assert!((b.conjugate() * (boot * after)).y > 0.9);
            }
        }
    }
    let inverted = |x| {
        follow_shin(
            DQuat::IDENTITY,
            DVec3::new(x, -1., 0.).normalize(),
            limit,
            1.,
        )
    };
    assert!(inverted(0.0001).angle_between(inverted(-0.0001)) < 0.001);
}

#[test]
fn ankles_stay_in_their_boots() {
    let mut most = [
        (0_f64, String::new()),
        (0., String::new()),
        (0., String::new()),
    ];
    for (n, (stick, grab)) in ASKED.into_iter().enumerate() {
        for secs in [0.6, 1.2, 2.2, 3.5] {
            let asked = |t: f64, s: &mut Snapshot| {
                s.tick += 900 * n as u64;
                s.control.stick = stick;
                grabbed(s, grab, t, secs);
            };
            let height = 4.905 * secs * secs;
            drop_from(Body::default(), height, 15., asked, |s, anim, pose| {
                let skel = anim.skeleton();
                for (shank, boot) in [(Bone::ShankL, Bone::BootL), (Bone::ShankR, Bone::BootR)] {
                    let rel = skel.world_bone_rotation(boot, &pose.bones).conjugate()
                        * skel.world_bone_rotation(shank, &pose.bones);
                    let up = rel * DVec3::Y;
                    let ahead = rel * DVec3::Z;
                    let angles = [up.z.atan2(up.y), up.x.atan2(up.y), ahead.x.atan2(ahead.z)];
                    for (most, a) in most.iter_mut().zip(angles.map(f64::to_degrees)) {
                        if a.abs() > most.0.abs() {
                            let t = s.time - 1.;
                            *most = (
                                a,
                                format!("{shank:?}, stick {stick}, {grab:?}, {t:.2} of {secs} s"),
                            );
                        }
                    }
                }
            });
        }
    }
    // A hard landing on the snow bends them as far as 50 degrees, and a hand that pulls a
    // ski across a little further for a moment.
    for ((what, limit), (a, place)) in [("forward", 56.), ("side", 30.), ("twist", 28.)]
        .iter()
        .zip(&most)
    {
        println!("ankle {what} {a:.0} degrees at {place}");
        assert!(a.abs() < *limit, "ankle {what} {a:.0} degrees at {place}");
    }
}

#[test]
fn arms_settle_after_a_spin_with_time_left_in_the_air() {
    for side in [-1., 1.] {
        let mut sampled = 0;
        let mut highest = f64::NEG_INFINITY;
        let mut forward = f64::INFINITY;
        drop_from(
            Body::default(),
            4.905 * 12. * 12.,
            30.,
            |t, s| {
                let rate = if t < 2. { std::f64::consts::PI } else { 0.025 };
                s.trick.on = true;
                s.trick.rate[0] = side * rate;
                s.trick.turned[0] =
                    side * (std::f64::consts::PI * t.min(2.) + 0.025 * (t - 2.).max(0.));
                s.trick.tuck = if t < 2. { 0.55 } else { 0. };
            },
            |s, anim, pose| {
                if !(3.0..10.).contains(&(s.time - 1.)) {
                    return;
                }
                let sk = anim.skeleton();
                let at = |b| sk.world_bone_position(b, pose.origin, &pose.bones);
                let chest = sk.world_bone_rotation(Bone::Spine3, &pose.bones);
                for (shoulder, hand) in [
                    (Bone::UpperArmL, Bone::HandL),
                    (Bone::UpperArmR, Bone::HandR),
                ] {
                    let delta = chest.conjugate() * (at(hand) - at(shoulder));
                    highest = highest.max(delta.y);
                    forward = forward.min(delta.z);
                    sampled += 1;
                }
            },
        );
        assert!(sampled >= 800);
        assert!(
            highest < 0.02 && forward > 0.08,
            "side {side}, high {highest:.3}, ahead {forward:.3}"
        );
    }
}

#[test]
fn hands_are_quiet_in_the_air_until_balance_is_lost() {
    // The strain on legs without snow under them jumps from frame to frame.
    let calm = fall(2., |_, _| {});
    let noisy = fall(2., |t, s| {
        s.control.effort = if (t * 60.) as u64 % 9 < 3 { 1. } else { 0.2 };
        s.control.edge_target = 0.4 * (t * 54.).sin();
    });
    for (a, b) in calm.iter().zip(&noisy).filter(|(a, _)| a.aloft) {
        for side in 0..2 {
            let off = (a.hands[side] - b.hands[side]).length();
            assert!(off < 0.02, "the arms shake {off:.3} m");
        }
    }
    let lost = fall(2., |_, s| {
        let over = DQuat::from_rotation_z(1.25);
        let hips = s.pelvis.p;
        s.pelvis.q = over * s.pelvis.q;
        for pose in [&mut s.upper].into_iter().chain(&mut s.boots) {
            pose.p = hips + over * (pose.p - hips);
            pose.q = over * pose.q;
        }
        for ski in &mut s.skis {
            ski.pose.p = hips + over * (ski.pose.p - hips);
            ski.pose.q = over * ski.pose.q;
        }
    });
    let wide = |f: &Frame| (f.hands[0] - f.hands[1]).length();
    let [calm, lost] = [&calm, &lost].map(|f| wide(at(&aloft(f), 0.5)));
    assert!(
        lost > calm + 0.12,
        "arms fight for balance: {calm:.2} {lost:.2}"
    );
}

/// `RUN=run.csv AT=87.8-91.6,120-122 cargo test --release flight_log -- --ignored
/// --nocapture`: every frame of flights of a logged run, and what they come to.
#[test]
#[ignore = "requires a recorded run in RUN and flight time ranges in AT"]
fn flight_log() {
    let env = |name: &str| std::env::var(name).unwrap_or_default();
    let text = std::fs::read_to_string(env("RUN")).expect("RUN is a log");
    let run = Run::parse(&text).unwrap();
    let mut ride = run.ride(&run.header.skier).unwrap();
    let tape = run.tape();
    let mut tick = 0;
    for span in env("AT").split(',') {
        let (from, to) = span.split_once('-').expect("AT is FROM-TO");
        let [from, to] = [from, to].map(|t| (t.parse::<f64>().unwrap() / TICK) as usize);
        let mut anim = Animator::new(&CharacterTuning::default());
        let (mut frames, mut spent) = (vec![], vec![]);
        while tick < from.saturating_sub(2000) {
            tape.step(&mut ride, tick);
            tick += 1;
        }
        while tick < to.min(tape.inputs.len() - 17) {
            for _ in 0..17 {
                tape.step(&mut ride, tick);
                tick += 1;
            }
            let s = ride.snapshot().clone();
            let hill = &*ride.hill;
            let view = AnimView {
                look_ahead: None,
                ground: &|x, z| hill.height(x, z),
                dt: DT,
            };
            let start = std::time::Instant::now();
            let pose = anim.update(&s, &view);
            if tick >= from {
                spent.push(start.elapsed().as_secs_f64() * 1e6);
                frames.push(Frame::see(&anim, &pose, &s));
            }
        }
        if !env("EACH").is_empty() {
            for f in frames.iter().step_by(env("EACH").parse().unwrap()) {
                let c = |p: DVec3| format!("{:5.2} {:5.2} {:5.2}", p.x, p.y, p.z);
                let d = |r: f64| r.to_degrees();
                println!(
                    "{:7.2} {} knees {:3.0} {:3.0} stance {:.2} | hands {} / {} | chest turn {:4.0} fwd {:3.0} lean {:3.0} | skis {:4.0} {:4.0} tips {:4.0} {:4.0} | boots {} / {}",
                    f.time,
                    if f.aloft { "air" } else { "   " },
                    f.knees[0],
                    f.knees[1],
                    f.stance,
                    c(f.hands[0]),
                    c(f.hands[1]),
                    d(f.chest.x),
                    d(f.chest.y),
                    d(f.chest.z),
                    d(f.skis[0][0]),
                    d(f.skis[1][0]),
                    d(f.skis[0][1]),
                    d(f.skis[1][1]),
                    c(f.boots[0]),
                    c(f.boots[1]),
                );
            }
        }
        let fastest = |of: &dyn Fn(&Frame) -> DVec3| {
            let air = frames.windows(2).filter(|w| w[0].aloft && w[1].aloft);
            let speeds = air.map(|w| (of(&w[1]) - of(&w[0])).length() / DT);
            speeds.fold(0., f64::max)
        };
        println!(
            "fastest hands {:.1} {:.1}, boots {:.1} {:.1}, head {:.1} m/s",
            fastest(&|f| f.hands[0]),
            fastest(&|f| f.hands[1]),
            fastest(&|f| f.boots[0]),
            fastest(&|f| f.boots[1]),
            fastest(&|f| f.head),
        );
        spent.sort_by(f64::total_cmp);
        println!(
            "a frame takes {:.0} us, the slowest of a hundred {:.0} us",
            spent[spent.len() / 2],
            spent[spent.len() * 99 / 100],
        );
        let v = Seen::of(&frames);
        println!(
            "{span}: {:.2} s | hands {:.2} boots {:.2} head {:.2} m/s | knees move {:.0} {:.0} deg | uneven hands {:.2} boots {:.2} m | chest turns {:.0}, skis {:.0} deg | frozen {:.2} s",
            v.secs,
            v.moves[0],
            v.moves[1],
            v.moves[2],
            v.knees[0],
            v.knees[1],
            v.uneven[0],
            v.uneven[1],
            v.turns[0],
            v.turns[1],
            v.frozen
        );
    }
}

#[test]
fn bumpers_reach_and_release_with_either_hand() {
    for grab in GRABS {
        for (index, hand) in [GrabHand::Left, GrabHand::Right].into_iter().enumerate() {
            let frames = reach_with(grab, 2.5, 0., |_| Some(hand));
            let gap = |t| frames.iter().find(|a| a.0 >= t).unwrap().1[index];
            let distances = [0.22, 0.75, 0.9, 1.3, 1.9, 2.45].map(gap);
            println!("{grab:?} {hand:?} {distances:.3?}");
            assert!(distances[0] > 0.15 && distances[5] > 0.2);
            assert!(
                distances[1..5].iter().all(|&d| d < 0.075),
                "{grab:?} {hand:?} {distances:.3?}"
            );
        }
    }
    let frames = reach_with(Grab::Safety, 3., 0., |t| {
        Some(if t < 1.1 {
            GrabHand::Left
        } else {
            GrabHand::Right
        })
    });
    let gap = |t| frames.iter().find(|a| a.0 >= t).unwrap().1;
    assert!(gap(1.)[0] < 0.075 && gap(1.9)[1] < 0.075);
    assert!(
        frames
            .iter()
            .any(|(t, d)| (1.1..1.8).contains(t) && d[0] > 0.15 && d[1] > 0.15)
    );
}
