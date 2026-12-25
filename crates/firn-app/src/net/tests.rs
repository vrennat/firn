//! Two whole games in one test, with a network between them that is as bad as it
//! is told to be.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

use super::{
    pretend::{self, Delay},
    robot::{Robot, trip},
    *,
};
use crate::{
    controls::MenuActions,
    cuts::tests::unlike,
    ride::Ride,
    settings::{TEST_HILL, Tracks, UserSettings},
};
use firn_sim::{
    input::InputFrame,
    math::{Pcg32, Pose},
    pilot::{Pilot, Plan},
    sim::{Setup, Spawn},
    skier::{Landed, Trick},
    snapshot::{SkierMode, Snapshot},
    test_hill::Lane,
    weather::presets,
};
use firn_world::{
    World,
    park::{
        line::Sort,
        stunt::{Stunt, attempt},
    },
};
use glam::DVec2;

const FRAME: usize = 16;

pub fn start(speed: f64) -> Spawn {
    Spawn {
        x: Lane::Groomed.centre(),
        z: 45.,
        heading: DVec3::Z,
        speed,
    }
}

/// Every tick of a run on the Test Hill, which ends in a fall if `falls`.
pub fn ski(seconds: f64, falls: bool, mut each: impl FnMut(&Snapshot)) {
    let setup = Setup::default();
    let mut ride =
        Ride::real_test_hill(Lane::Groomed, setup, Default::default(), Default::default());
    ride.restart(Some(start(14.)));
    let mut pilot = Pilot::new(Plan::Random, 43);
    for i in 0..(seconds * 60.) as usize {
        if falls && i == 240 {
            trip(&mut ride);
        }
        let drive = |r: &Ride| pilot.drive(r.sim().unwrap(), &*r.hill);
        ride.advance_driven(1. / 60., drive, &mut each);
    }
}

struct Side {
    game: GameSession,
    net: Net,
    robot: Robot,
    hung_up: Rc<Cell<u32>>,
}

/// `[a, b]`, and every tick of what `b` really did, by stretch.
struct Pair {
    clock: Rc<Cell<f64>>,
    sides: [Side; 2],
    truth: Vec<(u16, u32, Snapshot)>,
    /// `b` falls every few seconds.
    falls: bool,
}

pub fn game(spawn: Spawn) -> GameSession {
    let mut settings = UserSettings::default();
    settings.choose_place(TEST_HILL);
    let mut game = GameSession::new_sync(settings, false).unwrap();
    game.drop_in_sync().unwrap();
    game.ride.restart(Some(spawn));
    game
}

impl Pair {
    fn new(plan: Plan, falls: bool, delay: Delay) -> Self {
        let clock = Rc::new(Cell::new(0.));
        let side = |link: pretend::Pretend, game, robot| Side {
            hung_up: link.hung_up.clone(),
            game,
            net: Net::new(Box::new(link), "alone".into()),
            robot,
        };
        let mut beside = start(8.);
        beside.x += 3.;
        let glide = Robot::new(Plan::Glide, 1);
        let [a, b] = pretend::pair(&clock, &delay);
        Self {
            sides: [
                side(a, game(start(8.)), glide),
                side(b, game(beside), Robot::new(plan, 43)),
            ],
            clock,
            truth: vec![],
            falls,
        }
    }

    fn connect(&mut self) {
        for side in &mut self.sides {
            side.net.forget();
            side.net.partner.clear();
            side.net.open = true;
        }
    }

    /// A frame of both games. The other skier takes it tick by tick, so that every
    /// one of them is known.
    fn frame(&mut self) {
        let dt = FRAME as f64 * 1e-3;
        let [a, b] = &mut self.sides;
        let input = a.robot.input(&a.game, dt);
        a.game
            .step_frame(dt, input, DVec2::ZERO, MenuActions::default());
        let frame = (self.clock.get() / dt).round() as u32;
        let up = b.game.ride.snapshot().mode != SkierMode::Crashed;
        if self.falls && frame % 300 == 150 && up {
            trip(&mut b.game.ride);
        }
        let input = b.robot.input(&b.game, dt);
        let mut events = vec![];
        for _ in 0..FRAME {
            b.game
                .step_frame(1e-3, input, DVec2::ZERO, MenuActions::default());
            events.extend(b.game.last_snapshot.events.iter().copied());
            let s = b.game.ride.snapshot().clone();
            self.truth.push((0, s.tick as u32, s));
        }
        // As a game of whole frames would have them.
        b.game.last_snapshot.events = events;
        self.clock.set(self.clock.get() + dt);
        for side in &mut self.sides {
            side.game.company = Some(side.net.frame(&side.game, self.clock.get()));
            let felt = side.game.settings.tracks == Tracks::Felt;
            side.net.follow(&mut side.game.ride, felt);
        }
        let voice = &self.sides[1].net.voice;
        let new = self.truth.len() - FRAME;
        for (stretch, time, s) in &mut self.truth[new..] {
            *stretch = voice.stretch;
            *time = s.tick.saturating_sub(voice.from) as u32;
        }
    }

    fn run(&mut self, seconds: f64) {
        for _ in 0..(seconds * 1e3) as usize / FRAME {
            self.frame();
        }
    }

    /// How much is seen of the other skier in the first game.
    fn presence(&self) -> f64 {
        self.sides[0].net.partner.snapshot().0
    }

    fn line(&self, side: usize) -> &str {
        &self.sides[side].game.company.as_ref().unwrap().line
    }
}

/// How well a run came across.
#[derive(Default)]
struct Report {
    /// Where the skier was drawn against where they were at the moment shown,
    /// for the centre of mass and the worse of the skis, m.
    off: Vec<f64>,
    skis: Vec<f64>,
    /// Between two pictures: way against speed, m.
    jump: Vec<f64>,
    /// How old the picture is, s.
    late: Vec<f64>,
    seen: usize,
    modes: [usize; 3],
}

fn worst(v: &[f64], share: f64) -> f64 {
    let mut v = v.to_vec();
    v.sort_by(f64::total_cmp);
    v.get(((v.len().max(1) - 1) as f64 * share) as usize)
        .copied()
        .unwrap_or(0.)
}

impl Report {
    fn of(pair: &mut Pair, seconds: f64) -> Self {
        let mut report = Self::default();
        let mut last: Option<(DVec3, f64)> = None;
        for _ in 0..(seconds * 1e3) as usize / FRAME {
            pair.frame();
            let partner = &pair.sides[0].net.partner;
            let (presence, s) = partner.snapshot();
            if presence < 0.5 {
                last = None;
                continue;
            }
            report.seen += 1;
            report.modes[s.mode as usize] += 1;
            if let Some((from, at)) = last {
                let step = s.com - from - s.velocity * (s.time - at);
                report.jump.push(step.length());
            }
            last = Some((s.com, s.time));
            let stretch = pair.truth.last().unwrap().0;
            let of = |time: f64| {
                let time = time * 1e3;
                let i = pair
                    .truth
                    .iter()
                    .rposition(|(which, t, _)| *which == stretch && f64::from(*t) <= time)?;
                let (a, b) = (&pair.truth[i], pair.truth.get(i + 1)?);
                (b.0 == stretch).then(|| a.2.mix(&b.2, time - f64::from(a.1)))
            };
            let Some(real) = of(s.time) else { continue };
            report.off.push(real.com.distance(s.com));
            let ski = |i: usize| real.skis[i].pose.p.distance(s.skis[i].pose.p);
            report.skis.push(ski(0).max(ski(1)));
            let newest = f64::from(pair.truth.last().unwrap().1) * 1e-3;
            report.late.push(newest - s.time);
        }
        report
    }

    fn print(&self, name: &str) {
        let mm = |v: &[f64], share| worst(v, share) * 1e3;
        println!(
            "{name}: seen {} frames {:?}, late {:.0} to {:.0} ms, off {:.1}/{:.1}/{:.1} mm, \
             skis {:.1}/{:.1}/{:.1} mm, jumps {:.1}/{:.1}/{:.1} mm (median/99 %/worst)",
            self.seen,
            self.modes,
            mm(&self.late, 0.01),
            mm(&self.late, 0.99),
            mm(&self.off, 0.5),
            mm(&self.off, 0.99),
            mm(&self.off, 1.),
            mm(&self.skis, 0.5),
            mm(&self.skis, 0.99),
            mm(&self.skis, 1.),
            mm(&self.jump, 0.5),
            mm(&self.jump, 0.99),
            mm(&self.jump, 1.),
        );
    }
}

fn even() -> Delay {
    Rc::new(|_| 0.004)
}

/// Every message takes from 5 to 65 ms.
fn uneven() -> Delay {
    let rng = RefCell::new(Pcg32::new(9, 4));
    Rc::new(move |_| rng.borrow_mut().range(0.005, 0.065))
}

pub const TURNS: Plan = Plan::Links {
    stick: 0.5,
    across: 0.7,
};

#[test]
fn the_other_skier_is_drawn_where_they_were_a_moment_ago() {
    for (name, plan, falls, delay) in [
        ("even", TURNS, false, even()),
        ("uneven", TURNS, false, uneven()),
        ("random", Plan::Random, false, uneven()),
        ("fall", Plan::Random, true, even()),
    ] {
        let mut pair = Pair::new(plan, falls, delay);
        pair.run(1.);
        let r = Report::of(&mut pair, 10.);
        r.print(name);
        assert!(r.seen > 600, "{name}: seen in {} frames", r.seen);
        assert!(worst(&r.off, 0.99) < 0.05, "{name}");
        assert!(worst(&r.skis, 0.5) < 0.02, "{name}");
        let late = if name == "uneven" || name == "random" {
            0.32
        } else {
            0.13
        };
        assert!(worst(&r.late, 0.99) < late, "{name}");
        // At a steady 15 m/s a frame is 240 mm. A stutter of one frame would show.
        assert!(worst(&r.jump, 0.99) < 0.08, "{name}");
        if name == "fall" {
            assert!(r.modes[SkierMode::Crashed as usize] > 60);
        }
        let sent = pair.sides[1].net.link.sent() as f64 / 11.;
        println!("{name}: {sent:.0} bytes a second");
        assert!(sent < 10_000.);
    }
}

/// Nothing gets through for two seconds in the middle of a run.
#[test]
fn a_stall_fades_the_other_skier_out_and_in_again() {
    let stall: Delay = Rc::new(|now| {
        let jitter = 0.01 * (now * 77.).sin().abs();
        if (4.0..6.0).contains(&now) {
            6.0 - now
        } else {
            jitter
        }
    });
    let mut pair = Pair::new(TURNS, false, stall);
    pair.run(1.);
    let before = Report::of(&mut pair, 2.9);
    before.print("before");
    assert_eq!(before.seen, 181);
    pair.run(0.8);
    assert_eq!(pair.presence(), 0.);
    pair.run(1.2);
    assert_eq!(pair.presence(), 0., "nothing new has come yet");
    pair.run(0.8);
    assert_eq!(pair.presence(), 1.);
    let after = Report::of(&mut pair, 3.);
    after.print("after");
    assert!(worst(&after.off, 1.) < 0.05 && worst(&after.jump, 0.99) < 0.08);
    // The delay has nearly gone down again to what it was.
    assert!(*after.late.last().unwrap() < 0.15);
    assert_eq!(pair.sides[0].hung_up.get(), 0);
}

#[test]
fn a_restart_a_pause_and_a_game_that_ends_and_comes_back() {
    let mut pair = Pair::new(TURNS, false, even());
    pair.run(1.5);
    assert_eq!(pair.presence(), 1.);
    assert_eq!(pair.line(0), "With a friend");

    // They start again 60 m up the hill. Nobody is seen flying there.
    let mut up = start(8.);
    up.z = 100.;
    pair.sides[1].game.ride.restart(Some(up));
    let mut drawn = pair.sides[0].net.partner.at().unwrap();
    for _ in 0..80 {
        pair.frame();
        let (presence, s) = pair.sides[0].net.partner.snapshot();
        if presence > 0. {
            let far = s.com.distance(drawn);
            assert!(far < 1. || presence < 0.1, "{far} m with {presence}");
            drawn = s.com;
        }
    }
    assert_eq!(pair.presence(), 1.);
    assert!(drawn.distance(pair.sides[1].game.last_snapshot.com) < 4.);

    // The menu.
    pair.sides[1].game.screen = Screen::Pause;
    pair.run(1.);
    assert_eq!(pair.presence(), 0.);
    assert_eq!(pair.line(0), "Your friend is in the menus");
    pair.sides[1].game.screen = Screen::Skiing;
    pair.run(1.);
    assert_eq!(pair.presence(), 1.);
    // In one's own pause the other one skis on.
    pair.sides[0].game.screen = Screen::Pause;
    let there = pair.sides[0].net.partner.at().unwrap();
    pair.run(1.);
    let further = pair.sides[0].net.partner.at().unwrap();
    assert!(pair.presence() == 1. && further.distance(there) > 3.);
    pair.sides[0].game.screen = Screen::Skiing;

    // Gone, and back with the count at the start again.
    pair.sides[0].net.forget();
    let lost = pair.sides[0].net.partner.at();
    pair.sides[1].net.voice = Voice::default();
    for _ in 0..40 {
        let now = pair.clock.get() + 0.016;
        pair.clock.set(now);
        let side = &mut pair.sides[0];
        side.net.open = false;
        side.net.link.next();
        side.game.company = Some(side.net.frame(&side.game, now));
    }
    assert!(lost.is_some() && pair.presence() == 0.);
    assert_eq!(pair.line(0), "alone");
    pair.connect();
    pair.run(1.);
    assert_eq!(pair.presence(), 1.);
}

#[test]
fn two_different_worlds_do_not_meet() {
    let mut pair = Pair::new(TURNS, false, even());
    pair.run(1.);
    assert_eq!(pair.presence(), 1.);
    // New snow on one side only.
    let b = &mut pair.sides[1];
    b.game.settings.weather_index = 2;
    b.game.drop_in_sync().unwrap();
    pair.run(1.);
    assert_eq!(pair.presence(), 0.);
    assert_eq!(
        pair.line(0),
        "Your friend is on the Test Hill, Storm day. Go there to meet"
    );
    assert!(!pair.sides[1].net.voice.on, "poses are sent for nothing");
    // The other one follows.
    let a = &mut pair.sides[0];
    a.game.settings.weather_index = 2;
    a.game.drop_in_sync().unwrap();
    pair.run(1.);
    assert_eq!(pair.presence(), 1.);
    // Only the snow is tuned otherwise.
    pair.sides[1].game.snow_tune.stiffness[0].1 *= 1.5;
    pair.run(3.);
    assert_eq!(pair.presence(), 0.);
    assert!(pair.line(0).contains("other snow settings"));
}

/// One of four messages is lost and the others are late, and nothing at all gets
/// through for three seconds.
fn bad() -> Delay {
    let rng = RefCell::new(Pcg32::new(3, 4));
    Rc::new(move |now| {
        let late = rng.borrow_mut().range(0.005, 0.065);
        let lost = rng.borrow_mut().range(0., 1.) < 0.25 || (5.0..8.0).contains(&now);
        if lost { f64::INFINITY } else { late }
    })
}

#[test]
fn both_have_the_same_snow_after_a_run_over_a_bad_network() {
    for (name, plan, lane) in [
        ("turns", TURNS, Lane::Groomed),
        ("wild", Plan::Random, Lane::Groomed),
        ("powder", TURNS, Lane::Powder),
    ] {
        let mut pair = Pair::new(plan, false, bad());
        for (i, side) in pair.sides.iter_mut().enumerate() {
            side.robot = Robot::new(if i == 0 { TURNS } else { plan }, 40 + i as u64);
            let x = lane.centre() + i as f64 * 3.;
            side.game.ride.restart(Some(Spawn { x, ..start(8.) }));
        }
        pair.run(15.);
        // Both stand still, and what is under way arrives.
        for side in &mut pair.sides {
            side.robot = Robot::new(Plan::Stop, 1);
        }
        pair.run(8.);
        for (i, side) in pair.sides.iter().enumerate() {
            let (got, made) = side.net.tracks.progress(&pair.sides[1 - i].net.tracks);
            println!("{name}: side {i} has {got} of {made} cuts");
            assert!(made > 200 && got + 5 >= made, "{name}: {got} of {made}");
            let refused = side.net.tracks.refused;
            println!("{name}: side {i} refused {refused}");
            assert!(refused * 50 < made, "{name}: {refused} real ones refused");
        }
        let off = unlike(
            pair.sides
                .each_ref()
                .map(|s| &s.game.ride.sim().unwrap().tiles),
            0.003,
        );
        let mm = |share| worst(&off, share) * 1e3;
        println!(
            "{name}: {} cells, off by more than the cells around explain \
             {:.1}/{:.1}/{:.1} mm (median/90 %/99 %)",
            off.len(),
            mm(0.5),
            mm(0.9),
            mm(0.99)
        );
        assert!(off.len() > 5_000);
        assert!(mm(0.5) < SAME[0] && mm(0.9) < SAME[1], "{name}");
        assert!(mm(0.99) < 100., "{name}: real tracks were left out");
    }
}
/// How far the snow of both may be apart, half and 90 % of the cells, mm.
const SAME: [f64; 2] = [3., 30.];

/// Every pose of a skier who spins and flips, and how they are drawn elsewhere.
#[test]
fn a_flip_is_a_body_that_holds_together() {
    let mut park = World::build(firn_world::mountain("park").unwrap()).unwrap();
    park.apply_conditions(&presets()[0], &Default::default());
    let tracks = park.park().unwrap().tracks().to_vec();
    let jumps = tracks.iter().flat_map(|t| {
        let parts = t.features().iter().enumerate();
        parts
            .filter(|(_, f)| matches!(f.sort, Sort::Jump(_)))
            .map(move |(i, _)| (t, i))
    });
    let turns = [
        (0., -1.),
        (1., 0.),
        (0., 1.),
        (0.5, 0.),
        (1., -1.),
        (2., 0.),
        (0., -2.),
    ];
    let (mut read, mut turning, mut names, mut off) = (0, 0, vec![], vec![]);
    // Some let go in time, some too early or too late.
    let tries = jumps
        .zip(turns.into_iter().cycle())
        .flat_map(|t| [0.4, 0.7, 1.].map(|until| (t, until)));
    for (((track, i), (spin, flip)), until) in tries {
        let stunt = Stunt {
            spin,
            flip,
            pace: 1.,
            pop: true,
            push: 0.05,
            until,
            ..Default::default()
        };
        let mut partner = Partner::default();
        let mut truth: Vec<Snapshot> = vec![];
        let told = attempt(&park, track, i, &stunt, |s| {
            truth.push(s.clone());
            if s.tick % 10 != 0 {
                return;
            }
            let moment = Moment {
                stretch: 1,
                time: s.tick as u32,
                knocks: Knocks::default(),
                skier: s.clone(),
            };
            let bytes = Message::Skier(Box::new(moment)).bytes();
            let Ok(Message::Skier(m)) = Message::read(&bytes) else {
                panic!(
                    "refused at {:.2} s of {spin} spins and {flip} flips",
                    s.time
                );
            };
            read += 1;
            if s.tick % 50 == 0 {
                partner.hear(*m, SkiPreset::AllMountain, s.time);
            }
            partner.step(s.time, &park);
            let (seen, shown) = partner.snapshot();
            let first = truth[0].tick;
            let real = truth.get((shown.time * 1e3) as usize - first.min(shown.tick) as usize);
            if let Some(real) = real.filter(|r| seen == 1. && r.mode == SkierMode::Airborne) {
                turning += 1;
                let far = |a: Pose, b: Pose| (a.p - real.com).distance(b.p - shown.com);
                off.push(far(real.pelvis, shown.pelvis).max(far(real.upper, shown.upper)));
                off.push(far(real.boots[0], shown.boots[0]));
            }
        });
        names.extend(
            told.over
                .map(|(t, landed)| format!("{} {landed:?}", t.name())),
        );
    }
    println!(
        "{read} poses, {turning} in the air, joints off {:.0}/{:.0}/{:.0} mm: {names:?}",
        worst(&off, 0.5) * 1e3,
        worst(&off, 0.99) * 1e3,
        worst(&off, 1.) * 1e3
    );
    assert!(turning > 300 && names.iter().any(|n| n.contains("flip")));
    assert!(worst(&off, 0.99) < 0.1);
}

#[test]
fn a_trick_is_told_to_the_other_side() {
    let mut pair = Pair::new(TURNS, false, even());
    pair.run(1.);
    let trick = Trick {
        spins: 2,
        flips: -1,
        grab: Some(firn_sim::skier::Grab::Mute),
    };
    let landed = Landed::Clean;
    let side = &mut pair.sides[1];
    let events = &mut side.game.last_snapshot.events;
    events.push(SimEvent::Trick { trick, landed });
    side.net.speak(&side.game, pair.clock.get() + 1e-3);
    pair.run(0.5);
    assert_eq!(pair.line(0), "Your friend: backflip 360 mute, clean");
    pair.run(3.);
    assert_eq!(pair.line(0), "With a friend");
}

/// The player's run must not know about any of this.
#[test]
fn a_run_is_the_same_bit_for_bit_with_and_without_company() {
    let run = |company: bool, tracks: Tracks, plan: Plan, ahead: f64| {
        // Right on top of each other, one falling all the time.
        let mut pair = Pair::new(plan, true, uneven());
        let mut spawn = start(8.);
        spawn.z += ahead;
        pair.sides[0].robot = Robot::new(TURNS, 5);
        pair.sides[1].game.ride.restart(Some(spawn));
        pair.sides[0].game.settings.tracks = tracks;
        let (mut out, mut met) = (vec![], 0);
        for i in 0..900 {
            if company {
                pair.frame();
                met += usize::from(pair.sides[0].net.partner.at().is_some());
            } else {
                let a = &mut pair.sides[0];
                let input = a.robot.input(&a.game, 0.016);
                a.game
                    .step_frame(0.016, input, DVec2::ZERO, MenuActions::default());
            }
            let ride = &mut pair.sides[0].game.ride;
            out.push((ride.snapshot().clone(), ride.marks()));
            if i == 500 {
                ride.restart(None);
            }
        }
        (out, met)
    };
    let (alone, none) = run(false, Tracks::Seen, Plan::Random, 0.);
    let (with, met) = run(true, Tracks::Seen, Plan::Random, 0.);
    // Right behind them there are tracks to ski into, if they are felt.
    let felt = run(true, Tracks::Felt, Plan::Glide, 12.).0;
    assert!(alone.iter().zip(&felt).any(|(a, b)| a.0 != b.0));
    assert!(none == 0 && met > 700, "met in {met} frames");
    for (i, (a, b)) in alone.iter().zip(&with).enumerate() {
        assert_eq!(a.0, b.0, "frame {i}");
        assert!(a.1.len() == b.1.len(), "frame {i}");
        for (a, b) in a.1.iter().zip(&b.1) {
            assert_eq!(format!("{a:?}"), format!("{b:?}"));
        }
    }
}

/// A game that listens, and somebody who can send it anything.
struct Alone {
    clock: Rc<Cell<f64>>,
    game: GameSession,
    net: Net,
    other: pretend::Pretend,
    hung_up: Rc<Cell<u32>>,
}

impl Alone {
    fn new() -> Self {
        let clock = Rc::new(Cell::new(0.));
        let [link, other] = pretend::pair(&clock, &even());
        Self {
            hung_up: link.hung_up.clone(),
            net: Net::new(Box::new(link), "alone".into()),
            game: game(start(8.)),
            clock,
            other,
        }
    }

    fn frame(&mut self, events: impl IntoIterator<Item = Event>) -> String {
        events.into_iter().for_each(|e| self.other.happen(e));
        self.clock.set(self.clock.get() + 0.016);
        self.net.frame(&self.game, self.clock.get()).line
    }

    /// Somebody in the same place.
    fn hello(&self, skis: SkiPreset, seed: u64) -> Event {
        let greeting = Greeting {
            world: self.game.grounds().world,
            skis,
            look: Look::random(seed),
            ..wire::tests::greeting()
        };
        Event::Message(Message::Greeting(Box::new(greeting)).bytes())
    }

    fn pose(&self, stretch: u16, time: u32) -> Event {
        let moment = Moment {
            stretch,
            time,
            knocks: Knocks::default(),
            skier: self.game.last_snapshot.clone(),
        };
        Event::Message(Message::Skier(Box::new(moment)).bytes())
    }
}

#[test]
fn two_stretches_in_one_frame_do_no_harm() {
    let mut a = Alone::new();
    let events = [
        a.hello(SkiPreset::Carver, 1),
        a.pose(1, 0),
        a.pose(0, 0),
        a.pose(0, 50),
    ];
    a.frame(events);
    (0..20).for_each(|_| drop(a.frame([])));
    assert_eq!(a.hung_up.get(), 0);
}

#[test]
fn one_frame_looks_at_a_few_messages_only() {
    let mut a = Alone::new();
    a.frame([]);
    let many = (0..200).map(|i| a.pose(1, i)).collect::<Vec<_>>();
    a.frame(many);
    let left = std::iter::from_fn(|| a.net.link.next()).count();
    assert!((100..200).contains(&left), "{left} left");
}

/// New meshes are made for other clothes and for other skis.
#[test]
fn clothes_and_skis_change_seldom_whoever_comes_and_goes() {
    let mut a = Alone::new();
    a.frame([]);
    let (mut changes, mut last) = (0, None);
    for i in 0..625_u32 {
        let skis = SkiPreset::ALL[i as usize % 3];
        let mut events = vec![a.hello(skis, u64::from(i / 40)), a.pose(1, i * 16)];
        if i % 50 == 0 {
            events.splice(..0, [Event::Closed, Event::Opened]);
        }
        a.frame(events);
        let partner = &a.net.partner;
        let now = partner
            .shown(DVec3::ZERO, DVec3::ZERO)
            .map(|s| (s.skis, s.look));
        if now.is_some() && now != last {
            changes += 1;
            last = now;
        }
    }
    // Ten seconds.
    assert!((1..=3).contains(&changes), "{changes}");
}

/// The budget for clothes outlasts a guest, their clothes do not.
#[test]
fn a_new_guest_is_seen_in_their_own_clothes_or_not_at_all() {
    let mut a = Alone::new();
    let first = [a.hello(SkiPreset::Powder, 1), a.pose(1, 0)];
    a.frame(first);
    let (mut seen, mut hidden) = (0, 0);
    for i in 0..500_u32 {
        let mut events = vec![a.hello(SkiPreset::Carver, 2), a.pose(1, i * 16)];
        if i == 0 {
            events.splice(..0, [Event::Closed, Event::Opened]);
        }
        a.frame(events);
        match a.net.partner.shown(DVec3::ZERO, DVec3::ZERO) {
            Some(s) => {
                assert!(s.skis == SkiPreset::Carver && s.look == Look::random(2));
                seen += 1;
            }
            None => hidden += 1,
        }
    }
    assert!(seen > 100 && hidden > 250, "{seen} {hidden}");
}

#[test]
fn a_call_that_fails_ends_what_was_before() {
    let mut a = Alone::new();
    let hello = a.hello(SkiPreset::Carver, 1);
    a.frame([hello]);
    assert!(a.net.open && a.net.peer.is_some());
    let line = a.frame([Event::Failed("Nothing answers")]);
    assert_eq!(line, "Nothing answers");
    assert!(!a.net.open && a.net.peer.is_none());
    // Somebody new is not to blame for it.
    assert_eq!(a.frame([Event::Opened]), "alone");
}

#[test]
fn a_stranger_who_talks_nonsense_or_not_at_all_is_let_go() {
    let clock = Rc::new(Cell::new(0.));
    let [link, stranger] = pretend::pair(&clock, &even());
    let hung_up = link.hung_up.clone();
    let mut net = Net::new(Box::new(link), "alone".into());
    let mut game = game(start(8.));
    let mut rng = Pcg32::new(1, 2);
    let mut frame = |net: &mut Net, events: Vec<Event>| {
        events.into_iter().for_each(|e| stranger.happen(e));
        clock.set(clock.get() + 0.016);
        game.step_frame(
            0.016,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
        net.frame(&game, clock.get()).line
    };
    for i in 1..300 {
        let bytes = (0..rng.next_u32() % 700).map(|_| rng.next_u32() as u8);
        frame(
            &mut net,
            vec![Event::Opened, Event::Message(bytes.collect())],
        );
        assert_eq!(hung_up.get(), i);
    }
    // Another version is named, and told so.
    let mut bytes = Message::Greeting(Box::new(wire::tests::greeting())).bytes();
    bytes[5] += 1;
    let line = frame(&mut net, vec![Event::Opened, Event::Message(bytes)]);
    assert_eq!(line, "Your friend has another version of Firn");
    assert!(hung_up.get() == 299 && net.greeted.is_some());
    // And why nobody is there.
    let line = frame(&mut net, vec![Event::Failed("Nothing answers")]);
    assert_eq!(line, "Nothing answers");
    // Someone who greets well and then sends poses of nowhere and new clothes in
    // every message costs nothing.
    let grounds = net.grounds.as_ref().unwrap().2.clone();
    let hello = |seed| {
        Event::Message(
            Message::Greeting(Box::new(Greeting {
                world: grounds.world,
                look: crate::character::Look::random(seed),
                ..wire::tests::greeting()
            }))
            .bytes(),
        )
    };
    frame(&mut net, vec![Event::Opened, hello(0)]);
    let dressed = net.dressed;
    for seed in 1..40 {
        let mut s = Snapshot {
            com: DVec3::splat(f64::from(seed as u32) * 400.),
            ..Default::default()
        };
        let body = [&mut s.pelvis, &mut s.upper]
            .into_iter()
            .chain(&mut s.boots);
        body.chain(s.skis.iter_mut().map(|k| &mut k.pose))
            .for_each(|p| p.p = s.com);
        let moment = Moment {
            stretch: seed as u16 / 9,
            time: 4_000_000_000 - seed as u32 * 90_000_000,
            knocks: Knocks::default(),
            skier: s,
        };
        let pose = Event::Message(Message::Skier(Box::new(moment)).bytes());
        frame(&mut net, vec![hello(seed), pose]);
        assert_eq!(net.dressed, dressed);
        let (_, s) = net.partner.snapshot();
        assert!(s.com.is_finite() && s.velocity.is_finite());
    }
    assert_eq!(hung_up.get(), 299);
}

#[test]
fn a_deferred_cut_dies_with_its_connection() {
    let mut a = Alone::new();
    a.frame([a.hello(SkiPreset::AllMountain, 1)]);

    let p = a.game.ride.snapshot().com;
    let strips = crate::cuts::tests::line(p - DVec3::X * 0.4, p + DVec3::X * 0.4);
    a.game.ride.follow(strips.into_iter().map(|s| (s, true)));
    a.game.ride.advance(0.001, InputFrame::default());
    assert!(a.game.ride.pressed().is_empty());

    a.frame([Event::Closed]);
    a.net.follow(&mut a.game.ride, true);

    let mut away = start(8.);
    away.z += 20.;
    a.game.ride.restart(Some(away));
    a.game.ride.advance(0.001, InputFrame::default());

    assert!(a.game.ride.pressed().is_empty());
}

/// The other one skis on while this player is in the menu.
#[test]
fn a_pause_loses_no_tracks() {
    let mut pair = Pair::new(TURNS, false, even());
    pair.run(1.);
    let got = |pair: &Pair| {
        let sim = pair.sides[0].game.ride.sim().unwrap();
        crate::cuts::tests::cells(&sim.tiles).len()
    };
    pair.sides[0].game.screen = Screen::Pause;
    let before = got(&pair);
    pair.run(20.);
    assert_eq!(got(&pair), before);
    pair.sides[0].game.screen = Screen::Skiing;
    pair.run(0.5);
    let after = got(&pair);
    assert!(after > before + 5_000, "{before} {after}");
}

fn pose_at(x: f64, time: u32) -> Event {
    let mut spawn = start(8.);
    spawn.x = x;
    let skier = game(spawn).ride.snapshot().clone();

    let moment = Moment {
        stretch: 1,
        time,
        knocks: Knocks::default(),
        skier,
    };

    Event::Message(Message::Skier(Box::new(moment)).bytes())
}

fn one_cut(x: i32, z: i32) -> Event {
    let mut bytes = vec![1u8];
    bytes.extend((x * 1000).to_le_bytes());
    bytes.extend((z * 1000).to_le_bytes());
    bytes.extend(0u16.to_le_bytes());

    for _ in 0..7 {
        bytes.extend(100u16.to_le_bytes());
    }
    bytes.extend([0u8, 20, 50]);

    let cut = crate::cuts::Cut::take(&mut &bytes[..]).unwrap();
    let cuts = wire::Cuts {
        log: 7,
        gone: 0,
        first: 0,
        skis: SkiPreset::AllMountain,
        cuts: vec![cut],
    };

    Event::Message(Message::Cuts(cuts).bytes())
}

#[test]
fn rejected_pose_cannot_authorize_snow_changes() {
    let mut a = Alone::new();

    a.frame([a.hello(SkiPreset::AllMountain, 1), pose_at(20., 100)]);
    a.net.follow(&mut a.game.ride, true);

    let room = a.game.ride.room();

    a.frame([pose_at(200., 50), one_cut(200, 45)]);
    assert!(a.net.open && a.net.same_world());

    a.net.follow(&mut a.game.ride, true);
    assert_eq!(
        a.game.ride.room(),
        room,
        "an out-of-order pose authorized a cut"
    );
}

#[test]
fn matching_world_changes_require_a_new_pose() {
    let mut a = Alone::new();

    a.frame([a.hello(SkiPreset::AllMountain, 1), pose_at(100., 100)]);
    a.net.follow(&mut a.game.ride, true);

    let old = a.game.grounds().world;
    a.game.settings.weather_index = 2;
    a.game.drop_in_sync().unwrap();
    assert_ne!(a.game.grounds().world, old);

    let room = a.game.ride.room();

    // Both sides have changed worlds before the next frame.
    // There has been no pose in the new world.
    a.frame([a.hello(SkiPreset::AllMountain, 1), one_cut(100, 45)]);
    assert!(a.net.open && a.net.same_world());

    a.net.follow(&mut a.game.ride, true);
    assert_eq!(
        a.game.ride.room(),
        room,
        "the previous world's pose authorized a new-world cut"
    );

    a.game.ride.advance(0.001, InputFrame::default());
    assert!(a.game.ride.pressed().is_empty());
}

/// The other side was elsewhere for a moment, all in one frame of this side.
#[test]
fn going_away_and_back_at_once_needs_a_new_pose() {
    let mut a = Alone::new();
    a.frame([a.hello(SkiPreset::AllMountain, 1), pose_at(100., 100)]);
    a.net.follow(&mut a.game.ride, true);
    let room = a.game.ride.room();
    let elsewhere = {
        let mut other = Alone::new();
        other.game.settings.weather_index = 2;
        other.game.drop_in_sync().unwrap();
        other.hello(SkiPreset::AllMountain, 1)
    };
    let back = a.hello(SkiPreset::AllMountain, 1);
    a.frame([elsewhere, back, one_cut(100, 45)]);
    assert!(a.net.open && a.net.same_world());
    a.net.follow(&mut a.game.ride, true);
    assert_eq!(a.game.ride.room(), room);
}

/// A track is felt only if the player wanted that when it came and still does when its
/// turn comes, also if that changes in the pause.
#[test]
fn a_waiting_track_is_never_felt_against_the_setting() {
    let set = |pair: &mut Pair, felt| {
        let tracks = if felt { Tracks::Felt } else { Tracks::Seen };
        pair.sides[0].game.settings.tracks = tracks;
    };
    for (then, now) in [(true, true), (false, true), (true, false)] {
        let mut pair = Pair::new(TURNS, false, even());
        set(&mut pair, then);
        pair.run(1.);
        let cells = |pair: &Pair| {
            let sim = pair.sides[0].game.ride.sim().unwrap();
            crate::cuts::tests::cells(&sim.tiles).len()
        };
        pair.sides[0].game.screen = Screen::Pause;
        let before = cells(&pair);
        pair.run(20.);
        // Nothing new comes from here on.
        pair.sides[1].game.screen = Screen::Pause;
        pair.run(0.5);
        set(&mut pair, now);
        pair.sides[0].robot = Robot::new(Plan::Stop, 1);
        pair.sides[0].game.screen = Screen::Skiing;
        pair.run(0.5);
        let more = cells(&pair) - before;
        println!("felt {then}, then {now}: {more} cells more");
        assert_eq!(more > 5_000, then && now);
    }
}
