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
