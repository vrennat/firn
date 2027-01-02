use super::*;
use crate::{Song, assist::Assist, chart::Accent};
use firn_sim::snapshot::Snapshot;
use firn_sim::{
    input::Buttons,
    snapshot::{SimEvent, SkierMode},
};

const SEED: u32 = 7;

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

/// The jumps that somebody who keeps to the clock takes before the song ends.
fn in_song(hill: &Slope, seconds: f64) -> &[Flight] {
    let end = hill.timing.distance_at(seconds);
    &hill.flights[..hill.flights.partition_point(|f| f.lip < end)]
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
fn the_box_approach_keeps_both_sticks_triggers_and_pressure() {
    let hill = Slope::cut(&[], 6., &accents(6, &[1., 2., 3.]), SEED);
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
        .with_pressure(-1.);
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
fn switch_carves_light_and_score_the_same_side_as_the_turn() {
    use crate::line::{Line, Move};

    let hill = Slope::cut(&[], 6., &accents(6, &[]), SEED);
    for side in [-0.55, 0.55] {
        let mut ride = hill.ride();
        let mut line = Line::new(accents(6, &[]), 6.);
        for frame in 0..204 {
            let button = if frame == 24 {
                Buttons::SWITCH
            } else {
                Buttons::default()
            };
            let turn = if frame < 120 { 0. } else { side };
            let s = ride.frame(InputFrame::from_axes(turn, 0., 0., 0., button));
            line.riding(s.time - LEAD, &s, Some((turn, hill.arc)));
        }
        assert!(ride.sim.skier.tricks.in_switch());
        assert!(ride.sim.snapshot().velocity.x * side < -2.);
        assert!(line.pressure() * side as f32 > 0.3);
        assert_eq!(line.hits, 1);
        assert_eq!(line.last.unwrap().action, Move::Carve { right: side > 0. });
    }
}

#[test]
fn a_switch_carve_can_cross_either_bank_and_change_edges() {
    let hill = Slope::cut(&[], 8., &accents(8, &[]), SEED);
    for side in [-0.93, 0.93] {
        let mut ride = hill.ride();
        ride.sim.restart(
            &hill,
            Spawn {
                x: 5.2,
                speed: 35.54,
                ..Slope::spawn()
            },
        );
        // Pivot, hold an edge for two seconds and turn back while
        // climbing the bank. The skier still carries speed across it.
        let mut start = 0.;
        let mut outward = 0.;
        for frame in 0..366 {
            let buttons = if frame == 24 {
                Buttons::SWITCH
            } else {
                Buttons::default()
            };
            let steer = match frame {
                0..120 => 0.,
                120..240 => side,
                _ => -side,
            };
            let s = ride.frame(InputFrame::from_axes(steer, 0., 0., 0., buttons));
            assert_ne!(s.mode, SkierMode::Crashed, "{side} at {:.3}", s.time);
            if frame == 119 {
                start = s.com.x;
            } else if frame == 239 {
                assert!(ride.sim.skier.tricks.in_switch());
                assert!((start - s.com.x) * side.signum() > 12.);
                outward = -side.signum() * s.velocity.x;
            }
        }
        assert!(ride.sim.skier.tricks.in_switch());
        assert!(outward + side.signum() * ride.sim.snapshot().velocity.x > 4.);
    }
}

#[test]
fn a_carve_carries_wide_on_release_and_takes_weight_to_reverse() {
    let hill = Slope::cut(&[], 8., &accents(8, &[]), SEED);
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
    let hill = Slope::cut(&[], 9., &accents(9, &[]), SEED);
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
    // Down the middle of the valleys to both sides of the first.
    let (late, _, _) = run(-WIDE, 28., 0., 0.);
    let (early, _, _) = run(WIDE, 42., 0., 0.);
    assert!(late > 0.5 && early < -0.4);
    let (glide, _, _) = run(0., PACE, 0., 0.);
    let (tuck, _, _) = run(0., PACE, 1., 0.);
    let (brake, checked, recovered) = run(0., PACE, 0., 1.);
    assert!(tuck < glide - 0.04 && brake > glide + 0.2);
    assert!(checked < PACE - 2. && recovered > checked + 1.);
}

#[test]
fn the_snow_far_to_the_side_skis_like_the_snow_near_the_middle() {
    let hill = Slope::cut(&[], 9., &accents(9, &[]), SEED);
    let run = |x: f64| {
        let mut ride = hill.ride();
        ride.sim.restart(
            &hill,
            Spawn {
                x,
                heading: DVec3::new(0.3, 0., 1.).normalize(),
                ..Slope::spawn()
            },
        );
        let carve = InputFrame::from_axes(0.4, 0., 0., 0., Buttons::default());
        let mut way = vec![];
        for frame in 0..300 {
            let hand = if frame < 120 {
                carve
            } else {
                InputFrame::default()
            };
            let s = ride.frame(hand);
            assert_ne!(s.mode, SkierMode::Crashed, "{x} m out, frame {frame}");
            way.push(s.com - DVec3::X * x);
        }
        way
    };
    // The low drifts come again every 120 m, so both start on the same snow. The
    // walls of the two sides are not equally high.
    for x in [480., -480.] {
        let out = 11_760_f64.copysign(x);
        let (near, far) = (run(x), run(x + out));
        let apart = near.iter().zip(&far).map(|(a, b)| a.distance(*b));
        let most = apart.fold(0., f64::max);
        assert!(
            most < 0.001,
            "{most} m apart after a start at {} m",
            x + out
        );
    }
}

#[test]
fn a_full_tuck_can_ski_past_the_final_feature_until_the_song_ends() {
    let seconds = 96.;
    let hill = Slope::cut(&[], seconds, &accents(1, &[]), SEED);
    let mut ride = hill.ride();
    let pace = 42.;
    let z = (seconds - 2.) * pace;
    ride.sim.restart(
        &hill,
        Spawn {
            z,
            speed: pace,
            ..Slope::spawn()
        },
    );
    let tuck = InputFrame::from_axes(0., 0., 1., 0., Buttons::default());
    for _ in 0..120 {
        let s = ride.frame(tuck);
        assert_ne!(s.mode, SkierMode::Crashed, "z {:.1}", s.com.z);
    }
    assert!(ride.sim.snapshot().com.z > z + 2. * PACE);
}

#[test]
fn switch_pitch_damping_only_touches_a_loaded_ski_on_snow() {
    let hill = Slope::new(&mut accents(6, &[]), 6., SEED);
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
    let hill = Slope::new(&mut accents(6, &[]), 6., SEED);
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
    let hill = Slope::new(&mut chart, 34., SEED);
    assert_eq!(in_song(&hill, 34.).len(), 2);
    assert!((hill.flights[0].size - hill.flights[1].size).abs() > 0.2);
    assert!(hill.knots.windows(2).all(|ab| ab[0].z < ab[1].z));
    for point in &hill.knots {
        let h = 0.0001;
        // The middle of the run lies between the banks.
        let x = hill.arc.x(point.z);
        let dy = (hill.height(x, point.z + h) - hill.height(x, point.z - h)) / (2. * h);
        assert!((dy - point.grade).abs() < 0.0001, "{point:?} {dy}");
    }
    for f in &hill.flights {
        assert!(f.lip < f.catch);
        assert!((hill.surface(0., f.catch).dhdz + 0.21 + 0.20 * f.size).abs() < 1e-9);
    }
    assert!(
        Slope::new(&mut accents(6, &[]), 6., SEED)
            .rails()
            .is_empty()
    );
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
fn the_course_and_the_music_share_one_ordered_timeline() {
    let lifts = [(5., 0.5), (34., 1.), (43., 0.), (53., 1.), (75., 0.5)];
    let timing = Timing::new(&lifts);
    assert!(timing.distance_at(34.) > distance_at(34.));
    for pair in lifts.windows(2) {
        let (at, size) = pair[0];
        let room = timing.distance_at(pair[1].0) - timing.distance_at(at) - gap(size);
        assert!(room >= (RUN_IN + RECOVERY) * 0.9 + 3. - 1e-9);
    }
    let mut previous = -1.;
    for i in -15..=840 {
        let t = f64::from(i) * 0.1;
        let z = timing.distance_at(t);
        assert!(z > previous);
        assert!((timing.time_at(z) - t).abs() < 1e-9);
        previous = z;
    }
}

#[test]
fn long_glides_reach_the_next_lift_and_land_each_jump() {
    let lifts = [(5., 0.5), (27., 0.25), (49., 0.75)];
    let hill = Slope::cut(&lifts, 56., &accents(56, &[]), SEED);
    let mut ride = hill.ride();
    let mut jumps = 0;
    let mut landings = 0;
    for _ in 0..56 * 60 {
        let s = ride.frame(InputFrame::default());
        assert_ne!(s.mode, SkierMode::Crashed);
        for event in s.events {
            match event {
                SimEvent::Takeoff => {
                    let error = s.time - LEAD - lifts[jumps].0;
                    assert!(error.abs() < 1., "jump {jumps} off by {error:.2} s");
                    assert!((s.com.z - hill.flights[jumps].lip).abs() < 12.);
                    jumps += 1;
                }
                SimEvent::Landing { .. } => landings += 1,
                _ => {}
            }
        }
    }
    assert_eq!(jumps, lifts.len());
    assert_eq!(landings, jumps);
}

#[test]
fn a_straight_glide_keeps_reaching_the_lips_on_the_beat() {
    let lifts = [
        (6., 1.),
        (20., 0.5),
        (36., 1.),
        (52., 0.4),
        (70., 1.),
        (92., 0.5),
    ];
    let hill = Slope::cut(&lifts, 100., &accents(100, &[]), SEED);
    let mut ride = hill.ride();
    let mut jumps = hill.flights.iter().zip(lifts).peekable();
    while let Some((flight, (at, _))) = jumps.peek() {
        let s = ride.frame(InputFrame::default());
        assert_ne!(s.mode, SkierMode::Crashed, "before the jump at {at} s");
        if s.com.z >= flight.lip {
            let late = s.time - LEAD - at;
            assert!(late.abs() < 0.4, "the jump at {at} s came at {late:+.2} s");
            jumps.next();
        }
    }
}

#[test]
fn a_sustained_beat_mixes_short_and_full_jumps_on_the_pulse() {
    let beats: Vec<_> = (0..120).map(|i| f64::from(i) * 0.5).collect();
    let mut chart = accents(60, &beats);
    assert_eq!(chart.changes().count(), 0);
    let hill = Slope::new(&mut chart, 60., SEED);
    let later = &in_song(&hill, 60.)[1..];
    assert!(later.iter().any(|f| f.size < 0.3));
    assert!(later.iter().any(|f| f.size > BIG_AIR));
    for f in later {
        let at = hill.timing.time_at(f.lip + 3.45);
        for t in [at, at + hang(f.size)] {
            assert!(beats.iter().any(|b| (t - b).abs() < 0.02), "{t}");
        }
    }
    for pair in hill.flights.windows(2) {
        assert!(pair[1].lip - pair[0].catch >= MIN_BETWEEN - 1e-9);
    }
}

#[test]
fn variation_leaves_sparse_attacks_and_tight_approaches_alone() {
    let repeat = [(4., 0.45), (16., 0.45), (28., 0.45), (36.6, 1.)];
    let beats: Vec<_> = (0..80).map(|i| f64::from(i) * 0.5).collect();
    let mut jumps = repeat;
    vary_repeats(&accents(40, &beats), &mut jumps);
    assert_eq!(jumps, repeat);
    vary_repeats(&accents(40, &[4., 16., 28.]), &mut jumps[..3]);
    assert_eq!(jumps, repeat);
}

#[test]
fn repeated_lifts_and_a_breakdown_get_full_crests() {
    let mut song = Song {
        rate: 8000,
        frames: vec![[0; 2]; 56 * 8000],
    };
    for beat in 0..112 {
        let strength = if (24..54).contains(&beat) || beat >= 84 {
            24500
        } else {
            4200
        };
        let start = beat * 4000;
        song.frames[start..start + 15].fill([strength; 2]);
    }
    let mut chart = Chart::read(&song);
    let hill = Slope::new(&mut chart, 56., SEED);
    let peaks: Vec<_> = hill
        .flights
        .iter()
        .filter(|f| f.size > 0.86)
        .map(|f| hill.timing.time_at(f.lip + 3.45))
        .collect();
    for lift in [12., 42.] {
        assert!(
            peaks.iter().any(|at| (at - lift).abs() <= 0.18),
            "{peaks:?}"
        );
    }
    assert!(
        peaks.iter().any(|at| (1.0..=1.6).contains(&(27. - at))),
        "{peaks:?}"
    );
    assert!(
        hill.flights
            .windows(2)
            .all(|w| w[1].lip - w[0].catch >= MIN_BETWEEN - 1e-9)
    );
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
    let hill = Slope::new(&mut chart, 31., SEED);
    assert_eq!(in_song(&hill, 31.).len(), 3);
    assert!(hill.knots.windows(2).all(|ab| ab[0].z < ab[1].z));
    for pair in hill.flights.windows(2) {
        let flat = pair[1].lip - pair[0].catch;
        assert!(flat >= (RUN_IN + RECOVERY) * 0.9 + 3.);
    }
    let middle = hill.timing.time_at(hill.flights[1].lip + 3.45);
    assert!((middle - 13.9).abs() < 0.001);
    assert!(hill.flights[0].size > 0.95);
}

#[test]
fn a_box_takes_those_who_choose_it_and_lets_others_cross() {
    let hill = Slope::cut(&[], 9., &accents(9, &[1., 2., 3., 4., 5., 6.]), SEED);
    let fork = hill.forks[0];
    let middle = 0.5 * (fork.lip + fork.end);
    // Towards the middle of the box from `out` to its side, and up to that point.
    let run = |z: f64, out: f64, across: f64, pop: bool| {
        let mut ride = hill.ride();
        let back = if across == 0. {
            z
        } else {
            z - PACE * out / -across
        };
        ride.sim.restart(
            &hill,
            Spawn {
                x: hill.arc.x(z) + out,
                z: back,
                heading: DVec3::new(across / PACE, 0., 1.).normalize(),
                ..Slope::spawn()
            },
        );
        let (mut on, mut fell) = (false, false);
        for _ in 0..240 {
            let s = ride.sim.snapshot();
            let side = (s.com.x - hill.arc.x(s.com.z)).abs();
            let body = match side {
                _ if !pop => 0.,
                3.0.. => -1.,
                2.0.. => 1.,
                _ => 0.,
            };
            let hand = InputFrame::from_axes(0., 0., 0., 0., Buttons::default());
            let s = ride.frame(hand.with_body(body, 0.));
            on |= s.grind.on;
            fell |= s.mode == SkierMode::Crashed;
        }
        println!("z {z:.0} out {out} across {across} pop {pop}: on {on} fell {fell}");
        (on, fell)
    };
    for out in [-0.6, -0.3, 0.] {
        assert_eq!(
            run(fork.lip - 20., out, 0., false),
            (true, false),
            "{out} m"
        );
    }
    for side in [1., -1.] {
        for across in [3., 6., 12.] {
            let crossed = run(middle, side * (1.5 + 0.5 * across), -side * across, false);
            assert_eq!(crossed, (false, false), "{across} m/s");
        }
        // Also right behind the front, where the snow is still rising.
        for along in [3., 6., 9.] {
            for across in [10., 16.] {
                let out = side * (1.5 + 0.5 * across);
                let (_, fell) = run(fork.lip + along, out, -side * across, false);
                assert!(!fell, "{along} m along at {across} m/s");
            }
        }
        // Too crooked to stay on it, from the front or in a hop.
        let front = run(fork.lip + 1., side * 3.6, -side * 6., false);
        assert_eq!(front, (false, false));
        assert_eq!(run(middle, side * 8., -side * 8., true), (false, false));
        // At eight degrees some hops get onto it. None of them falls.
        assert!(!run(middle, side * 6., -side * 5., true).1);
    }
    let hops = [1., -1.].map(|side| run(middle, side * 4.5, -side * 2., true));
    assert!(hops.iter().any(|h| h.0) && hops.iter().all(|h| !h.1));
}

#[test]
fn a_deliberate_hop_gets_onto_a_box_at_an_angle() {
    let hill = Slope::cut(&[], 9., &accents(9, &[1., 2., 3., 4., 5., 6.]), SEED);
    let fork = hill.forks[0];
    let (mut grinds, mut falls) = (0, 0);
    for side in [1., -1.] {
        for part in [0.35, 0.5, 0.65] {
            // Pops this long before the box, at four degrees to it.
            for early in [0.25, 0.35, 0.45, 0.55] {
                let z = fork.lip + part * (fork.end - fork.lip);
                let across = PACE * 4_f64.to_radians().tan();
                let mut ride = hill.ride();
                ride.sim.restart(
                    &hill,
                    Spawn {
                        x: hill.arc.x(z) + side * across,
                        z: z - PACE,
                        heading: DVec3::new(-side * across / PACE, 0., 1.).normalize(),
                        ..Slope::spawn()
                    },
                );
                let (mut on, mut fell) = (0, false);
                for frame in 0..150 {
                    let left = 1. - f64::from(frame) / 60. - early;
                    let body = match left {
                        -0.1..=0. => 1.,
                        0.0..0.35 => -1.,
                        _ => 0.,
                    };
                    let hand = InputFrame::from_axes(0., 0., 0., 0., Buttons::default());
                    let s = ride.frame(hand.with_body(body, 0.));
                    on += i32::from(s.grind.on);
                    fell |= s.mode == SkierMode::Crashed;
                }
                grinds += i32::from(on >= 15 && !fell);
                falls += i32::from(fell);
            }
        }
    }
    println!("24 hops: {grinds} grinds, {falls} falls");
    assert!(grinds >= 6 && falls <= 2, "{grinds} grinds, {falls} falls");
}

#[test]
fn the_search_for_a_box_leaves_out_none_within_reach() {
    let times: Vec<_> = (0..30).map(|i| i as f64 + 0.3).collect();
    let hill = Slope::cut(&[], 30., &accents(30, &times), SEED);
    let boxes = hill.boxes();
    for valley in [0., 1., -3., f64::from(VALLEYS), -f64::from(VALLEYS)] {
        for side in [-41.9, -20., 0., 20., 41.9] {
            for rail in boxes {
                let z = rail.at(0.5 * rail.length()).p.z;
                let at = DVec3::new(hill.arc.x(z) + WIDE * valley + side, 0., z);
                let near = hill.rails_near(at);
                assert!(near.len() <= 3 * boxes.len());
                for (i, other) in hill.rails().iter().enumerate() {
                    let p = other.at(0.5 * other.length()).p;
                    let apart = (p - at).with_y(0.).length();
                    assert!(near.contains(&i) || apart > 60., "{apart:.0} m from {at:?}");
                }
            }
        }
    }
    // Far outside there is nothing to find, and nothing to trip over.
    assert!(hill.rails_near(DVec3::X * 9.0e5).len() <= boxes.len());
}

#[test]
fn curved_boxes_stay_under_the_visible_line() {
    // Use the real rail builder on both halves of a sweeping bend.
    let times: Vec<_> = (0..30).map(|i| i as f64 + 0.3).collect();
    let hill = Slope::cut(&[], 30., &accents(30, &times), SEED);
    assert!(hill.rails().len() >= 4);
    // The boxes of every valley, near and far.
    for rail in hill.rails() {
        for sample in 0..=24 {
            let p = rail.at(rail.length() * sample as f64 / 24.).p;
            let miss = off(p.x, hill.arc.x(p.z)).abs();
            assert!(miss < 0.1, "rail is {miss:.3} m off at {p:?}");
            let rise = p.y - super::sample(&hill.knots, p.z).y;
            assert!((rise - 0.38).abs() < 0.08, "height {rise:.3} at {p:?}");
        }
    }
}

#[test]
fn switch_can_unwind_a_carve_on_the_ramp_and_ride_out() {
    let hill = Slope::cut(&[(5., 0.5)], 14., &accents(14, &[]), SEED);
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
fn a_flip_pressed_at_the_lip_is_distinct_from_a_held_stance() {
    let hill = Slope::cut(&[(5.5, 1.)], 14., &accents(14, &[]), SEED);
    let lip = hill.flights[0].lip;
    for (from, push, flip) in [
        (1.5, 1., true),
        (1.5, -1., true),
        (12., -1., false),
        (1.5, 0.48, false),
    ] {
        let mut ride = hill.ride();
        while ride.sim.snapshot().com.z < lip - from {
            ride.frame(InputFrame::default());
            assert!(ride.frames < 480);
        }
        assert!(ride.sim.snapshot().skis.iter().any(|ski| ski.load > 20.));
        let hand = InputFrame::from_axes(0., push, 0., 0., Buttons::default());
        for _ in 0..48 {
            ride.frame(hand);
        }
        let s = ride.sim.snapshot();
        assert_eq!(s.mode, SkierMode::Airborne);
        if flip {
            assert!(push * s.trick.turned[1] > 0.5);
        } else {
            assert!(!s.trick.on);
        }
        assert!(s.trick.turned[0].abs() < 0.1);
    }
}

#[test]
fn the_lip_adds_no_impulse_and_a_fresh_spin_turns_in_flight() {
    let hill = Slope::cut(&[(5.5, 1.)], 14., &accents(14, &[]), SEED);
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

#[test]
fn a_push_wound_up_in_the_crouch_turns_only_after_a_pop() {
    let hill = Slope::cut(&[(5.5, 1.)], 14., &accents(14, &[]), SEED);
    let mut ride = hill.ride();
    let lip = hill.flights[0].lip;
    // Stop short of the lip with time left for the longest approach.
    while lip - ride.sim.snapshot().com.z > 1.5 * PACE {
        ride.frame(InputFrame::default());
    }
    // Seconds before the lip at which the push, the crouch and the pop begin,
    // and at which the push ends.
    let turned = |axis: usize, side: f64, [push, crouch, pop, end]: [f64; 4]| {
        let mut sim = ride.sim.clone();
        let mut hand = Assist::default();
        let mut most = 0_f64;
        for _ in 0..3200 {
            let s = sim.snapshot();
            let left = (lip - s.com.z) / s.velocity.z;
            let stick = if left < push && left > end { side } else { 0. };
            let body = if left < pop {
                f64::from(left > pop - 0.06)
            } else if left < crouch {
                -1.
            } else {
                0.
            };
            let mut axes = [0.; 2];
            axes[axis] = stick;
            let input = InputFrame::from_axes(axes[0], axes[1], 0., 0., Buttons::default())
                .with_body(body, 0.);
            let guided = hand.guide(Some(&sim), input);
            let sent = hill.drive(&mut sim, guided);
            sim.step(&hill, &sent);
            let angle = sim.snapshot().trick.turned[axis].abs();
            most = most.max(angle);
        }
        most
    };
    const NEVER: f64 = -9.;
    for (axis, side) in [(0, 1.), (0, -1.), (1, 1.), (1, -1.)] {
        let wound = turned(axis, side, [0.45, 0.9, 0.2, -0.3]);
        assert!(wound > std::f64::consts::PI, "{axis} {side}: {wound}");
        let quick = turned(axis, side, [0.45, 0.9, 0.2, -0.1]);
        assert!(
            quick < wound,
            "{axis} {side}: {quick} after letting go sooner"
        );
        for quiet in [
            // Already turning before the crouch.
            [1.2, 0.7, 0.2, -0.3],
            // Crouched without a pop.
            [0.45, 0.9, NEVER, -0.3],
            // A plain carve.
            [1.2, NEVER, NEVER, -0.3],
            // Let go before the pop.
            [0.7, 0.9, 0.2, 0.3],
        ] {
            let held = turned(axis, side, quiet);
            assert!(held < 0.5, "{axis} {side} {quiet:?}: {held}");
        }
    }
}

// Before cutting the landing to match an unassisted glide, eight of
// these nine approaches fell on the flat bottom of the gap.
#[test]
fn free_glide_lands_across_the_speed_band() {
    let chart = accents(14, &[]);
    for size in [0., 0.5, 1.] {
        let hill = Slope::cut(&[(5., size)], 14., &chart, SEED);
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
fn a_later_launch_lands_once_at_cruising_speed_and_in_a_full_tuck() {
    let hill = Slope::cut(&[(4., 0.6), (20., 1.)], 29., &accents(29, &[]), SEED);
    let jump = hill.flights[1];
    assert!(jump.lip < PACE * (20. + LEAD) - 15.);
    for (speed, tuck, limit) in [
        (CRUISE, 0., 9.),
        (PACE, 0., 9.),
        (42., 1., 11.),
        (46., 1., 12.),
    ] {
        let mut rider = hill.ride();
        rider.sim.restart(
            &hill,
            Spawn {
                x: jump.center,
                z: jump.lip - RUN_IN,
                speed: speed * (1. + GRADE * GRADE).sqrt(),
                ..Slope::spawn()
            },
        );
        let mut start = None;
        let mut contacts = 0;
        for _ in 0..660 {
            let s = rider.frame(InputFrame::from_axes(0., 0., tuck, 0., Buttons::default()));
            assert_ne!(s.mode, SkierMode::Crashed, "{speed} m/s");
            if s.mode == SkierMode::Airborne {
                start.get_or_insert(s.time);
            }
            for event in s.events {
                if let SimEvent::Landing { speed: impact } = event {
                    assert!(
                        s.time - start.unwrap() > 1.9,
                        "clipped the deck at {speed} m/s"
                    );
                    assert!(impact < limit, "impact {impact} at {speed} m/s");
                    contacts += 1;
                }
            }
            if s.com.z > jump.catch + 105. {
                break;
            }
        }
        assert!(
            rider.sim.snapshot().com.z > jump.catch + 105.,
            "{speed} m/s"
        );
        assert_eq!(contacts, 1);
    }
}

fn check_gradient(hill: &Slope, x: f64, z: f64) {
    let step = 1e-4;
    let s = hill.bed(x, z);
    let dx = (hill.height(x + step, z) - hill.height(x - step, z)) / (2. * step);
    let dz = (hill.height(x, z + step) - hill.height(x, z - step)) / (2. * step);
    assert!(
        (s.dhdx - dx).abs() < 1e-4 && (s.dhdz - dz).abs() < 1e-4,
        "{x}, {z}"
    );
}

fn drift_chart() -> Chart {
    let mut chart = accents(13, &[2., 3., 4.]);
    // A measured beat on uninterrupted snow, without a box or kicker.
    chart.accents.clear();
    chart.beats = vec![2., 3., 4.];
    chart
}

#[test]
fn fast_skis_can_lift_off_a_drift_or_glide_through_its_saddle() {
    let hill = Slope::cut(&[], 13., &drift_chart(), SEED);
    let z = distance_at(3.);
    let crown = hill.banks.nearest_crown(z, 120.);
    let saddle = crown + 60.;
    for dx in [0., 7., 25., 56., 60.] {
        for dz in [-34., -13., 0., 19., 34.] {
            check_gradient(&hill, crown + dx, z + dz);
        }
    }
    assert!(hill.crosses_drift(crown - 4., crown + 4., z + 28.));
    assert!(!hill.crosses_drift(saddle - 4., saddle + 4., z + 28.));
    for (x, speed, lift) in [
        (crown, 12., false),
        (saddle, PACE, false),
        (crown, PACE, true),
    ] {
        let mut ride = hill.ride();
        ride.sim.restart(
            &hill,
            Spawn {
                x,
                z: z - 62.,
                speed,
                ..Slope::spawn()
            },
        );
        let mut air = 0_f64;
        for _ in 0..540 {
            let s = ride.frame(InputFrame::default());
            assert_ne!(s.mode, SkierMode::Crashed);
            air = air.max(ride.sim.skier.control.flight.air);
            if s.com.z > z + 70. {
                break;
            }
        }
        let s = ride.sim.snapshot();
        assert!(s.com.z > z + 70. && s.mode == SkierMode::Skiing);
        assert_eq!(air > 0.6, lift, "speed {speed} x {x} air {air}");
    }
}

#[test]
fn a_tuck_clears_the_roll_before_the_next_kicker_rises() {
    let chart = drift_chart();
    let z = distance_at(3.);
    for (gap, lifts) in [(120., false), (130., true), (189., true)] {
        let hill = Slope::cut(&[(time_at(z + gap), 1.)], 13., &chart, SEED);
        let mut ride = hill.ride();
        ride.sim.restart(
            &hill,
            Spawn {
                x: 11.,
                speed: 46.,
                ..Slope::spawn()
            },
        );
        let mut lifted = false;
        for _ in 0..540 {
            let s = ride.frame(InputFrame::from_axes(0., 0., 1., 0., Buttons::default()));
            assert_ne!(s.mode, SkierMode::Crashed, "gap {gap}");
            if s.mode == SkierMode::Airborne {
                lifted = true;
                assert!(hill.crosses_drift(s.com.x - 2., s.com.x + 2., s.com.z));
            }
            if s.com.z >= hill.flights[0].lip - 10. {
                break;
            }
        }
        assert_eq!(lifted, lifts, "gap {gap}");
        let s = ride.sim.snapshot();
        assert!(s.com.z >= hill.flights[0].lip - 10. && s.mode == SkierMode::Skiing);
    }
}

#[test]
fn rolling_walls_offer_three_lines_at_the_same_speed() {
    let hill = Slope::cut(&[(5., 0.8)], 16., &accents(16, &[]), SEED);
    let f = &hill.flights[0];
    for z in [f.bypass[0].z, f.lip - 12., f.lip, f.catch, f.bypass[2].z] {
        for x in -48..48 {
            check_gradient(&hill, f64::from(x), z);
        }
    }
    // Measured from the middle of the hip, whichever side it is on.
    for (across, window) in [
        (-5.5, 2.0..2.7),
        (11.5, 0.7..1.6),
        (-54.5, 0.0..0.1),
        (38.5, 0.0..0.1),
    ] {
        let x = f.center + across * f.center.signum();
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
        let hill = Slope::cut(&[(5., 1.)], 16., &chart, SEED);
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

#[test]
fn a_landing_prefers_a_strong_beat_within_reach() {
    let mut chart = accents(16, &[]);
    let mut land = |beat: Option<f64>, strong: Option<f64>| {
        chart.beats = beat.into_iter().map(|t| t - LEAD).collect();
        chart.accents = strong
            .into_iter()
            .map(|t| Accent {
                at: t - LEAD,
                strength: 1.,
                bright: 0.5,
            })
            .collect();
        let hill = Slope::cut(&[(5., 1.)], 16., &chart, SEED);
        let mut rider = hill.ride();
        for _ in 0..720 {
            let s = rider.frame(InputFrame::default());
            let landed = |e: &SimEvent| matches!(e, SimEvent::Landing { .. });
            if s.events.iter().any(landed) {
                return (s.time, hill.off_beat(s.time));
            }
        }
        panic!("no landing")
    };
    let (at, off) = land(None, None);
    assert_eq!(off, [None; 2]);
    let beat = at + 0.05;
    for (strong, target) in [
        (at - 0.25, at - 0.25),
        (at + 0.18, at + 0.18),
        // Too far to reach. Stay with the nearest beat.
        (at - 0.36, beat),
        (at + 0.26, beat),
    ] {
        let (time, off) = land(Some(beat), Some(strong));
        assert!((time - target).abs() < 0.05, "{} s", time - target);
        for (off, beat) in off.into_iter().zip([beat, strong]) {
            assert!((off.unwrap() - (time - beat)).abs() < 1e-9);
        }
    }
}

#[test]
fn snow_never_rises_early_under_a_flip() {
    let mut chart = accents(16, &[]);
    let mut land = |beat: Option<f64>| {
        chart.beats = beat.into_iter().map(|t| t - LEAD).collect();
        let hill = Slope::cut(&[(5., 0.7)], 16., &chart, SEED);
        let lip = hill.flights[0].lip;
        let mut rider = hill.ride();
        let mut flipped = false;
        for _ in 0..720 {
            let flick = (-3. ..0.).contains(&(rider.sim.snapshot().com.z - lip));
            let push = if flick { -0.43 } else { 0. };
            let s = rider.frame(InputFrame::from_axes(0., push, 0., 0., Buttons::default()));
            assert_ne!(s.mode, SkierMode::Crashed);
            flipped |= s.trick.on && s.trick.turned[1].abs() > 1.;
            let landed = |e: &SimEvent| matches!(e, SimEvent::Landing { .. });
            if flipped && s.events.iter().any(landed) {
                return (s.time, hill.wave().z);
            }
        }
        panic!("no landing after a flip")
    };
    let (at, _) = land(None);
    // The solver expects this flip to stay up a little longer than it
    // does, so this beat comes before the touchdown it plans for.
    assert_eq!(land(Some(at + 0.06)), (at, 0.));
}

#[test]
fn a_seed_rebuilds_the_same_hill_and_another_gives_a_new_one() {
    let beats: Vec<_> = (0..180).map(|i| f64::from(i) * 0.5).collect();
    let cut = |seed| Slope::new(&mut accents(90, &beats), 90., seed);
    let shape = |hill: &Slope| {
        let heights: Vec<_> = (0..2800)
            .map(|z| hill.bed(4., f64::from(z)).height)
            .collect();
        let rails: Vec<_> = hill.forks.iter().map(|f| (f.lip, f.end, f.side)).collect();
        (heights, rails)
    };
    let lips = |hill: &Slope| hill.flights.iter().map(|f| f.lip).collect::<Vec<_>>();
    let first = cut(1);
    assert_eq!(shape(&first), shape(&cut(1)));
    let mut kinds = vec![(lips(&first), shape(&first))];
    let mut sides = [false; 2];
    for seed in 2..10 {
        let hill = cut(seed);
        assert_eq!(hill.seed, seed);
        sides[usize::from(hill.arc.width > 0.)] = true;
        for other in &kinds {
            assert!(other.0 != lips(&hill), "seed {seed} repeats the jumps");
            assert!(other.1.1 != shape(&hill).1, "seed {seed} repeats the rails");
        }
        kinds.push((lips(&hill), shape(&hill)));
    }
    assert_eq!(sides, [true; 2], "the valley only ever bends one way");
}

#[test]
fn every_seed_keeps_the_jumps_on_the_music_and_clear_of_each_other() {
    let beats: Vec<_> = (0..180).map(|i| f64::from(i) * 0.5).collect();
    let near = |t: f64| beats.iter().any(|b| (t - b).abs() < 0.02);
    for seed in 0..60 {
        let hill = Slope::new(&mut accents(90, &beats), 90., seed);
        let jumps = in_song(&hill, 90.).len();
        assert!((5..=10).contains(&jumps), "seed {seed}: {jumps} jumps");
        assert!(!hill.forks.is_empty(), "seed {seed} has no rail");
        assert!(hill.knots.windows(2).all(|k| k[0].z < k[1].z));
        for f in in_song(&hill, 90.) {
            let at = hill.timing.time_at(f.lip + 3.45);
            assert!(near(at), "seed {seed} takeoff {at}");
            let land = at + hang(f.size);
            assert!(near(land), "seed {seed} landing {land}");
            // A straight glide has to meet the kicker.
            assert_eq!(f.kicker(0.), 1., "seed {seed}");
        }
        for pair in hill.flights.windows(2) {
            assert!(pair[1].lip - pair[0].catch >= MIN_BETWEEN - 1e-9);
        }
        for pair in hill.boxes().windows(2) {
            let gap = pair[1].lip().top.z - pair[0].at(pair[0].length()).p.z;
            assert!(gap > 80., "seed {seed} rails {gap} apart");
        }
    }
}

#[test]
fn a_straight_glide_rides_the_snow_of_every_seed() {
    let lifts = [(4., 0.6), (18., 1.), (33., 0.3)];
    let beats: Vec<_> = (0..90).map(|i| f64::from(i) * 0.5).collect();
    let mut chart = accents(45, &beats);
    // No accents, no rails. Gliding over a rail without steering can end
    // in a fall on any hill.
    chart.accents.clear();
    for seed in 0..8 {
        let hill = Slope::cut(&lifts, 45., &chart, seed);
        let mut ride = hill.ride();
        for _ in 0..45 * 60 {
            let s = ride.frame(InputFrame::default());
            assert_ne!(
                s.mode,
                SkierMode::Crashed,
                "seed {seed} at {:.1} s, z {:.0}, {:?}",
                s.time - LEAD,
                s.com.z,
                ride.sim.fall_cause(),
            );
        }
    }
}

#[test]
fn a_push_on_a_short_bump_turns_a_little_and_comes_back_straight() {
    let hill = Slope::cut(&[], 13., &drift_chart(), SEED);
    let z = distance_at(3.);
    let x = hill.banks.nearest_crown(z, 120.);
    for speed in [34., PACE, 38., 40.] {
        for side in [-1., 1.] {
            let mut ride = hill.ride();
            ride.sim.restart(
                &hill,
                Spawn {
                    x,
                    z: z - 62.,
                    speed,
                    ..Slope::spawn()
                },
            );
            let (mut most, mut last) = (0_f64, 0.);
            for _ in 0..540 {
                let up = ride.sim.snapshot().mode == SkierMode::Airborne;
                let steer = if up { side } else { 0. };
                let s = ride.frame(InputFrame::from_axes(steer, 0., 0., 0., Buttons::default()));
                assert_ne!(s.mode, SkierMode::Crashed, "{speed} {side}");
                if s.mode == SkierMode::Airborne {
                    last = s.trick.turned[0];
                    most = most.max(last.abs());
                } else if up {
                    break;
                }
            }
            println!("bump at {speed} to {side}: {most:.2} rad, {last:.2} at the snow");
            assert!((0.05..0.45).contains(&most), "{speed} {side}: {most}");
            assert!(last.abs() < 0.12, "{speed} {side}: {last}");
        }
    }
}

#[test]
fn a_marked_jump_passes_a_push_on_unchanged() {
    let chart = drift_chart();
    let normal = firn_sim::skier::TrickTuning::default();
    let push = InputFrame::from_axes(1., 0., 0., 0., Buttons::default());
    for seed in 1..9 {
        let hill = Slope::cut(&[(5.5, 1.), (13., 0.4)], 22., &chart, seed);
        for flight in &hill.flights {
            let mut ride = hill.ride();
            while ride.sim.snapshot().com.z < flight.lip - 9. {
                ride.frame(InputFrame::default());
                assert!(ride.frames < 1200);
            }
            let mut flew = 0;
            for _ in 0..1500 {
                if ride.sim.skier.control.flight.air > 0. {
                    flew += 1;
                    assert_eq!(hill.drive(&mut ride.sim, push), push, "seed {seed}");
                    let turns = &ride.sim.skier.tune.tricks;
                    assert_eq!(turns.bends, normal.bends);
                    assert_eq!(turns.steer_grace, normal.steer_grace);
                } else if flew > 300 {
                    break;
                }
                let sent = hill.drive(&mut ride.sim, InputFrame::default());
                ride.sim.step(&hill, &sent);
            }
            assert!(flew > 300, "seed {seed}: {flew}");
        }
    }
}

#[test]
fn the_gate_behind_a_landing_is_there_before_the_lip_and_met_on_its_beat() {
    use crate::line::Line;
    let beats: Vec<f64> = (2..40).map(|i| 0.45 * f64::from(i) + 0.3).collect();
    // Small and short, middling, and the longest there is.
    for (size, pace, pop) in [(0., 36., false), (0.5, 36., true), (1., 41., true)] {
        let chart = accents(18, &beats);
        let hill = Slope::cut(&[(5., size)], 18., &chart, SEED);
        let mut line = Line::new(chart, 18.);
        let f = &hill.flights[0];
        let mut ride = hill.ride();
        ride.sim.restart(
            &hill,
            Spawn {
                x: f.center,
                z: f.lip - 2.2 * pace,
                speed: pace * (1. + GRADE * GRADE).sqrt(),
                ..Slope::spawn()
            },
        );
        let mut set = None;
        for _ in 0..8 * 60 {
            let s = ride.sim.snapshot();
            let left = (f.lip - s.com.z) / s.velocity.z;
            let body = match left {
                0.0..0.08 if pop => 1.,
                0.08..0.5 if pop => -1.,
                _ => 0.,
            };
            let hand = InputFrame::from_axes(0., 0., 0., 0., Buttons::default());
            let s = ride.frame(hand.with_body(body, 0.));
            line.riding(s.time, &s, Some((0., hill.arc)));
            line.read_gates(&s, &hill);
            let ahead = line.gates().iter().find(|g| g.center.y > f.lip);
            if set.is_none() && ahead.is_some() {
                assert!(s.com.z < f.lip, "size {size}: only set after the lip");
                set = ahead.copied();
            }
            let Some(gate) = set else { continue };
            if line.time < gate.at {
                assert!(line.gates().iter().any(|g| g.center == gate.center));
                continue;
            }
            let late = (gate.center.y - s.com.z) / s.velocity.z;
            assert!(late.abs() < 0.15, "size {size}: {late:.2} s off the beat");
            let beside = (s.com.x - gate.center.x).abs() - gate.half;
            assert!(beside < 2., "size {size}: {beside:.1} m outside");
            break;
        }
        assert!(set.is_some_and(|g| line.time >= g.at), "size {size}");
    }
}

/// Send sideways requests at pad cadence through both filters. The hand sees
/// the distance to the lip in seconds and the actual flight, before help.
fn sideways_jump(
    size: f64,
    mut hand: impl FnMut(f64, &Sim) -> [f64; 4],
) -> (f64, [f64; 2], [f64; 2], Option<firn_sim::skier::Landed>) {
    let hill = Slope::cut(&[(6., size)], 20., &accents(20, &[]), SEED);
    let lip = hill.flights[0].lip;
    let mut ride = hill.ride();
    let mut last = [0.; 2];
    let mut peak = [0_f64; 2];
    let mut flight = 0_f64;
    let mut result = None;
    for _ in 0..750 {
        let s = ride.sim.snapshot();
        let before = (lip - s.com.z) / s.velocity.z.max(1.);
        let [x, y, body, go] = hand(before, &ride.sim);
        let s = ride.frame(
            InputFrame::from_axes(x, y, go, 0., Buttons::default())
                .with_body(body, 0.)
                .with_side_spin(),
        );
        flight = flight.max(ride.sim.skier.control.flight.air);
        if s.trick.on {
            last = s.trick.turned.map(f64::to_degrees);
            for i in 0..2 {
                peak[i] = peak[i].max(last[i].abs());
            }
        }
        for event in s.events {
            if let SimEvent::Trick { landed, .. } = event {
                result = Some(landed);
            }
        }
        if s.mode == SkierMode::Crashed || result.is_some() || (flight > 0.3 && before < -3.) {
            break;
        }
    }
    assert!(flight > 0.3);
    (flight, peak, last, result)
}

#[test]
fn sideways_carries_a_new_push_across_the_tail_but_preserves_a_carve() {
    for (approach, turn) in [(0., true), (0.46, true), (1., false)] {
        let (_, peak, _, _) = sideways_jump(0.4, |b, _| {
            let x = if b < 0.1 {
                1.
            } else if b < 0.65 {
                approach
            } else {
                0.
            };
            [x, 0., 0., 0.]
        });
        if turn {
            assert!(peak[0] > 150., "{approach} {peak:?}");
        } else {
            assert_eq!(peak[0], 0.);
        }
    }
}

#[test]
fn sideways_keeps_ordinary_approaches_quiet() {
    for case in [
        "tuck", "stance", "tighten", "squeeze", "shaky", "jitter", "carve",
    ] {
        let mut tick = 0;
        let (_, peak, _, landed) = sideways_jump(0.4, |b, _| {
            tick += 1;
            let left = if tick % 2 == 0 { -1. } else { 1. };
            match case {
                "tuck" => [0., 0., 0., 1.],
                "stance" => [0., 1., 0., 1.],
                "tighten" if b < 0.65 => [(0.45 + (0.25 - b).max(0.) * 1.4).min(1.), 0., 0., 0.],
                "squeeze" if b < 0.65 => [if b < 0.1 { 0.85 } else { 0.55 }, 0., 0., 0.],
                "shaky" if b < 0.3 => [0.43 + left * 0.11, 0., 0., 0.],
                "jitter" if b < 0.3 => [left, 0., 0., 0.],
                "carve" if b < 0.65 => [
                    1.,
                    0.,
                    if (0.08..0.55).contains(&b) {
                        -1.
                    } else if (-0.06..0.08).contains(&b) {
                        1.
                    } else {
                        0.
                    },
                    0.,
                ],
                _ => [0.; 4],
            }
        });
        assert_eq!(landed, None, "{case}");
        assert!(peak[0] < 25. && peak[1] < 25., "{case} {peak:?}");
    }
}

#[test]
fn sideways_release_on_cue_lands_a_full_turn_and_a_loaded_spin_goes_further() {
    use firn_sim::skier::Landed;
    for dir in [-1., 1.] {
        let mut open = false;
        let (_, _, last, landed) = sideways_jump(0.4, |_, sim| {
            open |= sim.snapshot().trick.due;
            let air = sim.skier.control.flight.air;
            [if air > 0. && !open { dir } else { 0. }, 0., 0., 0.]
        });
        assert!(open && (dir * last[0] - 360.).abs() < 25., "{dir} {last:?}");
        assert_eq!(landed, Some(Landed::Clean));

        let (_, peak, _, landed) = sideways_jump(0.4, |b, sim| {
            let air = sim.skier.control.flight.air;
            let x = if b < 0.34 && air < 0.55 { dir } else { 0. };
            let body = if (0.08..0.55).contains(&b) {
                -1.
            } else if (-0.06..0.08).contains(&b) {
                1.
            } else {
                0.
            };
            [x, 0., body, 0.]
        });
        assert!(peak[0] > 650., "{dir} {peak:?}");
        assert!(
            matches!(landed, Some(Landed::Clean | Landed::Sketchy)),
            "{dir} {landed:?}"
        );
    }
}

#[test]
fn sideways_short_hop_survives_the_push_but_ends_on_snow() {
    let hill = Slope::cut(&[], 13., &drift_chart(), SEED);
    let mut ride = hill.ride();
    let sim = &mut ride.sim;
    let push = InputFrame::from_axes(1., 0., 0., 0., Buttons::SIDE_SPIN);
    sim.skier.control.flight.air = firn_sim::sim::TICK;
    sim.skier.control.flight.left = 0.8;
    hill.hop(sim, InputFrame::default());
    for air in [0.15, 0.2] {
        sim.skier.control.flight.air = air;
        assert_eq!(hill.hop(sim, push), push);
        assert!(sim.skier.tricks.short_hop);
    }
    sim.skier.control.flight.air = 0.;
    hill.hop(sim, InputFrame::default());
    assert!(!sim.skier.tricks.short_hop);
}

#[test]
fn a_tap_without_time_for_half_a_turn_bends_and_comes_back() {
    let hill = Slope::cut(&[], 13., &drift_chart(), SEED);
    let mut ride = hill.ride();
    let sim = &mut ride.sim;
    let push = InputFrame::from_axes(1., 0., 0., 0., Buttons::SIDE_SPIN);
    sim.skier.control.flight.air = firn_sim::sim::TICK;
    sim.skier.control.flight.left = 0.45;
    let start = hill.hop(sim, push);
    // It shows at once, but is no throw.
    assert!(start.steer() > 0.3 && start.steer() < sim.skier.tune.tricks.push[0]);
    assert!(sim.skier.tune.tricks.bends[0] > 0.25);
    sim.skier.control.flight.air = 0.35;
    sim.skier.control.flight.left = 0.02;
    hill.hop(sim, InputFrame::default());
    assert!(sim.skier.tune.tricks.bends[0] < 0.05);
}

#[test]
fn sideways_can_brake_and_reverse_without_recentering() {
    for dir in [-1., 1.] {
        let mut before = 0_f64;
        let mut crossed = false;
        let (_, _, last, _) = sideways_jump(0.4, |_, sim| {
            let air = sim.skier.control.flight.air;
            let spin = sim.snapshot().trick;
            if air > 0. && air < 0.25 {
                before = before.max(dir * spin.turned[0].to_degrees());
            }
            crossed |= dir * spin.rate[0] < -1. && dir * spin.turned[0] > 0.;
            let x = if air == 0. {
                0.
            } else if air < 0.25 {
                dir
            } else {
                -dir
            };
            [x, 0., 0., 0.]
        });
        assert!(
            before > 10. && crossed && dir * last[0] < -90.,
            "{dir} {before} {last:?}"
        );
    }
}

#[test]
fn sideways_gate_corrections_during_a_bounce_stay_steering() {
    let hill = Slope::cut(&[], 13., &drift_chart(), SEED);
    let mut ride = hill.ride();
    let sim = &mut ride.sim;
    let stick = |x| InputFrame::from_axes(x, 0., 0., 0., Buttons::default()).with_side_spin();
    let mut assist = crate::assist::Assist::default();
    sim.skier.control.flight.air = 0.013;
    sim.skier.control.flight.left = 0.21;
    for x in [0.64, 0.66, 0.68, 0.70, 0.73] {
        let hand = assist.guide(Some(sim), stick(x));
        assert!(!hand.buttons.has(Buttons::SIDE_SPIN));
    }
    // The tail comes down and lifts again while the same turn tightens.
    for (air, x) in [(0., 0.84), (0.001, 1.)] {
        sim.skier.control.flight.air = air;
        let hand = assist.guide(Some(sim), stick(x));
        assert!(!hand.buttons.has(Buttons::SIDE_SPIN));
    }
    let mut assist = crate::assist::Assist::default();
    assert!(
        assist
            .guide(Some(sim), stick(1.))
            .buttons
            .has(Buttons::SIDE_SPIN)
    );
}

#[test]
fn a_fast_rider_still_finds_jumps_when_the_song_ends() {
    let seconds = 90.;
    let times: Vec<_> = (4..70).map(f64::from).collect();
    let mut chart = accents(seconds as usize, &times);
    let hill = Slope::new(&mut chart, seconds, SEED);
    let lips: Vec<_> = hill.flights.iter().map(|f| f.lip).collect();
    // In a tuck the hill goes by up to a third faster than by the clock.
    let reach = distance_at(1.3 * seconds);
    assert!(*lips.last().unwrap() > reach - 200., "{lips:?} {reach}");
    let apart = lips.windows(2).map(|l| l[1] - l[0]);
    assert!(apart.fold(0., f64::max) < 24. * PACE, "{lips:?}");
    // Not a row of equal jumps.
    let past = hill.timing.distance_at(seconds);
    let late: Vec<_> = hill.flights.iter().filter(|f| f.lip > past).collect();
    assert!(late.len() > 1 && late.windows(2).all(|f| (f[0].size - f[1].size).abs() > 0.1));
    // By the clock nobody takes off when there is no time left to land.
    let late = hill.timing.distance_at(seconds - 8.)..hill.timing.distance_at(seconds + 1.);
    assert!(!lips.iter().any(|l| late.contains(l)), "{lips:?} {late:?}");
}
