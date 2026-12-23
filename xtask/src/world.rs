use firn_sim::{
    snow::{SnowPreset, SnowTuning},
    terrain::Terrain,
    weather::{BasePack, WeatherPreset},
};
use firn_world::{DEFAULT_SEED, Mountain, N, TARGETS, World, stats::Targets};
use glam::DVec3;
use std::{fs, hint::black_box, time::Instant};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub fn run(args: &[String]) -> std::result::Result<(), String> {
    let seed = match args {
        [] => DEFAULT_SEED,
        [s, n] if s == "--seed" => n.parse().map_err(|_| "expected integer seed")?,
        _ => return Err("usage: cargo xtask world [--seed N]".into()),
    };
    build(seed).map_err(|e| e.to_string())
}
fn build(seed: u64) -> Result<()> {
    fs::create_dir_all("cache")?;
    fs::create_dir_all("evidence/8")?;
    let targets: Targets = ron::from_str(
        &fs::read_to_string("data/terrain_targets.ron").unwrap_or_else(|_| TARGETS.into()),
    )?;
    let mountain = Mountain::parse(&fs::read_to_string("data/mountain.ron")?)?;
    let start = Instant::now();
    let mut w = World::from_ground(mountain.generate_ground(seed, targets.fit));
    let cache = w.to_bytes();
    fs::write("cache/world.bin", &cache)?;
    println!(
        "seed {seed}, {} bytes, generated in {:?}",
        cache.len(),
        start.elapsed()
    );
    let mut metrics = String::from("metric,run,value\n");
    for run in 1..=5 {
        let t = Instant::now();
        let loaded = World::from_bytes(&fs::read("cache/world.bin")?)?;
        let ms = t.elapsed().as_secs_f64() * 1000.;
        metrics += &format!("load_ms,{run},{ms}\n");
        if loaded.to_bytes() != cache {
            return Err("cache mismatch".into());
        }
    }
    let stats = w.statistics();
    println!(
        "ground {stats:?}, normalized errors {:?}",
        targets.error(stats).values()
    );
    let min = w.ground().iter().copied().fold(f32::MAX, f32::min);
    let max = w.ground().iter().copied().fold(f32::MIN, f32::max);
    println!(
        "elevation {min}..{max}, {} trees, {} rocks",
        w.trees().len(),
        w.rocks().len()
    );
    fs::write(
        "evidence/8/summary.txt",
        format!(
            "Seed {seed}, elevation {min:.1} to {max:.1} m, {} trees and {} rocks.\n\
         Orange marks the piste and yellow marks the cat track. Drop numbers match drops.csv.\n\
         Slope bands in degrees are blue below 15, green 15–25, yellow 25–35, orange 35–45, red 45–55 and purple above 55.\n\
         Views are terrain-only. Each timing row covers a disk read and decode or one million snow surface queries.\n\
         Unfitted = {}. Ground measurements {stats:?}\nFractions of allowed errors {:?}\n",
            w.trees().len(),
            w.rocks().len(),
            targets.unfitted,
            targets.error(stats).values()
        ),
    )?;
    maps(&w, min, max)?;
    let t = Instant::now();
    w.apply_conditions(
        &WeatherPreset {
            name: "Winter".into(),
            summary: String::new(),
            seed,
            base: vec![BasePack {
                from_elevation: 0.,
                layers: SnowPreset::SettledPowder.column(1.5).layers,
            }],
            hours: vec![],
            reference_elevation: 2000.,
            latitude: 46.,
            day_of_year: 32,
            run_hour: 12.,
            falling_snow: 0.,
            murk: 0.,
        },
        &SnowTuning::default(),
    );
    println!("{} archetypes in {:?}", w.archetype_count(), t.elapsed());
    for run in 1..=10 {
        let t = Instant::now();
        for i in 0..1_000_000 {
            // Nearby ski samples progressing at 20 m/s at 20k queries/s.
            let x = run as f64 * 273. + (i % 13) as f64 * 0.034;
            let z = 500. + i as f64 * 0.001;
            black_box(w.surface(black_box(x), black_box(z)));
        }
        metrics += &format!("surface_ns,{run},{}\n", t.elapsed().as_secs_f64() * 1000.);
    }
    for run in 1..=5 {
        let mut rng = firn_sim::math::Pcg32::new(run, 81);
        let t = Instant::now();
        for _ in 0..1_000_000 {
            black_box(w.surface(rng.range(0., 3200.), rng.range(0., 3200.)));
        }
        metrics += &format!(
            "random_surface_ns,{run},{}\n",
            t.elapsed().as_secs_f64() * 1000.
        );
    }
    println!("{metrics}");
    fs::write("evidence/8/metrics.csv", metrics)?;
    let mut names = String::from("number,name,x,y,z\n");
    for (i, d) in w.drop_points().iter().enumerate() {
        let p = d.position;
        names += &format!("{},{},{},{},{}\n", i + 1, d.name, p.x, p.y, p.z);
        vista(&w, p, d.facing, &format!("drop-{}", i + 1))?;
    }
    println!("{names}");
    fs::write("evidence/8/drops.csv", names)?;
    vista(
        &w,
        DVec3::new(1470., w.height(1470., 3010.), 3010.),
        DVec3::new(0., 0.32, -1.),
        "valley",
    )
}
fn png(name: &str, width: usize, data: &[u8]) -> Result<()> {
    let file = fs::File::create(format!("evidence/8/{name}.png"))?;
    let mut enc = png::Encoder::new(file, width as u32, (data.len() / 3 / width) as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.write_header()?.write_image_data(data)?;
    Ok(())
}
fn tint(color: [f64; 3], shade: f64) -> [u8; 3] {
    color.map(|v| (v * shade) as u8)
}
fn shade(normal: DVec3) -> f64 {
    0.68 + 0.63 * normal.dot(DVec3::new(-0.8, 0.51, -0.31))
}
fn maps(w: &World, low: f32, high: f32) -> Result<()> {
    let mut hill = Vec::with_capacity(N * N * 3);
    let mut slopes = Vec::with_capacity(N * N * 3);
    let mut overview = Vec::with_capacity(N * N * 3);
    for j in 0..N {
        for i in 0..N {
            let (x, z) = ((i * 2) as f64, (j * 2) as f64);
            let s = w.surface(x, z);
            let light = shade(s.normal());
            hill.extend(tint([186.; 3], light));
            let deg = s.dhdx.hypot(s.dhdz).atan().to_degrees();
            let class = [15., 25., 35., 45., 55.].partition_point(|&a| deg >= a);
            slopes.extend(tint(
                [
                    [78., 142., 158.],
                    [108., 184., 145.],
                    [234., 211., 131.],
                    [242., 142., 81.],
                    [198., 64., 55.],
                    [80., 33., 62.],
                ][class],
                0.64 + 0.4 * light,
            ));
            let t = (s.height - low as f64) / (high - low) as f64;
            let palette = [
                [45., 90., 86.],
                [90., 143., 118.],
                [124., 166., 172.],
                [180., 208., 231.],
                [242., 247., 255.],
            ];
            let k = ((4. * t) as usize).min(3);
            let color = std::array::from_fn(|c| {
                palette[k][c] + (t * 4. - k as f64) * (palette[k + 1][c] - palette[k][c])
            });
            overview.extend(if w.piste(x, z) {
                [255, 78, 25]
            } else if w.groomed(x, z) {
                [255, 206, 104]
            } else {
                tint(color, light)
            });
        }
    }
    let digits = [
        [2, 6, 2, 2, 7],
        [7, 1, 7, 4, 7],
        [7, 1, 7, 1, 7],
        [5, 5, 7, 1, 1],
        [7, 4, 7, 1, 7],
        [7, 4, 7, 5, 7],
    ];
    for (d, digit) in w.drop_points().iter().zip(digits) {
        for dy in -19_i32..=19 {
            for dx in -19_i32..=19 {
                let r = dx * dx + dy * dy;
                let x = (d.position.x * 0.5) as i32 + dx;
                let z = (d.position.z * 0.5) as i32 + dy;
                if r > 361 || x < 0 || z < 0 || x >= N as i32 || z >= N as i32 {
                    continue;
                }
                let i = 3 * (x as usize + z as usize * N);
                let mark = (-6..6).contains(&dx)
                    && (-10..10).contains(&dy)
                    && digit[((dy + 10) / 4) as usize] & (4 >> ((dx + 6) / 4)) != 0;
                overview[i..i + 3].copy_from_slice(if mark || r > 256 {
                    &[255, 246, 200]
                } else {
                    &[16, 35, 60]
                })
            }
        }
    }
    png("hillshade", N, &hill)?;
    png("slope-class", N, &slopes)?;
    png("overview", N, &overview)
}

// Terrain-only perspective captures. March each column front to back,
// retaining the highest projected point so distant ridges occlude correctly.
fn vista(w: &World, eye: DVec3, facing: DVec3, name: &str) -> Result<()> {
    let (width, height) = (960, 540);
    let mut data = [149, 192, 225].repeat(width * height);
    let forward = DVec3::new(facing.x, 0., facing.z).normalize_or(DVec3::Z);
    let right = forward.cross(DVec3::Y);
    for i in 0..width {
        let ray = forward + right * ((i as f64 - 480.) / 570.);
        let mut top = height;
        let mut d = 0.8;
        while d < 4200. && top > 0 {
            let p = eye + ray * d;
            if !w.bounds().contains(p.x, p.z) {
                break;
            }
            let s = w.surface(p.x, p.z);
            let row = (270. + 570. * ((eye.y + 2. - s.height) / d + facing.y)) as usize;
            if row < top {
                let n = s.normal();
                let c = if n.y < 0.6 {
                    [98., 89., 90.]
                } else if w.piste(p.x, p.z) {
                    [216., 248., 255.]
                } else {
                    [188., 211., 236.]
                };
                let fog = d / (d + 1800.);
                let lit = tint(c, shade(n));
                let pixel: [u8; 3] = std::array::from_fn(|k| {
                    (lit[k] as f64 * (1. - fog) + [149., 192., 225.][k] * fog) as u8
                });
                for y in row..top {
                    let k = 3 * (y * width + i);
                    data[k..k + 3].copy_from_slice(&pixel)
                }
                top = row
            }
            d += 0.45 + 0.003 * d;
        }
    }
    png(name, width, &data)
}
