use super::*;
use crate::{Song, assist::Assist};
use firn_sim::snapshot::Snapshot;
use firn_sim::{
    input::Buttons,
    snapshot::{SimEvent, SkierMode},
};

// A 60 Hz hand over the real contact solver. Sample every tick so a
// one-tick contact or a landing between display frames cannot disappear.
struct Rider<'a> {
    hill: &'a Slope,
    sim: Sim,
    hand: Assist,
    frames: u64,
}

impl Slope {
    fn ride(&self) -> Rider<'_> {
        let mut sim = Sim::new(self, Self::spawn(), Default::default());
        Self::tune(&mut sim);
        Rider {
            hill: self,
            sim,
            hand: Assist::default(),
            frames: 0,
        }
    }
}

impl Rider<'_> {
    fn frame(&mut self, input: InputFrame) -> Snapshot {
        let mut events = Vec::new();
        let start = self.frames * 1000 / 60;
        self.frames += 1;
        for _ in start..self.frames * 1000 / 60 {
            let guided = self.hand.guide(Some(&self.sim), input);
            let sent = self.hill.drive(&mut self.sim, guided);
            self.sim.step(self.hill, &sent);
            events.extend_from_slice(&self.sim.snapshot().events);
        }
        let mut sample = self.sim.snapshot().clone();
        sample.events = events;
        sample
    }
}

fn accents(seconds: usize, times: &[f64]) -> Chart {
    // Isolated non-musical impulses on a silent bed.
    let mut frames = vec![[0; 2]; 8000 * seconds];
    for &t in times {
        let start = (t * 8000.).round() as usize;
        frames[start..start + 12].fill([24_000; 2]);
    }
    Chart::read(&Song { rate: 8000, frames })
}

#[test]
fn the_box_approach_keeps_both_sticks_triggers_and_independent_feet() {
    let hill = Slope::cut(&[], 6., &accents(6, &[1., 2., 3.]));
    let lip = hill.forks[0].lip;
    let mut ride = hill.ride();
    ride.sim.restart(
        &hill,
        Spawn {
            x: hill.arc.x(lip) + 0.8,
            z: lip - 12.,
            ..Slope::spawn()
        },
    );
    for _ in 0..3 {
        ride.frame(InputFrame::default());
    }
    assert!(ride.sim.snapshot().skis.iter().any(|ski| ski.load > 20.));

    let mut assist = Assist::default();
    let input = InputFrame::from_axes(1., -0.7, 1., 1., Buttons::SLIDE)
        .with_body(-1., 0.8)
        .with_feet(-1., 0.6, 0.5);
    for hand in [input, input.mirrored(), InputFrame::default()] {
        let guided = assist.guide(Some(&ride.sim), hand);
        let sim = &mut ride.sim;
        let v = sim.skier.velocity();
        assert_eq!(hill.drive(sim, guided), hand);
        assert_eq!(sim.skier.grind.tune.pull, [0.; 2]);
        assert!(sim.skier.velocity().distance(v) < 1e-10);
    }
}

#[test]
fn a_carve_carries_wide_on_release_and_takes_weight_to_reverse() {
    let hill = Slope::cut(&[], 8., &accents(8, &[]));
    for side in [-1., 1.] {
        let mut ride = hill.ride();
        let mut ski = |turn: f64, frames| {
            let hand = InputFrame::from_axes(side * turn, 0., 0., 0., Buttons::default());
            for _ in 0..frames {
                ride.frame(hand);
                assert_ne!(ride.sim.snapshot().mode, SkierMode::Crashed);
            }
            let s = ride.sim.snapshot();
            println!(
                "t={:.2} x={:.2} z={:.2} vx={:.2}",
                s.time, s.com.x, s.com.z, s.velocity.x
            );
            (-side * s.com.x, -side * s.velocity.x)
        };
        ski(0., 30);
        let (edge, speed) = ski(1., 150);
        let (free, coast) = ski(0., 60);
        let (_, first) = ski(-1., 6);
        let (_, later) = ski(-1., 90);
        assert!(speed > 8. && free > 25. && free > edge + 5.);
        assert!(first > 0. && later < coast - 4.);
    }
}

#[test]
fn speed_changes_arrival_time_and_neutral_keeps_the_chosen_line() {
    let hill = Slope::cut(&[], 9., &accents(9, &[]));
    let run = |x, vz, go, slow| {
        let mut ride = hill.ride();
        ride.sim.restart(
            &hill,
            Spawn {
                x,
                speed: vz * (1. + GRADE * GRADE).sqrt(),
                ..Slope::spawn()
            },
        );
        let mut arrival = None;
        let mut release = 0.;
        for frame in 0..420 {
            let hand = if frame < 120 {
                InputFrame::from_axes(0., 0., go, slow, Buttons::default())
            } else {
                InputFrame::default()
            };
            let s = ride.frame(hand);
            if s.com.z >= 180. {
                arrival.get_or_insert(s.time);
            }
            assert_ne!(s.mode, SkierMode::Crashed);
            if frame == 119 {
                release = s.velocity.z;
            }
        }
        let s = ride.sim.snapshot();
        assert!((s.com.x - x).abs() < 1.);
        let offset = arrival.expect("crossed 180 m") - 180. / PACE;
        println!(
            "vz={vz} go={go} brake={slow}: at 2s {release:.2} m/s, 180m {offset:+.3}s, at 7s x={:.2} z={:.2} vz={:.2}",
            s.com.x, s.com.z, s.velocity.z
        );
        (offset, release, s.velocity.z)
    };
    let (late, _, _) = run(-45., 28., 0., 0.);
    let (early, _, _) = run(45., 42., 0., 0.);
    assert!(late > 0.5 && early < -0.4);
    let (glide, _, _) = run(0., PACE, 0., 0.);
    let (tuck, _, _) = run(0., PACE, 1., 0.);
    let (brake, checked, recovered) = run(0., PACE, 0., 1.);
    assert!(tuck < glide - 0.04 && brake > glide + 0.2);
    assert!(checked < PACE - 2. && recovered > checked + 1.);
}

#[test]
fn switch_pitch_damping_only_touches_a_loaded_ski_on_snow() {
    let hill = Slope::new(&mut accents(6, &[]), 6.);
    let mut ride = hill.ride();
    for frame in 1..=180 {
        let buttons = if frame == 60 {
            Buttons::SWITCH
        } else {
            Buttons::default()
        };
        ride.frame(InputFrame {
            buttons,
            ..InputFrame::default()
        });
    }
    let skier = &mut ride.sim.skier;
    assert!(skier.tricks.in_switch());
    skier.tune.boot_damp = [37., 0.32];
    skier.skis[0].report.load = 200.;
    skier.skis[1].report.load = 0.;
    let axis = skier.feet[0].pose.q * DVec3::X;
    for boot in &mut skier.feet {
        boot.spin = boot.pose.q * DVec3::X;
    }
    let free = skier.feet[1].spin;
    skier.grind.mode = firn_sim::grind::Mode::On;
    damp_switch_pitch(skier);
    assert_eq!(skier.feet[0].spin, axis);
    skier.grind.mode = firn_sim::grind::Mode::Free;
    damp_switch_pitch(skier);
    assert!(skier.feet[0].spin.dot(axis) < 1.);
    assert_eq!(skier.feet[1].spin, free);
    assert_eq!(skier.tune.boot_damp, [37., 0.32]);
    skier.tricks = Default::default();
    let before = skier.feet[0].spin;
    damp_switch_pitch(skier);
    assert_eq!(skier.feet[0].spin, before);
    assert_eq!(skier.tune.boot_damp, [37., 0.32]);
}

#[test]
fn recovering_an_edge_preserves_linear_momentum_and_leaves_a_flat_run_alone() {
    let hill = Slope::new(&mut accents(6, &[]), 6.);
    let mut ride = hill.ride();
    let skier = &mut ride.sim.skier;
    let initial = skier.velocity();
    let boot = skier.feet[0].velocity;
    let torso = skier.upper.velocity;
    let right = -DVec3::X;
    skier.control.sense.right = right;
    skier.control.sense.lean = 0.52;
    catch_edge(skier, GRADE);
    assert_eq!(skier.feet[0].velocity, boot);
    assert_eq!(skier.upper.velocity, torso);
    catch_edge(skier, -0.48);
    assert!((skier.feet[0].velocity - boot).dot(right) > 0.);
    assert!((skier.upper.velocity - torso).dot(right) < 0.);
    assert!(skier.velocity().distance(initial) < 1e-10);
    skier.control.sense.lean = -0.52;
    catch_edge(skier, -0.48);
    assert!(skier.feet[0].velocity.distance(boot) < 1e-10);
    assert!(skier.upper.velocity.distance(torso) < 1e-10);
}

#[test]
fn terrain_is_continuous_and_each_gradient_matches_the_snow() {
    let mut chart = accents(34, &[0.5, 1.3, 2.1, 6., 10.9, 24., 27.5, 31.]);
    let hill = Slope::new(&mut chart, 34.);
    assert_eq!(hill.flights.len(), 2);
    assert!((hill.flights[0].size - hill.flights[1].size).abs() > 0.2);
    assert!(hill.knots.windows(2).all(|ab| ab[0].z < ab[1].z));
    for point in &hill.knots {
        let h = 0.0001;
        let dy = (hill.height(5., point.z + h) - hill.height(5., point.z - h)) / (2. * h);
        assert!((dy - point.grade).abs() < 0.0001, "{point:?} {dy}");
    }
    for f in &hill.flights {
        assert!(f.lip < f.catch);
        assert!((hill.surface(0., f.catch).dhdz + 0.21 + 0.20 * f.size).abs() < 1e-9);
    }
    assert!(Slope::new(&mut accents(6, &[]), 6.).rails().is_empty());
}

#[test]
fn the_side_hit_meets_the_snow_with_the_same_slope() {
    let fork = Fork {
        lip: 30.,
        end: 92.,
        side: -1.,
    };
    let arc = Bends {
        width: 11.,
        frequency: 0.012,
    };
    let surface = |x: f64, z: f64| {
        let mut p = SurfacePoint {
            height: 0.,
            dhdx: 0.,
            dhdz: 0.,
        };
        fork.terrain(arc, x, z, &mut p);
        p
    };
    for d in [0., -5., 2.8, 4., 5.9, 7.] {
        for dz in [-12., -6., 1., 8., 13., 24.] {
            let z = fork.lip + dz;
            let x = arc.x(z) + d;
            let p = surface(x, z);
            let h = 1.0e-5;
            let dx = (surface(x + h, z).height - surface(x - h, z).height) / (2. * h);
            let slope = (surface(x, z + h).height - surface(x, z - h).height) / (2. * h);
            assert!((dx - p.dhdx).abs() < 1.0e-5 && (slope - p.dhdz).abs() < 1.0e-5);
            if d <= 2.8 || dz == -12. || dz == 24. {
                assert!(p.height < 1.0e-10);
            }
            if d > 6. && dz == 8. {
                assert!(p.height > 1.4);
            }
        }
    }
}

#[test]
fn a_transition_fits_between_main_jumps_without_eating_either_catch() {
    let mut chart = accents(31, &[4., 9.1, 13.9, 17.35, 24.5, 28.]);
    for a in &mut chart.accents {
        a.strength = if a.at == 4. {
            1.
        } else if a.at == 24.5 {
            0.85
        } else {
            0.5
        };
    }
    let hill = Slope::new(&mut chart, 31.);
    assert_eq!(hill.flights.len(), 3);
    assert!(hill.knots.windows(2).all(|ab| ab[0].z < ab[1].z));
    for pair in hill.flights.windows(2) {
        let flat = pair[1].lip - pair[0].catch;
        assert!(flat >= (RUN_IN + RECOVERY) * 0.9 + 3.);
    }
    let middle = hill.flights[1].lip / PACE - LEAD;
    assert!((middle - 13.9).abs() < 0.11);
    assert!(hill.flights[0].size > 0.95);
}

#[test]
fn curved_boxes_stay_under_the_visible_line() {
    // Use the real rail builder on both halves of a sweeping bend.
    let times: Vec<_> = (0..30).map(|i| i as f64 + 0.3).collect();
    let hill = Slope::cut(&[], 30., &accents(30, &times));
    assert!(hill.rails().len() >= 4);
    for rail in hill.rails() {
        for sample in 0..=24 {
            let p = rail.at(rail.length() * sample as f64 / 24.).p;
            let miss = (p.x - hill.arc.x(p.z)).abs();
            assert!(miss < 0.1, "rail is {miss:.3} m off at {p:?}");
            let rise = p.y - super::sample(&hill.knots, p.z).y;
            assert!((rise - 0.38).abs() < 0.08, "height {rise:.3} at {p:?}");
        }
    }
}

#[test]
fn switch_can_unwind_a_carve_on_the_ramp_and_ride_out() {
    let hill = Slope::cut(&[(5., 0.5)], 14., &accents(14, &[]));
    let mut ride = hill.ride();
    let mut touched = false;
    for frame in 0..660 {
        let remaining = hill.flights[0].lip - ride.sim.snapshot().com.z;
        let turn = match remaining {
            52.0..90.0 => -0.8,
            8.0..52.0 => 0.8,
            _ => 0.,
        };
        let buttons = if frame == 60 {
            Buttons::SWITCH
        } else {
            Buttons::default()
        };
        let hand = InputFrame::from_axes(turn, 0., 0., 0., buttons);
        let s = ride.frame(hand);
        assert_ne!(s.mode, SkierMode::Crashed, "frame {frame}");
        if remaining < 40. {
            assert!(ride.sim.skier.tricks.in_switch());
        }
        touched |= remaining < 0.
            && s.events
                .iter()
                .any(|e| matches!(e, SimEvent::Landing { .. }));
    }
    assert!(touched);
}

#[test]
fn the_lip_adds_no_impulse_and_a_fresh_spin_turns_in_flight() {
    let hill = Slope::cut(&[(5.5, 1.)], 14., &accents(14, &[]));
    let mut ride = hill.ride();
    let mut assist = Assist::default();
    let mut takeoff = None;
    for _ in 0..10_000 {
        let s = ride.sim.snapshot();
        let hand = if s.mode == SkierMode::Airborne {
            let t = *takeoff.get_or_insert_with(|| {
                println!(
                    "takeoff event at {:.3}s, position {:?}, velocity {:?}",
                    s.time, s.com, s.velocity
                );
                s.time
            });
            if s.time - t > 0.6 {
                assert!(s.trick.turned[0].abs() > 0.8);
                return;
            }
            InputFrame::from_axes(1., 0., 0., 0., Buttons::default())
        } else {
            InputFrame::default()
        };
        // Include the first unloaded ticks, before Takeoff is announced.
        let guided = assist.guide(Some(&ride.sim), hand);
        let sim = &mut ride.sim;
        let v = sim.skier.velocity();
        let sent = hill.drive(sim, guided);
        assert_eq!(sim.skier.velocity(), v);
        sim.step(&hill, &sent);
        assert_ne!(sim.snapshot().mode, SkierMode::Crashed);
    }
    panic!("missed the jump");
}
// Before cutting the landing to match an unassisted glide, eight of
// these nine approaches fell on the flat bottom of the gap.
#[test]
fn free_glide_lands_across_the_speed_band() {
    let chart = accents(14, &[]);
    for size in [0., 0.5, 1.] {
        let hill = Slope::cut(&[(5., size)], 14., &chart);
        for speed in [30., 36., 41.] {
            let mut rider = hill.ride();
            rider.sim.restart(
                &hill,
                Spawn {
                    speed: speed * (1. + GRADE * GRADE).sqrt(),
                    ..Slope::spawn()
                },
            );
            let mut caught = false;
            for _ in 0..820 {
                let s = rider.frame(InputFrame::default());
                assert_ne!(s.mode, SkierMode::Crashed, "{size} at {speed} m/s");
                for e in s.events {
                    if let SimEvent::Landing { speed: impact } = e
                        && s.com.z > hill.flights[0].lip
                    {
                        assert!(impact < 9., "{impact} on {size} at {speed} m/s");
                        caught = true;
                    }
                }
                if s.com.z > hill.flights[0].catch + 58. {
                    break;
                }
            }
            assert!(caught, "{size} at {speed} m/s skipped the jump");
        }
    }
}

#[test]
fn rolling_walls_offer_three_lines_at_the_same_speed() {
    let hill = Slope::cut(&[(5., 0.8)], 16., &accents(16, &[]));
    let f = &hill.flights[0];
    for z in [f.bypass[0].z, f.lip - 12., f.lip, f.catch, f.bypass[2].z] {
        for x in -48..48 {
            let x = f64::from(x);
            let step = 1e-4;
            let s = hill.bed(x, z);
            let dx = (hill.height(x + step, z) - hill.height(x - step, z)) / (2. * step);
            let dz = (hill.height(x, z + step) - hill.height(x, z - step)) / (2. * step);
            assert!(
                (s.dhdx - dx).abs() < 1e-4 && (s.dhdz - dz).abs() < 1e-4,
                "{x}, {z}"
            );
        }
    }
    for (x, window) in [
        (0., 2.0..2.7),
        (15., 0.7..1.5),
        (-49., 0.0..0.1),
        (44., 0.0..0.1),
    ] {
        let mut rider = hill.ride();
        rider.sim.restart(
            &hill,
            Spawn {
                x,
                ..Slope::spawn()
            },
        );
        let mut air = 0.;
        for _ in 0..750 {
            let s = rider.frame(InputFrame::default());
            assert_ne!(s.mode, SkierMode::Crashed);
            air = f64::max(air, rider.sim.skier.control.flight.air);
            if s.com.z > f.catch + 60. {
                break;
            }
        }
        assert!(window.contains(&air), "x {x} held {air:.3} s of air");
    }
}

#[test]
fn only_the_landing_moves_towards_a_beat_and_replay_restores_its_shape() {
    let mut chart = accents(16, &[]);
    let mut land = |beat: Option<f64>| {
        chart.beats = beat.into_iter().map(|t| t - LEAD).collect();
        let hill = Slope::cut(&[(5., 1.)], 16., &chart);
        let mut rider = hill.ride();
        let mut lift = None;
        for _ in 0..720 {
            let s = rider.frame(InputFrame::default());
            assert_ne!(s.mode, SkierMode::Crashed);
            if s.mode == SkierMode::Airborne && lift.is_none() {
                lift = Some((s.tick, s.com, s.velocity));
            }
            if let Some(impact) = s.events.iter().find_map(|e| match e {
                SimEvent::Landing { speed } => Some(*speed),
                _ => None,
            }) {
                let wave = hill.wave();
                hill.seek(0.);
                assert_eq!(hill.wave(), glam::Vec4::ZERO);
                hill.seek(s.time);
                assert_eq!(hill.wave(), wave);
                return (lift.unwrap(), s.time, impact, wave.z);
            }
        }
        panic!("no catch")
    };
    let (launch, at, impact, _) = land(None);
    for offset in [-0.18, 0.18] {
        let beat = at + offset;
        let (lift, time, hit, height) = land(Some(beat));
        assert_eq!(launch, lift);
        assert!((time - beat).abs() < 0.05 && height as f64 * offset < 0.);
        assert!(hit < impact + 0.4);
    }
}
