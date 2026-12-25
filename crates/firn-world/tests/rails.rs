//! Robots go for every rail of the garden, and the garden stands as its file
//! says. Each rail gets every third robot of the bench. For the table of all of
//! them, `cargo run --release -p firn-world --example rails`.

use firn_sim::grind::Exit;
use firn_sim::terrain::Terrain;
use firn_world::World;
use firn_world::rails::trial::{Entry, Told, Trick, attempt};
use std::sync::LazyLock;

static PARK: LazyLock<World> = LazyLock::new(|| {
    let park = firn_world::mountain("park").expect("the park");
    let mut world = World::build(park).expect("builds");
    world.apply_conditions(&firn_sim::weather::presets()[0], &Default::default());
    world
});

/// Every `nth` robot at every rail, one list for each rail.
fn run(entries: &[Entry], nth: usize) -> Vec<Vec<Told>> {
    let rails = PARK.rails().len();
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(6));
    let mut all: Vec<_> = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..threads)
            .map(|k| {
                scope.spawn(move || {
                    let go = |i| {
                        let mine = entries.iter().skip(i % nth).step_by(nth);
                        mine.map(move |e| attempt(&PARK, i, e, |_, _| ()))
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
    for (rail, told) in PARK.rails().iter().zip(run(&Entry::normal(), 3)) {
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
    for (rail, told) in PARK.rails().iter().zip(run(&Entry::rough(), 3)) {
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
    for trick in [Trick::Turns, Trick::Pop, Trick::PopLeft, Trick::Hold] {
        let tries = [Entry {
            trick,
            ..Entry::default()
        }];
        for (rail, told) in PARK.rails().iter().zip(run(&tries, 1)) {
            for t in told {
                let name = &rail.plan.name;
                fell.push(t.fell.is_some());
                let [right, left] = t.across;
                match trick {
                    // A shorter one is over before the skis are round. On a wide one
                    // they go across and back, on a thin one from side to side.
                    Trick::Turns if t.slid > 9.0 => {
                        let thin = rail.narrow();
                        let round = if thin { left - right } else { left.max(-right) };
                        assert!(round > 75.0, "{name}: {right} {left}");
                    }
                    Trick::PopLeft => assert_eq!(t.exit, Some(Exit::Pop), "{name}"),
                    _ => {}
                }
            }
        }
    }
    let fell = fell.iter().filter(|f| **f).count() as f64 / fell.len() as f64;
    assert!(fell < 0.05, "{fell}");
}

#[test]
fn rails_stand_clear_of_the_snow_and_of_each_other() {
    let rails = PARK.rails();
    assert!(rails.len() >= 18, "only {} rails", rails.len());
    for rail in rails {
        let name = &rail.plan.name;
        let mut s = 0.0;
        while s <= rail.length() {
            let p = rail.at(s).p;
            let high = p.y - PARK.surface(p.x, p.z).height;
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
