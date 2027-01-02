//! The drawn skier on the scripted rides of `firn_world::rehearsal`.
//!
//! With `FIRN_PRINTS=dir` the number of each ride goes to `dir/poses.txt`. A change that
//! only moves code leaves that file as it was.
use super::{Animator, CharacterTuning, Look, look::Part, people};
use firn_sim::weather::presets;
use firn_world::rehearsal::{Print, rides, world};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Ticks between two drawn frames, and so 62.5 frames a second.
const FRAME: u64 = 16;

#[test]
fn every_scripted_ride_draws_a_whole_skier() {
    let weather = &presets()[0];
    let hill = &world(weather);
    let rides = rides(hill, weather, 7);
    let next = AtomicUsize::new(0);
    let draw = |i: usize| {
        let ride = &rides[i];
        let mut anim = Animator::new(&CharacterTuning::default());
        anim.air = ride.setup.air();
        anim.requested = Look::random(i as u64);
        if i % 4 == 3 {
            anim.requested.part_mut(Part::Poles).style = people::NO_POLES;
        }
        // In the helmet view, looking on from outside, and changing between them.
        let worn = |tick: u64| match i % 3 {
            0 => 0.,
            1 => 1.,
            _ => (tick as f64 * 4e-4).sin().abs(),
        };
        let mut print = Print::default();
        ride.ski(hill, |s| {
            if s.tick % FRAME != 0 {
                return;
            }
            anim.worn = worn(s.tick);
            let pose = anim.on_hill(s, hill, FRAME as f64 * 1e-3);
            assert!(
                pose.origin.is_finite() && pose.bones.iter().all(|m| m.is_finite()),
                "{} at {}",
                ride.name,
                s.tick
            );
            print.numbers(pose.origin.to_array());
            for bone in &pose.bones {
                print.numbers(bone.to_cols_array().map(f64::from));
            }
            let snow = [pose.snow_cling, pose.high_spray, pose.packed_snow];
            print.numbers(snow.iter().chain(&pose.retrieving).map(|&v| f64::from(v)));
            print.numbers(
                pose.contact_snow
                    .iter()
                    .flat_map(|v| v.as_dvec4().to_array()),
            );
            for word in bytemuck::bytes_of(&pose.cloth).chunks(8) {
                let mut bits = [0; 8];
                bits[..word.len()].copy_from_slice(word);
                print.numbers([f64::from_bits(u64::from_le_bytes(bits))]);
            }
        });
        format!(
            "{i:03} {:016x} {} | {:?}\n",
            print.0, ride.name, ride.setup.ski
        )
    };
    let mut lines: Vec<String> = std::thread::scope(|scope| {
        let work = || {
            let mut out = vec![];
            loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= rides.len() {
                    return out;
                }
                out.push(draw(i));
            }
        };
        let jobs: Vec<_> = (0..8).map(|_| scope.spawn(work)).collect();
        jobs.into_iter().flat_map(|j| j.join().unwrap()).collect()
    });
    lines.sort();
    if let Some(dir) = std::env::var_os("FIRN_PRINTS") {
        std::fs::write(std::path::Path::new(&dir).join("poses.txt"), lines.concat()).unwrap();
    }
}
