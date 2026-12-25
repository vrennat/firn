//! Falls, one by one and always the same, to look at.
//!
//! `RUNS=a.csv,b.csv firn-app --capture falls --out DIR` skis logged runs again and
//! writes down how each fall in them began, one file for each.
//!
//! `FALL=DIR/a.ron,DIR/b.ron firn-app --capture fall --out DIR` lets the skier fall
//! again from there and puts the pictures of a fall on one sheet:
//!
//! | Variable | Meaning |
//! | --- | --- |
//! | `EYE` | Camera views with commas between them: one of the game by name, or `side`, `other`, `front`, which stand still beside the fall and only turn |
//! | `FROM`, `STEP`, `COUNT` | First picture, s after the first wrong touch, seconds from one to the next, and how many |
//! | `COLUMNS` | Pictures in a row |
//! | `PRESS` | The player presses a button this long after the fall began, s |
//!
//! `--capture fall-score` takes the same falls and draws nothing. It prints what is
//! wrong with each of them, and with what the camera of `EYE` sees of it.
use super::{Camera, Gpu, Renderer, Ride, read_pixels, skier::Sheet};
use crate::{
    camera::{Mode, View},
    game::{WeatherKey, loader::load_or_build},
    ride::place_of,
    runlog::Run,
};
use firn_sim::{
    crash::{CrashStart, trial::Seen},
    input::{Buttons, InputFrame},
    sim::{Setup, Spawn, TICK},
    skier::SkierTuning,
    snapshot::{SimEvent, SkierMode, Snapshot},
    snow::SnowTuning,
    test_hill::Lane,
};
use glam::{DVec2, DVec3};
use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, path::Path};

/// Ticks in a drawn frame at 60 frames a second, and how many of them show the
/// skier before the fall.
const TICKS: usize = 16;
const LEAD: usize = 36;

/// How a fall began.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Fall {
    pub place: String,
    pub weather: Option<WeatherKey>,
    pub setup: Setup,
    pub skier: SkierTuning,
    pub snow: SnowTuning,
    /// Seconds into the run.
    pub time: f64,
    pub start: CrashStart,
    /// The frames before it.
    pub lead: Vec<Snapshot>,
}

impl Fall {
    pub fn read(path: &str) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        ron::from_str(&text).map_err(|e| format!("{path}: {e}"))
    }

    /// The hill it happened on, with the skier on their feet nearby.
    pub fn ride(&self) -> Result<Ride, String> {
        let at = self.start.pelvis.pose.p;
        let spawn = Spawn {
            x: at.x + 30.,
            z: at.z,
            heading: DVec3::Z,
            speed: 0.,
        };
        let (setup, skier, snow) = (self.setup, self.skier.clone(), self.snow.clone());
        let Some(key) = &self.weather else {
            let mut ride = Ride::real_test_hill(Lane::Groomed, setup, skier.clone(), snow.clone());
            ride.reset_sim(Spawn { x: at.x, ..spawn }, setup, skier, snow);
            return Ok(ride);
        };
        let place = place_of(&self.place, true);
        let place = crate::runlog::recorded_place(place).ok_or("unknown place")?;
        let world = load_or_build(&place, &key.preset(), &snow)?;
        Ok(Ride::real_mountain(world, spawn, setup, skier, snow))
    }
}

fn set(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn number(name: &str, plain: f64) -> Result<f64, String> {
    set(name).map_or(Ok(plain), |v| {
        v.parse().map_err(|_| format!("{name} is a number"))
    })
}

/// Skis the runs again and writes down how each fall began.
pub(super) fn collect(out: &Path) -> Result<(), String> {
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    for file in set("RUNS").ok_or("set RUNS")?.split(',') {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
        let run = Run::parse(&text)?;
        let h = &run.header;
        let first = run.legs.first().ok_or("the run is empty")?.0.spawn;
        let mut ride = match h.mountain()? {
            Some((place, key)) => {
                let world = load_or_build(&place, &key.preset(), &h.snow)?;
                Ride::real_mountain(world, first, h.setup, h.skier.clone(), h.snow.clone())
            }
            None => Ride::real_test_hill(Lane::Groomed, h.setup, h.skier.clone(), h.snow.clone()),
        };
        let name = Path::new(file).file_stem().unwrap_or_default();
        let name = name.to_string_lossy();
        let name = &name[name.len().saturating_sub(7)..];
        let mut lead: VecDeque<Snapshot> = VecDeque::new();
        for (start, inputs) in &run.legs {
            ride.reset_sim(start.spawn, h.setup, h.skier.clone(), h.snow.clone());
            lead.clear();
            for input in inputs {
                ride.advance(TICK, *input);
                let s = ride.snapshot();
                let fell = |e: &SimEvent| matches!(e, SimEvent::Crash { .. });
                if s.events.iter().any(fell) {
                    let time = s.time;
                    let sim = ride.sim().ok_or("no simulation")?;
                    let fall = Fall {
                        place: h.place.clone(),
                        weather: h.mountain()?.map(|(_, key)| key.clone()),
                        setup: h.setup,
                        skier: h.skier.clone(),
                        snow: h.snow.clone(),
                        time,
                        start: sim.toppled().ok_or("no fall")?,
                        lead: lead.iter().cloned().collect(),
                    };
                    let fall_name = format!("{name}-{time:.1}.ron");
                    eprintln!(
                        "{fall_name}: {:.1} m/s at {:.1} {:.1}",
                        s.velocity.length(),
                        s.com.x,
                        s.com.z
                    );
                    let text = ron::to_string(&fall).map_err(|e| e.to_string())?;
                    std::fs::write(out.join(fall_name), text).map_err(|e| e.to_string())?;
                } else if s.mode != SkierMode::Crashed && s.tick.is_multiple_of(TICKS as u64) {
                    if lead.len() == LEAD {
                        lead.pop_front();
                    }
                    lead.push_back(s.clone());
                }
            }
        }
    }
    Ok(())
}

enum Eye {
    Game(Box<Camera>),
    /// From the middle of the body: along the way, to its left, and up, m.
    Beside([f64; 3], Option<DVec3>),
}

impl Eye {
    fn parse(name: &str) -> Result<Self, String> {
        Ok(match name {
            "side" => Self::Beside([1.5, 6.0, 1.6], None),
            "other" => Self::Beside([1.5, -6.0, 1.6], None),
            "front" => Self::Beside([7.0, 1.5, 1.8], None),
            _ => {
                let mut camera = Camera::default();
                crate::settings::Reload::default().update("camera.ron", &mut camera.cfg);
                camera.set_mode(Mode::named(name).ok_or(format!("unknown view {name}"))?);
                Self::Game(Box::new(camera))
            }
        })
    }

    fn view(&mut self, s: &Snapshot, ride: &Ride, way: DVec3, dt: f64) -> View {
        match self {
            Self::Game(camera) => {
                camera.update(s, &*ride.hill, dt, InputFrame::default(), DVec2::ZERO)
            }
            Self::Beside([along, left, up], at) => {
                let middle = match at {
                    None => s.com,
                    Some(at) => (*at + s.velocity * dt).lerp(s.com, 1. - (-dt * 8.).exp()),
                };
                *at = Some(middle);
                let mut eye = middle + way * *along + DVec3::Y.cross(way) * *left + DVec3::Y * *up;
                eye.y = eye.y.max(ride.hill.height(eye.x, eye.z) + 0.6);
                View {
                    eye,
                    direction: (middle - eye).normalize(),
                    fov: 38.,
                    ..Default::default()
                }
            }
        }
    }
}

/// How well a camera shows a fall.
#[derive(Default)]
struct Shown {
    frames: f64,
    /// Frames with every part of the body in the picture and nothing before it.
    whole: f64,
    /// Nearest to the body and to the snow, m, and fastest turn, degrees/s.
    near: f64,
    low: f64,
    turn: f64,
    last: Option<DVec3>,
}

impl Shown {
    fn note(&mut self, v: &View, s: &Snapshot, ride: &Ride, dt: f64) {
        let seen = |p: DVec3| {
            let inside = |(x, y): (f32, f32)| (0.0..=1.).contains(&x) && (0.0..=1.).contains(&y);
            let free = (1..12).all(|k| {
                let at = v.eye.lerp(p, f64::from(k) / 12.);
                at.y > ride.hill.height(at.x, at.z) - 0.1
            });
            free && v.project_uv(p, 1.6).is_some_and(inside)
        };
        self.frames += 1.;
        self.whole += f64::from(u8::from(s.ragdoll.iter().all(|b| seen(b.p))));
        let near = s.ragdoll.iter().map(|b| b.p.distance(v.eye));
        let near = near.fold(f64::MAX, f64::min);
        let low = v.eye.y - ride.hill.height(v.eye.x, v.eye.z);
        if self.frames == 1. {
            (self.near, self.low) = (near, low);
        }
        (self.near, self.low) = (self.near.min(near), self.low.min(low));
        if let Some(old) = self.last {
            let turn = v.direction.angle_between(old).to_degrees() / dt;
            self.turn = self.turn.max(turn);
        }
        self.last = Some(v.direction);
    }
}

/// Prints what is wrong with each fall and with the picture of it.
pub(super) fn score() -> Result<(), String> {
    let dt = TICK * TICKS as f64;
    let press = number("PRESS", f64::INFINITY)?;
    let view = set("EYE").unwrap_or("chase".into());
    println!(
        "{:18} {:>5} {:>5} {:>6} {:>5} {:>5} {:>6} {:>5} {:>6} {:>5} {:>6} {:>5} {:>5} {:>5} {:>5} {:>5} {:>5}",
        "fall",
        "m/s",
        "up",
        "slide",
        "turns",
        "lost",
        "bent",
        "in",
        "pierce",
        "deep",
        "whip",
        "gain",
        "whole",
        "near",
        "low",
        "deg/s",
        "steep"
    );
    for file in set("FALL").ok_or("set FALL")?.split(',') {
        let fall = Fall::read(file)?;
        let name = Path::new(file).file_stem().unwrap_or_default();
        let mut eye = Eye::parse(&view)?;
        let mut ride = fall.ride()?;
        let sim = ride.sim_mut().ok_or("no simulation")?;
        sim.falls.get_up = press.is_infinite();
        sim.topple(&fall.start);
        let zero = ride.snapshot().time;
        let way = (fall.start.pelvis.velocity.with_y(0.)).normalize_or(DVec3::Z);
        for s in &fall.lead {
            eye.view(s, &ride, way, dt);
        }
        let (mut seen, mut shown) = (Seen::default(), Shown::default());
        let mut hit = "";
        for _ in 0..(14. / dt) as usize {
            for _ in 0..TICKS {
                let since = ride.snapshot().time - zero;
                let mut input = InputFrame::default();
                if (press..press + 0.1).contains(&since) {
                    input.buttons = Buttons::POLE_PUSH;
                }
                ride.advance(TICK, input);
                for e in &ride.snapshot().events {
                    if let SimEvent::ObstacleHit { rock, .. } = e {
                        hit = if *rock { "rock" } else { "tree" };
                    }
                }
            }
            let s = ride.snapshot().clone();
            let v = eye.view(&s, &ride, way, dt);
            let tiles = &ride.sim().ok_or("no simulation")?.tiles;
            seen.note(&s, &*ride.hill, tiles);
            if s.mode != SkierMode::Crashed {
                break;
            }
            // A fall that ends in a heap is no better shown by waiting for ever.
            if seen.time < 4. {
                shown.note(&v, &s, &ride, dt);
            }
        }
        let at = fall.start.pelvis.pose.p;
        println!(
            "{:18} {:5.1} {:5.2} {:6.1} {:5.1} {:5} {:6.1} {:5.1} {:6.1} {:5.1} {:6.1} {:5.1} {:5.0} {:5.1} {:5.2} {:5.0} {:5.0} {hit} {:?}",
            name.to_string_lossy(),
            seen.entry,
            seen.time,
            seen.slide,
            seen.turns,
            seen.lost,
            seen.bent,
            seen.inside * 100.,
            seen.pierced * 100.,
            seen.buried * 100.,
            seen.whip,
            seen.gain,
            100. * shown.whole / shown.frames.max(1.),
            shown.near,
            shown.low,
            shown.turn,
            ride.hill.surface(at.x, at.z).normal().y.acos().to_degrees(),
            seen.deepest,
        );
    }
    Ok(())
}

/// Lets the skier fall again, and puts the pictures on sheets.
pub(super) fn run(
    out: &Path,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    super::daylight(&mut renderer);
    let from = number("FROM", -0.2)?;
    let step = number("STEP", 0.2)?;
    let count = number("COUNT", 12.)? as usize;
    let columns = number("COLUMNS", 4.)? as usize;
    let press = number("PRESS", f64::INFINITY)?;
    let extent = texture.size();
    let target = texture.create_view(&Default::default());
    for file in set("FALL").ok_or("set FALL")?.split(',') {
        let fall = Fall::read(file)?;
        let name = Path::new(file).file_stem().unwrap_or_default();
        let name = name.to_string_lossy();
        for view in set("EYE").unwrap_or("chase,side".into()).split(',') {
            let mut eye = Eye::parse(view)?;
            let mut ride = fall.ride()?;
            for _ in 0..1000 {
                ride.advance(TICK, InputFrame::default());
            }
            let sim = ride.sim_mut().ok_or("no simulation")?;
            sim.falls.get_up = press.is_infinite();
            sim.topple(&fall.start);
            let zero = ride.snapshot().time;
            let way = (fall.start.pelvis.velocity.with_y(0.)).normalize_or(DVec3::Z);
            let dt = TICK * TICKS as f64;
            let mut sheet = Sheet::new(extent, columns);
            renderer.camera_cut();
            let mut shoot = |ride: &mut Ride, s: &Snapshot, since: f64, taken: &mut usize| {
                let view = eye.view(s, ride, way, dt);
                renderer.draw(gpu, &target, [extent.width, extent.height], ride, s, view);
                let wait = gpu.device.poll(wgpu::PollType::wait_indefinitely());
                wait.map_err(|e| e.to_string())?;
                if *taken < count && since > from + step * *taken as f64 - 0.5 * dt {
                    sheet.push(read_pixels(gpu, texture, extent));
                    *taken += 1;
                }
                Ok::<_, String>(())
            };
            let mut taken = 0;
            for (i, s) in fall.lead.iter().enumerate() {
                let since = (i as f64 - fall.lead.len() as f64) * dt;
                let mut s = s.clone();
                s.time = zero + since;
                s.tick = 0;
                shoot(&mut ride, &s, since, &mut taken)?;
            }
            let mut mode = SkierMode::Crashed;
            while taken < count {
                for _ in 0..TICKS {
                    let since = ride.snapshot().time - zero;
                    let mut input = InputFrame::default();
                    if (press..press + 0.1).contains(&since) {
                        input.buttons = Buttons::POLE_PUSH;
                    }
                    ride.advance(TICK, input);
                }
                let s = ride.snapshot().clone();
                let since = s.time - zero;
                if s.mode != mode {
                    mode = s.mode;
                    eprintln!("{name}: {mode:?} after {since:.2} s");
                }
                shoot(&mut ride, &s, since, &mut taken)?;
            }
            sheet.save(&out.join(format!("{name}-{view}.png")))?;
        }
    }
    Ok(())
}
