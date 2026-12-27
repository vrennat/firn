//! Where every limb is in logged runs, simulated and drawn, without a picture:
//! `RUNS=a.csv,b.csv firn --capture limbs --out DIR` skis them again and writes
//! `DIR/<run>.csv`, one row per frame, to measure how quiet a leg or a pole is.
//!
//! Places are in metres from the middle of the skier along the axes of the world, turns
//! are quaternions (x, y, z, w). `sim_` is what the simulation says, the rest what is drawn.
//!
//! | Variable | Meaning |
//! | --- | --- |
//! | `HZ` | Frames a second. 125 if left out |
//! | `FROM`, `TO` | Seconds of the run to write down |
//! | `NOW` | Set: with the gains of this build in place of those of the day |
use crate::{
    character::{AnimView, Animator, Bone},
    runlog::Run,
};
use firn_sim::{math::Pose, sim::TICK};
use glam::{DQuat, DVec3};
use std::{fmt::Write, path::Path};

const BONES: [(&str, Bone); 17] = [
    ("pelvis", Bone::Pelvis),
    ("chest", Bone::Spine3),
    ("hip_l", Bone::ThighL),
    ("hip_r", Bone::ThighR),
    ("knee_l", Bone::ShankL),
    ("knee_r", Bone::ShankR),
    ("boot_l", Bone::BootL),
    ("boot_r", Bone::BootR),
    ("shoulder_l", Bone::UpperArmL),
    ("shoulder_r", Bone::UpperArmR),
    ("elbow_l", Bone::ForearmL),
    ("elbow_r", Bone::ForearmR),
    ("hand_l", Bone::HandL),
    ("hand_r", Bone::HandR),
    ("pole_l", Bone::PoleL),
    ("pole_r", Bone::PoleR),
    ("head", Bone::Head),
];
const BODIES: [&str; 6] = [
    "sim_pelvis",
    "sim_upper",
    "sim_boot_l",
    "sim_boot_r",
    "sim_ski_l",
    "sim_ski_r",
];
const NUMBERS: &str = "time,mode,trick,stick,draw,side,edge_target,ext_l,ext_r,tuck,effort,\
    vx,vy,vz,edge_l,edge_r,load_l,load_r,force_l,force_r,sink_l,sink_r,hard_l,hard_r,\
    snow_l,snow_r,air";

pub(super) fn run(out: &Path) -> Result<(), String> {
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let set = |name: &str| std::env::var(name).ok();
    let number = |name: &str, usual: f64| {
        set(name).map_or(Ok(usual), |v| v.parse().map_err(|_| format!("{name}: {v}")))
    };
    let (hz, from, to) = (
        number("HZ", 125.)?,
        number("FROM", 0.)?,
        number("TO", f64::MAX)?,
    );
    let ticks = ((1. / hz / TICK).round() as usize).max(1);
    for file in set("RUNS").ok_or("set RUNS")?.split(',') {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
        let run = Run::parse(&text)?;
        let mut ride = run.ride(&super::gains(&run))?;
        let tape = run.tape();
        let mut animator = Animator::new(&Default::default());
        let mut table = String::from(NUMBERS);
        for name in BODIES.into_iter().chain(BONES.map(|(name, _)| name)) {
            for part in ["x", "y", "z", "qx", "qy", "qz", "qw"] {
                let _ = write!(table, ",{name}_{part}");
            }
        }
        table.push('\n');
        let mut tick = 0;
        while tick < tape.inputs.len() && (tick as f64) * TICK <= to {
            let mut events = Vec::new();
            let end = (tick + ticks).min(tape.inputs.len());
            for tick in tick..end {
                tape.step(&mut ride, tick);
                events.extend(ride.snapshot().events.iter().cloned());
            }
            let dt = TICK * (end - tick) as f64;
            tick = end;
            let mut s = ride.snapshot().clone();
            s.events = events;
            let view = AnimView {
                look_ahead: None,
                ground: &|x, z| ride.hill.height(x, z),
                dt,
            };
            let pose = animator.update(&s, &view);
            if (tick as f64) * TICK < from {
                continue;
            }
            let [l, r] = &s.skis;
            let c = &s.control;
            let gap = |p: DVec3| p.y - ride.hill.height(p.x, p.z);
            let _ = write!(table, "{:.3},{},{}", s.time, s.mode as u8, s.trick.on as u8);
            for v in [
                c.stick,
                c.draw,
                c.side,
                c.edge_target,
                c.leg_extension[0],
                c.leg_extension[1],
                c.tuck,
                c.effort,
                s.velocity.x,
                s.velocity.y,
                s.velocity.z,
                l.edge_angle,
                r.edge_angle,
                l.load,
                r.load,
                l.side_force,
                r.side_force,
                l.sinkage,
                r.sinkage,
                l.hardness,
                r.hardness,
                gap(l.pose.p),
                gap(r.pose.p),
                f64::from(s.mode == firn_sim::snapshot::SkierMode::Airborne),
            ] {
                let _ = write!(table, ",{v:.4}");
            }
            let mut put = |p: DVec3, q: DQuat| {
                let p = p - s.com;
                for v in [p.x, p.y, p.z, q.x, q.y, q.z, q.w] {
                    let _ = write!(table, ",{v:.5}");
                }
            };
            for Pose { p, q } in [s.pelvis, s.upper, s.boots[0], s.boots[1], l.pose, r.pose] {
                put(p, q);
            }
            let mut at = [DVec3::ZERO; Bone::ALL.len()];
            for (bone, [_, end]) in animator.parts(&pose).take(Bone::ALL.len()) {
                at[bone.idx()] = end;
            }
            for (_, bone) in BONES {
                let q = animator.skeleton().world_bone_rotation(bone, &pose.bones);
                put(at[bone.idx()], q);
            }
            table.push('\n');
        }
        let name = Path::new(file).file_stem().unwrap_or_default();
        let name = format!("{}.csv", name.to_string_lossy());
        std::fs::write(out.join(name), table).map_err(|e| e.to_string())?;
    }
    Ok(())
}
