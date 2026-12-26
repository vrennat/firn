//! A pop belongs to a jump, and so does a tuck on the way in. Playtest, 2026-12-26:
//! "finding it near impossible to land the cannonball jump". The landings had been made
//! for skiers who glide in and do not pop.

use firn_sim::ski::SkiPreset;
use firn_sim::weather::presets;
use firn_world::leaps::{Leap, WAYS, Way, leap, leaps};
use firn_world::park::trial::share;
use firn_world::{World, mountains};

#[test]
fn every_jump_of_every_place_lands_however_somebody_comes_in() {
    let worlds = share(mountains(), |place| {
        let mut world = World::build(place).unwrap();
        world.apply_conditions(&presets()[0], &Default::default());
        let jumps = leaps(&world);
        (world, jumps)
    });
    let jobs: Vec<(&World, &Leap)> = (worlds.iter())
        .flat_map(|(world, jumps)| jumps.iter().map(move |jump| (world, jump)))
        .collect();
    let wrong = share(&jobs, |(world, jump)| {
        let ski = |way: Way| {
            let from = jump.near[usize::from(way.tuck)];
            leap(world, jump, from, way, SkiPreset::AllMountain)
        };
        // Off a natural lip everybody comes from the same place, and the fourth way is the
        // hardest. A park has other ground for each.
        let ways = if jump.plan.is_some() {
            &WAYS[..]
        } else {
            &WAYS[3..]
        };
        let told: Vec<_> = ways.iter().map(|&way| ski(way)).collect();
        let stood = told.iter().all(|t| !t.fell && t.share < 0.98);
        // Whoever pops in a park flies for longer and further.
        let worth = told.len() < 4
            || [0, 1].into_iter().all(|i| {
                let (plain, pop) = (&told[i], &told[i + 2]);
                pop.air > plain.air + 0.1 && pop.far > plain.far + 1.0
            });
        (!stood || !worth).then(|| format!("{}, {}: {told:#?}", world.mountain().id, jump.name))
    });
    let wrong: Vec<_> = wrong.into_iter().flatten().collect();
    assert!(jobs.len() > 200, "only {} jumps", jobs.len());
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
