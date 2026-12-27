//! A pop belongs to a jump, and so does a tuck on the way in. Playtest, 2026-12-26:
//! "finding it near impossible to land the cannonball jump". The landings had been made
//! for skiers who glide in and do not pop. All of it on boilerplate, where most jumps come
//! down hardest.

use firn_sim::ski::SkiPreset;
use firn_sim::weather::presets;
use firn_world::leaps::{Leap, WAYS, leap, leaps};
use firn_world::park::trial::share;
use firn_world::{World, mountains};

#[test]
fn every_jump_of_every_place_lands_however_somebody_comes_in() {
    let worlds = share(mountains(), |place| {
        let mut world = World::build(place).unwrap();
        world.apply_conditions(&presets()[3], &Default::default());
        let jumps = leaps(&world);
        (world, jumps)
    });
    let jobs: Vec<(&World, &Leap)> = (worlds.iter())
        .flat_map(|(world, jumps)| jumps.iter().map(move |jump| (world, jump)))
        .collect();
    let wrong = share(&jobs, |(world, jump)| {
        // Who only glides lands first, and who comes in a tuck and pops last and hardest.
        // On all these jumps and in every weather the ways between held if these two did.
        // Off a natural lip everybody comes from the same place, so only the last counts.
        let ways = match jump.plan {
            Some(_) => vec![WAYS[0], WAYS[3]],
            None => vec![WAYS[3]],
        };
        let told: Vec<_> = (ways.into_iter())
            .map(|way| {
                let from = jump.near[usize::from(way.tuck)];
                leap(world, jump, from, way, SkiPreset::AllMountain)
            })
            .collect();
        let stood = told.iter().all(|t| !t.fell && t.share < 0.98);
        (!stood).then(|| format!("{}, {}: {told:#?}", world.mountain().id, jump.name))
    });
    let wrong: Vec<_> = wrong.into_iter().flatten().collect();
    assert!(jobs.len() > 200, "only {} jumps", jobs.len());
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
