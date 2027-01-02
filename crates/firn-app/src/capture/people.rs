//! The skiers, always from the same places, in the same light and at the same
//! size: `firn-app --capture people --out DIR`.
//!
//! Pictures 1 to 10 stand still: front, three quarters, side, back, the chase
//! camera at 4 m, head and shoulders, a bare face, a ponytail from behind,
//! hands, boots. 11 to 15 are a tuck, a deep carve, a hard stop, a grab and the
//! middle of getting up. 16 has a man and a woman of two builds each, 17 twelve
//! sides, 18 the four levels of detail. An `s` behind a number is the same in
//! the shade. `ONLY=1,6,12` draws a few of them, `HIGH=1000` sets the height,
//! and `sheet.png` has all of them. `LOOKS=4,F1...` draws other skiers instead, by
//! the names that `--capture skier` knows: each from the chase camera, from the
//! front and head and shoulders, in the pose `POSE=tuck` if that is set. `TIMES=1` measures what a covered and a bare head
//! cost: triangles, the time to make them and that of a frame.
use super::{
    Gpu, Renderer, Ride, read_pixels, save,
    skier::{self, Scene},
};
use crate::camera::View;
use crate::character::look::{Body, Dye, Look, Part};
use crate::character::people::{self, Closet, Detail};
use firn_sim::{
    sim::Setup,
    skier::{Grab, SkierTuning},
    snapshot::Snapshot,
    weather::presets,
};
use firn_world::{
    leaps,
    stunt::{Robot, Stunt},
};
use glam::{DQuat, DVec3};
use std::path::Path;
use wgpu::*;

const DT: f64 = 1. / 60.;

struct Shot {
    number: &'static str,
    name: &'static str,
    pose: &'static str,
    view: &'static str,
    who: Who,
}

#[derive(Clone, Copy, PartialEq)]
enum Who {
    Man,
    Bare,
    Woman,
}

const fn shot(
    number: &'static str,
    name: &'static str,
    pose: &'static str,
    view: &'static str,
    who: Who,
) -> Shot {
    Shot {
        number,
        name,
        pose,
        view,
        who,
    }
}

const SHOTS: [Shot; 19] = [
    shot("1", "front", "glide", "front", Who::Man),
    shot("2", "quarter", "glide", "quarter", Who::Man),
    shot("3", "side", "glide", "side", Who::Man),
    shot("4", "back", "glide", "back", Who::Man),
    shot("5", "chase", "glide", "behind", Who::Man),
    shot("6", "head", "glide", "head", Who::Man),
    shot("7", "face", "glide", "face", Who::Bare),
    shot("8", "ponytail", "glide", "tail", Who::Woman),
    shot("9", "hands", "glide", "grip", Who::Man),
    shot("10", "boots", "glide", "cuffs", Who::Man),
    shot("11", "tuck", "tuck", "quarter", Who::Man),
    shot("12", "carve", "carve", "front", Who::Man),
    shot("13", "stop", "stop", "quarter", Who::Man),
    shot("14", "grab", "grab", "quarter", Who::Man),
    shot("15", "rise", "rise", "quarter", Who::Man),
    shot("1s", "front-shade", "glide", "front", Who::Man),
    shot("5s", "chase-shade", "glide", "behind", Who::Man),
    shot("7s", "face-shade", "glide", "face", Who::Bare),
    shot("8f", "face-woman", "glide", "face", Who::Woman),
];

/// Low sun from the front and the left, and none at all.
const SUN: [f32; 3] = [0.62, 0.36, 0.70];
const SHADE: [f32; 3] = [0.1, 0.17, -0.98];

pub(super) fn man() -> Look {
    Look {
        body: Body {
            height: 8,
            build: 7,
            shape: 10,
            fine: [0; 3],
        },
        ..Look::default()
    }
}

pub(super) fn woman() -> Look {
    let mut look = Look {
        body: Body {
            height: 5,
            build: 6,
            shape: 2,
            fine: [0; 3],
        },
        ..Look::default()
    };
    // Lagoon with a bone hat, chestnut hair.
    look.part_mut(Part::Jacket).dyes = [Dye(33), Dye(32), Dye(36)];
    look.part_mut(Part::Trousers).dyes = [Dye(4), Dye(5), Dye(6)];
    look.part_mut(Part::Hair).dyes = [Dye(59), Dye(60), Dye(0)];
    look.part_mut(Part::Hair).style = 4;
    bare(look)
}

/// The same skier without helmet, goggles and buff.
fn bare(mut look: Look) -> Look {
    for (part, none) in [(Part::Headwear, 6), (Part::Eyewear, 4), (Part::Face, 0)] {
        look.part_mut(part).style = none;
    }
    look
}

fn skier(who: Who) -> Look {
    match who {
        Who::Man => man(),
        Who::Bare => bare(man()),
        Who::Woman => woman(),
    }
}

/// The middle of a grab over the first jump of Big Air.
fn grab(renderer: &mut Renderer) -> Result<(Ride, Snapshot), String> {
    let place = firn_world::home();
    let snow = Default::default();
    let world = crate::game::loader::load_or_build(place, &presets()[0], &snow)?;
    let leap = leaps::on(&world, "Big Air", 113).ok_or("no jump on Big Air")?;
    let start = leap.from;
    let mut ride =
        Ride::real_mountain(world, start, Setup::default(), SkierTuning::default(), snow);
    let stunt = Stunt {
        spin: 0.,
        flip: 0.,
        holds: true,
        until: 0.,
        grab: Some((Grab::Mute, 99.)),
        told: None,
        taps: Default::default(),
        speed: 24.,
        pop: true,
        push: 0.,
    };
    let mut robot = Robot::new(&leap, stunt);
    let spawn = robot.spawn();
    ride.restart(Some(spawn));
    renderer.new_skier();
    let mut flown = 0;
    let mut s = ride.snapshot().clone();
    for _ in 0..60 * 12 {
        s = ride.advance_driven(DT, |r| robot.drive(r.snapshot()), |_| {});
        renderer.animate(&s, &*ride.hill);
        flown += usize::from(s.mode == firn_sim::snapshot::SkierMode::Airborne && s.time > 1.);
        if flown > 48 {
            break;
        }
    }
    Ok((ride, s))
}

struct Studio<'a> {
    gpu: &'a Gpu,
    texture: Texture,
}

impl<'a> Studio<'a> {
    fn new(gpu: &'a Gpu, [width, height]: [u32; 2]) -> Result<Self, String> {
        let most = gpu.device.limits().max_texture_dimension_2d;
        if width.min(height) == 0 || width.max(height) > most {
            return Err(format!("no picture has {width} x {height} pixels"));
        }
        let texture = gpu.device.create_texture(&TextureDescriptor {
            label: None,
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8UnormSrgb,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            mip_level_count: 1,
            sample_count: 1,
            view_formats: &[],
        });
        Ok(Self { gpu, texture })
    }

    fn take(&self, renderer: &mut Renderer, ride: &mut Ride, s: &Snapshot, view: View) -> Vec<u8> {
        let extent = self.texture.size();
        let target = self.texture.create_view(&Default::default());
        // Let light and shadows settle.
        for _ in 0..2 {
            renderer.camera_cut();
            let size = [extent.width, extent.height];
            renderer.draw(self.gpu, &target, size, ride, s, view);
        }
        read_pixels(self.gpu, &self.texture, extent)
    }
}

/// Pictures side by side, the last row filled up with grey.
struct Wall {
    size: [usize; 2],
    pixels: Vec<u8>,
}

impl Wall {
    fn new(size: [usize; 2]) -> Self {
        Self {
            size,
            pixels: vec![90; size[0] * size[1] * 4],
        }
    }

    fn hang(&mut self, at: [usize; 2], size: [usize; 2], pixels: &[u8]) {
        for y in 0..size[1].min(self.size[1].saturating_sub(at[1])) {
            let to = ((at[1] + y) * self.size[0] + at[0]) * 4;
            let from = y * size[0] * 4;
            self.pixels[to..to + size[0] * 4].copy_from_slice(&pixels[from..from + size[0] * 4]);
        }
    }

    /// Writes a number in the corner, as much of it as there is room for.
    fn label(&mut self, at: [usize; 2], text: &str) {
        const GLYPHS: [(char, [u8; 5]); 12] = [
            ('0', [7, 5, 5, 5, 7]),
            ('1', [2, 6, 2, 2, 7]),
            ('2', [7, 1, 7, 4, 7]),
            ('3', [7, 1, 7, 1, 7]),
            ('4', [5, 5, 7, 1, 1]),
            ('5', [7, 4, 7, 1, 7]),
            ('6', [7, 4, 7, 5, 7]),
            ('7', [7, 1, 2, 2, 2]),
            ('8', [7, 5, 7, 5, 7]),
            ('9', [7, 5, 7, 1, 7]),
            ('s', [3, 4, 2, 1, 6]),
            ('f', [3, 4, 6, 4, 4]),
        ];
        const DOT: usize = 6;
        for (k, c) in text.chars().enumerate() {
            let Some((_, rows)) = GLYPHS.iter().find(|g| g.0 == c) else {
                continue;
            };
            for y in 0..5 * DOT {
                for x in 0..3 * DOT {
                    let on = rows[y / DOT] >> (2 - x / DOT) & 1 > 0;
                    let to = [at[0] + 12 + x + k * 4 * DOT, at[1] + 12 + y];
                    if on && to[0] < self.size[0] && to[1] < self.size[1] {
                        let i = (to[1] * self.size[0] + to[0]) * 4;
                        self.pixels[i..i + 3].copy_from_slice(&[20, 24, 32]);
                    }
                }
            }
        }
    }

    fn save(&self, path: &Path) -> Result<(), String> {
        let extent = Extent3d {
            width: self.size[0] as u32,
            height: self.size[1] as u32,
            depth_or_array_layers: 1,
        };
        save(path, extent, &self.pixels)
    }
}

fn number(name: &str, usual: usize) -> usize {
    let set = std::env::var(name).ok();
    set.and_then(|v| v.parse().ok()).unwrap_or(usual)
}

pub(super) fn run(out: &Path, gpu: &Gpu, mut renderer: Renderer) -> Result<(), String> {
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let only = std::env::var("ONLY").ok();
    let wanted = |n: &str| only.as_ref().is_none_or(|o| o.split(',').any(|k| k == n));
    super::daylight(&mut renderer);
    if std::env::var_os("TIMES").is_some() {
        return times(gpu, renderer);
    }
    let high = number("HIGH", 1000);
    let cell = [high * 4 / 5, high];
    let studio = Studio::new(gpu, cell.map(|n| n as u32))?;
    if let Ok(names) = std::env::var("LOOKS") {
        return looks(&studio, renderer, &names, cell, out);
    }
    const ACROSS: usize = 5;
    let mut taken: Vec<(&str, Vec<u8>)> = vec![];
    let mut last: Option<(&str, Who, Ride, Snapshot)> = None;
    for shot in SHOTS.iter().filter(|s| wanted(s.number)) {
        renderer.wear(&skier(shot.who));
        let same = last.take().filter(|l| l.0 == shot.pose && l.1 == shot.who);
        let (mut ride, s) = match same {
            Some((_, _, ride, s)) => (ride, s),
            None if shot.pose == "grab" => grab(&mut renderer)?,
            None => {
                let scene = Scene::new(shot.pose, &mut renderer)?;
                (scene.ride, scene.snapshot)
            }
        };
        let shade = shot.number.ends_with('s');
        // The sun stands ahead of the skier and to the left, whichever way the
        // skier has turned.
        let front = (s.pelvis.q * DVec3::Z).with_y(0.).normalize_or(DVec3::Z);
        let turn = DQuat::from_rotation_y(front.x.atan2(front.z));
        let sun = turn * DVec3::from_array(SUN.map(f64::from));
        renderer.cfg.sun = if shade {
            SHADE
        } else {
            sun.as_vec3().to_array()
        };
        let view = Scene::looking(&s, &*ride.hill, shot.view)?;
        let pixels = studio.take(&mut renderer, &mut ride, &s, view);
        let mut one = Wall::new(cell);
        one.hang([0, 0], cell, &pixels);
        one.save(&out.join(format!("{:0>2}-{}.png", shot.number, shot.name)))?;
        taken.push((shot.number, pixels));
        last = Some((shot.pose, shot.who, ride, s));
    }
    let mut wide: Vec<(&str, [usize; 2], Vec<u8>)> = vec![];
    if wanted("16") || wanted("17") || wanted("18") {
        renderer.wear(&man());
        let scene = Scene::new("stand", &mut renderer)?;
        let (mut ride, s) = (scene.ride, scene.snapshot);
        renderer.cfg.sun = SUN;
        let own = renderer.own();
        let view = Scene::looking(&s, &*ride.hill, "front")?;
        let away = DVec3::Y * -900.;
        let rows = [
            ("16", "builds", 4),
            ("17", "turntable", 12),
            ("18", "detail", 4),
        ];
        for (number, name, count) in rows {
            if !wanted(number) {
                continue;
            }
            // Each body stands in its own way.
            let mut builds = vec![];
            for i in 0..if number == "16" { 4 } else { 0 } {
                let mut look = if i < 2 { man() } else { woman() };
                look.body.build = [3, 13, 3, 12][i];
                look.body.height = [9, 8, 5, 6][i];
                renderer.wear(&look);
                Scene::new("stand", &mut renderer)?;
                builds.push(renderer.own());
            }
            renderer.wear(&man());
            let studio = Studio::new(gpu, [cell[0] as u32 * 5, cell[1] as u32])?;
            let gap = if count == 12 { 1.9 } else { 1.55 };
            let row = count.min(6);
            renderer.others = (0..count)
                .map(|i| {
                    let mut other = builds.get(i).unwrap_or(&own).clone();
                    let right = view.direction.cross(DVec3::Y).normalize();
                    let ahead = view.direction.with_y(0.).normalize();
                    let (line, seat) = (i / row, i % row);
                    let at = right * ((seat as f64 - (row as f64 - 1.) * 0.5) * gap)
                        + ahead * (0.5 + 3.4 * line as f64);
                    let (x, z) = (own.pose.origin.x + at.x, own.pose.origin.z + at.z);
                    let climb = ride.hill.height(x, z)
                        - ride.hill.height(own.pose.origin.x, own.pose.origin.z);
                    let turn = if number == "17" {
                        std::f64::consts::TAU * i as f64 / 12.
                    } else if number == "16" {
                        -0.35
                    } else {
                        0.
                    };
                    turned(&mut other.pose, turn);
                    other.pose.origin += at + DVec3::Y * climb;
                    other
                })
                .collect();
            // The player's own stands out of the picture.
            renderer.skiers.parade = number == "18";
            let mut far = own.clone();
            far.pose.origin += away;
            let mut view = view;
            view.eye += view.direction.with_y(0.) * -2.2 + DVec3::Y * 0.45;
            view.fov = if count == 12 { 27. } else { 20. };
            let tilt = if count == 12 { 0.002 } else { -0.022 };
            view.direction = (view.direction + DVec3::Y * tilt).normalize();
            let extent = studio.texture.size();
            let target = studio.texture.create_view(&Default::default());
            for _ in 0..3 + count {
                renderer.model = Some(far.clone());
                renderer.camera_cut();
                let size = [extent.width, extent.height];
                renderer.draw(gpu, &target, size, &mut ride, &s, view);
            }
            let pixels = read_pixels(gpu, &studio.texture, extent);
            let size = [cell[0] * 5, cell[1]];
            let mut one = Wall::new(size);
            one.hang([0, 0], size, &pixels);
            one.save(&out.join(format!("{number}-{name}.png")))?;
            wide.push((number, size, pixels));
        }
        renderer.others.clear();
        renderer.skiers.parade = false;
    }
    let rows = taken.len().div_ceil(ACROSS) + wide.len();
    let mut sheet = Wall::new([cell[0] * ACROSS, cell[1] * rows]);
    for (i, (number, pixels)) in taken.iter().enumerate() {
        let at = [i % ACROSS * cell[0], i / ACROSS * cell[1]];
        sheet.hang(at, cell, pixels);
        sheet.label(at, number);
    }
    for (i, (number, size, pixels)) in wide.iter().enumerate() {
        let at = [0, (taken.len().div_ceil(ACROSS) + i) * cell[1]];
        sheet.hang(at, *size, pixels);
        sheet.label(at, number);
    }
    sheet.save(&out.join("sheet.png"))?;
    println!("{}", out.join("sheet.png").display());
    Ok(())
}

/// One row of pictures for every look in a list of names.
fn looks(
    studio: &Studio,
    mut renderer: Renderer,
    names: &str,
    cell: [usize; 2],
    out: &Path,
) -> Result<(), String> {
    const VIEWS: [&str; 3] = ["behind", "front", "head"];
    let pose = std::env::var("POSE").unwrap_or("glide".into());
    let mut count = 0;
    for name in names.split(',') {
        for look in skier::look(name.trim())? {
            count += 1;
            renderer.wear(&look);
            let scene = Scene::new(&pose, &mut renderer)?;
            let (mut ride, s) = (scene.ride, scene.snapshot);
            renderer.cfg.sun = SUN;
            let mut row = Wall::new([cell[0] * VIEWS.len(), cell[1]]);
            for (k, view) in VIEWS.into_iter().enumerate() {
                let view = Scene::looking(&s, &*ride.hill, view)?;
                let pixels = studio.take(&mut renderer, &mut ride, &s, view);
                row.hang([k * cell[0], 0], cell, &pixels);
            }
            row.save(&out.join(format!("look-{count:0>2}.png")))?;
        }
    }
    Ok(())
}

/// Triangles, the time to make them, and median and 95th percentile of the
/// graphics card's time, with a covered and with a bare head.
fn times(gpu: &Gpu, mut renderer: Renderer) -> Result<(), String> {
    let mut no_pack = bare(man());
    no_pack.part_mut(Part::Pack).style = 0;
    let who = [
        ("covered", man()),
        ("bare", bare(man())),
        ("no pack", no_pack),
    ];
    let middle = |times: &mut Vec<f32>, share: usize| {
        times.sort_by(f32::total_cmp);
        times.get(times.len() * share / 100).copied().unwrap_or(0.)
    };
    for (name, look) in &who {
        for detail in Detail::ALL {
            let mut count = 0;
            let mut made = |closet: &mut Closet| {
                let start = std::time::Instant::now();
                let mesh = people::build(look, Default::default(), detail, closet);
                count = mesh.indices.len() / 3;
                start.elapsed().as_secs_f32() * 1000.
            };
            let mut new: Vec<f32> = (0..15).map(|_| made(&mut Closet::default())).collect();
            let mut closet = Closet::default();
            let mut again: Vec<f32> = (0..15).map(|_| made(&mut closet)).skip(1).collect();
            println!(
                "{name}, {detail:?}: {count} triangles, made in {:.1} ms (median of 15), \
                 from the closet in {:.2} ms",
                middle(&mut new, 50),
                middle(&mut again, 50)
            );
        }
    }
    let studio = Studio::new(gpu, [1600, 1000])?;
    let target = studio.texture.create_view(&Default::default());
    renderer.wear(&man());
    let Scene {
        mut ride, snapshot, ..
    } = Scene::new("glide", &mut renderer)?;
    let wait = || {
        let done = gpu.device.poll(PollType::wait_indefinitely());
        done.map(drop).map_err(|e| e.to_string())
    };
    for name in ["behind", "quarter", "head"] {
        let view = Scene::looking(&snapshot, &*ride.hill, name)?;
        let mut all: [Vec<f32>; 2] = Default::default();
        for turn in 0..16 {
            renderer.wear(&who[turn % 2].1);
            renderer.animate(&snapshot, &*ride.hill);
            // Clothes are made and buffers have settled before it counts.
            for frame in 0..50 {
                renderer.timer = crate::timing::Timer::new(&gpu.device);
                renderer.draw(gpu, &target, [1600, 1000], &mut ride, &snapshot, view);
                wait()?;
                let mut timer = renderer.timer.take().ok_or("no clock")?;
                timer.resolve_ready(gpu);
                wait()?;
                all[turn % 2].extend(timer.span_ms().filter(|_| frame >= 10));
            }
        }
        for ((who, _), times) in who.iter().zip(&mut all) {
            println!(
                "{name}, {who}: {} frames, median {:.3} ms, 95 % {:.3} ms",
                times.len(),
                middle(times, 50),
                middle(times, 95)
            );
        }
    }
    Ok(())
}

/// Turns a posed skier about the line through the hips.
fn turned(pose: &mut crate::mesh::SkinPose, by: f64) {
    let spin = glam::Mat4::from_rotation_y(by as f32);
    for bone in &mut pose.bones {
        *bone = spin * *bone;
    }
}

#[test]
fn a_label_that_is_too_high_is_cut_off() {
    let mut wall = Wall::new([25, 32]);
    wall.label([0, 0], "88");
    assert!(wall.pixels.contains(&20));
}
