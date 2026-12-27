mod course;
mod halfmoon;
mod hard_stops;
mod jumps;
mod lips;
mod park;
mod rails;
mod sidetrack;
mod tricks;

use firn_world::{World, mountain};
use std::sync::LazyLock;

// Jumps, rails and tricks all ride the same snow.
fn park_world() -> &'static World {
    static PARK: LazyLock<World> = LazyLock::new(|| {
        let mut world = World::build(mountain("park").unwrap()).unwrap();
        world.apply_conditions(&firn_sim::weather::presets()[0], &Default::default());
        world
    });
    &PARK
}
