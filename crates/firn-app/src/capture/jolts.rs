//! Where the drawn skier jerks in logged runs, without a picture:
//! `RUNS=a.csv,b.csv firn --capture jolts --out DIR` skis them again at 62.5 frames
//! a second and writes `DIR/<run>.csv`, one row per frame.
//!
//! A jolt is how far a joint leaves the path it was on from one frame to the next,
//! seen from the hips, cm. A smooth turn has next to none, however fast it is. The
//! same number for the simulated body tells whether the animation made the jolt or
//! only drew it.
//!
//! | Variable | Meaning |
//! | --- | --- |
//! | `LEAST` | Jolts from this on are printed, cm. 8 if left out |
//! | `FROM`, `TO` | Seconds of the run to look at |
//! | `SUPPORT` | Also write world positions and signed heights over terrain in metres, and per-frame crash limit errors in degrees, elbow bends, trunk orientation, impacts and roll rate |
//! | `NOW` | Set: with the gains of this build in place of those of the day |
use crate::{
    character::{AnimView, Animator, Bone},
    runlog::Run,
};
use firn_sim::{
    sim::TICK,
    snapshot::{SimEvent, SkierMode, Snapshot},
};
use glam::{DQuat, DVec3};
use std::{fmt::Write, path::Path};

/// Ticks per sample. At 1 kHz this is 62.5 pictures a second.
const TICKS: usize = 16;
/// Joints that are looked at.
const JOINTS: [(&str, Bone); 14] = [
    ("chest", Bone::Spine3),
    ("head", Bone::Head),
    ("shoulder_l", Bone::UpperArmL),
    ("shoulder_r", Bone::UpperArmR),
    ("elbow_l", Bone::ForearmL),
    ("elbow_r", Bone::ForearmR),
    ("hand_l", Bone::HandL),
    ("hand_r", Bone::HandR),
    ("knee_l", Bone::ShankL),
    ("knee_r", Bone::ShankR),
    ("ankle_l", Bone::BootL),
    ("ankle_r", Bone::BootR),
    ("ski_l", Bone::SkiL6),
    ("ski_r", Bone::SkiR6),
];
/// What of the simulated body each joint of [`JOINTS`] hangs on: see [`simulated`].
const FROM: [usize; 14] = [0, 0, 0, 1, 0, 1, 0, 1, 2, 3, 2, 3, 4, 5];

/// Shoulders, boots and tips of the skis of the simulated body, seen from its hips.
fn simulated(s: &Snapshot) -> [DVec3; 6] {
    let chest = |out: f64| s.upper.p + s.upper.q * DVec3::new(out, 0.2, 0.);
    let tip = |i: usize| {
        let ski = &s.skis[i];
        let end = ski.nodes[ski.nodes.len() - 1];
        ski.pose.p + ski.pose.q * DVec3::new(0., end.height, end.s)
    };
    [
        chest(0.2),
        chest(-0.2),
        s.boots[0].p,
        s.boots[1].p,
        tip(0),
        tip(1),
    ]
    .map(|p| p - s.pelvis.p)
}

/// How the chest is bent over the hips, rad: forward, to the right, and turned left
/// about its own long axis.
fn bent(pelvis: DQuat, upper: DQuat) -> [f64; 3] {
    let q = pelvis.conjugate() * upper;
    let up = q * DVec3::Y;
    let lean = DQuat::from_rotation_arc(DVec3::Y, up);
    let front = lean.conjugate() * (q * DVec3::Z);
    let level = up.x.hypot(up.z);
    let tilt = level.atan2(up.y) / level.max(1e-9);
    [up.z * tilt, -up.x * tilt, front.x.atan2(front.z)]
}

/// How far each point left the path it was on, m.
fn jolts<const N: usize>(track: &[[DVec3; N]; 3]) -> [f64; N] {
    let [a, b, c] = track;
    std::array::from_fn(|i| (c[i] - b[i] * 2. + a[i]).length())
}

pub(super) fn run(out: &Path) -> Result<(), String> {
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let set = |name: &str| std::env::var(name).ok();
    let number = |name: &str, usual: f64| {
        set(name).map_or(Ok(usual), |v| v.parse().map_err(|_| format!("{name}: {v}")))
    };
    let (least, from, to) = (
        number("LEAST", 8.)?,
        number("FROM", 0.)?,
        number("TO", f64::MAX)?,
    );
    for file in set("RUNS").ok_or("set RUNS")?.split(',') {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
        let run = Run::parse(&text)?;
        let mut ride = run.ride(&super::gains(&run))?;
        let tape = run.tape();
        let mut animator = Animator::new(&Default::default());
        let mut table =
            String::from("time,mode,trick,over,right,turn,sim_upper,sim_boots,sim_tips");
        for (name, _) in JOINTS {
            let _ = write!(table, ",{name}");
        }
        table.push('\n');
        let mut drawn: Vec<[DVec3; JOINTS.len()]> = Vec::new();
        let mut body: Vec<[DVec3; 6]> = Vec::new();
        let mut support = set("SUPPORT").map(|_| {
            let mut csv = String::from(
                "frame,time,mode,rise,speed,attached_l,attached_r,edge,excess,inside,buried",
            );
            for point in [
                "hip", "head", "glove_l", "glove_r", "pole_l", "pole_r", "base_l", "base_r",
                "tip_l", "tip_r", "palm_l", "palm_r", "sim_hip", "sole_l", "sole_r",
            ] {
                for axis in ["x", "y", "z", "gap"] {
                    let _ = write!(csv, ",{point}_{axis}");
                }
            }
            csv.push_str(",elbow_l,elbow_r,chest_x,chest_y,chest_z,chest_w,impacts,roll_rad_s\n");
            csv
        });
        let mut counts = [[0_u32; 2]; 3];
        let name = Path::new(file).file_stem().unwrap_or_default();
        let name = name.to_string_lossy();
        println!("{name}");
        let mut tick = 0;
        while tick < tape.inputs.len() && (tick as f64) * TICK <= to {
            let mut events = Vec::new();
            let end = (tick + TICKS).min(tape.inputs.len());
            for tick in tick..end {
                tape.step(&mut ride, tick);
                events.extend(ride.snapshot().events.iter().cloned());
            }
            let dt = TICK * (end - tick) as f64;
            tick = end;
            let mut s = ride.snapshot().clone();
            s.events = events;
            let pose = animator.update(
                &s,
                &AnimView {
                    look_ahead: None,
                    ground: &|x, z| ride.hill.height(x, z),
                    dt,
                },
            );
            let mut at = [DVec3::ZERO; Bone::ALL.len()];
            for (bone, [_, end]) in animator.parts(&pose).take(Bone::ALL.len()) {
                at[bone.idx()] = end;
            }
            let hips = at[Bone::Pelvis.idx()];
            drawn.push(JOINTS.map(|(_, bone)| at[bone.idx()] - hips));
            body.push(simulated(&s));
            if s.time < from || drawn.len() < 3 {
                continue;
            }
            if let Some(csv) = &mut support {
                let mut seen = firn_sim::crash::trial::Seen::default();
                if s.mode == SkierMode::Crashed {
                    seen.note(&s, &*ride.hill, &ride.sim().ok_or("no simulation")?.tiles);
                }
                let _ = write!(
                    csv,
                    "{},{:.3},{:?},{:.4},{:.3},{},{},{:.3},{:.2},{:.4},{:.4}",
                    tick.div_ceil(TICKS),
                    s.time,
                    s.mode,
                    s.rise,
                    s.velocity.length(),
                    u8::from(s.skis[0].attached),
                    u8::from(s.skis[1].attached),
                    s.control.edge_target,
                    seen.bent,
                    seen.inside,
                    seen.buried
                );
                let skel = animator.skeleton();
                let tip = |b: Bone| {
                    at[b.idx()]
                        - skel.world_bone_rotation(b, &pose.bones) * DVec3::Y * skel.pole_len
                };
                let point = |b: Bone| at[b.idx()];
                let sole = |b| {
                    point(b) - skel.world_bone_rotation(b, &pose.bones) * firn_sim::skier::ANKLE
                };
                for p in [
                    hips,
                    point(Bone::Head),
                    point(Bone::PoleL),
                    point(Bone::PoleR),
                    tip(Bone::PoleL),
                    tip(Bone::PoleR),
                    point(Bone::SkiL3),
                    point(Bone::SkiR3),
                    point(Bone::SkiL6),
                    point(Bone::SkiR6),
                    s.ragdoll[6].p,
                    s.ragdoll[9].p,
                    s.pelvis.p,
                    sole(Bone::BootL),
                    sole(Bone::BootR),
                ] {
                    let gap = p.y - ride.hill.height(p.x, p.z);
                    let _ = write!(csv, ",{:.6},{:.6},{:.6},{gap:.5}", p.x, p.y, p.z);
                }
                let bend = |arm, fore, hand| {
                    (point(fore) - point(arm))
                        .angle_between(point(hand) - point(fore))
                        .to_degrees()
                };
                let left = bend(Bone::UpperArmL, Bone::ForearmL, Bone::HandL);
                let right = bend(Bone::UpperArmR, Bone::ForearmR, Bone::HandR);
                let [x, y, z, w] = skel
                    .world_bone_rotation(Bone::Spine3, &pose.bones)
                    .to_array();
                let hits = s
                    .events
                    .iter()
                    .filter(|e| {
                        matches!(
                            e,
                            SimEvent::BodyImpact { .. } | SimEvent::ObstacleHit { .. }
                        )
                    })
                    .count();
                let spin = ride
                    .sim()
                    .and_then(|sim| sim.fall())
                    .map_or(0., |rag| rag.roll_rate());
                let _ = writeln!(
                    csv,
                    ",{left:.3},{right:.3},{x:.6},{y:.6},{z:.6},{w:.6},{hits},{spin:.5}"
                );
            }
            let last = drawn.len() - 3;
            let cm = |v: f64| v * 100.;
            let seen = jolts(&[drawn[last], drawn[last + 1], drawn[last + 2]]).map(cm);
            let real = jolts(&[body[last], body[last + 1], body[last + 2]]).map(cm);
            let sim = [0, 2, 4].map(|i| real[i].max(real[i + 1]));
            let [over, right, turn] = bent(s.pelvis.q, s.upper.q).map(|v| v.to_degrees().round());
            let _ = write!(
                table,
                "{:.3},{:?},{},{over},{right},{turn},{:.1},{:.1},{:.1}",
                s.time,
                s.mode,
                u8::from(s.trick.on),
                sim[0],
                sim[1],
                sim[2]
            );
            for v in seen {
                let _ = write!(table, ",{v:.1}");
            }
            table.push('\n');
            // What the animation adds counts first.
            let (joint, most) = (seen.iter().enumerate())
                .max_by(|(i, a), (j, b)| (*a - real[FROM[*i]]).total_cmp(&(*b - real[FROM[*j]])))
                .map(|(i, v)| (i, *v))
                .unwrap_or_default();
            if most < least {
                continue;
            }
            let of = real[FROM[joint]];
            let ours = of < 0.5 * most;
            let mode = match s.mode {
                SkierMode::Skiing => 0,
                SkierMode::Airborne => 1,
                _ => 2,
            };
            counts[mode][usize::from(ours)] += 1;
            println!(
                "  {:7.2} s {:9} {:10} {most:5.1} cm, simulated {of:5.1}, chest over {over:3}, right {right:3}, turned {turn:4}{}",
                s.time,
                format!("{:?}", s.mode),
                JOINTS[joint].0,
                if s.trick.on { ", trick" } else { "" }
            );
        }
        let [snow, air, down] = counts.map(|[drew, made]| format!("{made} + {drew}"));
        println!(
            "  frames from {least} cm on, made by the animation + in the simulation: on snow {snow}, in the air {air}, down {down}"
        );
        if let Some(csv) = support {
            std::fs::write(out.join(format!("{name}-support.csv")), csv)
                .map_err(|e| e.to_string())?;
        }
        std::fs::write(out.join(format!("{name}.csv")), table).map_err(|e| e.to_string())?;
    }
    Ok(())
}
