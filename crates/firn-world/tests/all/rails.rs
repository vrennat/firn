//! Robots go for every rail of the mountain, and the rails stand as its file
//! says. Each rail gets every third robot of the bench. For the table of all of
//! them, `cargo run --release -p firn-world --example rails`.

use super::home;
use firn_sim::grind::{Exit, Rail};
use firn_sim::terrain::Terrain;
use firn_world::rails::trial::{EVER, Entry, Steer, Told, Trick, attempt};

/// Every `nth` robot at every rail, one list for each rail.
fn run(entries: &[Entry], nth: usize) -> Vec<Vec<Told>> {
    let rails = home().rails().len();
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(6));
    let mut all: Vec<_> = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..threads)
            .map(|k| {
                scope.spawn(move || {
                    let go = |i| {
                        let mine = entries.iter().skip(i % nth).step_by(nth);
                        mine.map(move |e| attempt(home(), i, e, |_, _| ()))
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

/// Some lie across the hill beside the runs, away from the parks. Whoever comes at one of
/// those without steering slides off below it on the way.
fn lies_across(rail: &Rail) -> bool {
    rail.at(0.0).along.z.abs() < 0.95
}

fn share(told: &[Told], of: impl Fn(&Told) -> bool) -> f64 {
    told.iter().filter(|t| of(t)).count() as f64 / told.len() as f64
}

#[test]
fn a_normal_approach_gets_onto_every_rail_nine_times_in_ten() {
    let mut all = Vec::new();
    for (rail, told) in home().rails().iter().zip(run(&Entry::normal(), 3)) {
        if lies_across(rail) {
            continue;
        }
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
    for (rail, told) in home().rails().iter().zip(run(&Entry::rough(), 3)) {
        let name = &rail.plan.name;
        if lies_across(rail) {
            continue;
        }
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
        // From 1.8 m beside its middle a skier still gets a foot on the edge of a wide box.
        let told = home().rails().iter().zip(run(&entries, 1));
        let told: Vec<_> = told.filter(|(r, _)| r.plan.width <= 1.0).collect();
        let told: Vec<_> = told.into_iter().flat_map(|(_, t)| t).collect();
        share(&told, |t| t.on.is_some())
    };
    let (wide, sharp) = (some(|e| e.aside.abs() > 1.5), some(|e| e.aim.abs() > 25.0));
    assert!(wide == 0.0 && sharp < 0.2, "{wide} {sharp}");
}

#[test]
fn every_key_does_something_on_a_rail_and_seldom_ends_in_a_fall() {
    let mut fell = Vec::new();
    let [_, _, up, aside, _, spin, ..] = Trick::all();
    let across = Trick::Steer(Steer {
        over: [-0.08, 0.38],
        far: 0.83,
    });
    for trick in [across, up, aside, spin] {
        let tries = [Entry {
            trick,
            ..Entry::default()
        }];
        for (rail, told) in home().rails().iter().zip(run(&tries, 1)) {
            for t in told {
                let name = &rail.plan.name;
                fell.push(t.fell.is_some());
                let [right, left] = t.across;
                match trick {
                    Trick::Steer(_) if t.slid > 9.0 => {
                        assert!(left.max(-right) > 75.0, "{name}: {right} {left}");
                        assert_eq!(t.exit, Some(Exit::End), "{name}");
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
    let mut rails = home().rails().iter();
    rails.position(|r| r.plan.name == name).unwrap()
}

fn bow() -> usize {
    rail("Bow Rail")
}

#[test]
fn a_leg_leaning_into_the_side_of_a_tube_trips_the_skier() {
    use firn_sim::sim::{Setup, Sim, Spawn};
    use glam::{DMat3, DQuat};

    // Both ski bases miss the end of the tube. The near leg leans
    // into its side, fast enough to trip the skier on contact.
    let world = home();
    let bar = &world.rails()[rail("Switch")];
    let f = bar.at(bar.length() - 0.55);
    let p = f.p + f.left * 0.54;
    let spawn = Spawn {
        x: p.x,
        z: p.z,
        heading: f.along,
        speed: 16.,
    };
    let mut sim = Sim::new(world, spawn, Setup::default());
    {
        let s = &mut sim.skier;
        let v = f.along * 16. - f.left * 7.;
        s.upper.velocity = v;
        s.pelvis.velocity = v;
        let q = DQuat::from_mat3(&DMat3::from_cols(f.left, f.up, f.along));
        for (foot, side) in s.feet.iter_mut().zip([0.72, 0.37]) {
            foot.pose.p = f.p + f.left * side - f.up * 0.35;
            foot.pose.q = q * DQuat::from_rotation_z(0.62);
            foot.velocity = v;
        }
    }
    sim.step(world, &Default::default());
    let (blow, fell) = (sim.skier.grind.blow, sim.fall().is_some());
    assert!(blow > 6. && fell, "tube impact {blow} m/s, fell {fell}");
}

#[test]
fn the_curve_just_short_of_the_tip_catches_a_tube() {
    use firn_sim::sim::{Setup, Sim, Spawn};
    use glam::{DMat3, DQuat};

    let world = home();
    let bar = &world.rails()[rail("Signal")];
    let f = bar.at(5.);
    let q = DQuat::from_mat3(&DMat3::from_cols(f.left, f.up, f.along));
    let spawn = Spawn {
        x: f.p.x,
        z: f.p.z,
        heading: f.along,
        speed: 16.,
    };
    // Both boots clear the tube. Only the curved edge just short of
    // the tip sweeps into it as the skier turns across the hill.
    let cross = |gap| {
        let mut sim = Sim::new(world, spawn, Setup::default());
        let s = &mut sim.skier;
        for (foot, side) in s.feet.iter_mut().zip([gap + 0.4, gap]) {
            foot.pose.p = f.p + f.left * side - f.up * (bar.half() + 0.05);
            foot.pose.q = q * DQuat::from_rotation_y(-30_f64.to_radians());
            foot.spin = -f.up * 6.;
            foot.velocity = f.along * 16.;
        }
        s.pelvis.pose.p = f.p + f.left * (gap + 0.2) + f.up * 0.48;
        s.upper.pose.p = s.pelvis.pose.p + f.up * 0.4;
        s.upper.velocity = f.along * 16.;
        s.pelvis.velocity = f.along * 16.;
        sim.step(world, &Default::default());
        assert!(!sim.snapshot().grind.on && sim.fall().is_none());
        sim.skier.feet[1].spin.dot(f.up)
    };
    // Five millimetres farther out even the rounded edge clears.
    let (caught, clear) = (cross(0.615), cross(0.620));
    assert!(caught > clear + 1., "{clear} to {caught} rad/s");
}

#[test]
fn losing_the_bow_rail_does_not_wind_the_skier_up() {
    let entry = Entry {
        // Catch just the far end of the ski, then slip off the tube.
        aside: 0.82,
        aim: -25.,
        ..Entry::default()
    };
    let mut fold = 1.0_f64;
    let mut spin = 0.0_f64;
    let result = attempt(home(), bow(), &entry, |sim, _| {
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
    let index = bow();
    for side in [-1.0, 1.0] {
        for pace in [0.94, 0.96, 0.98, 1.0] {
            let entry = Entry {
                switch: true,
                trick: Trick::PopIn(0.2),
                side,
                pace,
                ..Entry::default()
            };
            let told = attempt(home(), index, &entry, |_, _| ());
            assert!(told.on.is_some(), "{side} {pace}: never on it");
            assert!(told.exit != Some(Exit::Lost), "{side} {pace}: lost it");
            assert!(told.fell.is_none(), "{side} {pace}: fell");
        }
    }
}

#[test]
fn a_spin_off_the_lip_keeps_its_angle_on_a_thin_rail() {
    // No forced quarter turn. Once the skier checks the turn, hold it.
    for (name, side) in [
        ("Crescent", 1.0),
        ("Bow Rail", -1.0),
        ("Bow Rail", 1.0),
        ("Yard Kink", -1.0),
        ("Yard Kink", 1.0),
    ] {
        let entry = Entry {
            trick: Trick::PopIn(0.1),
            side,
            pace: 1.05,
            ..Entry::default()
        };
        let mut arc = vec![];
        let told = attempt(home(), rail(name), &entry, |sim, _| {
            let grind = &sim.snapshot().grind;
            if grind.on {
                arc.push(grind.yaw);
            }
        });
        let case = format!("{name}, {side}: {told:?}");
        assert!(arc.len() > 550, "{case}");
        assert!((arc[550] - arc[400]).abs() < 0.1, "{case}");
        assert_eq!((told.exit, told.fell), (Some(Exit::End), None), "{case}");
    }
}

#[test]
fn a_turn_let_go_late_keeps_a_thin_rail_and_comes_down_in_line() {
    // Let go 0.3 to 0.4 s before the end. Skis that come into line at once slip off the first
    // two rails. The snow behind the others is near, and skis that lie across until the end
    // of those still do so on the snow.
    for (name, side, holds) in [
        ("Yard Kink", -1.0, [0.501, 0.526]),
        ("Signal", 1.0, [0.892, 0.917]),
        ("Spillway Bar", -1.0, [0.843, 0.893]),
        ("Bow Rail", -1.0, [0.489, 0.514]),
    ] {
        for hold in holds {
            let entry = Entry {
                // Turn without asking to slide off the side.
                trick: Trick::Steer(Steer {
                    over: [0., hold],
                    far: 0.75,
                }),
                side,
                ..Entry::default()
            };
            let (mut was, mut off) = (false, None);
            let told = attempt(home(), rail(name), &entry, |sim, _| {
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

    let rail = &home().rails()[bow()];
    let (along, foot) = rail.posts[3];
    let top = rail.at(along);
    let spawn = Spawn {
        x: foot.x - 0.66,
        z: foot.z - 0.12,
        heading: top.left,
        speed: 8.,
    };
    let mut sim = Sim::new(home(), spawn, Setup::default());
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
        sim.step(home(), &Default::default());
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
    let rails = home().rails();
    assert!(rails.len() >= 18, "only {} rails", rails.len());
    for rail in rails {
        let name = &rail.plan.name;
        let mut s = 0.0;
        while s <= rail.length() {
            let p = rail.at(s).p;
            let high = p.y - home().surface(p.x, p.z).height;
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
}

/// How each of these robots leaves the rail of that name, upright.
fn leaves(name: &str, entries: impl IntoIterator<Item = Entry>) {
    for entry in entries {
        let told = attempt(home(), rail(name), &entry, |_, _| ());
        let well = told.exit == Some(Exit::End) && told.fell.is_none();
        assert!(well, "{name}: {entry:?} {told:?}");
    }
}

#[test]
fn a_short_push_stays_on_and_a_hard_hold_can_slide_off() {
    // From so long after the touch until so long after it, s, all to the left: every push of
    // the player's runs up to 0.4.5 that began on a rail. They only steered.
    for (name, from, to) in [
        ("Low Bridge", 0.031, 0.416),
        ("Low Bridge", 0.059, 0.335),
        ("Signal", 0.093, 0.309),
    ] {
        let [steered, held] = [to, EVER].map(|to| {
            let entry = Entry {
                trick: Trick::Steer(Steer {
                    over: [-from, to],
                    far: 1.0,
                }),
                side: -1.0,
                ..Entry::default()
            };
            attempt(home(), rail(name), &entry, |_, _| ())
        });
        let case = format!("{name} from {from} s: {steered:?} {held:?}");
        assert!(steered.fell.is_none() && held.fell.is_none(), "{case}");
        assert_eq!(steered.exit, Some(Exit::End), "{case}");
        assert!(held.turned > steered.turned + 45., "{case}");
        assert_eq!(held.exit, Some(Exit::Side), "{case}");
    }
}

#[test]
fn light_skis_get_round_a_bend() {
    // Taps at a quarter more than the usual pace. While the skis swing round they cannot
    // push off from the bend, and without the help for that all of these lose the rail.
    for (name, side, switch) in [
        ("Crescent", -1.0, false),
        ("Crescent", 1.0, false),
        ("Meadow Bend", 1.0, false),
        ("Meadow Bend", 1.0, true),
    ] {
        let entry = Entry {
            trick: Trick::Taps(1),
            side,
            switch,
            pace: 1.25,
            ..Entry::default()
        };
        leaves(name, [entry]);
    }
}

#[test]
fn a_foot_beside_a_wide_top_gets_up_on_it() {
    // In switch and at an angle one foot comes down beside the box. A turn needs both on it.
    leaves(
        "Loading Dock",
        [(-1.0, 0.4), (-1.0, 0.6), (1.0, 0.6)].map(|(side, aside)| Entry {
            trick: Trick::Taps(1),
            side,
            aside,
            aim: -6.0,
            switch: true,
            ..Entry::default()
        }),
    );
}

#[test]
fn a_diagonal_touch_on_one_ski_can_slide_off_the_deck() {
    use firn_sim::input::{Buttons, InputFrame};
    use firn_sim::sim::{Setup, Sim, Spawn};
    use firn_sim::ski::SkiPreset;
    use firn_sim::weather::presets;
    use glam::DVec3;

    // A late correction crosses the top. A brief touch must still
    // support the ski, without holding it behind as the body goes on.
    for (name, weather, ski, x, z, vx, vz, speed, delay) in [
        (
            "Loading Dock",
            0,
            SkiPreset::UltraCompact,
            2882.95,
            3882.756,
            -4.21,
            12.65,
            13.59,
            0,
        ),
        (
            "Freight Table",
            3,
            SkiPreset::TwinTip,
            2882.132,
            4050.187,
            -4.09,
            11.44,
            12.27,
            66,
        ),
    ] {
        let sky = &presets()[weather];
        let hill = firn_world::rehearsal::world(sky);
        let start = Spawn {
            x,
            z,
            heading: DVec3::new(vx, 0., vz).normalize(),
            speed,
        };
        let mut sim = Sim::new(&hill, start, Setup::in_weather(ski, sky));
        let mut touch = 0;
        for ms in 0..1300 {
            let turn = if ms < delay { 0. } else { -1. };
            sim.step(
                &hill,
                &InputFrame::from_axes(turn, 0., 0., 0., Buttons::NO_POLES),
            );
            if sim.snapshot().grind.on {
                assert_eq!(hill.rails()[sim.skier.grind.rail].plan.name, name);
                touch += 1;
            }
            assert!(
                sim.fall().is_none(),
                "{name} at {ms} ms after {touch} ms on the deck"
            );
        }
        assert!(
            (1..180).contains(&touch),
            "{name} held the ski for {touch} ms"
        );
    }
}
