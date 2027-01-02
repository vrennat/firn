//! Falling into The Twins anywhere, and standing on their banks again.
use super::*;
use firn_sim::{
    glam::{DQuat, DVec3},
    input::InputFrame,
    sim::{Setup, Sim, Spawn, TICK},
    snapshot::{SimEvent, SkierMode},
    terrain::Terrain,
};

#[test]
fn whoever_falls_into_the_twins_skis_on_from_the_nearest_bank() {
    let w = snow();
    let mut tried = [0; 2];
    let mut longest = 0_f64;
    for (i, j) in (0..14).flat_map(|i| (0..17).map(move |j| (i, j))) {
        let (x, z) = (1700. + f64::from(i) * 140., 2150. + f64::from(j) * 140.);
        let Some(water) = w.water(x, z) else { continue };
        let turn = f64::from(i * 7 + j * 3);
        let heading = DQuat::from_rotation_y(turn) * DVec3::Z;
        let spawn = Spawn {
            x,
            z,
            heading,
            speed: 0.,
        };
        let mut sim = Sim::new(w, spawn, Setup::default());
        let speed = f64::from((i + j) % 4) * 12.;
        let s = &mut sim.skier;
        let up = water.level + 3. - s.feet[0].pose.p.y;
        for b in [&mut s.upper, &mut s.pelvis].into_iter().chain(&mut s.feet) {
            b.pose.p.y += up;
            b.velocity = heading * speed - DVec3::Y * 6.;
        }
        let mut wet = None;
        let mut last = DVec3::ZERO;
        let mut ashore = None;
        for tick in 0..9000 {
            last = if ashore.is_none() {
                sim.snapshot().com
            } else {
                last
            };
            sim.step(w, &InputFrame::default());
            let fallen = sim.snapshot().mode == SkierMode::Crashed;
            let splash = |e: &SimEvent| matches!(e, SimEvent::WaterEntry { .. });
            if sim.snapshot().events.iter().any(splash) {
                wet.get_or_insert(tick);
            } else if !fallen && wet.is_some() && ashore.is_none() {
                ashore = Some(tick);
            }
            if ashore.is_some_and(|t| tick > t + 1500) {
                assert!(!fallen, "fell on the bank after {x} {z}");
                break;
            }
        }
        // The fastest near a bank fly over it and come down on the snow.
        if wet.is_none() {
            let at = sim.snapshot().com;
            assert!(w.water(at.x, at.z).is_none(), "no splash at {x} {z}");
            continue;
        }
        tried[usize::from(water.basin)] += 1;
        let time = f64::from(ashore.unwrap_or_else(|| panic!("left in {x} {z}")) - wet.unwrap());
        longest = longest.max(time * TICK);
        let far = |s: &Spawn| DVec3::new(s.x - last.x, 0., s.z - last.z).length();
        let bank = (w.shore(water.basin).iter())
            .min_by(|a, b| far(a).total_cmp(&far(b)))
            .unwrap();
        let at = sim.snapshot().com;
        let off = DVec3::new(at.x - bank.x, 0., at.z - bank.z).length();
        assert!(off < 25., "{x} {z}: {off:.0} m from the nearest bank");
        assert!(w.water(at.x, at.z).is_none(), "{x} {z}: back in at {at}");
    }
    println!("{tried:?} falls, ashore after {longest:.2} s at most");
    assert!(tried[0] > 40 && tried[1] > 0, "{tried:?}");
    assert!(longest < 4.5, "{longest:.2} s");
}
