//! The park example runs the full approach and speed sweep.
use super::park_world as world;
use firn_sim::terrain::Terrain;

use firn_world::park::line::Feature;
use firn_world::park::{Park, Track};

fn park() -> &'static Park {
    world().park().expect("lanes")
}

fn parts() -> impl Iterator<Item = (&'static Track, usize, &'static Feature)> {
    let parts = |t: &'static Track| t.features().iter().enumerate();
    (park().tracks().iter()).flat_map(move |t| parts(t).map(move |(i, f)| (t, i, f)))
}

#[test]
fn restart_goes_back_to_the_part_just_tried() {
    for (track, i, f) in parts() {
        let back = world()
            .again(track.way(f.at + 6.0), f.at + 6.0, (0.0, 0.0))
            .unwrap();
        let on = track.features().iter().position(|g| g.start > back.z);
        assert!(on.is_some_and(|on| on <= i), "{} to {back:?}", f.name);
        let far = f.start - back.z;
        assert!(far < 130.0, "{} goes {far:.0} m back", f.name);
        assert!((back.speed - track.pace(back.z)).abs() < 1e-9);
    }
    for track in park().tracks() {
        let last = track.features().last().unwrap();
        let back = world()
            .again(track.plan.x, last.end + 40.0, (0.0, 0.0))
            .unwrap();
        assert_eq!(back.z, track.start().z, "{} is over", track.plan.name);
    }
}
