//! Robots go for every rail of the garden, and the garden stands as its file
//! says. Each rail gets every third robot of the bench. For the table of all of
//! them, `cargo run --release -p firn-world --example rails`.

use super::park_world;
use firn_sim::grind::Exit;
use firn_sim::terrain::Terrain;
use firn_world::rails::trial::{Entry, Told, Trick, attempt};

/// Every `nth` robot at every rail, one list for each rail.
fn run(entries: &[Entry], nth: usize) -> Vec<Vec<Told>> {
    let rails = park_world().rails().len();
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(6));
    let mut all: Vec<_> = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..threads)
            .map(|k| {
                scope.spawn(move || {
                    let go = |i| {
                        let mine = entries.iter().skip(i % nth).step_by(nth);
                        mine.map(move |e| attempt(park_world(), i, e, |_, _| ()))
                    };
                    (k..rails)
                        .step_by(threads)
                        .map(|i| (i, go(i).collect::<Vec<_>>()))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        jobs.into_iter().flat_map(|j| j.join().unwrap()).collect()
    });
    all.sort_by_key(|(i, _)| *i);
    all.into_iter().map(|(_, told)| told).collect()
}

fn share(told: &[Told], of: impl Fn(&Told) -> bool) -> f64 {
    told.iter().filter(|t| of(t)).count() as f64 / told.len() as f64
}

#[test]
fn a_normal_approach_gets_onto_every_rail_nine_times_in_ten() {
    let mut all = Vec::new();
    for (rail, told) in park_world().rails().iter().zip(run(&Entry::normal(), 3)) {
        let far = |t: &Told| t.on.unwrap_or(-99.0) + t.slid > 0.9 * rail.length();
        let well = share(&told, |t| t.fell.is_none() && far(t));
        assert!(well >= 0.8, "{}: {well} of {told:?}", rail.plan.name);
        all.extend(told);
    }
    let on = share(&all, |t| t.on.is_some() && t.fell.is_none());
    assert!(on >= 0.95, "{on}");
}

#[test]
fn forty_centimetres_or_ten_degrees_off_still_work_most_of_the_time() {
    for (rail, told) in park_world().rails().iter().zip(run(&Entry::rough(), 3)) {
        let name = &rail.plan.name;
        let on = share(&told, |t| t.on.is_some());
        let stood = share(&told, |t| t.fell.is_none());
        assert!(on >= 0.75 && stood >= 0.75, "{name}: {on} {stood}");
    }
}

#[test]
fn far_off_means_past_it() {
    let far = Entry::wild();
    let some = |of: fn(&Entry) -> bool| {
        let entries: Vec<_> = far.iter().copied().filter(of).collect();
        share(&run(&entries, 1).concat(), |t| t.on.is_some())
    };
    let (wide, sharp) = (some(|e| e.aside.abs() > 1.5), some(|e| e.aim.abs() > 25.0));
    assert!(wide == 0.0 && sharp < 0.2, "{wide} {sharp}");
}

#[test]
fn every_key_does_something_on_a_rail_and_seldom_ends_in_a_fall() {
    let mut fell = Vec::new();
    let [_, _, up, aside, _, spin, ..] = Trick::all();
    for trick in [Trick::There, up, aside, spin] {
        let tries = [Entry {
            trick,
            ..Entry::default()
        }];
        for (rail, told) in park_world().rails().iter().zip(run(&tries, 1)) {
            for t in told {
                let name = &rail.plan.name;
                fell.push(t.fell.is_some());
                let [right, left] = t.across;
                match trick {
                    // A shorter one is over before the skis are round. On a wide one
                    // they go across and back, on a thin one from side to side.
                    Trick::There if t.slid > 9.0 => {
                        let thin = rail.narrow();
                        let round = if thin { left - right } else { left.max(-right) };
                        assert!(round > 75.0, "{name}: {right} {left}");
                    }
                    Trick::Pop(_) if trick != up => {
                        assert_eq!(t.exit, Some(Exit::Pop), "{name}");
                    }
                    _ => {}
                }
            }
        }
    }
    let fell = fell.iter().filter(|f| **f).count() as f64 / fell.len() as f64;
    assert!(fell < 0.05, "{fell}");
}

fn rail(name: &str) -> usize {
    let mut rails = park_world().rails().iter();
    rails.position(|r| r.plan.name == name).unwrap()
}

fn rainbow() -> usize {
    rail("Rainbow rail")
}

#[test]
fn losing_the_rainbow_rail_does_not_wind_the_skier_up() {
    let entry = Entry {
        // Catch just the far end of the ski, then slip off the tube.
        aside: 0.82,
        aim: -25.,
        ..Entry::default()
    };
    let mut fold = 1.0_f64;
    let mut spin = 0.0_f64;
    let result = attempt(park_world(), rainbow(), &entry, |sim, _| {
        let s = &sim.skier;
        fold = fold.min(s.pelvis.pose.up().dot(s.upper.pose.up()));
        spin = spin.max(s.upper.spin.length());
    });
    assert_eq!(result.exit, Some(Exit::Lost));
    assert!(result.fell.is_some());
    assert!(
        fold > 0.4 && spin < 25.,
        "fold cosine {fold}, spin {spin} rad/s"
    );
}

#[test]
fn a_spin_that_passes_straight_as_it_lands_stays_on_a_narrow_rail() {
    let index = rail("Slopestyle rainbow");
    for side in [-1.0, 1.0] {
        for pace in [0.94, 0.96, 0.98, 1.0] {
            let entry = Entry {
                switch: true,
                trick: Trick::PopIn(0.2),
                side,
                pace,
                ..Entry::default()
            };
            let told = attempt(park_world(), index, &entry, |_, _| ());
            assert!(told.on.is_some(), "{side} {pace}: never on it");
            assert!(told.exit != Some(Exit::Lost), "{side} {pace}: lost it");
            assert!(told.fell.is_none(), "{side} {pace}: fell");
        }
    }
}

#[test]
fn a_spin_off_the_lip_comes_down_across_a_thin_rail() {
    // A brisk skier used to slip off the first and come down along the other two.
    for (name, side) in [
        ("S-rail", 1.0),
        ("Rainbow rail", -1.0),
        ("Rainbow rail", 1.0),
        ("Long kink", -1.0),
        ("Long kink", 1.0),
    ] {
        let entry = Entry {
            trick: Trick::PopIn(0.1),
            side,
            pace: 1.05,
            ..Entry::default()
        };
        let mut touch = None;
        let told = attempt(park_world(), rail(name), &entry, |sim, _| {
            let grind = &sim.snapshot().grind;
            if grind.on && grind.stance == 1.0 {
                touch.get_or_insert(grind.yaw.sin().abs().asin().to_degrees());
            }
        });
        let case = format!("{name}, {side}: {touch:?} {told:?}");
        assert!(touch.unwrap() > 70.0, "{case}");
        assert_eq!((told.exit, told.fell), (Some(Exit::End), None), "{case}");
    }
}

#[test]
fn a_turn_let_go_late_keeps_a_thin_rail_and_comes_down_in_line() {
    // Let go 0.3 to 0.4 s before the end. Skis that come into line at once slip off the first
    // two rails. The snow behind the others is near, and skis that lie across until the end
    // of those still do so on the snow.
    for (name, side, holds) in [
        ("Down rail", -1.0, [0.501, 0.526]),
        ("Flat-down rail", 1.0, [0.892, 0.917]),
        ("Pipe slide", -1.0, [0.843, 0.893]),
        ("Rainbow rail", -1.0, [0.489, 0.514]),
    ] {
        for hold in holds {
            let entry = Entry {
                trick: Trick::Hold(hold),
                side,
                ..Entry::default()
            };
            let (mut was, mut off) = (false, None);
            let told = attempt(park_world(), rail(name), &entry, |sim, _| {
                let snap = sim.snapshot();
                was |= snap.grind.on;
                let snow = snap.skis[0].load + snap.skis[1].load > 60.0;
                if was && !snap.grind.on && snow && off.is_none() {
                    let ski = snap.skis[0].pose.forward() + snap.skis[1].pose.forward();
                    let straight = ski.normalize().dot(snap.velocity.normalize()).abs();
                    off = Some(straight.acos().to_degrees());
                }
            });
            let case = format!("{name}, {hold} s: {off:?} {told:?}");
            assert!(
                told.exit == Some(Exit::End) && told.fell.is_none(),
                "{case}"
            );
            assert!(off.unwrap() < 30.0, "{case}");
        }
    }
}

#[test]
fn a_falling_leg_cannot_pass_through_the_support_below_the_tube() {
    use firn_sim::crash::CrashStart;
    use firn_sim::sim::{Setup, Sim, Spawn};
    use firn_sim::snapshot::RagdollBone;
    use glam::DVec3;

    let rail = &park_world().rails()[rainbow()];
    let (along, foot) = rail.posts[3];
    let top = rail.at(along);
    let spawn = Spawn {
        x: foot.x - 0.66,
        z: foot.z - 0.12,
        heading: top.left,
        speed: 8.,
    };
    let mut sim = Sim::new(park_world(), spawn, Setup::default());
    let s = &sim.skier;
    sim.topple(&CrashStart {
        upper: s.upper,
        pelvis: s.pelvis,
        feet: s.feet,
        attached: [false; 2],
        seed: 1,
    });
    let mut closest = f64::INFINITY;
    for _ in 0..150 {
        sim.step(park_world(), &Default::default());
        for bone in [RagdollBone::ThighR, RagdollBone::ShankR] {
            let p = sim.snapshot().ragdoll[bone as usize].p;
            if (foot.y..top.p.y).contains(&p.y) {
                closest = closest.min((p - top.p).reject_from(DVec3::Y).length());
            }
        }
    }
    assert!(
        (0.105..0.4).contains(&closest),
        "leg centre {closest} m from post"
    );
}

#[test]
fn rails_stand_clear_of_the_snow_and_of_each_other() {
    let rails = park_world().rails();
    assert!(rails.len() >= 18, "only {} rails", rails.len());
    for rail in rails {
        let name = &rail.plan.name;
        let mut s = 0.0;
        while s <= rail.length() {
            let p = rail.at(s).p;
            let high = p.y - park_world().surface(p.x, p.z).height;
            assert!((0.1..2.3).contains(&high), "{name}: {high} m up at {s}");
            s += 0.25;
        }
        // Nobody lands on the next one or its heap.
        let (start, end) = (rail.at(0.0).p, rail.at(rail.length() + 12.0).p);
        for other in rails.iter().filter(|o| *o != rail) {
            let heap = other.lip();
            let beside = (heap.top.x - end.x).abs() > 4.0;
            let away = heap.top.z < start.z + 1.0 || heap.top.z - heap.run > end.z;
            assert!(beside || away, "{name} ends in {}", other.plan.name);
        }
    }
}

#[test]
fn siding_softens_a_diagonal_crossing_without_catching_the_skier() {
    let mut w = firn_world::World::build(firn_world::mountain("alderhorn").unwrap()).unwrap();
    w.apply_conditions(&firn_sim::weather::presets()[3], &Default::default());
    let i = w
        .rails()
        .iter()
        .position(|r| r.plan.name == "Siding")
        .unwrap();
    let crossing = |w: &firn_world::World| {
        let mut peak = 0_f64;
        let start = w.rails()[i].at(0.).p.z;
        let entry = Entry {
            aim: 25.,
            aside: -0.3,
            pace: 2.2,
            ..Entry::default()
        };
        let ride = attempt(w, i, &entry, |sim, _| {
            if (start - 7.0..start).contains(&sim.snapshot().com.z) {
                peak = peak.max(sim.skier.skis.iter().map(|s| s.report.load).sum());
            }
        });
        assert!(ride.on.is_none() && ride.fell.is_none(), "{ride:?}");
        peak
    };
    let broad = crossing(&w);
    assert!(broad < 2400., "diagonal load {broad} N");

    let current = w.rails().to_vec();
    // Sample the same centre and shoulder as the lip moves on the mountain.
    let lip = current[i].lip();
    let shoulder = lip.top - lip.along * 1.5 - current[i].at(0.).left * 2.2;
    let center = w.surface(lip.top.x, lip.top.z);
    let edge = w.surface(shoulder.x, shoulder.z);
    let old: firn_sim::sim::Setup = ron::from_str("()").unwrap();
    w.select_siding(old.original_siding);
    assert_eq!(w.rails()[i].lip().half, 1.3);
    assert_eq!(w.rails()[i].plan.lip.gap, 0.5);
    assert_eq!(w.surface(lip.top.x, lip.top.z), center);
    assert!(edge.height > w.surface(shoulder.x, shoulder.z).height + 0.15);
    for (j, r) in current.iter().enumerate() {
        if j != i {
            assert_eq!(w.rails()[j], *r, "{}", r.plan.name);
        }
    }
    assert!(crossing(&w) > 3000.);

    let encoded = ron::to_string(&firn_sim::sim::Setup::default()).unwrap();
    let fresh: firn_sim::sim::Setup = ron::from_str(&encoded).unwrap();
    w.select_siding(fresh.original_siding);
    assert_eq!(w.rails(), current);
    assert_eq!(w.surface(shoulder.x, shoulder.z), edge);
}
