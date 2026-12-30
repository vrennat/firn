use super::*;
use crate::scenery::Spot;
use firn_sim::{
    input::InputFrame,
    sim::{Setup, Sim, TICK},
    ski::SkiPreset,
    snapshot::SkierMode,
    snow::SurfaceKind,
    weather::presets,
};

const WALL: usize = 16;

#[test]
fn alderhorn_wall() {
    let m = mountain(HOME).unwrap();
    let mut w = World::build(m).unwrap();
    let drop = &m.drops[WALL];
    assert_eq!(drop.name, "The Wall");
    assert!(!drop.is_groomed());
    let here = |at, side| Spot::By(WALL, at, side).find(m).0;
    let height = |at| {
        let p = here(at, 0.);
        w.height(p.x, p.y)
    };
    // A short blind roll, a sustained headwall, then room to stand up.
    let pitch = |a, b| atan((height(a) - height(b)) / (b - a) as f64).to_degrees();
    assert!(pitch(0, 12) < 16.);
    assert!(pitch(55, 108) > 53.);
    assert!(pitch(225, 280) < 12.);
    let heap = here(48, 14.);
    assert!(w.height(heap.x, heap.y) > height(48) + 2.);
    // The natural forest thins out on steep ground. Keep the cut framed
    // on both sides until the skier can see the apron.
    for side in [-21., 21.] {
        let p = here(80, side);
        let mut trees = 0;
        w.forest(p.x, p.y, 12., &mut |o| {
            trees += usize::from(o.kind == ObstacleKind::Tree && o.height > 10.);
        });
        assert!(trees >= 3);
    }
    let apron = here(225, 0.);
    w.obstacles(apron.x, apron.y, 28., &mut |o| {
        panic!("on the apron: {o:?}")
    });

    let days = presets();
    for index in [0, 3, 1] {
        let weather = &days[index];
        w.apply_with_workers(weather, &SnowTuning::default(), 1);
        check_roll_in(&w, WALL);
        let profile = |at, side, kind| {
            let p = here(at, side);
            let mut pack = ContactProfile::default();
            w.profile(p.x, p.y, &mut pack);
            assert_eq!(pack.surface.dominant(), kind);
            pack
        };
        let ice = profile(100, 0., SurfaceKind::Ice);
        let hard = profile(235, 0., SurfaceKind::Groomed);
        let corn = profile(52, 13., SurfaceKind::Wet);
        // At equal pressure a ski edge cuts a shallower, weaker wall in ice.
        let hold = |p: &ContactProfile| p.loading(p.depth_at(100_000.)).shear;
        assert!(hold(&ice) < hold(&hard) && corn.mu > hard.mu);

        straight(&w, weather, true);
        if index == 0 {
            straight(&w, weather, false);
        }
    }
}

fn straight(w: &World, weather: &WeatherPreset, tuck: bool) {
    let d = &w.drop_points()[WALL];
    let start = Spawn {
        x: d.position.x,
        z: d.position.z,
        heading: d.facing.with_y(0.).normalize(),
        speed: 2.5,
    };
    let go = if tuck { 1. } else { 0. };
    let input = InputFrame::from_axes(0., 0., go, 0., Default::default());
    let mut sim = Sim::new(w, start, Setup::in_weather(SkiPreset::AllMountain, weather));
    let mut peak = 0_f64;
    let along = |sim: &Sim| (sim.snapshot().com - d.position).dot(start.heading);
    for _ in 0..(24. / TICK) as usize {
        sim.step(w, &input);
        peak = peak.max(sim.snapshot().velocity.length());
        if sim.fall().is_some() || along(&sim) >= 380. {
            break;
        }
    }
    let s = sim.snapshot();
    let exit = s.velocity.length();
    println!(
        "{} tuck={tuck} at {:.1} m: {:?}, peak {peak:.1}, exit {exit:.1} m/s",
        weather.name,
        along(&sim),
        s.mode
    );
    assert!(s.mode == SkierMode::Skiing && along(&sim) >= 380.);
    if tuck {
        assert!(peak > 40. && exit > 30.);
    }
}
