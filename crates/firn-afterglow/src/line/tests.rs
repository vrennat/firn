use super::*;
use crate::Song;
use firn_sim::{grind::Matter, skier::Grab};
use glam::DVec3;

const RIDGE: Bends = Bends {
    width: 15.,
    frequency: 0.013,
};

fn line() -> Line {
    let mut song = Song {
        rate: 8_000,
        frames: vec![[0; 2]; 32_000],
    };
    for i in 1..4 {
        song.frames[i * 8000] = [24000; 2];
    }
    Line::new(Chart::read(&song), 4.)
}

fn snow(z: f64, across: f64, hand: f64, lateral: f64) -> Snapshot {
    let mut s = Snapshot {
        com: DVec3::new(RIDGE.x(z) - across, 1., z),
        velocity: DVec3::new(RIDGE.tangent(z) * 30. - lateral, -5., 30.),
        ..Default::default()
    };
    s.control.edge_target = hand * 0.3;
    s.control.stick = hand;
    for ski in &mut s.skis {
        ski.pose.p = s.com - DVec3::Y;
        ski.edge_angle = s.control.edge_target;
        ski.load = 360.;
    }
    s
}

fn ride(line: &mut Line, now: f64, s: &Snapshot) {
    line.riding(now, s, Some((s.control.stick, RIDGE)));
}

fn carve(line: &mut Line, start: f64, sign: f64, x: f64) {
    for i in 0..=6 {
        let t = f64::from(i) * 0.05;
        let s = snow(100. + 30. * t, x + sign * 10. * t * t, sign, sign * 20. * t);
        ride(line, start + t, &s);
    }
}

#[test]
fn gate_pairs_are_staggered_by_the_music_and_stay_where_they_open() {
    let mut run = line();
    let hill = crate::Slope::new(&mut run.chart, 4., 7);
    run.chart.beats.clear();
    run.chart.accents = [(1., 0.35, 0.), (1.5, 0.65, 0.3), (2.7, 1., 0.9)]
        .map(|(at, strength, bright)| crate::chart::Accent {
            at,
            strength,
            bright,
        })
        .into();
    let mut s = snow(200., -180., 0., 0.);
    s.velocity.x = 0.;
    let origin = s.com.x;
    run.time = -1.3;
    run.read_gates(&s, &hill);
    let first = run.gates()[0];
    for k in &mut s.skis {
        k.pose.p.x = first.center.x;
        k.pose.p.z += 52.;
    }
    run.time = 0.4;
    run.read_gates(&s, &hill);
    let [left, right] = run.gates() else {
        panic!("expected two different turns");
    };
    assert_eq!(*left, first);
    // Half a second after the last gate is too soon for another.
    assert_eq!((left.at, right.at), (1., 2.7));
    assert!(left.center.x - left.half > origin);
    assert!(!left.right && right.right);
    assert!(right.center.x + right.half < left.center.x);
    assert!(left.half * 2. > 10. && right.half * 2. > 10.);
}

#[test]
fn dense_beats_leave_time_between_gates_and_rests_stay_open() {
    let mut song = Song {
        rate: 8000,
        frames: vec![[0; 2]; 12 * 8000],
    };
    for i in 2..18 {
        song.frames[i * 4000] = [24000; 2];
    }
    let mut chart = Chart::read(&song);
    // Without jumps and boxes, so that only the music decides.
    song.frames.fill([0; 2]);
    let hill = crate::Slope::new(&mut Chart::read(&song), 12., 7);
    chart.accents = [4., 5.]
        .map(|at| crate::chart::Accent {
            at,
            strength: 0.92,
            bright: 0.4,
        })
        .into();
    // The last regular beat deliberately projects into silence.
    chart.beats = vec![4., 4.5, 5., 5.5, 6.5, 11.5];
    let mut run = Line::new(chart, 12.);
    let mut s = snow(180., -175., 0., 0.);
    s.velocity.x = 0.;
    run.time = 1.7;
    run.read_gates(&s, &hill);
    let first = run.gates()[0];
    for k in &mut s.skis {
        k.pose.p.z += 30.;
    }
    run.time = 2.7;
    run.read_gates(&s, &hill);
    let times: Vec<_> = run.gates().iter().map(|g| g.at).collect();
    assert_eq!(times, [4., 5.], "the beat at 4.5 keeps only its light");
    for k in &mut s.skis {
        k.pose.p.z = first.center.y + 0.1;
        k.pose.p.x = first.center.x;
    }
    run.time = 4.06;
    run.carves.pressure = if first.right { 0.55 } else { -0.55 };
    run.read_gates(&s, &hill);
    let link = run.last.unwrap();
    assert_eq!((link.action, link.points), (Move::Gate, 300));
    assert!((link.offset - 0.06).abs() < 0.001);
    run.time = 10.;
    run.read_gates(&s, &hill);
    assert!(run.gates().is_empty());
    assert_eq!(run.hits, 1);
}

#[test]
fn a_beat_that_waited_behind_two_gates_is_not_shown_late() {
    // Two gates are the most ahead at once. The third beat gets its first
    // try when the skier passes the first gate, a little behind the beat.
    for (passed, shows) in [(4.2, true), (4.35, false)] {
        let mut chart = Chart::read(&Song {
            rate: 8000,
            frames: vec![[0; 2]; 12 * 8000],
        });
        let hill = crate::Slope::new(&mut chart, 12., 7);
        chart.beats.clear();
        chart.accents = [4., 4.8, 5.6]
            .map(|at| crate::chart::Accent {
                at,
                strength: 0.8,
                bright: 0.4,
            })
            .into();
        let mut run = Line::new(chart, 12.);
        let mut s = snow(180., -175., 0., 0.);
        s.velocity = DVec3::new(0., -5., 36.);
        run.time = 1.6;
        while run.time < 3.2 {
            run.time += 0.05;
            for k in &mut s.skis {
                k.pose.p.z += s.velocity.z * 0.05;
            }
            run.read_gates(&s, &hill);
        }
        let times: Vec<_> = run.gates().iter().map(|g| g.at).collect();
        assert_eq!(times, [4., 4.8]);
        let first = run.gates()[0];
        for k in &mut s.skis {
            k.pose.p.x = first.center.x;
            k.pose.p.z = first.center.y + 0.1;
        }
        run.time = passed;
        run.read_gates(&s, &hill);
        assert_eq!(
            run.gates().iter().any(|g| g.at == 5.6),
            shows,
            "passed the first gate at {passed}"
        );
    }
}

#[test]
fn gates_use_open_bypasses_but_keep_the_approach_and_side_hit_clear() {
    let mut song = Song {
        rate: 8_000,
        frames: vec![[0; 2]; 12 * 8_000],
    };
    for i in [1, 6] {
        song.frames[i * 8_000] = [24000; 2];
    }
    let mut chart = Chart::read(&song);
    let hill = crate::Slope::new(&mut chart, 12., 7);
    // A gate just to the left of where a glide from `start` ends up.
    let opens = |z: f64, start: f64, glide: f64| {
        let feet = glam::DVec2::new(start, z - 51.);
        gates::open_snow(&hill, feet, glam::DVec2::new(glide + 7.5, z), 5.8)
    };
    // Every valley is like the first, also far out.
    for valley in [0., 84., -84., 840.] {
        let jump = hill.flights[0];
        let middle = jump.center + valley;
        assert!(!opens(jump.lip, middle, middle));
        assert!(!opens(jump.catch, middle, middle));
        // Halfway to the next jump there is room for a gate beside both.
        let ridge = middle + 42. - 7.5;
        assert!(opens(jump.lip, ridge, ridge));
        assert!(opens(jump.catch, ridge, ridge));
        // Not for a skier who comes there over the jump.
        assert!(!opens(jump.catch, middle, ridge));

        let fork = hill.forks[0];
        let x = hill.arc.x(fork.lip) + valley;
        assert!(!opens(fork.lip, x, x));
        // The side hit keeps its side clear, the other one is open.
        assert!(!opens(fork.lip, x - 16. * fork.side, x - 16. * fork.side));
        let open = x + 24. * fork.side;
        assert!(opens(fork.lip, open, open));

        // The gate is clear of the 30 m runout, but the skier is still 20 m
        // short of the end and would cross it.
        let exit = hill.arc.x(fork.end) + valley;
        let across = exit - fork.side * 12.;
        let bypass = exit + fork.side * 24.;
        assert!(opens(fork.end + 31., bypass, bypass));
        assert!(!opens(fork.end + 31., exit + fork.side * 4., across));
        assert!(opens(fork.end + 52., exit + fork.side * 4., across));
    }
}

#[test]
fn a_phrase_can_be_skied_on_either_side_or_skipped_down_the_middle() {
    let mut song = Song {
        rate: 8000,
        frames: vec![[0; 2]; 18 * 8000],
    };
    song.frames[12 * 8000] = [24000; 2];
    for side in [-1., 0., 1.] {
        let mut chart = Chart::read(&song);
        let hill = crate::Slope::new(&mut chart, 18., 7);
        chart.beats.clear();
        chart.accents = [12., 13., 14.]
            .map(|at| crate::chart::Accent {
                at,
                strength: 0.8,
                bright: 0.6,
            })
            .into();
        let mut run = Line::new(chart, 18.);
        let mut s = snow(200., -180., 0., 0.);
        s.velocity.x = 0.;
        run.time = 9.05;
        run.read_gates(&s, &hill);
        let [a, b]: [Gate; 2] = run.gates().try_into().expect("only the first pair");
        assert_eq!((a.at, a.center.y), (b.at, b.center.y));
        assert_ne!(a.right, b.right);
        assert!(a.center.x - a.half > s.com.x && b.center.x + b.half < s.com.x);
        // Lean to one side. The rest of that side opens and no other.
        s.velocity.x = side * 3.;
        while run.time < 11.6 {
            run.time += 0.05;
            for k in &mut s.skis {
                k.pose.p += s.velocity.with_y(0.) * 0.05;
            }
            run.read_gates(&s, &hill);
        }
        let mut goal = if side > 0. { a } else { b };
        for (i, at) in [12., 13., 14.].into_iter().enumerate() {
            if side != 0. && i > 0 {
                goal = *run.gates().iter().find(|g| g.at == at).unwrap();
                assert!((goal.center.x - s.com.x) * side > goal.half);
            }
            run.time = at;
            run.carves.pressure = if goal.right { 0.5 } else { -0.5 };
            s.velocity.x = 0.;
            for k in &mut s.skis {
                k.pose.p.x = if side == 0. { s.com.x } else { goal.center.x };
                k.pose.p.z = goal.center.y + 0.1;
            }
            run.read_gates(&s, &hill);
            assert_eq!(run.hits, if side == 0. { 0 } else { i + 1 });
            run.time = at + Gate::TAIL + 0.01;
            run.read_gates(&s, &hill);
        }
    }
}

#[test]
fn forks_leave_half_a_minute_of_single_gates_between_them() {
    let mut song = Song {
        rate: 8_000,
        frames: vec![[0; 2]; 64 * 8000],
    };
    song.frames[60 * 8000] = [24_000; 2];
    for (at, gates) in [(41., 1), (45., 2)] {
        let mut chart = Chart::read(&song);
        let hill = crate::Slope::new(&mut chart, 64., 7);
        chart.beats.clear();
        chart.accents = [at, at + 1., at + 2.]
            .map(|at| crate::chart::Accent {
                at,
                strength: 0.8,
                bright: 0.6,
            })
            .into();
        let mut run = Line::new(chart, 64.);
        run.gates.ended_fork(12.);
        let mut s = snow(200., -180., 0., 0.);
        s.velocity.x = 0.;
        // A split shows up earlier than a single gate.
        run.time = at - if gates == 2 { 2.95 } else { 2.35 };
        run.read_gates(&s, &hill);
        assert_eq!(run.gates().len(), gates, "{at}");
    }
}

#[test]
fn a_fork_needs_a_whole_phrase_and_clear_snow_on_both_sides() {
    let mut song = Song {
        rate: 8_000,
        frames: vec![[0; 2]; 18 * 8000],
    };
    song.frames[12 * 8000] = [24_000; 2];
    let mut chart = Chart::read(&song);
    let hill = crate::Slope::new(&mut chart, 18., 7);
    let jump = hill.flights[0];
    let mut run = Line::new(chart, 18.);
    run.chart.beats.clear();
    let mut openings = |gap: f64, speed: f64, offset: f64, at: f64| {
        run.gates = Default::default();
        run.chart.accents = [12., 12. + gap, 12. + gap * 2.]
            .map(|at| crate::chart::Accent {
                at,
                strength: 0.8,
                bright: 0.6,
            })
            .into();
        let z = at - 2.95 * speed;
        let mut s = snow(z, RIDGE.x(z) - jump.center - offset, 0., 0.);
        s.velocity = DVec3::Z * speed;
        run.time = 9.05;
        run.read_gates(&s, &hill);
        run.gates().len()
    };
    // Well before the jump it fits in any valley, and on the ridge between two.
    let before = jump.lip - 150.;
    for offset in [0., 42., 84., -420.] {
        assert_eq!(openings(1., 32., offset, before), 2, "{offset}");
    }
    // Beside the jump there is no room for both of its sides.
    for offset in [0., 42., 84.] {
        assert_eq!(openings(1., 32., offset, jump.lip), 0, "{offset}");
    }
    assert_eq!(openings(1.5, 32., 0., before), 0);
    assert_eq!(openings(1., 22., 0., before), 0);
}

#[test]
fn gates_stay_up_through_a_fall_and_count_only_for_a_skier_on_their_feet() {
    for up_again in [false, true] {
        let mut run = line();
        let hill = crate::Slope::new(&mut run.chart, 4., 7);
        run.time = -1.3;
        let mut s = snow(200., -180., 0., 0.);
        s.velocity.x = 0.;
        run.read_gates(&s, &hill);
        let standing = run.gates().to_vec();
        let gate = standing[0];
        s.mode = SkierMode::Crashed;
        run.riding(-1.2, &s, None);
        run.read_gates(&s, &hill);
        assert_eq!(run.gates(), standing);
        if up_again {
            s.mode = SkierMode::Skiing;
            run.step(-0.1, &s);
            assert_eq!(run.gates(), standing);
        }
        for k in &mut s.skis {
            k.pose.p.x = gate.center.x;
            k.pose.p.z = gate.center.y + 0.01;
        }
        run.carves.pressure = if gate.right { 0.3 } else { -0.3 };
        run.time = gate.at;
        run.read_gates(&s, &hill);
        assert_eq!(run.hits, usize::from(up_again));
    }
}

#[test]
fn a_gate_requires_an_edge_towards_it_and_both_bindings_inside_on_the_beat() {
    let check = |pressure, offset, change: fn(&mut Snapshot, Gate), expected| {
        let mut run = line();
        let hill = crate::Slope::new(&mut run.chart, 4., 7);
        run.time = -1.3;
        let mut s = snow(200., -180., 0., 0.);
        s.velocity.x = 0.;
        run.read_gates(&s, &hill);
        let gate = run.gates()[0];
        let mut s = snow(gate.center.y + 0.01, 0., 0., 0.);
        for k in &mut s.skis {
            k.pose.p.x = gate.center.x;
        }
        change(&mut s, gate);
        run.carves.pressure = pressure;
        run.time = gate.at + offset;
        run.read_gates(&s, &hill);
        assert_eq!(run.hits, expected);
        assert_eq!(run.last_gate.is_some(), expected == 1);
        run.time = run.time.max(gate.at);
        run.carves.pressure = -0.3;
        run.read_gates(&s, &hill);
        assert_eq!(run.hits, expected, "a crossing is final");
    };
    let clean = |_: &mut Snapshot, _: Gate| {};
    check(-0.3, 0., clean, 1);
    check(0., 0., clean, 0);
    check(0.3, 0., clean, 0);
    check(-0.3, -WINDOW - 0.01, clean, 0);
    check(-0.3, WINDOW + 0.01, clean, 0);
    check(-0.3, 0., |s, g| s.skis[0].pose.p.x += g.half + 0.01, 0);
    check(-0.3, 0., |s, _| s.mode = SkierMode::Airborne, 0);
    check(-0.3, 0., |s, _| s.grind.on = true, 0);
    check(
        -0.3,
        0.,
        |s, _| s.skis.iter_mut().for_each(|k| k.load = 0.),
        0,
    );
}

#[test]
fn sustained_changes_link_on_either_bank_even_through_a_rest() {
    for (start, sign, x) in [(0.84, 1., -18.), (0.25, -1., 15.)] {
        let mut run = line();
        carve(&mut run, start, sign, x);
        let link = run.last.unwrap();
        assert_eq!(link.action, Move::Carve { right: sign > 0. });
        assert_eq!(link.offset.abs() < 0.08, start > 0.8);
        assert!(run.pressure() * sign as f32 > 0.8);
        ride(&mut run, 1.3, &snow(130., x, 0., 0.));
        carve(&mut run, 1.6, sign, x);
        assert_eq!(run.hits, 1, "releasing and pressing the same edge");
        carve(&mut run, 3.4, -sign, x);
        assert_eq!((run.score, run.chain, run.best), (400, 2, 2));
    }
}

#[test]
fn a_press_or_a_heading_change_alone_is_not_a_carve() {
    for case in 0..6 {
        let mut run = line();
        for i in 0..=8 {
            let mut s = snow(80., 4., 1., f64::from(i));
            let mut hand = 1.;
            match case {
                0 => hand = 0.,         // guided edge
                1 => s.velocity.x = 0., // straight
                2 => s.skis.iter_mut().for_each(|k| k.load = 0.),
                3 => s.skis.iter_mut().for_each(|k| k.slip_angle = 0.8),
                4 => s.mode = SkierMode::Airborne,
                _ if i % 3 == 2 => hand = 0., // taps
                _ => {}
            }
            run.riding(0.8 + f64::from(i) * 0.05, &s, Some((hand, RIDGE)));
        }
        assert_eq!(run.hits, 0, "case {case}");
    }
}

fn jump(run: &mut Line, sign: f64, trick: bool) {
    carve(run, 0., sign, 12.);
    let mut s = snow(113., 12. + sign * 1.7, 0., 6. * sign);
    for ski in &mut s.skis {
        ski.load = 0.;
    }
    ride(run, 0.35, &s);
    s.mode = SkierMode::Airborne;
    s.events.push(SimEvent::Takeoff);
    ride(run, 0.42, &s);
    s.events.clear();
    ride(run, 0.65, &s);
    assert_eq!(run.last.unwrap().action, Move::Launch);
    if trick {
        s.trick.on = true;
        s.trick.grab = Some(Grab::Mute);
        s.trick.turned[0] = std::f64::consts::TAU;
        for i in 0..=20 {
            ride(run, 0.7 + f64::from(i) * 0.05, &s);
        }
        assert_eq!(run.hits, 4, "one carve, takeoff, grab and rotation");
    }
}

fn touch(run: &mut Line, across: f64) -> Snapshot {
    let mut s = snow(168., across, 0., 4.);
    s.events.push(SimEvent::Landing { speed: 4. });
    ride(run, 2.25, &s);
    s.events.clear();
    s
}

#[test]
fn drifting_over_a_lip_and_landing_on_a_bend_cannot_farm_links() {
    let mut run = line();
    ride(&mut run, 0.85, &snow(80., 0., 0., 4.));
    let mut air = snow(86., 0., 0., 4.);
    air.mode = SkierMode::Airborne;
    air.events.push(SimEvent::Takeoff);
    ride(&mut run, 1., &air);
    air.events.clear();
    ride(&mut run, 2., &air);
    let s = touch(&mut run, 9.);
    ride(&mut run, 2.5, &s);
    assert_eq!((run.score, run.chain), (0, 0));
    assert!(run.impact.is_some());
}

#[test]
fn a_transfer_measures_real_contact_to_contact_travel_and_needs_a_clean_catch() {
    for (sign, distance, paid) in [(1., 6., 6.), (-1., 8., 8.), (1., 2., 0.), (-1., -4., 0.)] {
        let mut run = line();
        run.chart.accents.clear();
        jump(&mut run, sign, false);
        let s = touch(&mut run, 12. + sign * (0.9 + distance));
        let impact = run.impact.unwrap();
        assert!(impact.strength > 0.);
        assert_eq!(run.hits, 2, "touchdown alone");
        ride(&mut run, 2.47, &s);
        ride(&mut run, 2.6, &s);
        let link = run.last.unwrap();
        assert_eq!(link.point, impact.point);
        assert!((link.transfer - paid).abs() < 1e-6);
        assert_eq!(link.points, if paid > 0. { 700 } else { 300 });
        assert_eq!(run.hits, 3);
    }
}

#[test]
fn a_skid_a_rail_or_a_restart_cannot_bank_a_transfer() {
    for case in 0..3 {
        let mut run = line();
        jump(&mut run, 1., false);
        let mut s = touch(&mut run, 21.);
        match case {
            0 => s.skis[0].slip_angle = 0.7,
            1 => s.grind.on = true,
            _ => s.events.push(SimEvent::Restart),
        }
        ride(&mut run, 2.34, &s);
        ride(&mut run, 2.53, &snow(178., 21., 0., 0.));
        assert_eq!(run.hits, 2);
        if case == 2 {
            assert_eq!((run.chain, run.best), (0, 2));
            assert!(run.impact.is_none());
        }
    }
}

#[test]
fn delayed_verdict_pays_the_trick_and_transfer_together_once() {
    for landed in [Landed::Clean, Landed::Sketchy, Landed::Bail] {
        let mut run = line();
        jump(&mut run, -1., true);
        let mut s = touch(&mut run, 4.);
        ride(&mut run, 2.56, &s);
        assert_eq!(run.hits, 4);
        let trick = Trick {
            spins: -2,
            flips: 0,
            grab: Some(Grab::Mute),
        };
        s.events = vec![SimEvent::Trick { trick, landed }];
        ride(&mut run, 2.67, &s);
        ride(&mut run, 2.68, &s);
        if landed == Landed::Clean {
            let link = run.last.unwrap();
            assert_eq!(link.action, Move::Trick(trick));
            assert_eq!(link.points, (900 + 400) * 2);
            assert_eq!((run.hits, run.chain), (5, 5));
        } else {
            assert_eq!(run.hits, 4);
            assert_eq!(run.chain, if landed == Landed::Bail { 0 } else { 4 });
        }
    }
}

#[test]
fn rail_contact_slide_rotation_and_pop_each_link_once() {
    let mut run = line();
    let mut s = snow(60., 0., 0., 0.);
    let matter = Matter::Plastic;
    s.grind.on = true;
    s.grind.speed = 30.;
    s.events = vec![SimEvent::RailOn { matter, speed: 1. }];
    ride(&mut run, 0.1, &s);
    s.events.clear();
    for i in 1..=60 {
        s.grind.yaw =
            (f64::from(i).min(10.) + f64::from((i - 50_i32).max(0))) * std::f64::consts::PI / 20.;
        ride(&mut run, 0.1 + f64::from(i) / 60., &s);
    }
    assert_eq!(run.last.unwrap().rail_spin, Some(180));
    assert_eq!((run.hits, run.score), (3, 200 + 300 + 450));
    // The departure event can precede the last tick of contact.
    s.events = vec![SimEvent::RailOff {
        matter,
        exit: Exit::Pop,
    }];
    ride(&mut run, 1.2, &s);
    assert_eq!(run.last.unwrap().action, Move::Pop);
    s.events.clear();
    ride(&mut run, 1.25, &s);
    s.grind.on = false;
    s.events = vec![SimEvent::Takeoff];
    s.mode = SkierMode::Airborne;
    ride(&mut run, 1.32, &s);
    s.events.clear();
    ride(&mut run, 1.57, &s);
    assert_eq!(run.last.unwrap().action, Move::Pop);
    let s = touch(&mut run, 0.);
    ride(&mut run, 2.47, &s);
    assert_eq!((run.hits, run.chain), (5, 5));
}

#[test]
fn skiing_through_a_flag_knocks_that_one_and_scores_nothing() {
    use firn_sim::terrain::Terrain;
    // How far outside the pole, how high, and whether the flag is hit.
    for (out, lift, hit) in [
        (0.5, 0., true),
        (-0.2, 0., true),
        (-2., 0., false),
        (2., 0., false),
        (0.5, 3., false),
    ] {
        for side in [1., -1.] {
            let mut run = line();
            let hill = crate::Slope::new(&mut run.chart, 4., 7);
            run.time = -1.3;
            let mut s = snow(200., -180., 0., 0.);
            s.velocity.x = 0.;
            run.read_gates(&s, &hill);
            let gate = run.gates()[0];
            s.com.x = gate.center.x + side * (gate.half + out);
            s.com.z = gate.center.y + 0.01;
            s.com.y = hill.height(s.com.x, s.com.z) + 1. + lift;
            for k in &mut s.skis {
                k.pose.p = s.com - DVec3::Y;
            }
            run.time = gate.at;
            run.read_gates(&s, &hill);
            let knock = run.gates()[0].knock;
            assert_eq!(knock.map(|k| k.side), hit.then_some(side), "{out} {lift}");
            assert_eq!(run.knock, knock);
            assert!(out < 0. || run.hits == 0);
        }
    }
}
