//! The park example runs the full approach and speed sweep.
use super::park_world as world;
use firn_sim::ski::SkiPreset;
use firn_sim::terrain::Terrain;

use firn_world::park::line::{Feature, Sort};
use firn_world::park::trial::lap;
use firn_world::park::{Park, Track};

fn park() -> &'static Park {
    world().park().expect("lanes")
}

fn parts() -> impl Iterator<Item = (&'static Track, usize, &'static Feature)> {
    let parts = |t: &'static Track| t.features().iter().enumerate();
    (park().tracks().iter()).flat_map(move |t| parts(t).map(move |(i, f)| (t, i, f)))
}

#[test]
fn a_glide_links_the_jumps_from_the_start() {
    let track = &park().tracks()[0];
    let (told, time) = lap(world(), track, SkiPreset::AllMountain, false);
    assert!(time <= 60., "{}: {time} s", track.plan.name);
    assert_eq!(told.len(), track.features().len());
    for (feature, attempt) in track.features().iter().zip(told) {
        assert!(attempt.through, "{}: {attempt:?}", feature.name);
        if matches!(feature.sort, Sort::Jump(_)) {
            assert!(
                (0.85..1.12).contains(&attempt.pace),
                "{}: {attempt:?}",
                feature.name
            );
        }
    }
}

#[test]
fn restart_goes_back_to_the_part_just_tried() {
    for (track, i, f) in parts() {
        let back = world()
            .again(track.way(f.at + 6.0), f.at + 6.0, (0.0, 0.0))
            .unwrap();
        let on = track.features().iter().position(|g| g.start > back.z);
        assert!(on.is_some_and(|on| on <= i), "{} to {back:?}", f.name);
        assert!(f.start - back.z < 130.0, "{} is far back", f.name);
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
