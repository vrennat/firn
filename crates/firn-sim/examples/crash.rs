//! Run from the workspace root. firn-sim has no dev-dependencies, so link
//! the PNG encoder already built by xtask for the optional capture pass.
//!
//!     cargo build -p xtask
//!     cargo rustc -p firn-sim --example crash -- --cfg crash_png --extern png=$(find target/debug -name 'libpng-*.rlib' | head -1) $(find target/debug/build -name out -type d -print | sed 's/^/-Ldependency=/')
//!     target/debug/examples/crash
//!
//! Plain cargo run -p firn-sim --example crash prints the table.
#![allow(unexpected_cfgs)]
use firn_sim::{
    crash::{CrashStart, Ragdoll},
    glam::{DQuat, DVec3},
    math::Pose,
    ski::Body,
    snapshot::{SimEvent, Snapshot},
    snow::{SnowPreset, SnowTiles, Spray},
    test_hill::Plane,
};
use std::time::Instant;

fn start() -> CrashStart {
    let q = DQuat::from_rotation_z(0.18) * DQuat::from_rotation_x(0.25);
    let origin = DVec3::new(0., 0.42, 0.);
    let spin = DVec3::new(5., 0.8, -1.);
    let body = |x, y, z, mass, r2| {
        let d = q * DVec3::new(x, y, z);
        Body {
            pose: Pose::new(origin + d, q),
            velocity: DVec3::new(1., -1., 19.) + spin.cross(d - q * DVec3::Y),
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
    let dt = 0.001;
    let mut frames = Vec::new();
    for preset in [
        SnowPreset::FirmGroomed,
        SnowPreset::ColdPowder,
        SnowPreset::Ice,
    ] {
        let mut rag = Ragdoll::from_skier(&start());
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
