use firn_sim::{
    snow::{SnowPreset, SnowTuning},
    terrain::Terrain,
    weather::{BasePack, WeatherPreset},
};
use firn_world::{DEFAULT_SEED, Mountain, N, TARGETS, World, stats::Targets};
use glam::{DVec3, Vec3};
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
         Contours every 20 m, heavier lines at 100 m. Coloured routes are suggestions. Each timing row covers a disk read and decode or one million snow surface queries.\n\
         Unfitted = {}. Ground measurements {stats:?}\nFractions of allowed errors {:?}\n",
            w.trees().len(),
            w.rocks().len(),
            targets.unfitted,
            targets.error(stats).values()
        ),
    )?;
    maps(&w, min, max, &mountain)?;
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
    let mesh = mesh(&w);
    let mut names = String::from("number,name,x,y,z\n");
    for (i, d) in w.drop_points().iter().enumerate() {
        let p = d.position;
        names += &format!("{},{},{},{},{}\n", i + 1, d.name, p.x, p.y, p.z);
        let dir = mountain.lines_of_descent[i][0];
        let look = DVec3::new(dir.0 - p.x, 0., dir.1 - p.z).normalize();
        vista(
            &w,
            &mesh,
            p + DVec3::Y * 7.,
            look - DVec3::Y * if i == 5 { 0.38 } else { 0.69 },
            795.,
            &format!("drop-{}", i + 1),
        )?;
    }
    println!("{names}");
    fs::write("evidence/8/drops.csv", names)?;
    let valley = DVec3::new(1570., w.height(1570., 3120.) + 3., 3120.);
    vista(
        &w,
        &mesh,
        valley,
        DVec3::new(-0.025, 0.32, -1.),
        1200.,
        "valley",
    )?;
    let eye = DVec3::new(-740., 4450., 4550.);
    vista(
        &w,
        &mesh,
        eye,
        DVec3::new(1510., 2110., 1480.) - eye,
        1190.,
        "aerial",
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
fn maps(w: &World, low: f32, high: f32, mountain: &Mountain) -> Result<()> {
    let mut hill = Vec::with_capacity(N * N * 3);
    let mut slopes = Vec::with_capacity(N * N * 3);
    let mut contour = Vec::with_capacity(N * N * 3);
    let mut overview = Vec::with_capacity(N * N * 3);
    for j in 0..N {
        for i in 0..N {
            let (x, z) = ((i * 2) as f64, (j * 2) as f64);
            let s = w.surface(x, z);
            let light = shade(s.normal());
            let pitch = s.dhdx.hypot(s.dhdz).max(0.01);
            let line = |step: f64| (s.height - (s.height / step).round() * step).abs() / pitch;
            let ink = if line(100.) < 1.6 {
                [56, 74, 80]
            } else if line(20.) < 0.87 {
                [136, 145, 140]
            } else {
                tint(
                    if w.land(x, z).tree_density > 0.24 {
                        [173., 201., 177.]
                    } else {
                        [233., 235., 228.]
                    },
                    0.71 + 0.29 * light,
                )
            };
            contour.extend(ink);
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
    for (idx, d) in w.drop_points().iter().enumerate() {
        let mut prev = (d.position.x, d.position.z);
        let color = [
            [0, 106, 178],
            [217, 68, 32],
            [118, 44, 150],
            [0, 141, 127],
            [187, 32, 99],
            [236, 105, 9],
        ][idx];
        for &(x, z) in &mountain.lines_of_descent[idx] {
            let steps = (prev.0 - x).hypot(prev.1 - z).ceil() as usize;
            for k in 0..steps {
                let t = k as f64 / steps as f64;
                let mut px = prev.0 + (x - prev.0) * t;
                let pz = prev.1 + (z - prev.1) * t;
                if idx == 5 {
                    px = mountain.piste_x(pz)
                }
                for j in -3i32..=3 {
                    for i in -3i32..=3 {
                        if i * i + j * j > 9 {
                            continue;
                        }
                        let u = (px * 0.5) as i32 + i;
                        let v = (pz * 0.5) as i32 + j;
                        if (0..N as i32).contains(&u) && (0..N as i32).contains(&v) {
                            let offset = (v as usize * N + u as usize) * 3;
                            contour[offset..offset + 3].copy_from_slice(&color)
                        }
                    }
                }
            }
            prev = (x, z);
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
                });
                contour[i..i + 3].copy_from_slice(&overview[i..i + 3]);
            }
        }
    }
    png("contours", N, &contour)?;
    png("hillshade", N, &hill)?;
    png("slope-class", N, &slopes)?;
    png("overview", N, &overview)
}

// Software z-buffer so foreground trees, slots and overlying ridges all
// occlude each other, including in the oblique aerial view.
const WIDTH: usize = 1440;
const HEIGHT: usize = 900;
#[derive(Clone, Copy, Default)]
struct Vertex {
    p: Vec3,
    color: Vec3,
}
fn mesh(w: &World) -> Vec<Vertex> {
    let sun = Vec3::new(0.76, 0.46, 0.46).normalize();
    // Project the narrow conifer shadows into the lighting grid.
    let mut shade = vec![1f32; N * N];
    for tree in w.trees() {
        let length = (tree.height * 0.84) as i32;
        for t in 0..length {
            let x = (tree.position.x * 0.5 - t as f64).round() as i32;
            let z = (tree.position.z * 0.5 - t as f64 * 0.61).round() as i32;
            if (0..N as i32).contains(&x) && (0..N as i32).contains(&z) {
                shade[z as usize * N + x as usize] = 0.25 + 0.64 * t as f32 / length as f32;
            }
        }
    }
    (0..N * N)
        .map(|i| {
            let (x, z) = ((i % N * 2) as f64, (i / N * 2) as f64);
            let s = w.surface(x, z);
            let n = s.normal().as_vec3();
            let light =
                shade[i] * n.dot(sun).max(0.) * w.sun_visibility(x, z, 121f64.to_radians(), 0.48);
            let rock = n.y < 0.643 || w.appearance(x, z).depth < 0.015;
            let color = if rock {
                Vec3::new(44., 48., 63.) + Vec3::new(91., 82., 75.) * light
            } else {
                let base = Vec3::new(81., 118., 169.) + Vec3::new(175., 135., 84.) * light;
                if w.groomed(x, z) {
                    base * Vec3::new(0.95, 0.985, 1.)
                } else {
                    base
                }
            };
            Vertex {
                p: Vec3::new(x as f32, s.height as f32, z as f32),
                color,
            }
        })
        .collect()
}
struct Frame {
    rgb: Vec<u8>,
    depth: Vec<f32>,
}
impl Frame {
    // Plane equations in screen space. Depth is reciprocal camera distance.
    fn triangle(&mut self, a: Vertex, b: Vertex, c: Vertex) {
        if a.p.z.min(b.p.z).min(c.p.z) <= 0. {
            return;
        }
        let lo = a.p.min(b.p).min(c.p);
        let hi = a.p.max(b.p).max(c.p);
        if hi.x < 0. || hi.y < 0. || lo.x >= WIDTH as f32 || lo.y >= HEIGHT as f32 {
            return;
        }
        let e = b.p - a.p;
        let f = c.p - a.p;
        let det = e.x * f.y - e.y * f.x;
        if det.abs() < 1e-7 {
            return;
        }
        let e = e / det;
        let f = f / det;
        for y in lo.y.ceil() as usize..=(hi.y as usize).min(HEIGHT - 1) {
            let dy = y as f32 - a.p.y;
            for x in lo.x.ceil() as usize..=(hi.x as usize).min(WIDTH - 1) {
                let dx = x as f32 - a.p.x;
                let u = dx * f.y - dy * f.x;
                let v = dy * e.x - dx * e.y;
                let t = 1. - u - v;
                if u.min(v).min(t) < -0.00001 {
                    continue;
                }
                let k = y * WIDTH + x;
                let depth = t * a.p.z + u * b.p.z + v * c.p.z;
                if depth > self.depth[k] {
                    self.depth[k] = depth;
                    let col = t * a.color + u * b.color + v * c.color;
                    self.rgb[3 * k..3 * k + 3].copy_from_slice(&col.to_array().map(|c| c as u8))
                }
            }
        }
    }
}
fn vista(w: &World, mesh: &[Vertex], eye: DVec3, dir: DVec3, focal: f32, name: &str) -> Result<()> {
    let forward = dir.normalize().as_vec3();
    let right = forward.cross(Vec3::Y).normalize();
    let up = right.cross(forward);
    let fog = Vec3::new(188., 215., 244.);
    let project = |p: Vec3, color: Vec3| {
        let v = p - eye.as_vec3();
        let d = v.dot(forward);
        if d < 0.2 {
            return Vertex::default();
        }
        let haze = (d - if eye.y > 4000. { 2800. } else { 0. }).max(0.);
        Vertex {
            p: Vec3::new(
                WIDTH as f32 * 0.5 + focal * v.dot(right) / d,
                HEIGHT as f32 * 0.5 - focal * v.dot(up) / d,
                d.recip(),
            ),
            color: {
                // Valley mist thickens close to the river below the drops.
                let mist = if eye.y > 2500. && eye.y < 3400. {
                    firn_sim::math::smoothstep(2180., 1590., p.y as f64) as f32
                } else {
                    0.
                };
                color.lerp(fog, 1. - (1. - mist) * 7800. / (haze + 7800.))
            },
        }
    };
    let mut img = Frame {
        rgb: Vec::with_capacity(WIDTH * HEIGHT * 3),
        depth: vec![0.; WIDTH * HEIGHT],
    };
    for y in 0..HEIGHT {
        let t = (0.18 + 0.99 * y as f32 / HEIGHT as f32 - forward.y).clamp(0., 1.);
        let sky = Vec3::new(47., 112., 181.).lerp(fog, t);
        img.rgb
            .extend(sky.to_array().map(|x| x as u8).repeat(WIDTH))
    }
    let mut row = vec![Vertex::default(); N];
    for j in 0..N {
        let mut left = Vertex::default();
        for i in 0..N {
            let v = mesh[j * N + i];
            let p = project(v.p, v.color);
            if i > 0 && j > 0 {
                img.triangle(left, row[i], p);
                img.triangle(left, p, row[i - 1]);
            }
            left = row[i];
            row[i] = p;
        }
    }
    for tree in w.trees() {
        let base = tree.position.as_vec3() + Vec3::Y * 1.6;
        let height = tree.height as f32;
        let width = right * height * 0.185;
        let dark = Vec3::new(17., 42., 54.) * (0.78 + (tree.variant % 53) as f32 * 0.009);
        let tip = project(base + Vec3::Y * height, dark * 1.42);
        let cap = base + Vec3::Y * height * 0.8;
        let white = Vec3::new(211., 225., 243.);
        img.triangle(
            project(cap - width * 0.23, white * 0.8),
            project(base + Vec3::Y * height * 1.02, white),
            project(cap + width * 0.23, white),
        );
        img.triangle(
            project(base - width, dark),
            tip,
            project(base + width, dark * 1.8),
        );
    }
    png(name, WIDTH, &img.rgb)
}
