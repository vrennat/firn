//! Getting up in openings nobody picked by hand. A single start can pass or
//! fail by luck, so count the faults over many.
use super::*;

const GAPS: usize = 148;

#[test]
fn the_body_stays_out_of_both_trunks_in_random_gaps() {
    let mut seed = 0x9e37_79b9_u64;
    let mut roll = |from: f64, to: f64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        from + (to - from) * ((seed >> 11) as f64 / (1_u64 << 53) as f64)
    };
    let gaps: Vec<_> = (0..GAPS)
        .map(|i| {
            let side = if roll(0., 1.) < 0.5 { -1. } else { 1. };
            let speed = roll(3., 17.);
            let offset = side * roll(0.05, 0.22);
            let radius = roll(0.14, 0.34);
            let dx = -side * roll(1.3, 2.1);
            let dz = roll(-1.3, 1.3);
            let lane = [Lane::Ice, Lane::Groomed, Lane::Powder][i % 3];
            let ski = [SkiPreset::Carver, SkiPreset::AllMountain, SkiPreset::Float][i / 3 % 3];
            let trees = [(offset, 0., radius), (offset + dx, dz, 0.31)];
            (lane, ski, speed, trees)
        })
        .collect();
    let found: Vec<Recovery> = std::thread::scope(|s| {
        let parts: Vec<_> = gaps
            .chunks(GAPS.div_ceil(4))
            .map(|part| {
                s.spawn(move || {
                    let mut found = vec![];
                    for &(lane, ski, speed, trees) in part {
                        let (ride, trees) = trees_on_slope(lane, ski, 60., speed, &trees);
                        found.push(measure_recovery(ride, &trees, 60));
                    }
                    found
                })
            })
            .collect();
        parts.into_iter().flat_map(|p| p.join().unwrap()).collect()
    });
    let count = |fault: fn(&Recovery) -> bool| found.iter().filter(|r| fault(r)).count();
    let faults = [
        count(|r| r.body < 0.),
        count(|r| r.limbs < 0.),
        count(|r| r.ski < 0.),
        count(|r| r.hip_accel > 140.),
    ];
    println!("bodies, limbs and skis in a trunk, hips jerked: {faults:?} of {GAPS}");
    let most = [0, 3, 1, 15];
    assert!(
        faults.iter().zip(most).all(|(n, most)| *n <= most),
        "bodies, limbs and skis in a trunk, hips jerked: {faults:?}, at most {most:?}"
    );
}
