//! Robots go for every rail of the garden. Prints how it went.
//!
//! `cargo run --release -p firn-world --example rails` for the table,
//! `TURNS=1` for a line on every way to turn and to pop on every rail, forward and in
//! switch, to both sides, `TURNS=Pop` for those with that in their name,
//! `TRACE=3 AIM=5 ASIDE=0.2 PACE=1 TRICK=1 SIDE=-1 SWITCH=1` for one try, tick by tick,
//! see [`Entry::from_env`]. `PLACE=sidetrack` picks another place than the park,
//! `PLACE=firn,paperwood` some of them and `PLACE=all` every one that has rails.
use firn_sim::glam::DVec3;
use firn_sim::snapshot::SkierMode;
use firn_sim::terrain::Terrain;
use firn_world::World;
use firn_world::rails::trial::{EVER, Entry, Flick, Steer, Told, Trick, attempt, pace};

fn trace(garden: &World, index: usize) {
    let entry = Entry::from_env().expect("a try");
    let every = std::env::var("EVERY").ok().and_then(|v| v.parse().ok());
    let every: u64 = every.unwrap_or(25);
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
/// exit, whether it fell, how it rode away, twist of the waist, hardest push, whether it
/// came down on the rail again, seconds in the air after it, degrees turned there, and
/// metres to the left of it on the way down.
fn turns(garden: &World, place: &str, only: &str) {
    let holds = [0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0, 1.1, 1.2, EVER];
    // Thumbs that move up to 0.1 s apart: the left one is over from there to there, s
    // after the flick. The first is a pop without it, those from half a second before
    // pop out of a spin.
    let over = [
        (0.0, 0.0),
        (-0.5, -0.1),
        (-0.5, -0.08),
        (-0.5, -0.06),
        (-0.5, 0.06),
        (-0.5, 0.08),
        (-0.5, 0.1),
        (-0.5, 0.2),
        (-0.5, 0.3),
        (-0.5, EVER),
        (-0.1, 0.1),
        (-0.08, 0.1),
        (-0.06, 0.1),
        (0.0, 0.15),
        (0.06, 0.2),
        (0.08, 0.2),
        (0.1, 0.2),
        (0.0, EVER),
    ];
    let pops = over.into_iter().flat_map(|(from, to)| {
        let flick = Flick::over(from, to);
        [(EVER, false), (0.06, false), (EVER, true)].map(|(load, late)| {
            Trick::Pop(Flick {
                load,
                late,
                ..flick
            })
        })
    });
    // Only steering, or already turning: from before the rail, or from just after the touch.
    let steers = [
        (0.2, 0.1, 1.0),
        (0.2, 0.25, 1.0),
        (0.2, EVER, 0.55),
        (0.2, EVER, 1.0),
        (-0.03, 0.42, 1.0),
        (-0.1, 0.3, 1.0),
        (-0.03, EVER, 1.0),
        (-0.1, EVER, 1.0),
    ];
    let steers = steers.map(|(from, to, far)| {
        let over = [from, to];
        Trick::Steer(Steer { over, far })
    });
    let tricks: Vec<_> = [Trick::Glide]
        .into_iter()
        .chain([1, 2, 4].map(Trick::Taps))
        .chain([Trick::There])
        .chain(holds.map(Trick::Hold))
        .chain([0.0, 0.2, 0.4, EVER].map(Trick::PopIn))
        .chain(pops)
        .chain(steers)
        .collect();
    let tricks = tricks.into_iter().map(|trick| (trick, name(trick)));
    let tricks: Vec<_> = tricks.filter(|(_, name)| name.contains(only)).collect();
    let ways = [(false, -1.0), (false, 1.0), (true, -1.0), (true, 1.0)];
    let tries: Vec<_> = (0..garden.rails().len())
        .flat_map(|i| tricks.iter().map(move |t| (i, t)))
        .flat_map(|(i, t)| ways.map(|way| (i, t, way)))
        .collect();
    let go = |&(i, (trick, name), (switch, side)): &(usize, &(Trick, String), (bool, f64))| {
        let entry = Entry {
            switch,
            trick: *trick,
            side,
            ..Entry::default()
        };
        let rail = &garden.rails()[i];
        let t = attempt(garden, i, &entry, |_, _| ());
        let reached = t.on.map_or(0.0, |on| (on + t.slid) / rail.length());
        let exit = t.exit.map_or("-".into(), |e| format!("{e:?}"));
        format!(
            "{place},{},{},{:.1},{:.1},{},{name},{side},{},{reached:.2},{:.0},{:.0},{exit},{},{},{:.0},{:.1},{},{:.2},{:.0},{:.2}",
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
            u8::from(t.again),
            t.air,
            t.out,
            t.beside,
        )
    };
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get().clamp(1, 12));
    let mut lines: Vec<(usize, String)> = std::thread::scope(|scope| {
        let (tries, go) = (&tries, &go);
        let jobs: Vec<_> = (0..threads)
            .map(|k| {
                let mine = tries.iter().enumerate().skip(k).step_by(threads);
                scope.spawn(move || mine.map(|(n, t)| (n, go(t))).collect::<Vec<_>>())
            })
            .collect();
        jobs.into_iter().flat_map(|j| j.join().unwrap()).collect()
    });
    lines.sort_by_key(|(n, _)| *n);
    for (_, line) in lines {
        println!("{line}");
    }
}

/// What the lines of [`turns`] call a trick.
fn name(trick: Trick) -> String {
    let flick = match trick {
        Trick::Pop(flick) => flick,
        Trick::Steer(Steer { over, far }) => {
            let late = if over[0] < 0.0 {
                format!(" from {}", -over[0])
            } else {
                String::new()
            };
            return format!("Steer {far}{late} until {}", over[1]);
        }
        _ => return format!("{trick:?}"),
    };
    let load = if flick.load < EVER { "quick " } else { "" };
    let at = if flick.late { "end" } else { "middle" };
    let [from, to] = flick.over;
    format!("{load}Pop {at} {from} to {to}")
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
    let places = std::env::var("PLACE").unwrap_or("park".into());
    let places: Vec<_> = if places == "all" {
        let all = firn_world::mountains().iter();
        all.map(|m| m.id.as_str()).collect()
    } else {
        places.split(',').collect()
    };
    for place in places {
        ride(place);
    }
}

fn ride(place: &str) {
    let mountain = firn_world::mountain(place).expect("a place from data/mountains");
    let mut garden = World::build(mountain).unwrap();
    if garden.rails().is_empty() {
        return;
    }
    garden.apply_conditions(&firn_sim::weather::presets()[0], &Default::default());
    if let Ok(only) = std::env::var("TURNS") {
        return turns(&garden, place, if only == "1" { "" } else { &only });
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
        "{:18} {:>5} | normal: on  reach  end fell | rough: on  reach  end fell | wild: on  reach  end fell | tricks: tap pop side spin",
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
                            let all = Trick::all();
                            let tricks = [1, 2, 3, 5].map(|k| trick(all[k]));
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
