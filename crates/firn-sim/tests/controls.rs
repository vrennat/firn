//! Measure what the player gets from the controls, including the path and
//! actual ski loads. An actuator target can change while its output is pinned.

use firn_sim::glam::DVec3;
use firn_sim::input::{Buttons, InputFrame};
use firn_sim::math::G;
use firn_sim::sim::{Setup, Sim, Spawn};
use firn_sim::ski::SkiPreset;
use firn_sim::snow::SnowPreset;
use firn_sim::test_hill::Plane;

fn glide(hill: &Plane, ski: SkiPreset) -> Sim {
    let mut sim = Sim::new(
        hill,
        Spawn {
            heading: DVec3::Z,
            speed: 10.,
            ..Spawn::default()
        },
        Setup {
            ski,
            ..Setup::default()
        },
    );
    for _ in 0..750 {
        sim.step(hill, &InputFrame::default());
    }
    sim
}

#[test]
fn triggers_change_pressure_then_hold_a_different_height() {
    let hill = Plane::preset(15., SnowPreset::FirmGroomed);
    let measure = |extend, flex| {
        let mut sim = glide(&hill, SkiPreset::AllMountain);
        let input = InputFrame::from_axes(0., 0., extend, flex, Buttons::default());
        let mut load = 0.;
        for tick in 0..1200 {
            sim.step(&hill, &input);
            let s = &sim.skier;
            if tick < 100 {
                let n = s.control.sense.normal;
                let force = s.skis[0].report.force + s.skis[1].report.force;
                load += force.dot(n) / (100. * s.mass() * G * n.y);
            }
        }
        let s = &sim.skier;
        let leg = 0.5 * (s.legs[0].length + s.legs[1].length);
        assert!(sim.fall().is_none() && s.velocity().x.abs() < 0.02);
        (load, leg)
    };
    let (base, rest) = measure(0., 0.);
    let (push, long) = measure(1., 0.);
    let (light, short) = measure(0., 1.);
    let (half, mid) = measure(0.5, 0.);
    println!(
        "first 100 ms {light:.2}, {base:.2}, {half:.2}, {push:.2} x load, legs {short:.3}, {rest:.3}, {mid:.3}, {long:.3} m"
    );
    assert!(push > base + 0.1 && light < base - 0.1);
    assert!(long > rest + 0.06 && short < rest - 0.08);
    assert!(half > base && half < push && mid > rest + 0.02 && mid < long - 0.02);
}

#[test]
fn easing_off_the_left_trigger_reengages_the_edge_with_the_stick_held() {
    let hill = Plane::preset(15., SnowPreset::FirmGroomed);
    let mut sim = glide(&hill, SkiPreset::AllMountain);
    for (flex, ticks) in [(1., 700), (0., 900)] {
        let input = InputFrame::from_axes(0.65, 0., 0., flex, Buttons::default());
        for _ in 0..ticks {
            sim.step(&hill, &input);
        }
        assert!(sim.fall().is_none());
        let f = sim.skier.control.sense;
        if flex > 0. {
            assert!(f.skid.to_degrees() > 25.);
        } else {
            assert!(f.skid.to_degrees().abs() < 5.);
            assert!(f.edge.iter().all(|angle| angle.to_degrees() > 20.));
        }
    }
}

#[test]
fn pressure_tightens_the_line_and_flex_releases_it() {
    for (snow, slope, ski, side) in [
        (SnowPreset::FirmGroomed, 15., SkiPreset::AllMountain, 1.),
        (SnowPreset::ColdPowder, 25., SkiPreset::Powder, -1.),
    ] {
        let hill = Plane::preset(slope, snow);
        let turn = |fore, extend, flex| {
            let mut sim = glide(&hill, ski);
            let input = InputFrame::from_axes(0.45 * side, fore, extend, flex, Buttons::default());
            for _ in 0..1750 {
                sim.step(&hill, &input);
            }
            assert!(sim.fall().is_none());
            let v = sim.skier.velocity();
            (side * (-v.x).atan2(v.z).to_degrees(), v.length())
        };
        let (neutral, fast) = turn(0., 0., 0.);
        let (front, _) = turn(1., 0., 0.);
        let (back, _) = turn(-1., 0., 0.);
        let (extend, _) = turn(0., 1., 0.);
        let (_, flex) = turn(0., 0., 1.);
        println!(
            "{snow:?}: aft {back:.1}, neutral {neutral:.1}, fore {front:.1}, extend {extend:.1} deg, flex {fast:.1} to {flex:.1} m/s"
        );
        assert!(front > neutral + 3. && back < neutral - 3.);
        assert!(extend > neutral + 2.);
        assert!(flex < fast - 1.);
    }
}
