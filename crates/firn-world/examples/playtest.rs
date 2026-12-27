//! Automated playtest bench across all places in Firn:
//! `cargo run --release -p firn-world --example playtest`
//! Optional `PLACE=supernova,timberyard` filters to specific place ids.
//!
//! For every place this verifies:
//! - World builds cleanly and declared `heights` match built elevation bounds
//! - Park lanes: inter-lane banks (< 64 deg), full robot laps top to a stop below, rails
//! - Curved shapes: seam-free transition into the surrounding hill
//! - Mountains & slope parks: `Pilot` robot skis every drop start-to-finish,
//!   jumps break cleanly over the slope, rails clear the snow, and lifts clear heads

use std::io::Write;
use std::sync::Arc;

mod place;

use firn_sim::input::InputFrame;
use firn_sim::pilot::{Pilot, Plan};
use firn_sim::sim::{Setup, Sim, Spawn, TICK};
use firn_sim::ski::SkiPreset;
use firn_sim::skier::SkierTuning;
use firn_sim::snow::SnowTuning;
use firn_sim::terrain::Terrain;
use firn_sim::walls::{Keys, ride};
use firn_sim::weather::presets;
use firn_world::leaps::WAYS;
use firn_world::park::trial::{lap, share};
use firn_world::rails::trial::{Entry as RailEntry, attempt as rail_attempt};
use firn_world::{Mountain, World, mountains};
use glam::{DVec2, DVec3};

struct Report {
    id: String,
    name: String,
    drops: usize,
    summary: String,
    issues: Vec<String>,
}

fn check_heights(m: &Mountain, w: &World, issues: &mut Vec<String>) {
    let (low, high) = w
        .ground()
        .iter()
        .fold((f32::MAX, f32::MIN), |(a, b), &y| (a.min(y), b.max(y)));
    let (from, to) = m.heights;
    if (f64::from(low) - from).abs() >= 25.0 || (f64::from(high) - to).abs() >= 25.0 {
        issues.push(format!(
            "heights ({from}, {to}) off from built ({low:.0}, {high:.0})"
        ));
    }
}

fn check_starts_and_rails(m: &Mountain, w: &World, issues: &mut Vec<String>) {
    for (i, d) in w.drop_points().iter().enumerate() {
        let mut blocked = false;
        w.obstacles(d.position.x, d.position.z, 20.0, &mut |_| blocked = true);
        if blocked {
            issues.push(format!("drop {} start blocked within 20 m", d.name));
        }
        let (x, z) = m.route(i).last().unwrap();
        let fall = d.position.y - w.height(x, z);
        if fall <= 20.0 {
            issues.push(format!("drop {} only falls {fall:.1} m", d.name));
        }
    }
    for rail in w.rails() {
        let mut s = 0.0;
        let mut bad = None;
        while s <= rail.length() {
            let p = rail.at(s).p;
            let high = p.y - w.surface(p.x, p.z).height;
            if !(0.08..2.6).contains(&high) {
                bad = Some((s, high));
                break;
            }
            s += 0.5;
        }
        if let Some((s, high)) = bad {
            issues.push(format!(
                "rail {} height {high:.2} m at {s:.1} m",
                rail.plan.name
            ));
        }
    }
}

fn check_shapes(w: &World, issues: &mut Vec<String>) {
    let Some(shapes) = w.shapes() else { return };
    for s in &shapes.list {
        let ((x, z), reach) = s.circle();
        let step = 0.5;
        let stride = 6.0;
        let n = (2.0 * reach / stride) as i32;
        'shape: for i in 0..=n {
            let side = f64::from(i) * stride - reach;
            for (dx, dz, from) in [
                (0.0, step, (x + side, z - reach)),
                (step, 0.0, (x - reach, z + side)),
            ] {
                let mut p = from;
                let mut last = w.surface(p.0, p.1);
                for _ in 0..(2.0 * reach / step) as i32 {
                    p = (p.0 + dx, p.1 + dz);
                    let now = w.surface(p.0, p.1);
                    // Only flag seam steps inside this shape's own footprint (not another shape).
                    if !s.covers(p.0, p.1, 2.0) {
                        last = now;
                        continue;
                    }
                    let slope = |sp: &firn_sim::terrain::SurfacePoint| sp.dhdx * dx + sp.dhdz * dz;
                    let (a, b) = (slope(&last), slope(&now));
                    let rise = now.height - last.height;
                    if rise < a.min(b) - 0.24 || rise > a.max(b) + 0.24 {
                        issues.push(format!(
                            "shape {} seam step {rise:.2} m at ({:.0},{:.0})",
                            s.plan.name, p.0, p.1
                        ));
                        break 'shape;
                    }
                    last = now;
                }
            }
        }
    }
}

fn check_scenery_clear(m: &Mountain, w: &World, issues: &mut Vec<String>) {
    // Check solid props (variant == u32::MAX) within 12 m of drop lines and jump corridors.
    for (drop, d) in m.drops.iter().enumerate() {
        let path: Vec<_> = m.route(drop).collect();
        let mut reported = false;
        for (k, &(x, z)) in path.iter().enumerate().step_by(4) {
            if reported {
                break;
            }
            w.obstacles(x, z, 28.0, &mut |o| {
                if !reported && o.variant == u32::MAX {
                    let dist = (o.position.x - x).hypot(o.position.z - z) - o.radius;
                    if dist < 12.0 {
                        issues.push(format!(
                            "solid prop {dist:.1} m from drop {} at {k} m ({:.0},{:.0})",
                            d.name, o.position.x, o.position.z
                        ));
                        reported = true;
                    }
                }
            });
        }
    }
    for jump in m.jumps() {
        let ((jx, jz), (dx, dz)) = m.lip(jump);
        let center = DVec2::new(jx + dx * 15.0, jz + dz * 15.0);
        let mut reported = false;
        w.obstacles(center.x, center.y, 75.0, &mut |o| {
            if !reported && o.variant == u32::MAX {
                let from = DVec2::new(o.position.x - jx, o.position.z - jz);
                let dir = DVec2::new(dx, dz);
                let run = from.dot(dir);
                let side = from.perp_dot(dir).abs();
                if (-40.0..70.0).contains(&run) && side - o.radius < 1.3 * jump.width {
                    issues.push(format!(
                        "solid prop in jump line {} at {} ({run:.0} m past lip)",
                        jump.line, jump.at
                    ));
                    reported = true;
                }
            }
        });
    }
}

fn check_jumps(m: &Mountain, w: &World, issues: &mut Vec<String>) {
    for jump in m.jumps() {
        let ((x, z), (dx, dz)) = m.lip(jump);
        let pitch = |a: f64, b: f64| {
            let y = |d: f64| w.height(x + dx * d, z + dz * d);
            ((y(a) - y(b)) / (b - a)).atan().to_degrees()
        };
        let edge = pitch(0.0, 4.0) - pitch(-4.0, 0.0);
        if edge <= 9.0 {
            issues.push(format!(
                "jump line {} at {} lip break only {edge:.1} deg",
                jump.line, jump.at
            ));
        }
    }
}

fn descend_drop(w: &World, m: &Mountain, idx: usize) -> (f64, usize, f64, f64) {
    let d = &w.drop_points()[idx];
    let path: Vec<_> = m.route(idx).collect();
    let start = Spawn {
        x: d.position.x,
        z: d.position.z,
        heading: d.facing.with_y(0.0).normalize_or(DVec3::Z),
        speed: 2.5,
    };
    let setup = Setup::default();
    let mut sim = Sim::with_tuning(w, start, setup, SkierTuning::default());
    let mut pilot = Pilot::new(Plan::Glide, 2);
    let mut at = 0usize;
    let mut secs = 0.0;
    let mut falls = 0usize;
    let mut top = 0.0_f64;
    let mut air = 0.0;
    let mut step_n = 0usize;
    let mut input = InputFrame::default();
    let limit = (path.len() as f64 / 9.0).clamp(90.0, 260.0);
    while secs < limit && at + 40 < path.len() {
        let s = sim.snapshot();
        if step_n.is_multiple_of(20) {
            let p = s.com;
            let (x, z) = place::aim_ahead(&path, &mut at, p.x, p.z);
            pilot.plan = Plan::Reach { x, z, speed: 18.0 };
            input = pilot.drive(&sim, w);
        }
        top = top.max(s.velocity.length());
        sim.step(w, &input);
        step_n += 1;
        secs += TICK;
        if sim.skier.skis.iter().all(|sk| sk.report.load <= 0.0) {
            air += TICK;
        }
        if sim.fall().is_some() {
            falls += 1;
            at = (at + 25).min(path.len() - 1);
            let (rx, rz) = path[at];
            let n = w.surface(rx, rz).normal();
            let spawn = Spawn {
                x: rx,
                z: rz,
                heading: DVec3::new(n.x, 0.0, n.z).normalize_or(DVec3::Z),
                speed: 2.5,
            };
            sim = Sim::with_tuning(w, spawn, setup, SkierTuning::default());
            step_n = 0;
        }
    }
    let done = (at + 40).min(path.len()) as f64 / path.len() as f64;
    (done, falls, top, air)
}

fn playtest_place(m: &Arc<Mountain>) -> Report {
    let mut issues = Vec::new();
    let mut w = match World::build(m) {
        Ok(w) => w,
        Err(e) => {
            return Report {
                id: m.id.clone(),
                name: m.name.clone(),
                drops: m.drops.len(),
                summary: "BUILD FAILED".into(),
                issues: vec![e],
            };
        }
    };
    w.apply_conditions(&presets()[0], &SnowTuning::default());
    check_heights(m, &w, &mut issues);
    check_starts_and_rails(m, &w, &mut issues);
    check_scenery_clear(m, &w, &mut issues);
    check_shapes(&w, &mut issues);
    check_jumps(m, &w, &mut issues);

    let summary = if let Some(park) = w.park() {
        let mut max_bank = 0.0_f64;
        for (i, (bank, z)) in park.banks().into_iter().enumerate() {
            max_bank = max_bank.max(bank);
            if bank >= 64.0 {
                issues.push(format!(
                    "bank {bank:.0} deg after lane {} at {z:.0} m",
                    i + 1
                ));
            }
        }
        let tracks = park.tracks();
        let results = share(tracks, |t| {
            lap(&w, t, SkiPreset::AllMountain, WAYS[0], false)
        });
        let mut clean = 0usize;
        for (t, lap) in tracks.iter().zip(&results) {
            let (told, time) = (&lap.told, lap.time);
            let ok = lap.room.is_some()
                && told.len() == t.features().len()
                && told.iter().all(|f| f.through && f.fell.is_none());
            if ok {
                clean += 1;
            } else {
                issues.push(format!(
                    "lane {} lap incomplete ({}/{} features, {time:.0}s, last {:?})",
                    t.plan.name,
                    told.len(),
                    t.features().len(),
                    told.last().map(|l| (l.fell, l.through, l.fall))
                ));
            }
        }
        let rail_count = w.rails().len();
        let mut rail_ok = 0usize;
        let r_indices: Vec<usize> = (0..rail_count).collect();
        let r_results = share(&r_indices, |&i| {
            rail_attempt(&w, i, &RailEntry::default(), |_, _| {})
        });
        for (i, r) in r_results.iter().enumerate() {
            if r.on.is_some() && r.fell.is_none() {
                rail_ok += 1;
            } else {
                issues.push(format!(
                    "rail {} normal approach failed (on {:?}, fell {:?})",
                    w.rails()[i].plan.name,
                    r.on,
                    r.fell
                ));
            }
        }
        format!(
            "lanes {clean}/{} clean, max bank {max_bank:.0}°, rails {rail_ok}/{rail_count}",
            tracks.len()
        )
    } else if let Some(shapes) = w.shapes().filter(|_| m.laps)
        && (0..m.drops.len()).all(|i| {
            m.route(i)
                .any(|(x, z)| shapes.list.iter().any(|s| s.covers(x, z, 6.0)))
        })
    {
        let drop_ids: Vec<usize> = (0..m.drops.len()).collect();
        let rides = share(&drop_ids, |&i| {
            let d = &w.drop_points()[i];
            let spawn = Spawn {
                x: d.position.x,
                z: d.position.z,
                heading: d.facing.with_y(0.0).normalize_or(DVec3::Z),
                speed: 2.5,
            };
            let keys = Keys {
                first: 1.0,
                ..Keys::default()
            };
            ride(
                &w,
                spawn,
                Setup::default(),
                SkierTuning::default(),
                keys,
                40.0,
                |_, _| {},
            )
        });
        let stood = rides.iter().filter(|r| r.fall.is_none()).count();
        let hits: usize = rides.iter().map(|r| r.hits.len()).sum();
        for (i, r) in rides.iter().enumerate() {
            if let Some(f) = &r.fall {
                issues.push(format!(
                    "drop {} fell during wall ride: {f:?}",
                    m.drops[i].name
                ));
            }
        }
        format!(
            "wall arena: {stood}/{} drops stood, {hits} total wall hits, {} rails",
            m.drops.len(),
            w.rails().len()
        )
    } else {
        let drop_ids: Vec<usize> = (0..m.drops.len()).collect();
        let runs = share(&drop_ids, |&i| descend_drop(&w, m, i));
        let mut finished = 0usize;
        let mut total_falls = 0usize;
        let mut max_speed = 0.0_f64;
        for (i, &(done, falls, top, _air)) in runs.iter().enumerate() {
            if done >= 0.95 {
                finished += 1;
            } else {
                issues.push(format!(
                    "drop {} only reached {:.0}% ({falls} falls)",
                    m.drops[i].name,
                    100.0 * done
                ));
            }
            if falls > 3 {
                issues.push(format!("drop {} had {falls} falls", m.drops[i].name));
            }
            total_falls += falls;
            max_speed = max_speed.max(top);
        }
        format!(
            "descents {finished}/{} finished, {total_falls} falls, peak {max_speed:.0} m/s, {} jumps, {} rails",
            m.drops.len(),
            m.jumps().len(),
            w.rails().len()
        )
    };

    Report {
        id: m.id.clone(),
        name: m.name.clone(),
        drops: m.drops.len(),
        summary,
        issues,
    }
}

fn main() {
    let filter: Vec<String> = std::env::var("PLACE")
        .ok()
        .map(|s| s.split(',').map(str::to_string).collect())
        .unwrap_or_default();
    let list: Vec<&Arc<Mountain>> = mountains()
        .iter()
        .filter(|m| filter.is_empty() || filter.iter().any(|f| f == &m.id))
        .collect();
    println!("Playtesting {} places...\n", list.len());
    let mut bad = 0usize;
    for (idx, m) in list.iter().enumerate() {
        let t0 = std::time::Instant::now();
        let r = playtest_place(m);
        let dt = t0.elapsed().as_secs_f32();
        let mark = if r.issues.is_empty() { "OK  " } else { "WARN" };
        println!(
            "{:2}. [{mark}] {:14} ({:14}, {:2} drops, {:4.1}s) — {}",
            idx + 1,
            r.name,
            r.id,
            r.drops,
            dt,
            r.summary
        );
        for issue in &r.issues {
            println!("      ! {issue}");
        }
        let _ = std::io::stdout().flush();
        if !r.issues.is_empty() {
            bad += 1;
        }
    }
    println!(
        "\nSummary: {} clean, {bad} with issues out of {} places.",
        list.len() - bad,
        list.len()
    );
    if bad > 0 {
        std::process::exit(1);
    }
}
