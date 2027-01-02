//! Three linked jumps off Crowbar. Use the real gate and the speed
//! carried out of each landing, never a restart between kickers.
use super::snow;
use crate::leaps::{leaps, ride};
use firn_sim::{
    input::{Buttons, InputFrame},
    sim::{Setup, Sim, Spawn},
    ski::SkiPreset,
    snapshot::SkierMode,
    weather::presets,
};

#[test]
fn three_step_downs_to_switchyard() {
    let w = snow();
    let gate = &w.drop_points()[10];
    let finish = w.finishes().iter().find(|g| g.finishes_drop(10)).unwrap();
    let jumps: Vec<_> = leaps(w).into_iter().filter(|j| j.line == 10).collect();
    assert_eq!(jumps.len(), 3);
    for go in [0., 0.5, 1.] {
        let mut sim = Sim::new(
            w,
            Spawn {
                x: gate.position.x,
                z: gate.position.z,
                heading: gate.facing.with_y(0.).normalize(),
                speed: 2.5,
            },
            Setup::in_weather(SkiPreset::AllMountain, &presets()[0]),
        );
        for (index, jump) in jumps.iter().enumerate() {
            let t = ride(w, jump, &mut sim, |_, _| {
                InputFrame::from_axes(0., 0., go, 0., Buttons::default())
            });
            let mph = t.speed / 0.44704;
            assert!(
                !t.fell && t.air > 1.5 && t.far > 30. && t.share < 1.,
                "go {go} {} {t:?}",
                jump.name
            );
            if index == 0 {
                assert!(mph >= 55., "first lip at {mph} mph");
            }
            if go == 1. && index == 2 {
                assert!(mph >= 80. && t.air > 3. && t.far < 213., "{t:?}");
            }
        }
        let mut crossed = false;
        for _ in 0..18000 {
            let before = sim.snapshot().com;
            sim.step(w, &InputFrame::default());
            crossed = finish.crossed(before, sim.snapshot().com);
            if crossed || sim.fall().is_some() {
                break;
            }
        }
        let s = sim.snapshot();
        assert!(
            crossed && s.mode == SkierMode::Skiing,
            "go {go} {:?} {:?}",
            s.com,
            sim.fall_cause()
        );
    }
}

#[test]
fn crowbar_skis_down_to_the_big_air_gate() {
    use firn_sim::terrain::Terrain;
    let w = snow();
    let m = w.mountain();
    let path = m.connections().find(|p| p[0] == m.drops[8].at).unwrap();
    let (x, z) = m.drops[10].at;
    let mut height = w.height(path[0].0, path[0].1);
    for &(u, v) in &path[1..] {
        let next = w.height(u, v);
        assert!(next < height, "uphill near the wind hut at {u}, {v}");
        w.obstacles(u, v, 4., &mut |_| panic!("blocked at {u}, {v}"));
        height = next;
    }
    let &(u, v) = path.last().unwrap();
    assert!(firn_sim::math::hypot(u - x, v - z) < 5.);
}

#[test]
fn coasting_from_crowbar_follows_pry_past_the_fork() {
    let w = snow();
    let gate = &w.drop_points()[8];
    let mut skier = Sim::new(
        w,
        Spawn {
            x: gate.position.x,
            z: gate.position.z,
            heading: gate.facing.with_y(0.).normalize(),
            speed: 2.5,
        },
        Setup::in_weather(SkiPreset::AllMountain, &presets()[0]),
    );
    for _ in 0..22000 {
        if skier.snapshot().com.x >= 620. || skier.fall().is_some() {
            break;
        }
        skier.step(w, &InputFrame::default());
    }
    let p = skier.snapshot().com;
    assert!(skier.fall().is_none() && p.x >= 620., "{p:?}");
    assert!(
        w.mountain()
            .route(8)
            .any(|(x, z)| firn_sim::math::hypot(p.x - x, p.z - z) < 8.),
        "coasted off Pry at {p:?}"
    );
}

#[test]
fn the_switchyard_bank_carries_a_wide_entry_and_a_straight_exit() {
    use firn_sim::{glam::DVec3, terrain::Terrain};

    let w = snow();
    // A skier coming through the arch to the outside can ride 32 m up
    // the bank. Keep room beyond the track for a missed turn.
    for post in w.switchyard_fence() {
        assert!((post - DVec3::new(506., post.y, 2070.)).length() > 108.);
    }

    // Follow the diagonal across the change of banks. A crest here can
    // throw a skier across the lane even with the skis pointing straight.
    let line = DVec3::new(0.44, 0., 0.90).normalize();
    let height = |t: f64| w.height(650. + t * line.x, 2200. + t * line.z);
    for t in (12..=64).step_by(2) {
        let t = f64::from(t);
        let grade_change = (2. * height(t) - height(t - 10.) - height(t + 10.)) / 10.;
        assert!(
            grade_change < 0.15,
            "convex break at {t} m ({grade_change})"
        );
    }
}

#[test]
fn switchyard_keeps_the_surveyed_takeoffs_and_landings() {
    use firn_sim::terrain::Terrain;

    let w = snow();
    let m = w.mountain();
    let plan = m.shape(&|_| {});
    let mut checked = [0; 3];
    for jump in m.jumps().iter().filter(|j| (12..=14).contains(&j.line)) {
        checked[jump.line - 12] += 1;
        let ((x, z), axis) = m.lip(jump);
        let name = &m.drops[jump.line].name;
        assert_eq!(axis, (1., 0.), "{name} at {x}");
        // Check the surface actually sampled by the skis, including
        // between posts and all the way out to both flags.
        for run in [-6., -2., 0.] {
            let centre = w.height(x + run, z);
            for i in -32..=32 {
                let u = jump.width * f64::from(i) / 32.;
                let delta = w.height(x + run, z + u) - centre;
                assert!(delta.abs() < 0.01, "{name} at {x}, {run} by {u}: {delta}");
            }
        }
        // The separate mountain finishing pass grades the Big Air bank
        // nearby. It must leave every post of the built features alone.
        let half = if jump.lip == crate::Lip::Hip {
            24
        } else {
            jump.width.ceil() as i32 + 4
        };
        for along in (-(jump.ramp as i32 + 1) / 2)..=20 {
            for cross in -half / 2..=half / 2 {
                let at =
                    (z as i32 / 2 + cross) as usize * w.posts() + (x as i32 / 2 + along) as usize;
                assert_eq!(
                    w.ground()[at],
                    plan.ground[at],
                    "{name} at {x}, post {along}, {cross}"
                );
            }
        }
    }
    assert_eq!(checked, [3; 3]);
}
