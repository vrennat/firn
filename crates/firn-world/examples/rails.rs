//! Robots go for every rail of the garden. Prints how it went.
//!
//! `cargo run --release -p firn-world --example rails` for the table,
//! `TURNS=1` for a line on every way to turn on every rail, forward and in switch, to
//! both sides, `TRACE=3 AIM=5 ASIDE=0.2 PACE=1 TRICK=1 SIDE=-1 SWITCH=1` for one try,
//! tick by tick. `PLACE=sidetrack` picks another place than the park.
use firn_sim::glam::DVec3;
use firn_sim::ski::SkiPreset;
use firn_sim::snapshot::SkierMode;
use firn_sim::terrain::Terrain;
use firn_world::World;
use firn_world::rails::trial::{Entry, Told, Trick, attempt, pace};

fn trace(garden: &World, index: usize) {
    let number = |name: &str, or: f64| {
        std::env::var(name)
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(or)
    };
    let entry = Entry {
        pace: number("PACE", 1.0),
        aside: number("ASIDE", 0.0),
        aim: number("AIM", 0.0),
        switch: number("SWITCH", 0.0) > 0.0,
        trick: match number("HOLD", 0.0) {
            0.0 => Trick::ALL[number("TRICK", 0.0) as usize],
            long => Trick::Hold(long),
        },
        side: number("SIDE", 1.0),
        ski: SkiPreset::ALL[number("SKI", 1.0) as usize],
    };
    let every = number("EVERY", 25.0) as u64;
    let rail = &garden.rails()[index];
    println!("{} {entry:?}", rail.plan.name);
    println!(
        "   ms mode     s   side  high   yaw  hips chest  lean  speed |  load     | w    | leg         | snow load   | body up, left, ahead"
    );
    let told = attempt(garden, index, &entry, |sim, _| {
        let s = sim.snapshot();
        let g = &sim.skier.grind;
        if s.mode == SkierMode::Crashed {
            // What the simulation judges a fall by, to see which of them it was.
            let k = &sim.skier;
            let twist = k.pelvis.pose.q.conjugate() * k.upper.pose.q;
            println!(
                "fell: {:?}, waist {:.0}, chest off hips {:.0}, lean {:.2}, knock {:.1}, torque on the skis {:.0?}",
                s.events,
                2.0 * twist.y.atan2(twist.w).to_degrees(),
                (k.pelvis.pose.up().angle_between(k.upper.pose.up())).to_degrees(),
                k.control.sense.lean,
                g.blow,
                k.skis.each_ref().map(|i| i.report.torque),
            );
        }
        if s.tick % every != 0 && g.moment.is_none() {
            return;
        }
        let feet = (sim.skier.feet[0].pose.p + sim.skier.feet[1].pose.p) * 0.5;
        let along = rail.nearest(feet, None);
        let f = rail.at(along);
        let off = feet - f.p;
        let way = |d: DVec3| d.dot(f.left).atan2(d.dot(f.along)).to_degrees();
        let body = s.com - feet;
        println!(
            "{:5} {:5} {:6.2} {:6.2} {:5.2} {:5.0} {:5.0} {:5.0} {:5.2} {:6.2} | {:4.0} {:4.0} | {:.2} | {:.2} {:.2} | {:4.0} {:4.0} | {:.2} {:5.2} {:5.2} {:?}",
            s.tick,
            format!("{:?}", g.mode),
            along,
            off.dot(f.left),
            off.dot(f.up),
            way(sim.skier.feet[0].pose.forward()),
            way(sim.skier.pelvis.pose.forward()),
            way(sim.skier.upper.pose.forward()),
            s.grind.sway,
            s.velocity.length(),
            g.load[0],
            g.load[1],
            g.weight,
            sim.skier.legs[0].length,
            sim.skier.legs[1].length,
            s.skis[0].load,
            s.skis[1].load,
            body.dot(f.up),
            body.dot(f.left),
            body.dot(f.along),
            g.moment,
        );
    });
    println!("{told:?}");
}

/// One line for each try: place, rail, narrow, length, m/s, entry, trick, side, whether it
/// got on, share of the rail it reached, degrees turned, degrees off straight at the end,
/// exit, whether it fell, how it rode away, twist of the waist and hardest push.
fn turns(garden: &World, place: &str) {
    use firn_world::rails::trial::EVER;
    let holds = [0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0, 1.1, 1.2, EVER];
    let tricks: Vec<_> = [Trick::Glide, Trick::Pop, Trick::PopAside, Trick::StepOff]
        .into_iter()
        .chain([1, 2, 4].map(Trick::Taps))
        .chain([Trick::There])
        .chain(holds.map(Trick::Hold))
        .chain([0.0, 0.2, 0.4, EVER].map(Trick::PopIn))
        .collect();
    let (tricks, rails) = (&tricks, garden.rails());
    let go = move |k: usize| {
        let mut lines = Vec::new();
        for (i, rail) in rails.iter().enumerate().skip(k).step_by(6) {
            for (n, &trick) in tricks.iter().enumerate() {
                for (switch, side) in [(false, -1.0), (false, 1.0), (true, -1.0), (true, 1.0)] {
                    let entry = Entry {
                        switch,
                        trick,
                        side,
                        ..Entry::default()
                    };
                    let t = attempt(garden, i, &entry, |_, _| ());
                    let reached = t.on.map_or(0.0, |on| (on + t.slid) / rail.length());
                    let exit = t.exit.map_or("-".into(), |e| format!("{e:?}"));
                    let line = format!(
                        "{place},{},{},{:.1},{:.1},{},{trick:?},{side},{},{reached:.2},{:.0},{:.0},{exit},{},{},{:.0},{:.1}",
                        rail.plan.name,
                        u8::from(rail.narrow()),
                        rail.length(),
                        t.speed[0],
                        if switch { "switch" } else { "regular" },
                        u8::from(t.on.is_some()),
                        t.turned,
                        t.skew,
                        u8::from(t.fell.is_some()),
                        match (t.away, t.backward) {
                            (false, _) => "-",
                            (_, true) => "switch",
                            _ => "forward",
                        },
                        t.wrung,
                        t.load,
                    );
                    lines.push((i, n, line));
                }
            }
        }
        lines
    };
    let mut lines: Vec<_> = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..6).map(|k| scope.spawn(move || go(k))).collect();
        jobs.into_iter().flat_map(|j| j.join().unwrap()).collect()
    });
    lines.sort_by_key(|(i, n, _)| (*i, *n));
    for (.., line) in lines {
        println!("{line}");
    }
}

/// What a millisecond of skiing costs: on open snow in the lane next to the
/// garden, before its rails, and on one.
fn time(garden: &World) {
    let mut spent = [0.0; 3];
    let mut ticks = [0_u32; 3];
    let mut worst: f64 = 0.0;
    for index in 0..garden.rails().len() {
        let mut last = std::time::Instant::now();
        attempt(garden, index, &Entry::default(), |sim, _| {
            let g = &sim.skier.grind;
            let lip = garden.rails()[index].lip();
            let ahead = lip.top.z - sim.skier.pelvis.pose.p.z;
            let k = if g.weight > 0.0 {
                2
            } else {
                usize::from(ahead < lip.run)
            };
            let now = std::time::Instant::now();
            let took = (now - last).as_secs_f64() * 1.0e6;
            spent[k] += took;
            worst = worst.max(took);
            ticks[k] += 1;
            last = now;
        });
    }
    for (name, (s, n)) in ["slope", "lip", "rail"].iter().zip(spent.iter().zip(ticks)) {
        println!("{name:7} {:6.1} us a tick over {n} ticks", s / f64::from(n));
    }
    println!("slowest tick {worst:.0} us");
}

struct Row {
    got_on: usize,
    slid: f64,
    end: usize,
    fell: usize,
    of: usize,
}

fn sum(told: &[Told], length: f64) -> Row {
    let on: Vec<_> = told.iter().filter(|t| t.on.is_some()).collect();
    Row {
        got_on: on.len(),
        slid: on
            .iter()
            .map(|t| (t.slid + t.on.unwrap_or(0.0)) / length)
            .sum::<f64>()
            / on.len().max(1) as f64,
        end: on
            .iter()
            .filter(|t| t.exit == Some(firn_sim::grind::Exit::End))
            .count(),
        fell: told.iter().filter(|t| t.fell.is_some()).count(),
        of: told.len(),
    }
}

fn main() {
    let place = std::env::var("PLACE").unwrap_or("park".into());
    let mountain = firn_world::mountain(&place).expect("a place from data/mountains");
    let mut garden = World::build(mountain).unwrap();
    garden.apply_conditions(&firn_sim::weather::presets()[0], &Default::default());
    if std::env::var("TURNS").is_ok() {
        return turns(&garden, &place);
    }
    if std::env::var("TIME").is_ok() {
        return time(&garden);
    }
    if let Some(index) = std::env::var("TRACE").ok().and_then(|v| v.parse().ok()) {
        return trace(&garden, index);
    }
    let run = |index: usize, entries: &[Entry]| -> Vec<Told> {
        entries
            .iter()
            .map(|e| {
                let go = || attempt(&garden, index, e, |_, _| ());
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(go)).unwrap_or_else(|_| {
                    println!("{index} {e:?} BROKE");
                    Told::default()
                })
            })
            .collect()
    };
    println!(
        "{:18} {:>5} | normal: on  reach  end fell | rough: on  reach  end fell | wild: on  reach  end fell | tricks: tap pop side hold",
        "rail", "m/s"
    );
    let count = garden.rails().len();
    let rows: Vec<_> = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..5)
            .map(|k| {
                let run = &run;
                scope.spawn(move || {
                    (k..count)
                        .step_by(5)
                        .map(|i| {
                            let trick = |trick| {
                                let e = [0.9, 1.0, 1.1].map(|pace| Entry {
                                    pace,
                                    trick,
                                    ..Entry::default()
                                });
                                run(i, &e)
                            };
                            let tricks =
                                [Trick::Taps(1), Trick::Pop, Trick::PopAside, Trick::StepOff]
                                    .map(trick);
                            {
                                let runs = [Entry::normal(), Entry::rough(), Entry::wild()];
                                (i, runs.map(|e| run(i, &e)), tricks)
                            }
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        jobs.into_iter().flat_map(|j| j.join().unwrap()).collect()
    });
    let mut rows = rows;
    rows.sort_by_key(|r| r.0);
    let mut all = [[0usize; 3]; 3];
    for (i, runs, tricks) in &rows {
        let rail = &garden.rails()[*i];
        let length = rail.length();
        let sums = [0, 1, 2].map(|k| sum(&runs[k], length));
        for (k, r) in sums.iter().enumerate() {
            all[k][0] += r.got_on;
            all[k][1] += r.fell;
            all[k][2] += r.of;
        }
        let show = |t: &Vec<Told>| {
            let fell = t.iter().filter(|t| t.fell.is_some()).count();
            let on = t.iter().filter(|t| t.on.is_some()).count();
            format!("{on}/{fell}f")
        };
        let row = |r: &Row| {
            format!(
                "{:2}/{:2} {:4.0}%  {:3}  {:3}",
                r.got_on,
                r.of,
                100.0 * r.slid,
                r.end,
                r.fell
            )
        };
        println!(
            "{i:2} {:15} {:5.1} |  {} | {}",
            rail.plan.name,
            pace(&garden, rail.at(0.0).p.x, rail.at(0.0).p.z),
            sums.iter().map(row).collect::<Vec<_>>().join(" |  "),
            tricks.iter().map(show).collect::<Vec<_>>().join(" "),
        );
    }
    for (name, [on, fell, of]) in ["normal", "rough", "wild"].iter().zip(all) {
        println!("{name}: on {on}/{of}, fell {fell}/{of}");
    }
}
