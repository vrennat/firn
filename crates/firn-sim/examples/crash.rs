//! Run from the workspace root. firn-sim has no dev-dependencies, so link
//! the PNG encoder already built by xtask for the optional capture pass.
//!
//!     cargo build -p xtask
//!     cargo rustc -p firn-sim --example crash -- --cfg crash_png --extern png=$(find target/debug -name 'libpng-*.rlib' | head -1) $(find target/debug/build -name out -type d -print | sed 's/^/-Ldependency=/')
//!     target/debug/examples/crash
//!
//! Plain cargo run -p firn-sim --example crash prints the timing table.
//! Append -- score [speed] for the 240 falls on planes (CSV).
//! To score run-8c3fd.csv on the mountain use xtask's dependencies
//! in a clean target directory (no dev-dependencies in firn-sim):
//!
//!     cargo build -p xtask --target-dir target/log
//!     rustc --edition 2024 -O --cfg crash_run crates/firn-sim/examples/crash.rs -o target/log/score $(find target/log/debug/build -name out -type d | sed 's/^/-Ldependency=/') $(for lib in firn_sim firn_world; do echo --extern $lib=$(find target/log/debug -name "lib$lib-*.rlib" | head -1); done)
//!     target/log/score path/to/run-8c3fd.csv
//!
//! Time is until rest or timeout. Path and height track the centre of mass.
//! Gain is the largest increase from any preceding speed. Turns accumulate
//! chest rotation about all axes. Gap is final ski separation, brake is path
//! after release and excess is how much faster a loose ski went than the body.
#![allow(unexpected_cfgs)]
use firn_sim::{
    crash::{CrashStart, Ragdoll},
    glam::{DQuat, DVec3},
    math::Pose,
    ski::Body,
    snapshot::{SimEvent, Snapshot},
    snow::{SnowPreset, SnowTiles, Spray},
    terrain::Terrain,
    test_hill::Plane,
};
use std::time::Instant;

fn start(q: DQuat, origin: DVec3, velocity: DVec3, spin: DVec3) -> CrashStart {
    let body = |x, y, z, mass, r2| {
        let d = q * DVec3::new(x, y, z);
        Body {
            pose: Pose::new(origin + d, q),
            velocity: velocity + spin.cross(d - q * DVec3::Y),
            spin,
            mass,
            inertia: DVec3::splat(mass * r2),
            centre: DVec3::ZERO,
        }
    };
    CrashStart {
        pelvis: body(0., 0.91, -0.12, 18., 0.024),
        upper: body(0., 1.29, 0.02, 40., 0.09),
        feet: [
            body(0.18, 0., 0., 14.5, 0.08),
            body(-0.18, 0., 0., 14.5, 0.08),
        ],
        attached: [true; 2],
        seed: 726,
    }
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("score") => return sweep(),
        #[cfg(crash_run)]
        Some(path) => return replay(path),
        _ => (),
    }
    let dt = 0.001;
    let mut frames = Vec::new();
    for preset in [
        SnowPreset::FirmGroomed,
        SnowPreset::ColdPowder,
        SnowPreset::Ice,
    ] {
        let mut rag = Ragdoll::from_skier(&start(
            DQuat::from_rotation_z(0.18) * DQuat::from_rotation_x(0.25),
            DVec3::Y * 0.42,
            DVec3::new(1., -1., 19.),
            DVec3::new(5., 0.8, -1.),
        ));
        let ground = Plane::preset(0., preset);
        let mut tiles = SnowTiles::default();
        let mut spray = Spray::default();
        let mut releases = 0;
        println!("\n{preset:?}\n time   run (m)    m/s  head y   hip y  off   moved kg   energy J");
        let mut costs = Vec::new();
        for k in 0..=60000 {
            if k % 100 == 0 && k <= 1100 {
                let mut snap = Snapshot::default();
                rag.write_snapshot(&mut snap);
                frames.push((snap, spray.parcels.clone()));
            }
            if k % 500 == 0 || k < 500 && k % 100 == 0 || rag.finished() {
                let b = rag.bodies();
                println!(
                    "{:5.2} {:9.2} {:6.2} {:7.2} {:7.2} {:4} {:10.3} {:10.1}",
                    rag.time(),
                    b[0].pose.p.z,
                    b[0].velocity.length(),
                    b[3].pose.p.y,
                    b[0].pose.p.y,
                    releases,
                    rag.displaced_mass(),
                    rag.mechanical_energy()
                );
            }
            if rag.finished() {
                break;
            }
            let now = Instant::now();
            rag.step(&ground, &mut tiles, &mut spray, dt, |e| {
                if matches!(e, SimEvent::BindingRelease { .. }) {
                    releases += 1;
                }
            });
            costs.push(now.elapsed().as_secs_f64() * 1e6);
            spray.step(&ground, &mut tiles, DVec3::ZERO, dt);
        }
        let n = costs.len();
        costs.sort_by(f64::total_cmp);
        let mean = costs.iter().sum::<f64>() / n as f64;
        let variance = costs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / n as f64;
        println!(
            "{} ticks, mean {mean:.2} us, SD {:.2}, p50 {:.2}, p95 {:.2}, REST {}",
            n,
            variance.sqrt(),
            costs[n / 2],
            costs[n * 95 / 100],
            rag.at_rest()
        );
    }
    #[cfg(crash_png)]
    for top in [false, true] {
        strip(&frames, top);
    }
}

#[cfg(crash_png)]
fn strip(frames: &[(Snapshot, Vec<firn_sim::snow::Parcel>)], top: bool) {
    use std::{fs, io::BufWriter};
    const W: usize = 2016;
    const H: usize = 600;
    let mut rgb = vec![255u8; W * H * 3];
    for (k, (s, parcels)) in frames.iter().enumerate() {
        let (x0, y0) = ((k % 12 * 168) as i32, (k / 12 * 200) as i32);
        let mut pixel = |x: i32, y: i32, c: [u8; 3]| {
            if (0..167).contains(&x) && (0..199).contains(&y) {
                let j = ((y0 + y) as usize * W + (x0 + x) as usize) * 3;
                rgb[j..j + 3].copy_from_slice(&c);
            }
        };
        let scale = 50.;
        for y in 0..199 {
            for x in 0..167 {
                pixel(
                    x,
                    y,
                    if top || y < 163 {
                        [221, 236, 247]
                    } else {
                        [184, 210, 231]
                    },
                );
            }
        }
        let project = |p: DVec3| {
            (
                (84. + scale * (p.z - s.pelvis.p.z)) as i32,
                if top {
                    (100. - scale * (p.x - s.pelvis.p.x)) as i32
                } else {
                    (163. - scale * p.y) as i32
                },
            )
        };
        for p in parcels {
            let (x, y) = project(p.position);
            pixel(x, y, [255; 3]);
            if p.mass > 0.002 {
                pixel(x + 1, y, [255; 3]);
                pixel(x, y + 1, [255; 3]);
            }
        }
        let mut line = |a: DVec3, b: DVec3, r: i32, c: [u8; 3]| {
            let (x, y) = project(a);
            let (u, v) = project(b);
            let steps = (u - x).abs().max((v - y).abs()).max(1);
            for i in 0..=steps {
                for l in -r..=r {
                    for m in -r..=r {
                        if l * l + m * m <= r * r {
                            pixel(x + (u - x) * i / steps + l, y + (v - y) * i / steps + m, c);
                        }
                    }
                }
            }
        };
        let body = s.ragdoll;
        for side in [1, 0] {
            let ski = s.skis[side].pose;
            let leg = 10 + side * 2;
            let tone = if side == 0 {
                [25, 54, 88]
            } else {
                [85, 123, 156]
            };
            line(
                ski.point(-DVec3::Z * 0.88),
                ski.point(DVec3::Z * 0.88),
                1,
                if s.skis[side].attached {
                    [0, 131, 141]
                } else {
                    [127, 68, 163]
                },
            );
            let knee = body[leg].point(-DVec3::Y * 0.215);
            line(body[0].p, knee, 5, tone);
            line(knee, s.boots[side].p, 4, tone);
            line(
                s.boots[side].p,
                s.boots[side].point(DVec3::Z * 0.13),
                4,
                [19, 37, 57],
            );
        }
        line(body[0].p, body[1].p, 7, [229, 85, 31]);
        line(body[1].p, body[2].p, 9, [242, 109, 30]);
        line(body[14].p, body[14].p, 6, [55, 65, 86]);
        line(body[3].p, body[3].p, 7, [30, 44, 68]);
        line(
            body[3].point(DVec3::Z * 0.08),
            body[3].point(DVec3::Z * 0.12),
            3,
            [250, 179, 42],
        );
        for arm in [7, 4] {
            let c = if arm == 4 {
                [199, 49, 24]
            } else {
                [251, 147, 64]
            };
            let elbow = body[arm].point(-DVec3::Y * 0.155);
            line(body[arm].point(DVec3::Y * 0.155), elbow, 4, c);
            line(elbow, body[arm + 2].p, 3, c);
            line(body[arm + 2].p, body[arm + 2].p, 3, [34, 43, 62]);
        }
    }
    fs::create_dir_all("evidence/10").unwrap();
    let name = if top { "top" } else { "side" };
    let file = fs::File::create(format!("evidence/10/{name}.png")).unwrap();
    let mut encoder = png::Encoder::new(BufWriter::new(file), W as u32, H as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&rgb)
        .unwrap();
}

// Use the same 25 ms window as the run log analysis. Measure motion on
// screen (including position corrections), not just solver velocities.
fn parts(s: &Snapshot) -> [DVec3; 19] {
    std::array::from_fn(|i| {
        let p = if i < 15 {
            s.ragdoll[i].p
        } else {
            let end = if i % 2 == 0 { -0.88 } else { 0.88 };
            s.skis[(i - 15) / 2].pose.point(DVec3::Z * end)
        };
        p - s.com
    })
}

fn heading() {
    println!(
        "case,slope,snow,entry_mps,rest,time_s,path_m,height_m,part_mps,hand_mps,ski_end_mps,turns,gap_l_m,gap_r_m,brake_m,gain_mps,boot_gap_m,spray_kg,spray_mps,rise_m,excess_mps"
    );
}

fn score(
    name: &str,
    ground: &dyn Terrain,
    mut rag: Ragdoll,
    mut tiles: SnowTiles,
    mut spray: Spray,
    wind: DVec3,
) {
    let mut s = Snapshot::default();
    rag.write_snapshot(&mut s);
    let surface = ground.surface(s.com.x, s.com.z);
    let slope = surface.normal().y.acos().to_degrees();
    let snow = ground.appearance(s.com.x, s.com.z).dominant();
    let entry = s.velocity.length();
    let mut lowest = entry;
    let mut gain = 0_f64;
    let mut path = 0.;
    let mut height = s.com.y - surface.height;
    let mut turns = 0.;
    let mut peak = [0_f64; 3];
    let mut history = [parts(&s); 25];
    let mut brake = [0.; 2];
    let mut tick = 0;
    let mut split = 0_f64;
    let mut spray_peak = 0_f64;
    let mut spray_mass = 0.;
    let mut excess = 0_f64;
    let initial = height;
    while !rag.finished() {
        let prev = s.com;
        let chest = s.upper.q;
        let skis = s.skis;
        rag.step(ground, &mut tiles, &mut spray, 0.001, |_| {});
        for p in spray.drain_new() {
            spray_mass += p.parcel.mass;
            spray_peak = spray_peak.max(p.parcel.velocity.length());
        }
        spray.step(ground, &mut tiles, wind, 0.001);
        rag.write_snapshot(&mut s);
        for i in 0..2 {
            if s.skis[i].attached {
                split = split.max(
                    s.skis[i]
                        .pose
                        .point(DVec3::new(0., 0.14, -0.03))
                        .distance(s.boots[i].p),
                );
            }
            if !skis[i].attached {
                brake[i] += skis[i].pose.p.distance(s.skis[i].pose.p);
                excess = excess.max(rag.bodies()[15 + i].velocity.length() - s.velocity.length());
            }
        }
        path += prev.distance(s.com);
        height = height.max(s.com.y - ground.height(s.com.x, s.com.z));
        turns += chest.angle_between(s.upper.q).abs() / std::f64::consts::TAU;
        let speed = s.velocity.length();
        lowest = lowest.min(speed);
        gain = gain.max(speed - lowest);
        let now = parts(&s);
        let old = std::mem::replace(&mut history[tick % 25], now);
        tick += 1;
        if tick >= 25 {
            for i in 0..19 {
                let speed = now[i].distance(old[i]) / 0.025;
                if i < 15 {
                    peak[0] = peak[0].max(speed);
                }
                if i == 6 || i == 9 {
                    peak[1] = peak[1].max(speed);
                }
                // A stopped ski receding from a moving camera isn't a fling.
                if i >= 15 && (skis[(i - 15) / 2].attached || brake[(i - 15) / 2] < 1.) {
                    peak[2] = peak[2].max(speed);
                }
            }
        }
    }
    let rise = height - initial;
    let gap = s.skis.map(|k| k.pose.p.distance(s.com));
    println!(
        "{name},{slope:.1},{snow:?},{entry:.2},{},{:.3},{path:.2},{height:.3},{:.2},{:.2},{:.2},{turns:.3},{:.2},{:.2},{:.2},{gain:.3},{split:.3},{spray_mass:.2},{spray_peak:.1},{rise:.3},{excess:.2}",
        rag.at_rest(),
        rag.time(),
        peak[0],
        peak[1],
        peak[2],
        gap[0],
        gap[1],
        brake[0].max(brake[1])
    );
}

fn sweep() {
    heading();
    for speed in [5., 15., 20., 25., 28.] {
        if std::env::args()
            .nth(2)
            .is_some_and(|v| v.parse::<f64>().unwrap() != speed)
        {
            continue;
        }
        for slope in [10., 20., 30., 40.] {
            for preset in [
                SnowPreset::ColdPowder,
                SnowPreset::FirmGroomed,
                SnowPreset::Ice,
            ] {
                let ground = Plane::preset(slope, preset);
                let hill = DQuat::from_rotation_x(ground.slope);
                for (name, axis) in [
                    ("left", -DVec3::Z),
                    ("right", DVec3::Z),
                    ("front", DVec3::X),
                    ("back", -DVec3::X),
                ] {
                    let q = hill * DQuat::from_axis_angle(axis, 0.85);
                    let mut input = start(
                        q,
                        hill * DVec3::Y * 0.03,
                        hill * DVec3::Z * speed,
                        hill * axis * 2.,
                    );
                    // Feet stay on the slope as the body tips about them.
                    for (i, x) in [0.18, -0.18].into_iter().enumerate() {
                        input.feet[i].pose = Pose::new(hill * DVec3::new(x, 0., 0.), hill);
                    }
                    score(
                        name,
                        &ground,
                        Ragdoll::from_skier(&input),
                        SnowTiles::default(),
                        Spray::default(),
                        DVec3::ZERO,
                    );
                }
            }
        }
    }
}

// This branch skis a different line from the recorded inputs. Fit each first
// down frame instead. The log has bone positions but no segment spins or
// tracks, so use the last measured yaw rate and fresh snow.
#[cfg(crash_run)]
fn replay(path: &str) {
    use firn_sim::{math::look_rotation, weather::presets};
    let text = std::fs::read_to_string(path).unwrap();
    let mut lines = text.lines().filter(|l| !l.starts_with('#'));
    let columns: Vec<_> = lines.next().unwrap().split(',').collect();
    let index = |key: &str| columns.iter().position(|c| *c == key).unwrap();
    let mut world = firn_world::World::generate(firn_world::DEFAULT_SEED).unwrap();
    let weather = &presets()[2];
    world.apply_conditions(weather, &Default::default());
    heading();
    let mut down = false;
    for line in lines {
        let row: Vec<_> = line.split(',').collect();
        let was_down = down;
        down = row[index("mode")] == "down";
        if !down || was_down {
            continue;
        }
        let num = |i: usize| row[i].parse::<f64>().unwrap();
        let vector = |key: &str| {
            let i = index(key);
            DVec3::new(num(i), num(i + 1), num(i + 2))
        };
        let com = vector("x");
        let velocity = vector("vx");
        let spin = world.surface(com.x, com.z).normal() * num(index("turn_rate")).to_radians();
        let pelvis = vector("pelvis_x");
        let neck = vector("neck_x");
        let trunk = |left: DVec3, up: DVec3| look_rotation(left.cross(up), up);
        let q = trunk(vector("hip_l_x") - vector("hip_r_x"), neck - pelvis);
        let mut input = start(q, com, velocity, spin);
        input.pelvis.pose = Pose::new(com + pelvis, q);
        input.upper.pose = Pose::new(
            com + vector("chest_x"),
            trunk(
                vector("shoulder_l_x") - vector("shoulder_r_x"),
                neck - vector("chest_x"),
            ),
        );
        for (i, side) in ["l", "r"].into_iter().enumerate() {
            let bone = |name: &str| vector(&format!("{name}_{side}_x"));
            let mid = bone("ski_mid");
            let forward = bone("ski_tip") - bone("ski_tail");
            let up = bone("ankle") - mid;
            input.feet[i].pose = Pose::new(com + mid, look_rotation(forward, up));
        }
        // The source rig and the drawn rig carry different mass distributions.
        let [left, right] = &mut input.feet;
        let bodies = [&mut input.pelvis, &mut input.upper, left, right];
        let offset = bodies
            .iter()
            .map(|b| (b.pose.p - com) * b.mass)
            .sum::<DVec3>()
            / bodies.iter().map(|b| b.mass).sum::<f64>();
        for b in bodies {
            b.pose.p -= offset;
            b.velocity = velocity + spin.cross(b.pose.p - com);
        }
        score(
            &format!("run-{}", row[index("time")]),
            &world,
            Ragdoll::from_skier(&input),
            SnowTiles::default(),
            Spray::default(),
            DVec3::new(8.34, 0., -7.28),
        );
    }
}
