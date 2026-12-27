//! Coast every marked line with both sticks and triggers released.
//! `cargo run --release -p firn-world --example flats`
//! PLACE=stormglass,kiln, WEATHER=0 and SKI=Compact select a subset or setup.
//! SPLITS=1 prints 100 m sections alongside the totals.
//!
//! Neutral skis don't follow bends. Put them back on the line at the same
//! speed if they stray 10 m. Count falls and stalls separately, then sample
//! the remaining terrain from 14 m/s. This measures glide, not completion.

mod place;

use firn_sim::{
    sim::{Setup, Sim, Spawn, TICK},
    ski::SkiPreset,
    snow::SnowTuning,
    terrain::Terrain,
    weather::presets,
};
use firn_world::{World, mountains};
use glam::DVec3;

#[derive(Clone, Copy, Default)]
struct Coast {
    ticks: usize,
    below: [usize; 2],
    returns: usize,
    falls: usize,
    stalls: usize,
}

impl Coast {
    fn count(&mut self, speed: f64) {
        self.ticks += 1;
        self.below[0] += usize::from(speed < 10.);
        self.below[1] += usize::from(speed < 14.);
    }

    fn add(&mut self, other: Self) {
        self.ticks += other.ticks;
        self.below[0] += other.below[0];
        self.below[1] += other.below[1];
        self.returns += other.returns;
        self.falls += other.falls;
        self.stalls += other.stalls;
    }

    fn print(&self, place: &str, label: &str, section: &str) {
        let seconds = |ticks: usize| ticks as f64 * TICK;
        println!(
            "{place},{label},{section},{:.3},{:.3},{:.3},{},{},{}",
            seconds(self.ticks),
            seconds(self.below[0]),
            seconds(self.below[1]),
            self.returns,
            self.falls,
            self.stalls
        );
    }
}

fn coast(world: &World, index: usize, setup: Setup, splits: bool) -> Coast {
    let m = world.mountain();
    let d = &world.drop_points()[index];
    let line: Vec<_> = std::iter::once((d.position.x, d.position.z))
        .chain(m.route(index))
        .collect();
    let mut bins = vec![Coast::default(); line.len().div_ceil(100)];
    let start = m.courses.iter().find(|c| c.plan.drop == index).map_or(
        Spawn {
            x: d.position.x,
            z: d.position.z,
            heading: d.facing.with_y(0.).normalize_or(DVec3::Z),
            speed: 2.5,
        },
        |c| c.spawn(),
    );
    let mut sim = Sim::new(world, start, setup);
    let mut at = 0;
    let mut idle = 0;
    while at + 1 < line.len() {
        // Sample progress every 20 ms. Give a slow skier five seconds
        // without a metre of progress before calling it a stall.
        let bin = &mut bins[at / 100];
        for _ in 0..20 {
            sim.step(world, &Default::default());
            bin.count(sim.snapshot().velocity.length());
            if sim.fall().is_some() {
                break;
            }
        }
        let s = sim.snapshot();
        let p = s.com;
        let prev = at;
        place::aim_ahead(&line, &mut at, p.x, p.z);
        idle = if at == prev { idle + 1 } else { 0 };
        let (x, z) = line[at];
        let speed = if sim.fall().is_some() || idle >= 250 {
            bin.falls += usize::from(sim.fall().is_some());
            bin.stalls += usize::from(idle >= 250);
            at = (at + 20).min(line.len() - 1);
            idle = 0;
            14.
        } else if (p.x - x).hypot(p.z - z) > 10. {
            bin.returns += 1;
            s.velocity.length()
        } else {
            continue;
        };
        let (x, z) = line[at];
        let (a, b) = line[(at + 15).min(line.len() - 1)];
        let heading = DVec3::new(a - x, 0., b - z).normalize_or(DVec3::Z);
        sim = Sim::new(
            world,
            Spawn {
                x,
                z,
                heading,
                speed,
            },
            setup,
        );
    }
    let mut total = Coast::default();
    for (i, bin) in bins.iter().enumerate() {
        total.add(*bin);
        if splits {
            let at = i * 100;
            let end = (at + 100).min(line.len() - 1);
            let height = |(x, z)| world.height(x, z);
            let pitch = ((height(line[at]) - height(line[end])) / (end - at).max(1) as f64)
                .atan()
                .to_degrees();
            bin.print(&m.id, &d.name, &format!("{at},{pitch:.1}"));
        }
    }
    total
}

fn main() {
    let places = std::env::var("PLACE").ok();
    let splits = std::env::var_os("SPLITS").is_some();
    let weather = std::env::var("WEATHER").unwrap_or_else(|_| "0".into());
    let preset = &presets()[weather.parse::<usize>().expect("weather index")];
    let ski: SkiPreset =
        ron::from_str(&std::env::var("SKI").unwrap_or_else(|_| "AllMountain".into()))
            .expect("ski preset");
    let setup = Setup::in_weather(ski, preset);
    eprintln!("{} on {}", ski.name(), preset.name);
    println!("place,line,metres,pitch,seconds,below10,below14,returns,falls,stalls");
    for m in mountains() {
        if places
            .as_ref()
            .is_some_and(|ids| !ids.split(',').any(|id| id == m.id))
        {
            continue;
        }
        let mut world = World::build(m).expect("mountain");
        world.apply_conditions(preset, &SnowTuning::default());
        let mut total = Coast::default();
        std::thread::scope(|scope| {
            let world = &world;
            let jobs: Vec<_> = (0..m.drops.len())
                .map(|i| scope.spawn(move || coast(world, i, setup, splits)))
                .collect();
            for (i, job) in jobs.into_iter().enumerate() {
                let r = job.join().unwrap();
                r.print(&m.id, &m.drops[i].name, ",");
                total.add(r);
            }
        });
        total.print(&m.id, "TOTAL", ",");
    }
}
