//! Two games on one slope: `firn-app --capture partner --out DIR` draws the first
//! one with the other skier in it, sent over a network that is a little slow and
//! uneven. `ONLY=air,fallen` picks from the scenes. `TIMES=1` measures instead what
//! the other skier costs, in turn with and without, and `TIMES=spray` what two cost
//! in deep snow.
use super::{Gpu, Renderer, read_pixels, save};
use crate::{
    camera::View,
    controls::{InputDevice, MenuActions},
    game::GameSession,
    net::{
        Net,
        pretend::{self, Delay},
        robot::{Robot, trip},
    },
    settings::UserSettings,
    ui::UiOverlay,
};
use firn_sim::{math::Pcg32, pilot::Plan, sim::Spawn, terrain::Terrain};
use glam::{DVec2, DVec3};
use std::{
    cell::{Cell, RefCell},
    fmt::Write,
    path::Path,
    rc::Rc,
    sync::Arc,
    time::Instant,
};

const DT: f64 = 1. / 60.;

struct Scene {
    name: &'static str,
    /// Where the other one starts from the player, m: ahead and to the left.
    from: [f64; 2],
    speed: f64,
    /// Whether they fall.
    falls: bool,
    /// Seconds after the start, or after the fall, at which a picture is taken.
    at: &'static [f64],
    /// Starts so far before a lip.
    jump: Option<f64>,
    /// Starts where the snow is softest, and not at the drop.
    deep: bool,
    /// Which of the weathers, by its place in the list.
    weather: usize,
}

const SCENES: [Scene; 10] = [
    Scene {
        name: "beside",
        from: [2., 3.],
        speed: 9.,
        falls: false,
        at: &[2.0, 4.0],
        jump: None,
        deep: false,
        weather: 0,
    },
    Scene {
        name: "ahead",
        from: [14., 2.],
        speed: 9.,
        falls: false,
        at: &[2.0, 4.0],
        jump: None,
        deep: false,
        weather: 0,
    },
    Scene {
        name: "far",
        from: [70., 6.],
        speed: 9.,
        falls: false,
        at: &[2.0],
        jump: None,
        deep: false,
        weather: 0,
    },
    Scene {
        name: "behind",
        from: [-25., 5.],
        speed: 9.,
        falls: false,
        at: &[2.0],
        jump: None,
        deep: false,
        weather: 0,
    },
    Scene {
        name: "air",
        from: [9., 2.],
        speed: 14.,
        falls: false,
        at: &[2.0, 2.25, 2.5],
        jump: Some(34.),
        deep: false,
        weather: 0,
    },
    Scene {
        name: "fallen",
        from: [7., 1.5],
        speed: 14.,
        falls: true,
        at: &[0.4, 1.5, 2.6, 3.5],
        jump: None,
        deep: false,
        weather: 0,
    },
    Scene {
        name: "close",
        from: [0.6, 1.5],
        speed: 9.,
        falls: false,
        at: &[1.5, 2.5],
        jump: None,
        deep: false,
        weather: 0,
    },
    // Both in deep snow, and one's own line across the tracks of the other.
    Scene {
        name: "powder",
        from: [3., 4.],
        speed: 14.,
        falls: false,
        at: &[1.5, 2.2, 3.0],
        jump: None,
        deep: true,
        weather: 2,
    },
    Scene {
        name: "tracks",
        from: [14., 2.5],
        speed: 11.,
        falls: false,
        at: &[2.5, 4.5],
        jump: None,
        deep: false,
        weather: 2,
    },
    Scene {
        name: "firm",
        from: [14., 2.5],
        speed: 11.,
        falls: false,
        at: &[2.5, 4.5],
        jump: None,
        deep: false,
        weather: 0,
    },
];

/// Where a run of 130 m straight down has the softest snow and nothing in the way.
fn softest(hill: &dyn Terrain) -> Option<(f64, f64)> {
    let b = hill.bounds();
    let run = |from: DVec2| {
        let (mut p, mut hard) = (from, 0.);
        for _ in 0..13 {
            let normal = hill.surface(p.x, p.y).normal();
            let mut free = (0.86..0.95).contains(&normal.y) && b.contains(p.x, p.y);
            hill.obstacles(p.x, p.y, 7., &mut |_| free = false);
            if !free {
                return None;
            }
            let snow = hill.appearance(p.x, p.y);
            hard += f64::from(snow.density) - 100. * f64::from(snow.depth.min(1.));
            p += DVec2::new(normal.x, normal.z).normalize() * 10.;
        }
        Some((hard, from))
    };
    let along = |lo: f64, hi: f64| (1..80).map(move |i| lo + (hi - lo) * f64::from(i) / 80.);
    along(b.min_x, b.max_x)
        .flat_map(|x| along(b.min_z, b.max_z).map(move |z| DVec2::new(x, z)))
        .filter_map(run)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, at)| (at.x, at.y))
}

/// A network that takes from 5 to 35 ms.
fn network() -> Delay {
    let rng = RefCell::new(Pcg32::new(9, 4));
    Rc::new(move |_| rng.borrow_mut().range(0.005, 0.035))
}

struct Two {
    clock: Rc<Cell<f64>>,
    games: [GameSession; 2],
    nets: [Net; 2],
    robots: [Robot; 2],
    felt: bool,
    /// Time that the network of the first took in the latest frame, ms.
    took: f64,
    /// The other one's own place in every frame, to compare.
    truth: Vec<(f64, DVec3)>,
}

impl Two {
    fn new(place: &Arc<firn_world::Mountain>, drop: usize) -> Result<Self, String> {
        let game = |look| {
            let mut settings = UserSettings::default();
            settings.choose_place(&place.id);
            settings.run.drop_index = drop;
            if let Some(seed) = look {
                settings.look = crate::character::Look::random(seed);
            }
            let mut game = GameSession::new_sync(settings, true)?;
            game.drop_in_sync()?;
            Ok::<_, String>(game)
        };
        let clock = Rc::new(Cell::new(0.));
        let nets = pretend::pair(&clock, &network())
            .map(|link| Net::new(Box::new(link), "Waiting for a friend".into()));
        Ok(Self {
            games: [game(None)?, game(Some(12))?],
            nets,
            robots: [0, 1].map(|_| Robot::new(Plan::Glide, 1)),
            clock,
            felt: true,
            took: 0.,
            truth: vec![],
        })
    }

    fn start(&mut self, place: &firn_world::Mountain, scene: &Scene) -> Result<(), String> {
        for game in &mut self.games {
            if game.settings.run.weather_index != scene.weather {
                game.settings.run.weather_index = scene.weather;
                game.drop_in_sync()?;
            }
        }
        let (x, z, ahead) = match scene.jump {
            Some(before) => {
                let jump = place.jumps().first().ok_or("no jump here")?;
                let ((x, z), (dx, dz)) = place.lip(jump);
                (x - dx * before, z - dz * before, DVec3::new(dx, 0., dz))
            }
            None if scene.deep => {
                let (x, z) = softest(&*self.games[0].ride.hill).ok_or("no soft snow")?;
                let down = self.games[0].ride.hill.surface(x, z).normal();
                (x, z, down.with_y(0.).normalize())
            }
            None => {
                let s = self.games[0].ride.spawn();
                (s.x, s.z, s.heading)
            }
        };
        let own = Spawn {
            x,
            z,
            heading: ahead,
            speed: scene.speed,
        };
        let [far, left] = scene.from;
        let to = ahead * far + DVec3::Y.cross(ahead) * left;
        let other = Spawn {
            x: x + to.x,
            z: z + to.z,
            ..own
        };
        for (game, spawn) in self.games.iter_mut().zip([own, other]) {
            game.ride.clear_tracks();
            game.ride.restart(Some(spawn));
        }
        let plan = if scene.jump.is_some() {
            Plan::Glide
        } else {
            Plan::Links {
                stick: 0.45,
                across: 0.5,
            }
        };
        self.robots = [Robot::new(plan, 1), Robot::new(plan, 1)];
        self.truth.clear();
        Ok(())
    }

    fn frame(&mut self) {
        self.clock.set(self.clock.get() + DT);
        let now = self.clock.get();
        for i in 0..2 {
            let game = &mut self.games[i];
            let input = self.robots[i].input(game, DT);
            game.step_frame(DT, input, DVec2::ZERO, MenuActions::default());
            let began = Instant::now();
            game.company = Some(self.nets[i].frame(game, now));
            if self.felt {
                self.nets[i].follow(&mut game.ride);
            } else {
                self.nets[i].draw_for_comparison(&mut game.ride);
            }
            if i == 0 {
                self.took = began.elapsed().as_secs_f64() * 1e3;
            }
        }
        (self.truth).push((now, self.games[1].last_snapshot.com));
    }
}

/// From the side, at the middle between the two skiers or at the other one alone.
pub(super) fn beside(game: &GameSession, at: DVec3, own: Option<DVec3>) -> View {
    let s = &game.last_snapshot;
    let way = s.velocity.with_y(0.).normalize_or(DVec3::Z);
    let middle = own.map_or(at, |own| (at + own) * 0.5);
    let wide = own.map_or(5., |own| 4. + at.distance(own));
    let offset = DVec3::Y.cross(way) * wide + way * wide * 0.35 + DVec3::Y * 0.6;
    let mut eye = middle + offset;
    eye.y = eye.y.max(game.ride.hill.height(eye.x, eye.z) + 0.8);
    View {
        eye,
        direction: (middle - DVec3::Y * 0.3 - eye).normalize(),
        fov: 34.,
        ..Default::default()
    }
}

pub(super) fn run(
    place: &Arc<firn_world::Mountain>,
    drop: usize,
    out: &Path,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let mut two = Two::new(place, drop)?;
    if std::env::var("TIMES").is_ok_and(|v| v == "spray") {
        return stretches(&mut two, place, gpu, texture, renderer);
    }
    if std::env::var("TIMES").is_ok() {
        return times(&mut two, place, out, gpu, texture, renderer);
    }
    let mut ui = UiOverlay::new_headless(gpu, texture.format());
    let target = texture.create_view(&Default::default());
    let extent = texture.size();
    let size = [extent.width, extent.height];
    let scale = extent.width as f32 / 1600.;
    let only = std::env::var("ONLY").ok();
    let chosen = |s: &&Scene| {
        only.as_ref()
            .is_none_or(|o| o.split(',').any(|n| n == s.name))
    };
    for scene in SCENES.iter().filter(chosen) {
        two.start(place, scene)?;
        let mut left = scene.at.iter();
        let mut next = left.next();
        let mut frame = 0;
        while let Some(&at) = next {
            two.frame();
            frame += 1;
            if scene.falls && frame == 1 {
                trip(&mut two.games[1].ride);
            }
            let shown = two.nets[0].shown(&two.games[0]);
            let game = &mut two.games[0];
            super::follow_session(&mut renderer.cfg, game.render_cfg);
            if game.take_camera_cut() {
                renderer.camera_cut();
            }
            let (clear, mut spray) = game.take_pending_spray();
            spray.extend(two.nets[0].spray(game));
            renderer.emit_spray(gpu, &*game.ride.hill, clear, &spray);
            renderer.wear(&game.settings.look);
            renderer.others = shown;
            let (s, view) = (game.last_snapshot.clone(), game.view());
            renderer.draw(gpu, &target, size, &mut game.ride, &s, view);
            if f64::from(frame) * DT < at {
                continue;
            }
            next = left.next();
            ui.draw_headless(gpu, &target, size, scale, game, InputDevice::KeyboardMouse);
            let file = |what: &str| out.join(format!("{}-{at}-{what}.png", scene.name));
            save(&file("view"), extent, &read_pixels(gpu, texture, extent))?;
            let Some(other) = game.company.as_ref().and_then(|c| c.at) else {
                println!("{} {at}: nobody there", scene.name);
                continue;
            };
            let now = two.truth.last().map_or(0., |t| t.0);
            let was = |ago: f64| {
                let i = (two.truth).partition_point(|t| t.0 < now - ago);
                two.truth[i.min(two.truth.len() - 1)].1
            };
            let moment = (0..40)
                .map(|i| f64::from(i) * 0.008)
                .min_by(|a, b| {
                    let off = |ago: f64| was(ago).distance(other);
                    off(*a).total_cmp(&off(*b))
                })
                .unwrap_or(0.);
            println!(
                "{} {at}: {:.1} m away, {:.2} m over the snow, as they were {:.0} ms ago, seen {:.2}",
                scene.name,
                other.distance(s.com),
                other.y - game.ride.hill.height(other.x, other.z),
                moment * 1e3,
                renderer.others.first().map_or(0., |o| o.fade),
            );
            let both = (other.distance(s.com) < 12.).then_some(s.com);
            let views = [("side", both), ("near", None)];
            for (name, own) in views {
                let view = beside(game, other, own);
                // It sees them from the side, so nobody is in the way.
                let fade = renderer.others.first().map(|o| o.fade);
                if name == "near" {
                    renderer.others.iter_mut().for_each(|o| o.fade = 1.);
                }
                for _ in 0..3 {
                    renderer.camera_cut();
                    renderer.draw(gpu, &target, size, &mut game.ride, &s, view);
                }
                if let Some(fade) = fade {
                    renderer.others.iter_mut().for_each(|o| o.fade = fade);
                }
                save(&file(name), extent, &read_pixels(gpu, texture, extent))?;
            }
            renderer.camera_cut();
        }
    }
    Ok(())
}

/// The cost of deep snow for two. What is thrown stays in the air, so the same six
/// seconds are skied in turn alone, with a friend who throws nothing, and with one who
/// does. One's own skis do not feel the tracks here, so all are the same run.
fn stretches(
    two: &mut Two,
    place: &firn_world::Mountain,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    const FRAMES: usize = 360;
    let scene = SCENES
        .iter()
        .find(|s| s.name == "powder")
        .ok_or("no scene")?;
    let target = texture.create_view(&Default::default());
    let size = [texture.width(), texture.height()];
    let wait = || {
        (gpu.device.poll(wgpu::PollType::wait_indefinitely()))
            .map(drop)
            .map_err(|e| e.to_string())
    };
    two.felt = false;
    let names = ["alone", "a friend without spray", "a friend with spray"];
    // Frame by frame, all rounds of each way.
    let mut all = vec![[const { Vec::<[f64; 2]>::new() }; 3]; FRAMES];
    let mut thrown = [(0, 0.); 2];
    let add = |to: &mut (usize, f64), items: &[(f64, firn_sim::snow::Thrown)]| {
        to.0 += items.len();
        to.1 += items.iter().map(|(_, t)| t.parcel.mass).sum::<f64>();
    };
    for round in 0..12 {
        let way = [0, 1, 2, 2, 1, 0][round % 6];
        two.start(place, scene)?;
        (0..30).for_each(|_| two.frame());
        for costs in &mut all {
            two.frame();
            let game = &mut two.games[0];
            super::follow_session(&mut renderer.cfg, game.render_cfg);
            let (clear, mut spray) = game.take_pending_spray();
            add(&mut thrown[0], &spray);
            let theirs = two.nets[0].spray(game);
            if way == 2 {
                add(&mut thrown[1], &theirs);
                spray.extend(theirs);
            }
            renderer.emit_spray(gpu, &*game.ride.hill, clear, &spray);
            let shown = two.nets[0].shown(game);
            renderer.others = if way > 0 { shown } else { vec![] };
            let (s, view) = (game.last_snapshot.clone(), game.view());
            renderer.timer = crate::timing::Timer::new(&gpu.device);
            let began = Instant::now();
            renderer.draw(gpu, &target, size, &mut game.ride, &s, view);
            let cpu = began.elapsed().as_secs_f64() * 1e3;
            wait()?;
            let mut timer = renderer.timer.take().ok_or("no clock")?;
            timer.resolve_ready(gpu);
            wait()?;
            if let Some(span) = timer.span_ms() {
                costs[way].push([cpu, f64::from(span)]);
            }
        }
    }
    println!(
        "throws and kg: own in 12 rounds {:.0?}, of the friend in 4 {:.0?}",
        thrown[0], thrown[1]
    );
    for (kind, what) in ["processor", "graphics"].iter().enumerate() {
        // The median of all rounds for each frame, and then the thickest second.
        let costs = |way: usize| -> Vec<f64> {
            (all.iter().map(|c| &c[way]).filter(|c| !c.is_empty()))
                .map(|c| {
                    let mut v: Vec<f64> = c.iter().map(|v| v[kind]).collect();
                    v.sort_by(f64::total_cmp);
                    v[v.len() / 2]
                })
                .collect()
        };
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
        for (way, name) in names.iter().enumerate() {
            let v = costs(way);
            let second = v.windows(60).map(mean).fold(0., f64::max);
            let most = v.iter().copied().fold(0., f64::max);
            println!(
                "{what}, {name}: mean {:.2} ms, dearest second {second:.2}, dearest frame {most:.2}",
                mean(&v)
            );
        }
    }
    Ok(())
}

/// The cost of a frame with the other skier three metres away, against the same
/// frame without.
///
/// What they throw stays in the air, so with `TIMES=spray` whole stretches are skied
/// in turn with a friend, with one who throws nothing, and alone.
fn times(
    two: &mut Two,
    place: &firn_world::Mountain,
    out: &Path,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    let target = texture.create_view(&Default::default());
    let size = [texture.width(), texture.height()];
    let mut table = String::from("with,net_ms,cpu_ms,gpu_ms,whole_ms\n");
    let mut all: [[Vec<f64>; 4]; 2] = Default::default();
    let wait = || {
        (gpu.device.poll(wgpu::PollType::wait_indefinitely()))
            .map(drop)
            .map_err(|e| e.to_string())
    };
    let mut frame = 0;
    while frame < 1500 {
        if frame % 300 == 0 {
            two.start(place, &SCENES[0])?;
            // Clothes are made and buffers have settled before it counts.
            (0..60).for_each(|_| two.frame());
        }
        frame += 1;
        two.frame();
        let game = &mut two.games[0];
        super::follow_session(&mut renderer.cfg, game.render_cfg);
        let (clear, spray) = game.take_pending_spray();
        renderer.emit_spray(gpu, &*game.ride.hill, clear, &spray);
        let began = Instant::now();
        let shown = two.nets[0].shown(game);
        let net = two.took + began.elapsed().as_secs_f64() * 1e3;
        let with = !shown.is_empty();
        let (s, view) = (game.last_snapshot.clone(), game.view());
        // The same moment twice, and who comes first takes turns.
        for with in [frame % 2 == 0, frame % 2 == 1].map(|w| w && with) {
            renderer.others = if with { shown.clone() } else { vec![] };
            renderer.timer = crate::timing::Timer::new(&gpu.device);
            let began = Instant::now();
            renderer.draw(gpu, &target, size, &mut game.ride, &s, view);
            let cpu = began.elapsed().as_secs_f64() * 1e3;
            wait()?;
            let whole = began.elapsed().as_secs_f64() * 1e3;
            let mut timer = renderer.timer.take().ok_or("no clock")?;
            timer.resolve_ready(gpu);
            wait()?;
            let Some(span) = timer.span_ms().filter(|_| frame > 60) else {
                continue;
            };
            let row = [if with { net } else { 0. }, cpu, f64::from(span), whole];
            let cells = row.map(|v| format!("{v:.4}")).join(",");
            writeln!(table, "{},{cells}", u8::from(with)).map_err(|e| e.to_string())?;
            for (all, v) in all[usize::from(with)].iter_mut().zip(row) {
                all.push(v);
            }
        }
    }
    for (name, rows) in ["alone", "with a friend"].iter().zip(&mut all) {
        let count = rows[0].len();
        let shares = rows.each_mut().map(|v| {
            v.sort_by(f64::total_cmp);
            let at = |share: f64| v.get((count as f64 * share) as usize).copied();
            format!("{:.3}/{:.3}", at(0.5).unwrap_or(0.), at(0.95).unwrap_or(0.))
        });
        println!(
            "{name}, {count} frames, median/95 % ms: net {}, cpu {}, gpu {}, whole {}",
            shares[0], shares[1], shares[2], shares[3]
        );
    }
    std::fs::write(out.join("partner-times.csv"), table).map_err(|e| e.to_string())
}
