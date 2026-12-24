//! How the drawn skier moves from the lip to the snow.

use super::look::Body;
use super::pose_tests::on_snow;
use super::{AnimView, Animator, Bone, CharacterTuning, SKI_BONES, animate::hinge_bend_angle};
use crate::{mesh::SkinPose, runlog::Run};
use firn_sim::{
    sim::TICK,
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

/// The left trigger in the air: a hand on the boot for as long as it is held.
#[test]
fn a_grab_holds_the_boot_and_lets_go_in_time() {
    let hold = CharacterTuning::default().flight.hold;
    let closest = |secs: f64, stick: f64| {
        let mut held = [vec![], vec![]];
        let height = 4.905 * secs * secs;
        let pulled = |_: f64, s: &mut Snapshot| {
            s.control.draw = 1.;
            s.control.stick = stick;
        };
        drop_from(Body::default(), height, 15., pulled, |s, anim, pose| {
            if s.mode != SkierMode::Airborne {
                return;
            }
            let skel = anim.skeleton();
            for (side, [hand, boot]) in [[Bone::HandL, Bone::BootL], [Bone::HandR, Bone::BootR]]
                .into_iter()
                .enumerate()
            {
                let out = [1., -1.][side] * hold[0];
                let spot = skel.world_bone_position(boot, pose.origin, &pose.bones)
                    + skel.world_bone_rotation(boot, &pose.bones)
                        * DVec3::new(out, hold[1], hold[2]);
                let hand = skel.world_bone_position(hand, pose.origin, &pose.bones);
                held[side].push((hand - spot).length());
            }
        });
        held
    };
    // The hand on the side of the stick comes down.
    for (stick, side) in [(1., 1), (-1., 0)] {
        let held = closest(2.5, stick);
        let middle = held[side][held[side].len() / 2];
        println!("hand to boot in the middle {middle:.3} m");
        assert!(middle < 0.05, "misses the boot by {middle:.2} m");
        assert!(held[1 - side][held[side].len() / 2] > 0.35, "only one hand");
        assert!(
            *held[side].last().unwrap() > 0.25,
            "still holds it at the snow"
        );
    }
    let hop = closest(0.5, 1.);
    assert!(hop[0].iter().all(|d| *d > 0.3), "no time for that on a hop");
}

/// The legs hang free in the air. On the snow and at the touchdown they are where
/// the simulation has them, or the skis would jump.
#[test]
fn boots_are_back_in_place_for_the_snow() {
    for secs in [0.4, 0.9, 2., 4.] {
        let (mut most, mut landing) = (0_f64, None);
        let held = |_: f64, s: &mut Snapshot| {
            s.control.stick = 1.;
            s.control.draw = 1.;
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
        println!("{secs} s: {most:.3} m off at most, {landing:.3} at the snow");
        assert!(landing < 0.035, "{secs} s: {landing:.3} m at the snow");
        assert!(secs < 1. || most > 0.2, "the legs hardly move: {most:.3}");
    }
}

/// Everything a player can ask of a skier in the air: stick and triggers.
pub(super) const ASKED: [[f64; 2]; 8] = [
    [0., 0.],
    [1., 0.],
    [-1., 0.],
    [0., 1.],
    [1., 1.],
    [-1., 1.],
    [1., -1.],
    [-1., -1.],
];

/// Poses of flights with all of it.
pub(super) fn poses(body: Body) -> Vec<SkinPose> {
    let mut poses = vec![];
    for (n, [stick, draw]) in ASKED.into_iter().enumerate() {
        let secs = [1.1, 2.6][n % 2];
        let mut frame = n;
        let asked = |_: f64, s: &mut Snapshot| {
            s.tick += 700 * n as u64;
            s.control.stick = stick;
            s.control.draw = draw;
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
    for (n, [stick, draw]) in ASKED.into_iter().enumerate() {
        for secs in [0.6, 1.2, 2.2, 3.5] {
            let asked = |_: f64, s: &mut Snapshot| {
                s.tick += 900 * n as u64;
                s.control.stick = stick;
                s.control.draw = draw;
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
                            format!("{name}, stick {stick}, trigger {draw}, {t:.2} of {secs} s"),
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
                        note(1, gap, format!("{hand:?} and {a:?}"));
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
        assert!(gap > 0., "{gap:.3} m between {place}");
    }
}

/// A ski boot lets the shin lean forward a little and hardly to the side.
#[test]
fn ankles_stay_in_their_boots() {
    let mut most = [
        (0_f64, String::new()),
        (0., String::new()),
        (0., String::new()),
    ];
    for (n, [stick, draw]) in ASKED.into_iter().enumerate() {
        for secs in [0.6, 1.2, 2.2, 3.5] {
            let asked = |_: f64, s: &mut Snapshot| {
                s.tick += 900 * n as u64;
                s.control.stick = stick;
                s.control.draw = draw;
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
                                format!(
                                    "{shank:?}, stick {stick}, trigger {draw}, {t:.2} of {secs} s"
                                ),
                            );
                        }
                    }
                }
            });
        }
    }
    // A hard landing on the snow bends them as far as 50 degrees.
    for ((what, limit), (a, place)) in [("forward", 52.), ("side", 22.), ("twist", 24.)]
        .iter()
        .zip(&most)
    {
        println!("ankle {what} {a:.0} degrees at {place}");
        assert!(a.abs() < *limit, "ankle {what} {a:.0} degrees at {place}");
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
#[ignore = "reads a log"]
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
