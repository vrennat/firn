//! The mountain from above, for placing things: `cargo run --release -p
//! firn-world --example chart > chart.ppm`. One pixel is 2 m. Lines have a tick
//! every 100 m and a larger one every 500 m, contours are 100 m apart. Trees are
//! green, rocks grey, scenery red. `PLACE` picks another mountain, `CROP=x,z,size` (m) shows a part, and
//! `TABLE=1` prints where each line runs instead.

mod place;

use firn_sim::{
    snow::SnowTuning,
    terrain::{ObstacleKind, Terrain},
    weather::presets,
};
use firn_world::World;
use std::io::Write;

fn main() {
    let mountain = place::place();
    let mut world = World::build(mountain).expect("mountain");
    world.apply_conditions(&presets()[0], &SnowTuning::default());
    let lines = world.drop_points().len();
    if std::env::var_os("TABLE").is_some() {
        for i in 0..lines {
            println!("{} {}", i + 1, world.drop_points()[i].name);
            for (at, (x, z)) in mountain.route(i).enumerate().step_by(100) {
                let s = world.surface(x, z);
                let slope = s.dhdx.hypot(s.dhdz).atan().to_degrees();
                println!(
                    "  {at:5} x {x:6.0} z {z:6.0} y {:6.0} slope {slope:3.0}",
                    s.height
                );
            }
        }
        return;
    }
    let crop = std::env::var("CROP").unwrap_or(format!("0,0,{}", world.size()));
    let crop: Vec<f64> = crop
        .split(',')
        .map(|v| v.parse().expect("number"))
        .collect();
    let (left, top, size) = (crop[0], crop[1], crop[2]);
    const W: usize = 1600;
    let scale = size / W as f64;
    let mut px = vec![[0u8; 3]; W * W];
    for j in 0..W {
        for i in 0..W {
            let (x, z) = (left + i as f64 * scale, top + j as f64 * scale);
            let s = world.surface(
                x.clamp(3., world.size() - 3.),
                z.clamp(3., world.size() - 3.),
            );
            let light = (0.72 + 0.6 * s.dhdx - 0.35 * s.dhdz).clamp(0.12_f64, 1.);
            let near = (s.height / 100.).round() * 100. - s.height;
            let grade = s.dhdx.hypot(s.dhdz).max(0.05);
            let line = if near.abs() < grade * scale * 0.6 {
                0.7
            } else {
                1.
            };
            let v = (light * line * 255.) as u8;
            px[j * W + i] = [(f64::from(v) * 0.94) as u8, (f64::from(v) * 0.97) as u8, v];
        }
    }
    let mut dot = |x: f64, z: f64, r: f64, c: [u8; 3]| {
        let (a, b) = ((x - left) / scale, (z - top) / scale);
        let r = (r / scale).max(0.6);
        for j in (b - r).max(0.) as usize..=((b + r).max(0.) as usize).min(W - 1) {
            for i in (a - r).max(0.) as usize..=((a + r).max(0.) as usize).min(W - 1) {
                if (i as f64 - a).hypot(j as f64 - b) <= r {
                    px[j * W + i] = c;
                }
            }
        }
    };
    world.obstacles(0., 0., 1e4, &mut |o| {
        let c = if !o.is_whole() {
            return;
        } else if o.kind == ObstacleKind::Tree {
            [30, 110, 70]
        } else {
            [90, 90, 100]
        };
        dot(o.position.x, o.position.z, 1.6, c);
    });
    world.things(0., 0., 1e4, &mut |t| {
        if t.model != firn_world::scenery::Model::Fir {
            dot(
                t.position.x,
                t.position.z,
                1.2 + 0.25 * t.size.min(14.),
                [200, 40, 30],
            );
        }
    });
    let colours = [
        [230, 120, 0],
        [200, 0, 160],
        [0, 110, 230],
        [0, 160, 160],
        [120, 60, 220],
        [180, 150, 0],
    ];
    for i in 0..lines {
        for (at, (x, z)) in mountain.route(i).enumerate() {
            let r = match at {
                _ if at % 500 == 0 => 9.,
                _ if at % 100 == 0 => 5.,
                _ => 1.2,
            };
            dot(x, z, r, colours[i % 6]);
        }
    }
    let mut out = std::io::stdout().lock();
    writeln!(out, "P6 {W} {W} 255").expect("write");
    out.write_all(px.as_flattened()).expect("write");
}
