//! A pop belongs to a jump, and so does a tuck on the way in. Playtest, 2026-12-26:
//! "finding it near impossible to land the cannonball jump". The landings had been made
//! for skiers who glide in and do not pop. All of it on boilerplate, where most jumps come
//! down hardest.

use firn_sim::ski::SkiPreset;
use firn_sim::weather::presets;
use firn_world::leaps::{WAYS, leap, leaps};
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
    let mut jobs = Vec::new();
    let mut count = 0;
    for (world, jumps) in &worlds {
        count += jumps.len();
        for jump in jumps {
            // A glide lands first, a tuck with a pop last and hardest. The ways
            // between held if these two did. At a natural lip only the last counts.
            if jump.plan.is_some() {
                jobs.push((world, jump, WAYS[0]));
            }
            jobs.push((world, jump, WAYS[3]));
        }
    }
    assert!(count > 200, "only {count} jumps");
    let wrong = share(&jobs, |&(world, jump, way)| {
        let from = jump.near[usize::from(way.tuck)];
        let told = leap(world, jump, from, way, SkiPreset::AllMountain);
        // Airtime is recorded by a landing past the lip. An empty report has
        // no fall and zero load too.
        let stood = told.air > 0.0 && !told.fell && told.share < 0.98;
        (!stood).then(|| format!("{}, {}, {way:?}: {told:#?}", world.mountain().id, jump.name))
    });
    assert_eq!(wrong.len(), jobs.len(), "missing jump reports");
    let wrong: Vec<_> = wrong.into_iter().flatten().collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
