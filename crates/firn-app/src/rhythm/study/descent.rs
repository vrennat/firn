//! Closed-loop player for the abstract run. Same audio clock, snow,
//! controls and renderer used after a drop at the title.
use super::*;
use crate::rhythm::Stage;
use firn_sim::{skier::Landed, snapshot::SimEvent, terrain::Terrain};

#[derive(Default)]
pub(super) struct Pilot {
    release: Option<f64>,
    next_turn: f64,
    rail: f64,
}

impl Pilot {
    pub(super) fn input(&mut self, stage: &Stage, t: f64) -> InputFrame {
        let s = &stage.snap;
        let slope = &stage.hill;
        let input = |turn, stance, buttons| InputFrame::from_axes(turn, stance, 0., 0., buttons);
        let free = Buttons::default();
        if s.grind.on {
            let left = (s.grind.end.z - s.grind.at.z) / s.grind.speed;
            return input(if t - self.rail < 0.31 { 0.99 } else { 0. }, 0., free)
                .with_body(if left > 0.17 { -1. } else { 1. }, 0.);
        }
        self.rail = t;
        if s.mode == SkierMode::Airborne {
            // Leave a quarter second between seeing LET GO and opening
            // up. The test should not need a frame-perfect response.
            if stage.let_go() {
                self.release.get_or_insert(t + 0.25);
            }
            self.next_turn = t + 0.45;
            let z = s.com.z;
            if let Some((i, flight)) = slope
                .flights
                .iter()
                .enumerate()
                .find(|(_, f)| z > f.lip && z < f.catch + 22.)
                && self.release.is_none_or(|release| t < release)
            {
                if i % 2 == 1 || flight.size > 0.9 {
                    return input(0., -1., free).with_body(0., -1.);
                }
                return input(if i % 3 == 0 { 1. } else { -1. }, 0., Buttons::AIR_SPIN)
                    .with_body(0., 1.);
            }
            return InputFrame::default();
        }
        self.release = None;
        // Aim for the middle of the box. This is one possible route,
        // and a sweeping edge can now go around it on either side.
        if let Some(f) = slope.fork(s.com.z)
            && (0. ..115.).contains(&(f.lip - s.com.z))
        {
            let x = s.com.x - slope.arc.x(s.com.z);
            let vx = s.velocity.x - slope.arc.tangent(s.com.z) * s.velocity.z;
            return input((0.32 * x + 0.26 * vx).clamp(-1., 1.), 0., free);
        }
        if let Some(f) = slope
            .flights
            .iter()
            .find(|f| (10. ..150.).contains(&(f.lip - s.com.z)))
        {
            return input(
                (0.135 * (s.com.x - f.center) + 0.20 * s.velocity.x).clamp(-1., 1.),
                0.,
                free,
            );
        }
        if t > self.next_turn {
            return input(0.48 * (3.08 * t).sin(), 0., free);
        }
        InputFrame::default()
    }
}

fn run(reduced: bool, mut observe: impl FnMut(usize, &mut Stage, &Line)) {
    let mut pilot = Pilot::default();
    let duration = Run::Flow.length() as f64 - LEAD;
    let chart = Chart::read(&Run::Flow.clicks());
    let (mut stage, mut line) = Stage::course(chart, duration);
    println!("Flights {:?}", stage.hill.flights);
    for frame in 1..=Run::Flow.length() * HZ {
        let time = frame as f64 / HZ as f64 - LEAD;
        let input = pilot.input(&stage, time);
        stage.advance(&mut line, time, input, reduced);
        observe(frame, &mut stage, &line);
    }
    println!("{} points, {} links", line.score, line.hits);
}

#[test]
fn course() {
    let mut peak = 0_f64;
    let mut rails = 0;
    let mut tricks = 0;
    let mut carves = [false; 2];
    let mut last_hit = 0;
    let mut air = Vec::new();
    let mut previous = crate::camera::View::default();
    run(false, |frame, stage, line| {
        let s = &stage.snap;
        if s.mode == SkierMode::Airborne {
            air.push(stage.view);
        }
        if s.events
            .iter()
            .any(|e| matches!(e, SimEvent::Landing { .. }))
        {
            if air.len() > HZ {
                let (x, z) = (s.com.x, s.com.z);
                let foot = DVec3::new(x, stage.hill.height(x, z), z);
                for view in &air {
                    let (u, v) = view.project_uv(foot, 16. / 9.).expect("catch ahead");
                    assert!(
                        (0.25..=0.75).contains(&u) && (0.1..=0.88).contains(&v),
                        "lost sight of the landing at {u:.2}, {v:.2}"
                    );
                }
            }
            air.clear();
        }
        if line.hits != last_hit {
            last_hit = line.hits;
            if let Some(link) = line.last
                && let Move::Carve { right } = link.action
            {
                assert_eq!(s.mode, SkierMode::Skiing);
                assert!(!s.grind.on);
                carves[usize::from(right)] = true;
            }
        }
        peak = peak.max(s.com.y - stage.hill.height(s.com.x, s.com.z));
        assert_ne!(s.mode, SkierMode::Crashed, "t={} {:?}", line.time, s.com);
        assert!((line.time + LEAD - stage.ride.snapshot().time).abs() <= 0.0011);
        let eye = stage.view.eye;
        assert!(eye.y > stage.hill.height(eye.x, eye.z) + 0.7);
        assert!(stage.view.direction.is_normalized());
        if frame > 1 {
            assert!(stage.view.direction.dot(previous.direction) > 0.995);
            assert!((stage.view.fov - previous.fov).abs() < 1.2);
        }
        previous = stage.view;
        for e in &s.events {
            println!("t={:.3} {e:?}", line.time);
            rails += usize::from(matches!(e, SimEvent::RailOn { .. }));
            tricks += usize::from(matches!(
                e,
                SimEvent::Trick {
                    landed: firn_sim::skier::Landed::Clean,
                    ..
                }
            ));
        }
    });
    println!("peak {peak:.1} m, {rails} grinds and {tricks} clean tricks");
    assert!((2. ..7.).contains(&peak), "peak {peak:.2} m");
    assert_eq!((tricks, rails), (2, 3));
    assert_eq!(carves, [true; 2]);
}

#[test]
fn a_box_a_side_hit_and_open_snow_are_three_different_lines() {
    for edge in [-1., 0., 1.] {
        let mut chart = Chart::read(&Run::Flow.clicks());
        // Give the opening box a downbeat. On the unmodified fixture
        // the first playable accent falls after the end of this rail.
        chart.accents[0].at = 0.03;
        let (mut stage, mut line) = Stage::course(chart, Run::Flow.length() as f64 - LEAD);
        let fork = stage.hill.fork(0.).unwrap();
        let mut airborne = 0;
        let mut grind = false;
        let mut linked = false;
        let mut grab = false;
        let mut peak = 0.0_f64;
        for frame in 1..=HZ * 4 {
            let z = stage.snap.com.z;
            let t = frame as f64 / HZ as f64 - LEAD;
            let input = if z < fork.lip {
                InputFrame::from_axes(
                    match edge {
                        0. => -0.18,
                        -1. => 0.25,
                        _ => fork.side,
                    },
                    0.,
                    0.,
                    0.,
                    Buttons::default(),
                )
            } else if stage.snap.mode == SkierMode::Airborne {
                InputFrame::default().with_body(0., 1.)
            } else {
                InputFrame::default()
            };
            stage.advance(&mut line, t, input, false);
            let s = &stage.snap;
            assert_ne!(s.mode, SkierMode::Crashed, "edge {edge} at {t}");
            if s.com.z < fork.lip - 3. {
                continue;
            }
            peak = peak.max(s.com.y - stage.hill.height(s.com.x, s.com.z));
            grind |= s.grind.on;
            airborne += usize::from(s.mode == SkierMode::Airborne);
            grab |= s.trick.grab.is_some();
            linked |= line
                .last
                .is_some_and(|a| matches!(a.action, Move::Launch | Move::Grab));
        }
        println!(
            "edge {edge} grind {grind} peak {peak} frames {airborne} grab {grab} linked {linked}"
        );
        assert_eq!(grind, edge == 0.);
        if edge > 0. {
            assert!(peak > 3. && airborne >= HZ && grab && linked);
        } else if edge < 0. {
            assert!(peak < 1.2 && airborne == 0 && !linked);
        }
    }
}

#[test]
fn abrupt_turns_and_held_controls_keep_the_skier_on_the_course() {
    for case in ["turns", "tuck", "flip"] {
        let song = Run::Flow.clicks();
        let chart = Chart::read(&song);
        let duration = Run::Flow.length() as f64 - LEAD;
        let (mut stage, mut line) = Stage::course(chart, duration);
        let mut rails = 0;
        let mut tricks = 0;
        let mut open = None;
        let mut pilot = Pilot::default();
        let mut carves = [false; 2];
        for frame in 1..=Run::Flow.length() * HZ {
            let t = frame as f64 / HZ as f64 - LEAD;
            let air = stage.snap.mode == SkierMode::Airborne;
            if !air {
                open = None;
            }
            if stage.let_go() {
                open.get_or_insert(frame + HZ / 4);
            }
            let let_go = open.is_some_and(|n| frame >= n);
            let jumping = stage
                .hill
                .flights
                .iter()
                .any(|f| (f.lip..f.catch + 24.).contains(&stage.snap.com.z));
            let axes = |x, y, go| InputFrame::from_axes(x, y, go, 0., Buttons::default());
            let input = match case {
                "turns" => axes(((t + 0.1) * std::f64::consts::TAU).cos().signum(), 0., 0.),
                "tuck" => axes(0., 1., 1.),
                _ if let_go => InputFrame::default(),
                _ if air && jumping => axes(0., -1., 0.).with_body(0., -1.),
                _ => pilot.input(&stage, t),
            };
            stage.advance(&mut line, t, input, false);
            let s = &stage.snap;
            assert_ne!(s.mode, SkierMode::Crashed, "{case} at {t}");
            if s.mode == SkierMode::Skiing && !s.grind.on && s.control.stick.abs() > 0.18 {
                carves[usize::from(s.control.stick > 0.)] = true;
            }
            for event in &s.events {
                match event {
                    SimEvent::RailOn { .. } => rails += 1,
                    SimEvent::Trick {
                        trick,
                        landed: firn_sim::skier::Landed::Clean,
                    } if trick.flips != 0 => tricks += 1,
                    _ => {}
                }
            }
        }
        println!(
            "INPUT {case} x{:.1} z{:.1} rails {rails} tricks {tricks}",
            stage.snap.com.x, stage.snap.com.z
        );
        match case {
            "turns" => {
                assert_eq!(carves, [true; 2]);
                assert_eq!(rails, 0, "wide turns should bypass the boxes");
                assert!(stage.snap.com.x.abs() > 40.);
            }
            "tuck" => assert_eq!(tricks, 0, "a held run-in started a flip"),
            _ => assert_eq!((tricks, rails), (2, 3)),
        }
    }
}

/// Same first jump and initial spin each time. With no thumb on a
/// dedicated spin button, compare the recorded inputs and actual rotations.
fn opening_spin(sign: f64, diagonal: bool, second: Option<f64>) -> ([f64; 2], Landed) {
    let chart = Chart::read(&Run::Flow.clicks());
    let (mut stage, mut line) = Stage::course(chart, Run::Flow.length() as f64 - LEAD);
    let lip = stage.hill.flights[0].lip;
    let mut cue = None;
    let mut angle = None;
    let mut late = false;
    for frame in 1..=13 * HZ {
        let t = frame as f64 / HZ as f64 - LEAD;
        if stage.let_go() {
            cue.get_or_insert(frame);
        }
        let elapsed = cue.map(|at| (frame - at) as f64 / HZ as f64);
        let mut hand = InputFrame::default();
        if stage.snap.mode == SkierMode::Airborne && stage.snap.com.z > lip {
            let mut x = 0.9 * sign;
            let mut reach = 0.86;
            if let (Some(dt), Some(next)) = (elapsed, second) {
                x = if (0.26..0.68).contains(&dt) {
                    next * sign
                } else {
                    0.
                };
                reach = 0.;
            }
            hand = InputFrame::from_axes(
                x,
                if diagonal { 0.5 } else { 0. },
                0.8,
                0.7,
                Buttons::NO_POLES
                    .with(Buttons::POLE_PUSH)
                    .with(Buttons::TUCK),
            )
            .with_body(0., reach)
            .with_feet(0.3, 0.2, 0.2);
        }
        if second.is_some() && elapsed.is_some_and(|dt| dt > 0.68) {
            hand = InputFrame::default();
        }
        stage.advance(&mut line, t, hand, false);
        let Some(dt) = elapsed else {
            continue;
        };
        for event in &stage.snap.events {
            if let SimEvent::Trick { landed, .. } = event {
                assert!(late, "no opportunity for a late input");
                return (angle.expect("room for a second throw"), *landed);
            }
        }
        if stage.snap.mode != SkierMode::Airborne {
            continue;
        }
        let sent = stage.ride.inputs().last().unwrap().0;
        let left = stage.ride.sim().unwrap().skier.control.flight.left;
        late |= left < 0.35;
        let mut expected = hand;
        if hand.steer != 0 {
            expected.buttons = expected.buttons.with(Buttons::AIR_SPIN);
        }
        assert_eq!(sent, expected, "lost input with {left} s to snow");
        if dt > 0.76 {
            angle.get_or_insert(stage.snap.trick.turned);
        }
    }
    panic!("missed the cue or catch on the first jump");
}

#[test]
fn a_diagonal_keeps_the_second_axis_through_the_cue() {
    let spin = opening_spin(1., false, None);
    let diagonal = opening_spin(1., true, None);
    assert!(spin.0[0].abs() > 1. && diagonal.0[0].abs() > 1.);
    assert!((diagonal.0[0] - spin.0[0]).abs() > 0.05);
    assert_eq!(
        spin.1,
        Landed::Bail,
        "holding through touchdown no longer opens the skier automatically"
    );
}

#[test]
fn a_fresh_throw_after_opening_can_brake_or_speed_up_the_spin() {
    for sign in [-1., 1.] {
        let turn = |next| {
            let (angle, landing) = opening_spin(sign, false, Some(next));
            (sign * angle[0], landing)
        };
        let (coast, _) = turn(0.);
        let (brake, _) = turn(-1.);
        let (faster, landing) = turn(0.4);
        assert!(brake < coast - 0.1 && faster > coast + 0.1);
        assert_eq!(landing, Landed::Clean);
    }
}

#[test]
fn a_small_flick_just_before_the_lip_can_start_a_trick() {
    let mut turns = Vec::new();
    for (x, y) in [(0.43, 0.), (0., -0.43)] {
        let chart = Chart::read(&Run::Flow.clicks());
        let (mut stage, mut line) = Stage::course(chart, Run::Flow.length() as f64 - LEAD);
        let lip = stage.hill.flights[0].lip;
        for frame in 1..=12 * HZ {
            let input = if (-3. ..0.).contains(&(stage.snap.com.z - lip)) {
                InputFrame::from_axes(x, y, 0., 0., Buttons::default())
            } else {
                InputFrame::default()
            };
            stage.advance(&mut line, frame as f64 / HZ as f64 - LEAD, input, false);
            for e in &stage.snap.events {
                if let SimEvent::Trick { trick, landed } = e {
                    assert_eq!(*landed, Landed::Clean);
                    turns.push((trick.spins != 0, trick.flips != 0));
                }
            }
        }
    }
    assert_eq!(turns, [(true, false), (false, true)]);
}

#[test]
fn first_air_input_can_replace_the_approach_turn() {
    for hz in [30, 60, 170] {
        let mut turns = Vec::new();
        // Use the same takeoff twice. The skier can ride around later jumps.
        for request in [(0., -1.), (1., 0.)] {
            let chart = Chart::read(&Run::Flow.clicks());
            let (mut stage, mut line) = Stage::course(chart, Run::Flow.length() as f64 - LEAD);
            let lip = stage.hill.flights[0].lip;
            let mut carved = false;
            for frame in 1..=12 * hz {
                let mut input = InputFrame::default();
                if (-3. ..20.).contains(&(stage.snap.com.z - lip)) {
                    let (x, y) = if stage.snap.mode == SkierMode::Airborne {
                        assert!(carved);
                        request
                    } else {
                        carved = true;
                        (-0.48, 0.)
                    };
                    input = InputFrame::from_axes(x, y, 0., 0., Buttons::default());
                }
                stage.advance(&mut line, frame as f64 / hz as f64 - LEAD, input, false);
                for e in &stage.snap.events {
                    if let SimEvent::Trick { trick, .. } = e {
                        turns.push((trick.spins.signum(), trick.flips.signum()));
                    }
                }
            }
        }
        assert_eq!(turns, [(0, -1), (1, 0)], "{hz} Hz");
    }
}

#[test]
fn reduced_descent_keeps_the_course_without_orbits_or_effects() {
    let mut history = crate::rhythm::lights::History::default();
    let mut landings = 0;
    let mut still = None;
    run(true, |frame, stage, line| {
        let view = stage.view;
        assert_eq!((view.roll, view.fov, view.shot.shutter), (0., 60., 0.));
        let delta = stage.snap.com - view.eye;
        assert!((delta.x.hypot(delta.z) - 5.45).abs() < 1e-6);
        landings += stage
            .snap
            .events
            .iter()
            .filter(|e| matches!(e, SimEvent::Landing { .. }))
            .count();
        if frame.is_multiple_of(15) {
            let mut lights = history.next(&stage.ride, &stage.snap, line);
            lights.course(stage, line, false);
            let active = lights.vertices();
            lights.course(stage, line, true);
            assert!(active > lights.vertices());
            assert_eq!(*still.get_or_insert(lights.vertices()), lights.vertices());
        }
    });
    assert!(landings >= 2);
}

#[test]
fn box_contact_and_score_do_not_depend_on_display_rate() {
    let mut reference = None;
    for hz in [30, 60, 144] {
        let duration = Run::Flow.length() as f64 - LEAD;
        let chart = Chart::read(&Run::Flow.clicks());
        let (mut stage, mut line) = Stage::course(chart, duration);
        for i in 1..=hz * 2 {
            stage.advance(
                &mut line,
                f64::from(i) / f64::from(hz) - LEAD,
                InputFrame::from_axes(-0.18, 0., 0., 0., Buttons::default()),
                false,
            );
        }
        let link = line.last.expect("the first contact is on a box");
        assert_eq!(link.action, Move::Grind);
        let result = (line.hits, line.score, link.at, link.offset);
        assert_eq!(*reference.get_or_insert(result), result, "{hz} Hz");
    }
}

#[test]
fn the_ragdoll_plays_through_the_dip_and_rejoins_the_live_course() {
    let chart = Chart::read(&Run::Flow.clicks());
    let (mut stage, mut line) = Stage::course(chart, Run::Flow.length() as f64 - LEAD);
    let mut start = None;
    let mut fell = 0;
    let mut last = None;
    let mut motion = 0.;
    let mut peak = 0.0_f32;
    for frame in 1..=345 {
        let t = frame as f64 / HZ as f64 - LEAD;
        if frame == 202 {
            let sim = stage.ride.sim_mut().unwrap();
            let skier = &sim.skier;
            let crash = firn_sim::crash::CrashStart {
                upper: skier.upper,
                pelvis: skier.pelvis,
                feet: skier.feet,
                attached: [true, false],
                seed: 137,
            };
            start = Some(t);
            sim.topple(&crash);
        }
        stage.advance(&mut line, t, InputFrame::default(), false);
        if stage.snap.mode == SkierMode::Crashed {
            assert!(stage.ride.sim().unwrap().fall().is_some());
            let arm = stage.snap.ragdoll[4].p - stage.snap.pelvis.p;
            if let Some(old) = last {
                motion += arm.distance(old);
            }
            last = Some(arm);
            fell += 1;
            if t < start.unwrap() + 0.72 {
                assert_eq!(stage.fade, 0.);
            }
        }
        peak = stage.fade.max(peak);
    }
    assert!((69..=79).contains(&fell), "{fell} frames");
    assert!(motion > 0.25 && peak > 0.95);
    assert_eq!(stage.fade, 0.);
    assert_ne!(stage.snap.mode, SkierMode::Crashed);
    assert!((stage.snap.time - LEAD - line.time).abs() < 0.003);
}

#[test]
fn delayed_draw_and_rejoin_keep_the_music_clock() {
    let duration = Run::Flow.length() as f64 - LEAD;
    let chart = Chart::read(&Run::Flow.clicks());
    let (mut stage, mut line) = Stage::course(chart, duration);
    let neutral = InputFrame::default();
    let mut time = -LEAD;
    for step in 0..60 {
        // Miss a few frames, then redraw the same device timestamp.
        time += if step == 24 { 0.62 } else { 0.041 };
        stage.advance(&mut line, time, neutral, false);
        if step == 24 {
            assert!(line.time < time, "bounded work on the stalled frame");
        }
    }
    let tick = stage.snap.tick;
    stage.advance(&mut line, time, neutral, false);
    assert_eq!(stage.snap.tick, tick);
    assert!((line.time - time).abs() < 1e-8);
    let across = InputFrame::from_axes(-0.95, 0., 0., 0., Buttons::default());
    for _ in 0..25 {
        time += 0.04;
        stage.advance(&mut line, time, across, false);
    }
    let at = stage.ride.snapshot().com;
    assert!((at.x - stage.hill.arc.x(at.z)).abs() > 3.);
    let reset = InputFrame {
        buttons: Buttons::RESTART,
        ..Default::default()
    };
    time += 0.04;
    stage.advance(&mut line, time, reset, false);
    let (entry, spawn, _) = stage.ride.start();
    assert_eq!((spawn.x, spawn.z), (at.x, at.z));
    for _ in 0..6 {
        time += 0.04;
        stage.advance(&mut line, time, reset, false);
        assert_eq!(stage.ride.start().0, entry, "held restart fires only once");
        assert_ne!(stage.snap.mode, SkierMode::Crashed);
        assert!((stage.ride.snapshot().time - time - LEAD).abs() < 0.0021);
        assert!(stage.snap.com.z > spawn.z);
    }
    // Restart discards the solver's sub-millisecond remainder. Repeated
    // taps between ticks must not accumulate drift against the track.
    for i in 0..16 {
        time += 1. / 60.;
        stage.advance(
            &mut line,
            time,
            if i % 2 == 0 { neutral } else { reset },
            false,
        );
        assert!((line.time - time).abs() < 0.0011);
        assert!((stage.ride.snapshot().time - time - LEAD).abs() < 0.0011);
    }
}

#[test]
#[ignore = "needs a GPU and an explicit private output directory"]
fn pictures() {
    use crate::{
        capture::{read_pixels, save},
        controls::InputDevice,
        render::{Gpu, Renderer, texture},
        rhythm::hud,
        ui::UiOverlay,
    };
    use wgpu::{Instance, TextureFormat, TextureUsages};
    const W: u32 = 1280;
    const H: u32 = 720;
    let out =
        std::path::PathBuf::from(std::env::var_os("FIRN_RHYTHM_OUT").expect("set FIRN_RHYTHM_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    let mut game = session();
    let gpu = pollster::block_on(Gpu::new(&Instance::default(), None));
    let fmt = TextureFormat::Rgba8UnormSrgb;
    let mut renderer = Renderer::new(&gpu, fmt);
    let mut ui = UiOverlay::new_headless(&gpu, fmt);
    ui.replace_hud = true;
    let theme = ui.theme;
    let tex = texture(
        &gpu.device,
        "Descent",
        W,
        H,
        1,
        fmt,
        1,
        TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
    );
    let view = tex.create_view(&Default::default());
    let mode = std::env::var("FIRN_RHYTHM_VIEW").unwrap_or_default();
    let reduced = mode == "reduced";
    let quiet = reduced || mode == "normal";
    game.settings.reduced_motion = reduced;
    let filming = std::env::var_os("FIRN_RHYTHM_MOVIE").is_some();
    let mut recorder = filming.then(|| capture::movie(&out, Run::Flow));
    let mut prev = 0;
    let mut number = 0;
    renderer.cfg = game.render_cfg;
    run(reduced, |frame, stage, line| {
        let selected = frame.is_multiple_of(60);
        renderer.afterglow.stage(stage, line, quiet);
        if filming && frame % 2 != 0
            || !filming && !selected && (frame % 20 != 0 || frame - prev < 4)
        {
            return;
        }
        prev = frame;
        stage.draw(&game, &mut renderer, &gpu, &view, [W, H]);
        if !selected && !filming {
            return;
        }
        ui.draw_headless_with(
            &gpu,
            &view,
            [W, H],
            1.,
            &mut game,
            InputDevice::Gamepad,
            vec![],
            |ctx, game| hud::arcade(ctx, &theme, game, line, stage),
        );
        let pixels = read_pixels(&gpu, &tex, tex.size());
        if let Some(child) = recorder.as_mut() {
            use std::io::Write;
            child.stdin.as_mut().unwrap().write_all(&pixels).unwrap();
        }
        if selected {
            number += 1;
            println!(
                "{number:02} t={:.3} {:?} score {}",
                line.time + LEAD,
                line.chart.light(line.time),
                line.score
            );
            save(&out.join(format!("{number:02}.png")), tex.size(), &pixels).unwrap();
        }
    });
    if let Some(mut child) = recorder {
        assert!(child.wait().unwrap().success());
    }
}

#[test]
fn a_long_glide_is_quiet_between_contacts_and_pause_clears_the_pulse() {
    use crate::haptics::{HapticsConfig, mix::HapticMix};
    let mut continuous = HapticMix::new();
    let cfg = HapticsConfig::default();
    let mut active = 0;
    let mut before = 0;
    let mut streak = 0;
    let mut longest = 0;
    let mut carves = [false; 2];
    let mut stopped = false;
    run(false, |_, stage, line| {
        let old = continuous.step(&stage.snap, 1. / HZ as f32, &cfg, Some(1.));
        before += usize::from(old.mean() > 0.001);
        let signal = stage.feedback(1.);
        assert!(stage.feedback(0.).is_silent());
        if !signal.is_silent() {
            active += 1;
            streak += 1;
            longest = longest.max(streak);
            if !stopped {
                stage.clear_pulse();
                assert!(stage.feedback(1.).is_silent());
                stopped = true;
            }
        } else {
            streak = 0;
        }
        if let Some(link) = line.last
            && let Move::Carve { right } = link.action
            && line.time - link.at < 1. / HZ as f64
        {
            let direction = signal.right.mean() - signal.left.mean();
            assert!(if right {
                direction > 0.
            } else {
                direction < 0.
            });
            carves[usize::from(right)] = true;
        }
    });
    println!(
        "{before} free-ski frames, {active} contact frames, longest {longest} of {} frames",
        Run::Flow.length() * HZ
    );
    assert!(active > 0 && active < before / 2);
    assert!(longest <= HZ / 4);
    assert_eq!(carves, [true; 2]);
    assert!(stopped);
}

#[test]
fn switch_pitch_stays_quiet_on_a_glide_and_held_carves() {
    for edge in [0., -0.9, 0.9] {
        let (mut stage, mut line) = Stage::course(
            Chart::read(&Song {
                rate: 8000,
                frames: vec![[0; 2]; 64000],
            }),
            8.,
        );
        let mut previous = None::<[f64; 2]>;
        let mut peak = 0_f64;
        let mut start = 0.;
        for frame in 1..=300 {
            let buttons = if frame == 60 {
                Buttons::SWITCH
            } else {
                Buttons::default()
            };
            let steer = if frame > 180 { edge } else { 0. };
            let input = InputFrame::from_axes(steer, 0., 0., 0., buttons);
            stage.advance(&mut line, frame as f64 / 60. - LEAD, input, false);
            assert_ne!(stage.snap.mode, SkierMode::Crashed);
            if frame < 180 {
                continue;
            }
            assert!(stage.ride.sim().unwrap().skier.tricks.in_switch());
            let s = &stage.snap;
            if frame == 180 {
                start = s.com.x;
            }
            if frame == 300 && edge != 0. {
                assert!((start - s.com.x) * edge.signum() > 7.);
            }
            let pitch = s.skis.map(|ski| ski.pose.forward().y.asin().to_degrees());
            if let Some(last) = previous.replace(pitch) {
                for (a, b) in pitch.into_iter().zip(last) {
                    peak = peak.max((a - b).abs());
                }
            }
        }
        assert!(peak < 1., "edge {edge}, pitch jumped {peak} degrees");
    }
}

#[test]
fn scrubbing_moves_the_landing_before_the_first_camera_frame() {
    use crate::game::UiCommand;
    let mut game = session();
    let mut chart = Chart::read(&Run::Flow.clicks());
    chart.beats = vec![6.90];
    let (mut stage, mut line) = Stage::course(chart, Run::Flow.length() as f64 - LEAD);
    for frame in 1..=10 * HZ {
        stage.advance(
            &mut line,
            frame as f64 / HZ as f64 - LEAD,
            InputFrame::default(),
            false,
        );
    }
    let hill = stage.hill.clone();
    let high = hill.wave();
    assert!(high.z.abs() > 0.05, "{high:?}");
    game.apply_command(UiCommand::Pause);
    game.paused_ridge = Some(Box::new(stage));
    game.enter_replay();
    assert!(game.last_snapshot.time < 1.);
    assert_eq!(hill.wave(), glam::Vec4::ZERO);
    game.apply_command(UiCommand::ReplayScrub(9.5));
    assert_eq!(hill.wave(), high);
    let saved = crate::game::movie::Bookmark::start(&mut game, 2.).unwrap();
    assert_eq!(hill.wave(), glam::Vec4::ZERO);
    saved.restore(&mut game);
    assert_eq!(hill.wave(), high);
    game.apply_command(UiCommand::ReplayScrub(2.));
    assert_eq!(hill.wave(), glam::Vec4::ZERO);
}
