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
    settings::{TEST_HILL, UserSettings},
};
use firn_sim::{
    input::InputFrame,
    math::Pcg32,
    pilot::{Pilot, Plan},
    sim::{Setup, Spawn},
    snapshot::{SkierMode, Snapshot},
    test_hill::Lane,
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
    felt: bool,
}

struct Pair {
    clock: Rc<Cell<f64>>,
    sides: [Side; 2],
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
            game,
            net: Net::new(Box::new(link), "alone".into()),
            robot,
            felt: true,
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
            falls,
        }
    }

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
        b.game
            .step_frame(dt, input, DVec2::ZERO, MenuActions::default());
        self.clock.set(self.clock.get() + dt);
        for side in &mut self.sides {
            side.game.company = Some(side.net.frame(&side.game, self.clock.get()));
            if side.felt {
                side.net.follow(&mut side.game.ride);
            } else {
                side.net.draw_for_comparison(&mut side.game.ride);
            }
        }
    }
}

fn worst(v: &[f64], share: f64) -> f64 {
    let mut v = v.to_vec();
    v.sort_by(f64::total_cmp);
    v.get(((v.len().max(1) - 1) as f64 * share) as usize)
        .copied()
        .unwrap_or(0.)
}

fn even() -> Delay {
    Rc::new(|_| 0.004)
}

#[test]
fn friends_can_ride_from_bell_house_and_meet_again_at_the_bowl() {
    ride_together(|| None);
}

pub(super) fn ride_together(connect: impl FnOnce() -> Option<[Box<dyn Link>; 2]>) {
    use crate::game::{UiCommand, lobby::Action};
    let clock = Rc::new(Cell::new(0.));
    // Build both mountains before connecting, even with an empty cache.
    let games = [0, 1].map(|i| {
        let mut g = GameSession::new_sync(UserSettings::default(), true).unwrap();
        g.apply_command(UiCommand::OpenTogether);
        if i == 0 {
            g.apply_command(UiCommand::Together(Action::Host));
        } else {
            g.apply_command(UiCommand::Together(Action::Address));
            g.lobby.type_address("127.0.0.1");
            g.apply_command(UiCommand::Together(Action::Join));
        }
        g
    });
    let connections = connect();
    let real = connections.is_some();
    let links = connections.unwrap_or_else(|| {
        let [a, b] = pretend::pair(&clock, &uneven());
        [Box::new(a), Box::new(b)]
    });
    let mut links = links.into_iter();
    let sides = games.map(|mut game| {
        let mut entry = None;
        assert!(game.lobby.update(&mut entry, |way| {
            let expected = if links.len() == 2 {
                Way::Host
            } else {
                Way::Join("127.0.0.1".into())
            };
            assert_eq!(*way, expected);
            Ok(Net::new(links.next().unwrap(), "waiting".into()))
        }));
        let mut net = entry.unwrap();
        game.company = Some(net.frame(&game, clock.get()));
        game.apply_command(UiCommand::Together(Action::Meet));
        assert_eq!(game.screen, Screen::Skiing);
        assert_eq!(game.ride.place(), firn_world::HOME);
        Side {
            game,
            net,
            robot: Robot::new(Plan::Glide, 1),
            felt: true,
        }
    });
    let mut pair = Pair {
        clock,
        sides,
        falls: false,
    };
    let [one, two] = &pair.sides;
    let gap = one
        .game
        .last_snapshot
        .com
        .distance(two.game.last_snapshot.com);
    assert!((3.0..4.0).contains(&gap), "arrived {gap} m apart");
    let frames = |pair: &mut Pair, n| {
        for _ in 0..n {
            let start = std::time::Instant::now();
            pair.frame();
            if real {
                let step = std::time::Duration::from_millis(FRAME as u64);
                std::thread::sleep(step.saturating_sub(start.elapsed()));
            }
        }
    };
    let together = |pair: &Pair| {
        for (i, side) in pair.sides.iter().enumerate() {
            let seen = side
                .game
                .company
                .as_ref()
                .unwrap()
                .at
                .expect("other skier on the map");
            let there = pair.sides[1 - i].game.last_snapshot.com;
            assert!(
                seen.distance(there) < 6.,
                "side {i} sees {seen} instead of {there}"
            );
        }
    };
    frames(&mut pair, 56);
    together(&pair);
    let place = pair.sides[0].game.grounds();
    for side in &mut pair.sides {
        let g = &mut side.game;
        g.apply_command(UiCommand::EnterMountainMap);
        g.apply_command(UiCommand::MapRun(1));
        assert_eq!(g.nearby_lift().map(|l| l.drop), Some(1));
        g.apply_command(UiCommand::Gondola);
    }
    frames(&mut pair, 170);
    for side in &pair.sides {
        assert_eq!(side.game.settings.drop_index, 1);
        assert_eq!(side.game.grounds(), place);
        assert_eq!(side.game.screen, Screen::Skiing);
        assert!(side.game.last_snapshot.com.y > 2600.);
    }
    together(&pair);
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

/// Lose one packet in four, then all packets for three seconds.
/// After that the link has the usual jitter but delivers every packet.
fn bad() -> Delay {
    let rng = RefCell::new(Pcg32::new(3, 4));
    Rc::new(move |now| {
        let late = rng.borrow_mut().range(0.005, 0.065);
        let lost = now < 8. && (rng.borrow_mut().range(0., 1.) < 0.25 || now >= 5.);
        if lost { f64::INFINITY } else { late }
    })
}

#[test]
fn both_have_the_same_snow_after_a_run_over_a_bad_network() {
    let mut pair = Pair::new(TURNS, false, bad());
    for (i, side) in pair.sides.iter_mut().enumerate() {
        side.robot = Robot::new(TURNS, 40 + i as u64);
        let x = Lane::Powder.centre() + i as f64 * 3.;
        side.game.ride.restart(Some(Spawn { x, ..start(8.) }));
    }
    // Compare the remote run at its own timestamp once the link recovers.
    let mut errors = [Vec::new(), Vec::new()];
    let mut history = [Vec::new(), Vec::new()];
    for frame in 0..23_000 / FRAME {
        if frame == 15_000 / FRAME {
            for side in &mut pair.sides {
                side.robot = Robot::new(Plan::Stop, 1);
            }
        }
        pair.frame();
        if frame == 7_000 / FRAME {
            assert!(
                pair.sides
                    .iter()
                    .all(|s| s.net.friend.partner.at().is_none())
            );
        }
        if frame < 8_000 / FRAME {
            continue;
        }
        for (i, side) in pair.sides.iter().enumerate() {
            let tick = side
                .game
                .ride
                .snapshot()
                .tick
                .saturating_sub(side.net.voice.from);
            history[i].push((tick as f64, side.game.ride.snapshot().com));
        }
        for (i, side) in pair.sides.iter().enumerate() {
            let (seen, shown) = side.net.friend.partner.snapshot();
            if seen < 1. {
                continue;
            }
            let t = shown.time * 1000.;
            let other = &history[1 - i];
            let end = other.partition_point(|&(at, _)| at <= t);
            if end > 0 && end < other.len() {
                let (from, a) = other[end - 1];
                let (to, b) = other[end];
                errors[i].push(shown.com.distance(a.lerp(b, (t - from) / (to - from))));
            }
        }
    }
    for (i, off) in errors.iter().enumerate() {
        assert!(off.len() > 600, "side {i} saw only {} frames", off.len());
        assert!(
            worst(off, 0.99) < 0.05,
            "side {i} off by {} m",
            worst(off, 0.99)
        );
    }
    for (i, side) in pair.sides.iter().enumerate() {
        let (got, made) = side
            .net
            .friend
            .tracks
            .progress(&pair.sides[1 - i].net.friend.tracks);
        println!("side {i} has {got} of {made} cuts");
        assert!(made > 200 && got + 5 >= made, "{got} of {made}");
        let refused = side.net.friend.tracks.refused;
        println!("side {i} refused {refused}");
        assert!(refused * 50 < made, "{refused} real ones refused");
    }
    let off = unlike(
        pair.sides
            .each_ref()
            .map(|s| &s.game.ride.sim().unwrap().tiles),
        0.003,
    );
    let mm = |share| worst(&off, share) * 1e3;
    println!(
        "{} cells, off by more than the cells around explain \
             {:.1}/{:.1}/{:.1} mm (median/90 %/99 %)",
        off.len(),
        mm(0.5),
        mm(0.9),
        mm(0.99)
    );
    assert!(off.len() > 5_000);
    assert!(mm(0.5) < SAME[0] && mm(0.9) < SAME[1]);
    assert!(mm(0.99) < 100., "real tracks were left out");
}
/// How far the snow of both may be apart, half and 90 % of the cells, mm.
const SAME: [f64; 2] = [3., 30.];

/// Only the snow changes the run. The network and drawing alone cannot influence it.
#[test]
fn another_skiers_tracks_are_what_changes_a_run() {
    let run = |company: bool, felt: bool, plan: Plan, ahead: f64| {
        // Right on top of each other, one falling all the time.
        let mut pair = Pair::new(plan, true, uneven());
        let mut spawn = start(8.);
        spawn.z += ahead;
        pair.sides[0].robot = Robot::new(TURNS, 5);
        pair.sides[1].game.ride.restart(Some(spawn));
        pair.sides[0].felt = felt;
        let (mut out, mut met) = (vec![], 0);
        for i in 0..900 {
            if company {
                pair.frame();
                met += usize::from(pair.sides[0].net.friend.partner.at().is_some());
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
    let (alone, none) = run(false, false, Plan::Random, 0.);
    let (with, met) = run(true, false, Plan::Random, 0.);
    // Right behind them there are tracks to ski into, if they are felt.
    let felt = run(true, true, Plan::Glide, 12.).0;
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
}

impl Alone {
    fn new() -> Self {
        Self::with_link(|link| Net::new(link, "alone".into()))
    }

    fn with_link(connect: impl FnOnce(Box<dyn Link>) -> Net) -> Self {
        let clock = Rc::new(Cell::new(0.));
        let [link, other] = pretend::pair(&clock, &even());
        Self {
            net: connect(Box::new(link)),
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
    let dressed = net.friend.dressed;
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
        assert_eq!(net.friend.dressed, dressed);
        let (_, s) = net.friend.partner.snapshot();
        assert!(s.com.is_finite() && s.velocity.is_finite());
    }
    assert_eq!(hung_up.get(), 299);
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
    a.net.follow(&mut a.game.ride);

    let room = a.game.ride.room();

    a.frame([pose_at(200., 50), one_cut(200, 45)]);
    assert!(a.net.open && a.net.same_world());

    a.net.follow(&mut a.game.ride);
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
    a.net.follow(&mut a.game.ride);

    let old = a.game.grounds().world;
    a.game.settings.weather_index = 2;
    a.game.drop_in_sync().unwrap();
    assert_ne!(a.game.grounds().world, old);

    let room = a.game.ride.room();

    // Both sides have changed worlds before the next frame.
    // There has been no pose in the new world.
    a.frame([a.hello(SkiPreset::AllMountain, 1), one_cut(100, 45)]);
    assert!(a.net.open && a.net.same_world());

    a.net.follow(&mut a.game.ride);
    assert_eq!(
        a.game.ride.room(),
        room,
        "the previous world's pose authorized a new-world cut"
    );

    a.game.ride.advance(0.001, InputFrame::default());
    assert!(a.game.ride.pressed().is_empty());
}

#[cfg(feature = "grpc")]
#[test]
fn changing_guests_in_one_frame_resets_the_visitor_and_not_the_host() {
    let mut a = Alone::with_link(Net::hosting);
    let start = a.game.ride.start();
    let hello = a.hello(SkiPreset::AllMountain, 1);
    a.frame([hello, pose_at(20., 100), one_cut(20, 45)]);
    assert!(a.net.friend.peer.is_some());
    assert!(a.net.friend.own_clothes);
    let old_look = a.net.friend.dressed.unwrap().2;
    a.net.friend.tracks.refused = 3;
    let next = a.hello(SkiPreset::AllMountain, 2);
    a.frame([Event::Closed, Event::Opened, next]);
    assert_eq!(a.game.ride.start(), start);
    assert_ne!(a.net.friend.dressed.unwrap().2, old_look);
    assert_eq!(a.net.friend.tracks.refused, 0);
    assert!(a.net.friend.partner.at().is_none());
    assert!(a.net.friend.peer.as_ref().unwrap().away);
    assert!(!a.net.group_departed());
    assert_eq!(a.frame([Event::Closed]), "Waiting for a friend");
    assert!(!a.net.group_departed());
    assert!(!a.net.voice.on && a.net.friend.peer.is_none());
    a.frame([Event::Opened, a.hello(SkiPreset::AllMountain, 3)]);
    assert!(a.net.friend.peer.is_some());
    assert_eq!(a.frame([Event::Failed("Expired")]), "Expired");
    assert!(a.net.group_departed());
}
