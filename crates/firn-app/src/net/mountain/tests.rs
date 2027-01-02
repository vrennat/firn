use super::*;
use crate::{
    controls::MenuActions,
    game::{UiCommand, lobby::Action},
    settings::{MemoryStorage, UserSettings},
};
use firn_sim::{input::InputFrame, snapshot::SkierMode};
use glam::DVec2;
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    rc::Rc,
};

#[derive(Clone)]
struct Wire {
    seat: Rc<Cell<u8>>,
    queue: Rc<RefCell<VecDeque<Event>>>,
    outgoing: Rc<RefCell<Vec<Vec<u8>>>>,
}

impl Wire {
    fn at(seat: u8) -> Self {
        Self {
            seat: Rc::new(Cell::new(seat)),
            queue: Default::default(),
            outgoing: Default::default(),
        }
    }

    fn receive(&self, seat: u8, data: &[u8]) {
        let mut packet = vec![seat];
        packet.extend(data);
        self.queue.borrow_mut().push_back(Event::Message(packet));
    }
}

impl Link for Wire {
    fn next(&mut self) -> Option<Event> {
        self.queue.borrow_mut().pop_front()
    }
    fn send(&mut self, bytes: Vec<u8>) {
        assert!(bytes.len() < wire::LONGEST);
        assert!(!matches!(Message::read(&bytes).unwrap(), Message::Have(_)));
        self.outgoing.borrow_mut().push(bytes);
    }
    fn seat(&self) -> Option<u8> {
        Some(self.seat.get())
    }
    fn sent(&self) -> u64 {
        0
    }
    fn hang_up(&mut self) {
        panic!("another skier must not hang up the shared world")
    }
}

#[test]
fn go_online_waits_for_a_seat_and_preserves_offline_choices() {
    let mut game = GameSession::new_sync(UserSettings::default(), true).unwrap();
    game.settings.run.drop_index = 3;
    game.settings.run.weather_index = 4;
    let mut net = None;
    assert!(!game.lobby.update(&mut net, |_| unreachable!()));
    game.apply_command(UiCommand::RideOnline);
    let wire = Wire::at(3);
    assert!(game.lobby.update(&mut net, |way| {
        assert_eq!(*way, Way::Mountain);
        Ok(Net::shared(Box::new(wire.clone())))
    }));
    let link = net.as_mut().unwrap();
    game.company = Some(link.frame(&game, 0.));
    game.shared_arrival(link);
    assert_eq!(game.screen, Screen::Together);
    assert_eq!(
        (
            game.settings.run.weather_index,
            game.settings.run.drop_index
        ),
        (4, 3)
    );
    assert!(wire.outgoing.borrow().is_empty());
    wire.queue.borrow_mut().push_back(Event::Opened);
    game.company = Some(link.frame(&game, 0.1));
    game.shared_arrival(link);
    assert_eq!(
        (
            game.settings.run.weather_index,
            game.settings.run.drop_index
        ),
        (0, 0)
    );
    assert_eq!(game.lobby.seat, Some(3));
    assert_eq!(game.screen, Screen::Skiing);
    game.step_frame(
        0.05,
        InputFrame::default(),
        DVec2::ZERO,
        MenuActions::default(),
    );
    link.frame(&game, 0.2);
    let before = game.ride.snapshot().clone();
    let start = game.ride.start().0;
    let hello = wire.outgoing.borrow()[0].clone();
    wire.receive(8, &hello);
    link.frame(&game, 0.21);
    assert_eq!(link.nearby().count(), 1);
    assert_ne!(link.mountain.as_ref().unwrap().snow.cuts.log, 0);
    wire.outgoing.borrow_mut().clear();
    wire.queue.borrow_mut().push_back(Event::Rejoining);
    game.company = Some(link.frame(&game, 0.22));
    assert_eq!(game.company.as_ref().unwrap().line, "Rejoining Alderhorn…");
    game.shared_arrival(link);
    assert!(link.failure().is_none() && link.seat().is_none());
    assert_eq!(link.nearby().count(), 0);
    assert!(wire.outgoing.borrow().is_empty());
    assert_eq!(link.mountain.as_ref().unwrap().snow.cuts.log, 0);
    wire.seat.set(8);
    wire.queue.borrow_mut().push_back(Event::Opened);
    game.company = Some(link.frame(&game, 0.23));
    assert_eq!(
        game.company.as_ref().unwrap().line,
        "Online  ·  Only you here"
    );
    game.shared_arrival(link);
    assert_eq!(game.lobby.seat, Some(8));
    assert_eq!(game.screen, Screen::Skiing);
    assert_eq!(game.ride.snapshot(), &before);
    assert_eq!(game.ride.start().0, start);
    assert_eq!(wire.outgoing.borrow()[0], hello);
    assert!(
        matches!(Message::read(&wire.outgoing.borrow()[1]), Ok(Message::Skier(m)) if m.time == 230)
    );
    wire.receive(3, &hello);
    assert_eq!(
        link.frame(&game, 0.24).line,
        "Online  ·  2 skiers on Alderhorn"
    );
    game.apply_command(UiCommand::SelectWeather(2));
    assert_eq!(game.settings.run.weather_index, 0);
    let store = MemoryStorage::default();
    game.settings_dirty = true;
    game.flush_settings(&store);
    let offline = UserSettings::load(&store);
    assert_eq!((offline.run.weather_index, offline.run.drop_index), (4, 3));
    game.screen = Screen::Together;
    game.apply_command(UiCommand::Together(Action::Disconnect));
    assert!(game.company.is_none() && game.lobby.public_skiers.is_none());
    assert!(game.lobby.update(&mut net, |_| unreachable!()));
    assert!(net.is_none() && !game.lobby.shared && game.lobby.seat.is_none());
    assert_eq!(
        (
            game.settings.run.weather_index,
            game.settings.run.drop_index
        ),
        (4, 3)
    );
}

#[test]
fn all_bell_house_starts_are_distinct_and_skiable() {
    let mut game = GameSession::new_sync(UserSettings::default(), true).unwrap();
    game.lobby.shared = true;
    game.settings.run.weather_index = 0;
    game.settings.run.drop_index = 0;
    let mut starts = Vec::new();
    for seat in 1..=CAPACITY as u8 {
        game.lobby.seat = Some(seat);
        game.drop_in_sync().unwrap();
        let spawn = game.ride.snapshot().com;
        assert!(
            starts.iter().all(|p| spawn.distance(*p) > 3.),
            "seat {seat}"
        );
        starts.push(spawn);
        for _ in 0..120 {
            game.step_frame(
                1. / 60.,
                InputFrame::default(),
                DVec2::ZERO,
                MenuActions::default(),
            );
            assert_ne!(game.ride.snapshot().mode, SkierMode::Crashed, "seat {seat}");
        }
    }
}

#[test]
fn shared_visitors_have_separate_poses_tracks_and_departures() {
    // The receiver joins two existing skiers on Alderhorn. Include a
    // duplicate self, invalid seat, incompatible snow and a late join.
    let mut game = GameSession::new_sync(UserSettings::default(), true).unwrap();
    game.lobby.shared = true;
    game.lobby.seat = Some(3);
    game.settings.run.weather_index = 0;
    game.settings.run.drop_index = 0;
    game.drop_in_sync().unwrap();
    let wire = Wire::at(3);
    let mut net = Net::shared(Box::new(wire.clone()));
    wire.queue.borrow_mut().push_back(Event::Opened);
    net.frame(&game, 0.);
    let hello = wire.outgoing.borrow()[0].clone();
    let mut other = hello.clone();
    other[7] ^= 1;
    for id in [0, 1, 2, 3, 17] {
        wire.receive(id, &hello);
    }
    wire.receive(4, &other);
    wire.receive(5, &[255]);
    let mut visitor = GameSession::new_sync(UserSettings::default(), true).unwrap();
    visitor.lobby.shared = true;
    visitor.lobby.seat = Some(1);
    visitor.settings.run.weather_index = 0;
    visitor.settings.run.drop_index = 0;
    visitor.drop_in_sync().unwrap();
    let from = Wire::at(1);
    let mut sender = Net::shared(Box::new(from.clone()));
    from.queue.borrow_mut().push_back(Event::Opened);
    let mut second = GameSession::new_sync(UserSettings::default(), true).unwrap();
    second.lobby.shared = true;
    second.lobby.seat = Some(2);
    second.settings.run.weather_index = 0;
    second.settings.run.drop_index = 0;
    second.drop_in_sync().unwrap();
    let from2 = Wire::at(2);
    let mut sender2 = Net::shared(Box::new(from2.clone()));
    from2.queue.borrow_mut().push_back(Event::Opened);
    let mut pressed = 0;
    for i in 1..=270 {
        let dt = 1. / 60.;
        let time = f64::from(i) * dt;
        visitor.step_frame(
            dt,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
        game.step_frame(
            dt,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
        second.step_frame(
            dt,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
        sender.frame(&visitor, time);
        sender2.frame(&second, time);
        for data in from.outgoing.borrow_mut().drain(..) {
            if i <= 190 {
                wire.receive(1, &data);
            }
        }
        for data in from2.outgoing.borrow_mut().drain(..) {
            wire.receive(2, &data);
        }
        if i == 191 {
            wire.receive(1, &[]);
        }
        let status = net.frame(&game, time);
        net.follow(&mut game.ride);
        pressed += game.ride.pressed().len();
        if i == 150 {
            assert_eq!(net.mountain_positions().count(), 2);
            assert!(status.line.contains("3 skiers"), "{status:?}");
            assert_eq!(net.nearby().count(), 2);
            let positions: Vec<_> = net.mountain_positions().collect();
            let first = visitor.ride.snapshot().com;
            let next = second.ride.snapshot().com;
            assert!(first.distance(next) > 1.);
            assert!(positions[0].distance(first) < positions[0].distance(next));
            assert!(positions[1].distance(next) < positions[1].distance(first));
            assert_eq!(net.shown(&game).len(), 2);
        }
        if i >= 191 {
            assert!(status.at.is_some());
            assert!(status.line.contains("2 skiers"));
        }
    }
    assert!(pressed > 10, "{pressed} remote strips pressed");
    wire.receive(1, &[3]);
    net.frame(&game, 5.);
    assert_eq!(net.nearby().count(), 1);
    wire.receive(1, &hello);
    net.frame(&game, 5.1);
    assert_eq!(net.nearby().count(), 2);
    assert_eq!(net.mountain_positions().count(), 1);
    assert!(net.open);
    wire.queue
        .borrow_mut()
        .push_back(Event::Failed("Connection ended"));
    let lost = net.frame(&game, 5.2);
    assert!(lost.at.is_none() && !net.open && net.seat().is_none());
    assert_eq!(game.screen, Screen::Skiing);
}

#[test]
fn a_full_mountain_shows_all_fifteen_skiers_and_keeps_surviving_outfits() {
    const FRAMES: usize = 135;
    let mut frames: Vec<Vec<(u8, Vec<u8>)>> = (0..FRAMES).map(|_| Vec::new()).collect();
    // Reuse one simulator to record each lane, then feed them to the last
    // skier together. The actual pose validator sees distinct anatomies,
    // motion and snow contact at every gate.
    let mut game = GameSession::new_sync(UserSettings::default(), true).unwrap();
    game.lobby.shared = true;
    game.settings.run.drop_index = 0;
    game.settings.run.weather_index = 0;
    let dt = 1. / 60.;
    for seat in 1..CAPACITY as u8 {
        game.lobby.seat = Some(seat);
        game.settings.look = Look::random(u64::from(seat));
        game.drop_in_sync().unwrap();
        let wire = Wire::at(seat);
        wire.queue.borrow_mut().push_back(Event::Opened);
        let mut send = Net::shared(Box::new(wire.clone()));
        for (i, frame) in frames.iter_mut().enumerate() {
            game.step_frame(
                dt,
                InputFrame::default(),
                DVec2::ZERO,
                MenuActions::default(),
            );
            send.frame(&game, i as f64 * dt);
            frame.extend(
                wire.outgoing
                    .borrow_mut()
                    .drain(..)
                    .map(|bytes| (seat, bytes)),
            );
        }
    }
    game.lobby.seat = Some(16);
    game.drop_in_sync().unwrap();
    let wire = Wire::at(16);
    wire.queue.borrow_mut().push_back(Event::Opened);
    let mut receive = Net::shared(Box::new(wire.clone()));
    let mut pressed = 0;
    for (i, frame) in frames.into_iter().enumerate() {
        game.step_frame(
            dt,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
        for (seat, data) in frame {
            wire.receive(seat, &data);
        }
        let summary = receive.frame(&game, i as f64 * dt);
        receive.follow(&mut game.ride);
        pressed += game.ride.pressed().len();
        game.shared_arrival(&receive);
        if i > 60 {
            assert_eq!(game.lobby.locations.len(), 15, "frame {i} {summary:?}");
            assert!(summary.line.contains("16 skiers"));
            let here = game.last_snapshot.com;
            let closest = game.lobby.locations.iter().min_by(|a, b| {
                a.distance_squared(here)
                    .total_cmp(&b.distance_squared(here))
            });
            assert_eq!(summary.at.as_ref(), closest);
            assert!(wire.queue.borrow().is_empty());
        }
    }
    assert!(pressed > 15, "{pressed}");
    let shown = receive.shown(&game);
    assert_eq!(shown.len(), 15);
    assert!(shown.iter().any(|s| s.fade > 0.));
    for seat in (1..16).step_by(2) {
        wire.receive(seat, &[]);
    }
    let summary = receive.frame(&game, FRAMES as f64 * dt);
    receive.follow(&mut game.ride);
    game.shared_arrival(&receive);
    assert!(summary.line.contains("8 skiers"));
    assert_eq!(receive.nearby().count(), 7);
    let survivors = &receive.mountain.as_ref().unwrap().visitors;
    for seat in (2..=14).step_by(2) {
        assert_eq!(survivors[seat - 1].number, seat as u8);
        assert_eq!(
            survivors[seat - 1]
                .skier
                .peer
                .as_ref()
                .unwrap()
                .greeting
                .look,
            Look::random(seat as u64)
        );
    }
}

fn gate() -> (GameSession, Wire, Net) {
    let mut game = GameSession::new_sync(UserSettings::default(), true).unwrap();
    game.lobby.shared = true;
    game.lobby.seat = Some(3);
    game.settings.run.weather_index = 0;
    game.settings.run.drop_index = 0;
    game.drop_in_sync().unwrap();
    let wire = Wire::at(3);
    wire.queue.borrow_mut().push_back(Event::Opened);
    let mut link = Net::shared(Box::new(wire.clone()));
    link.frame(&game, 0.);
    (game, wire, link)
}

#[test]
fn online_total_counts_seats_once_until_the_connection_ends() {
    let (mut game, wire, mut net) = gate();
    let hello = wire.outgoing.borrow()[0].clone();
    let mut check = |time, expected, total| {
        game.company = Some(net.frame(&game, time));
        game.shared_arrival(&net);
        assert_eq!(game.company.as_ref().unwrap().line, expected);
        assert_eq!(game.lobby.public_skiers, total);
    };
    check(0.1, "Online  ·  Only you here", Some(1));
    for seat in [1, 1, 3, 7] {
        wire.receive(seat, &hello);
    }
    check(0.2, "Online  ·  3 skiers on Alderhorn", Some(3));
    wire.receive(1, &Message::Away.bytes());
    check(0.3, "Online  ·  3 skiers on Alderhorn", Some(3));
    wire.receive(7, &[]);
    check(0.4, "Online  ·  2 skiers on Alderhorn", Some(2));
    wire.receive(1, &[]);
    check(0.5, "Online  ·  Only you here", Some(1));
    wire.receive(7, &hello);
    wire.queue.borrow_mut().push_back(Event::Closed);
    check(0.6, "Left the mountain", None);
}

#[test]
fn a_shared_mountain_contact_needs_an_active_visitor() {
    for (seat, leave, active, expected) in [
        (1, false, true, 1),
        (3, false, true, 0),
        (1, true, true, 0),
        (1, false, false, 0),
    ] {
        let (mut game, wire, mut net) = gate();
        wire.receive(seat, &wire.outgoing.borrow()[0]);
        let mut impacts = 0;
        for frame in 1..=100 {
            game.step_frame(
                0.01,
                InputFrame::default(),
                DVec2::ZERO,
                MenuActions::default(),
            );
            let now = f64::from(frame) * 0.01;
            if frame % 5 == 0 {
                // Cross the player's line at 0.85 s from the side.
                let mut skier = game.ride.snapshot().clone();
                let by = DVec3::X * (0.85 - now) * 14.;
                skier.velocity -= DVec3::X * 14.;
                skier.com += by;
                skier.pelvis.p += by;
                skier.upper.p += by;
                for i in 0..2 {
                    skier.boots[i].p += by;
                    skier.skis[i].pose.p += by;
                }
                let msg = Message::Skier(Box::new(Moment {
                    stretch: 1,
                    time: frame as u32 * 10,
                    knocks: Default::default(),
                    skier,
                }));
                wire.receive(seat, &msg.bytes());
            }
            if leave && frame == 79 {
                wire.receive(seat, &[]);
            }
            net.play_frame(&mut game, now, active, |_| Default::default());
            impacts += game
                .ride
                .pressed()
                .iter()
                .filter(|(_, c)| matches!(c, crate::ride::Change::Bump(_)))
                .count();
        }
        assert_eq!(
            impacts, expected,
            "seat {seat}, departure {leave}, active {active}"
        );
        assert_eq!(
            game.ride.snapshot().mode == SkierMode::Crashed,
            expected != 0
        );
    }
}

#[test]
fn rejoining_keeps_the_photo_paused_and_failure_leaves_the_run_intact() {
    let (mut game, wire, mut net) = gate();
    game.apply_command(UiCommand::Pause);
    game.apply_command(UiCommand::Photo(crate::game::photo::Command::Open));
    let before = game.ride.snapshot().clone();
    let room = game.ride.room();
    let strip = crate::cuts::tests::line(DVec3::ZERO, DVec3::X)[0];
    game.ride.follow_seat(1, [(strip, true)]);
    assert_eq!(game.ride.room(), room - 1);
    wire.outgoing.borrow_mut().clear();
    wire.queue
        .borrow_mut()
        .extend([Event::Rejoining, Event::Opened]);
    game.company = Some(net.frame(&game, 0.1));
    game.shared_arrival(&net);
    assert_eq!(game.ride.room(), room);
    assert!(wire.outgoing.borrow().is_empty());
    game.company = Some(net.frame(&game, 0.15));
    game.shared_arrival(&net);
    assert!(net.open && game.photo.is_some() && game.holds_skiers());
    let sent = wire.outgoing.borrow();
    assert_eq!(sent.len(), 2);
    assert!(matches!(Message::read(&sent[0]), Ok(Message::Greeting(_))));
    assert_eq!(sent[1], Message::Away.bytes());
    drop(sent);
    wire.queue.borrow_mut().push_back(Event::Failed("Offline"));
    game.company = Some(net.frame(&game, 0.2));
    game.shared_arrival(&net);
    assert_eq!(net.failure(), Some("Offline"));
    assert!(game.photo.is_some() && game.lobby.shared && game.company.is_some());
    assert_eq!(game.screen, Screen::Pause);
    assert_eq!(game.ride.snapshot(), &before);
}

#[test]
fn an_interrupted_join_waits_for_the_note_and_starts_paused_after_focus_loss() {
    for before_open in [true, false] {
        let mut game = GameSession::new_sync(UserSettings::default(), true).unwrap();
        game.settings.run.weather_index = 0;
        game.apply_command(UiCommand::OpenTogether);
        game.apply_command(UiCommand::Together(Action::Mountain));
        if before_open {
            game.focus_lost();
        }
        let wire = Wire::at(4);
        let mut net = None;
        game.lobby
            .update(&mut net, |_| Ok(Net::shared(Box::new(wire.clone()))));
        let link = net.as_mut().unwrap();
        if !before_open {
            game.focus_lost();
        }
        wire.queue.borrow_mut().push_back(Event::Opened);
        game.note_open = true;
        game.company = Some(link.frame(&game, 0.1));
        game.shared_arrival(link);
        assert_eq!(game.screen, Screen::Together);
        game.note_open = false;
        game.company = Some(link.frame(&game, 0.2));
        game.shared_arrival(link);
        assert_eq!(game.lobby.seat, Some(4));
        assert_eq!(game.screen, Screen::Pause);
        link.frame(&game, 0.3);
        assert!(!wire.outgoing.borrow().iter().any(|bytes| matches!(
            Message::read(bytes),
            Ok(Message::Skier(_) | Message::Cuts(_))
        )));
        game.apply_command(UiCommand::Resume);
        assert_eq!(game.screen, Screen::Skiing);
        link.frame(&game, 0.4);
        assert!(
            wire.outgoing
                .borrow()
                .iter()
                .any(|bytes| matches!(Message::read(bytes), Ok(Message::Skier(_))))
        );
    }
}

#[test]
fn public_tracks_wait_through_private_playback_and_its_final_pose() {
    let (mut game, wire, mut link) = gate();
    let (mut other, sender, mut visitor) = gate();
    let step = |g: &mut GameSession| {
        g.step_frame(
            1. / 60.,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
    };
    game.start_recording().unwrap();
    let mut frames = Vec::new();
    for _ in 0..120 {
        step(&mut game);
        frames.push(game.ride.snapshot().clone());
    }
    let tape = game.ride.stop_recording().unwrap();
    game.start_playback(tape).unwrap();
    let mut live = 0;
    for i in 0..300 {
        let now = (i + 1) as f64 / 60.;
        if i == 150 {
            assert!(!game.ride.is_playing_back() && game.ride.began_with_playback());
            game.apply_command(UiCommand::Pause);
            game.apply_command(UiCommand::GoOverview);
            game.apply_command(UiCommand::DropIn);
        }
        step(&mut other);
        step(&mut game);
        visitor.frame(&other, now);
        for data in sender.outgoing.borrow_mut().drain(..) {
            wire.receive(2, &data);
        }
        link.frame(&game, now);
        link.follow(&mut game.ride);
        if let Some(expected) = frames.get(i) {
            assert_eq!(game.ride.snapshot(), expected);
        }
        if i < 150 {
            assert!(
                game.ride.pressed().is_empty(),
                "live track in a private run at {i}"
            );
        } else {
            live += game.ride.pressed().len();
        }
    }
    assert!(
        live > 10,
        "expected live tracks after a new drop, got {live}"
    );
}

#[test]
fn tape_controls_cannot_interrupt_a_public_join() {
    let mut game = GameSession::new_sync(UserSettings::default(), true).unwrap();
    game.settings.run.weather_index = 0;
    game.drop_in_sync().unwrap();
    game.start_recording().unwrap();
    game.step_frame(
        0.05,
        InputFrame::default(),
        DVec2::ZERO,
        MenuActions::default(),
    );
    let tape = game.ride.stop_recording().unwrap();
    game.screen = Screen::Title;
    game.apply_command(UiCommand::OpenTogether);
    game.apply_command(UiCommand::Together(Action::Mountain));
    let try_tapes = |game: &mut GameSession| {
        assert!(game.start_recording().is_err());
        assert!(game.start_playback(tape.clone()).is_err());
        assert!(!game.ride.is_playing_back() && !game.ride.is_recording());
        assert_eq!(game.screen, Screen::Together);
    };
    try_tapes(&mut game);
    let wire = Wire::at(6);
    let mut net = None;
    assert!(
        game.lobby
            .update(&mut net, |_| Ok(Net::shared(Box::new(wire.clone()))))
    );
    let link = net.as_mut().unwrap();
    game.company = Some(link.frame(&game, 0.));
    game.shared_arrival(link);
    try_tapes(&mut game);
    wire.queue.borrow_mut().push_back(Event::Opened);
    game.company = Some(link.frame(&game, 0.1));
    game.shared_arrival(link);
    assert_eq!(game.lobby.seat, Some(6));
    assert_eq!(game.screen, Screen::Skiing);
    game.start_playback(tape).unwrap();
}

#[test]
fn private_tape_uses_its_own_snow_without_changing_the_next_public_run() {
    let (mut game, _wire, mut net) = gate();
    let live = game.grounds().world;
    game.start_recording().unwrap();
    game.step_frame(
        0.05,
        InputFrame::default(),
        DVec2::ZERO,
        MenuActions::default(),
    );
    let mut tape = game.ride.stop_recording().unwrap();
    // A solo F1 edit changes the simulation independently of the last bake.
    tape.snow.stiffness[0].1 *= 1.1;
    let edited = tape.snow.clone();
    let live_edge = game.skier_tune.most_edge;
    tape.skier.most_edge = live_edge * 0.9;
    game.start_playback(tape).unwrap();
    assert_eq!(
        game.ride.sim().unwrap().skier.tune.most_edge,
        live_edge * 0.9
    );
    assert_eq!(game.ride.sim().unwrap().snow, edited);
    assert_eq!(game.snow_tune, Default::default());
    game.end_input_session();
    game.apply_command(UiCommand::Pause);
    game.apply_command(UiCommand::GoOverview);
    game.apply_command(UiCommand::DropIn);
    assert_eq!(game.screen, Screen::Skiing);
    assert_eq!(game.ride.sim().unwrap().snow, Default::default());
    assert_eq!(game.grounds().world, live);
    assert_eq!(game.ride.sim().unwrap().skier.tune.most_edge, live_edge);
    net.frame(&game, 0.6);
    assert!(net.failure().is_none());
}

#[test]
fn public_tape_end_and_stop_stay_private_until_a_live_restart() {
    for natural in [true, false] {
        let (mut game, wire, mut net) = gate();
        let step = |g: &mut GameSession, dt| {
            g.step_frame(
                dt,
                InputFrame::default(),
                DVec2::ZERO,
                MenuActions::default(),
            )
        };
        game.start_recording().unwrap();
        step(&mut game, 0.05);
        let recording = game.ride.stop_recording().unwrap();
        game.start_playback(recording).unwrap();
        step(&mut game, 0.04);
        assert!(game.start_recording().is_err());
        assert!(game.ride.is_playing_back());
        net.frame(&game, 0.1);
        wire.outgoing.borrow_mut().clear();
        if natural {
            step(&mut game, 0.01);
        } else {
            game.end_input_session();
        }
        assert!(!game.ride.is_playing_back());
        assert!(game.start_recording().is_err());
        assert!(game.ride.began_with_playback());
        wire.queue
            .borrow_mut()
            .extend([Event::Rejoining, Event::Opened]);
        net.frame(&game, 0.2);
        step(&mut game, 0.02);
        net.frame(&game, 0.3);
        let gameplay = || {
            wire.outgoing.borrow().iter().any(|data| {
                matches!(
                    Message::read(data),
                    Ok(Message::Skier(_) | Message::Cuts(_))
                )
            })
        };
        assert!(!gameplay(), "sent recording, natural end {natural}");
        game.apply_command(UiCommand::Pause);
        game.apply_command(UiCommand::RestartRun);
        let message = net.frame(&game, 0.4);
        assert!(message.line.contains("Choose a run"));
        assert!(!gameplay());
        game.apply_command(UiCommand::Pause);
        game.apply_command(UiCommand::GoOverview);
        assert_eq!(game.screen, Screen::Overview);
        game.apply_command(UiCommand::DropIn);
        assert_eq!(game.screen, Screen::Skiing);
        assert!(!game.ride.began_with_playback());
        net.frame(&game, 0.6);
        assert!(gameplay(), "fresh live run should transmit");
        game.start_recording().unwrap();
        assert!(game.ride.is_recording());
    }
}

#[test]
fn public_failed_admission_returns_to_choices_without_entering_skiing() {
    let mut game = GameSession::new_sync(UserSettings::default(), true).unwrap();
    game.snow_tune.stiffness[0].1 *= 1.1;
    let solo = game.snow_tune.clone();
    game.apply_command(UiCommand::OpenTogether);
    game.apply_command(UiCommand::Together(Action::Mountain));
    let wire = Wire::at(1);
    let mut net = None;
    game.lobby
        .update(&mut net, |_| Ok(Net::shared(Box::new(wire.clone()))));
    wire.queue
        .borrow_mut()
        .push_back(Event::Failed("Mountain full"));
    let link = net.as_mut().unwrap();
    game.company = Some(link.frame(&game, 0.));
    game.shared_arrival(link);
    if game.lobby.update(&mut net, |_| unreachable!()) {
        game.company = None;
    }
    assert_eq!(game.screen, Screen::Together);
    assert_eq!(game.snow_tune, solo);
    assert_eq!(game.lobby.error.as_deref(), Some("Mountain full"));
    assert_eq!(
        game.friends_menu()[0].command,
        UiCommand::Together(Action::Mountain)
    );
    assert!(net.is_none());
    assert!(wire.outgoing.borrow().is_empty());
}

#[test]
fn public_reused_slot_does_not_ask_for_the_previous_skiers_fit() {
    let (game, wire, mut net) = gate();
    let hello = wire.outgoing.borrow()[0].clone();
    wire.receive(1, &hello);
    wire.receive(2, &hello);
    net.frame(&game, 0.02);
    let mut resets = vec![];
    net.refresh_outfits(|i| resets.push(i));
    assert_eq!(resets, [1, 2]);
    wire.receive(1, &[]);
    let Message::Greeting(mut other) = Message::read(&hello).unwrap() else {
        unreachable!()
    };
    other.look = Look::random(780);
    wire.receive(4, &Message::Greeting(other).bytes());
    net.frame_with(&game, 0.05, |i| {
        assert_ne!(i, 1, "reused the previous skier’s fit");
        Default::default()
    });
    net.refresh_outfits(|i| resets.push(i));
    assert_eq!(resets, [1, 2, 1]);
    net.refresh_outfits(|_| panic!("reset a continuing skier"));
}

#[test]
fn public_conditions_are_fixed_and_back_and_drop_in_both_work() {
    let (mut game, _wire, mut net) = gate();
    game.company = Some(net.frame(&game, 0.01));
    game.apply_command(UiCommand::Pause);
    game.apply_command(UiCommand::GoOverview);
    assert_eq!(game.screen, Screen::Overview);
    let press = |game: &mut GameSession, actions| {
        game.step_frame(1. / 60., InputFrame::default(), DVec2::ZERO, actions)
    };
    press(
        &mut game,
        MenuActions {
            tab_next: true,
            ..Default::default()
        },
    );
    assert_eq!(
        game.menus.overview_tab,
        crate::game::OverviewTab::GearAndLight
    );
    press(
        &mut game,
        MenuActions {
            tab_prev: true,
            ..Default::default()
        },
    );
    assert_eq!(
        game.menus.overview_tab,
        crate::game::OverviewTab::Conditions
    );
    let seed = game.settings.run.custom_weather.seed;
    game.apply_command(UiCommand::SelectWeather(game.custom_weather_index()));
    press(
        &mut game,
        MenuActions {
            down: true,
            ..Default::default()
        },
    );
    assert_eq!(game.settings.run.weather_index, 0);
    assert_eq!(game.settings.run.custom_weather.seed, seed);
    press(
        &mut game,
        MenuActions {
            back: true,
            ..Default::default()
        },
    );
    assert_eq!(game.screen, Screen::Pause);
    game.apply_command(UiCommand::GoOverview);
    let saved = game.settings.clone();
    game.apply_command(UiCommand::DropTestHill);
    assert_eq!(game.settings, saved);
    assert_eq!(game.screen, Screen::Overview);
    game.apply_command(UiCommand::SelectDrop(1));
    press(
        &mut game,
        MenuActions {
            confirm: true,
            ..Default::default()
        },
    );
    assert_eq!(game.screen, Screen::Skiing);
    assert_eq!(game.ride.place(), firn_world::HOME);
    assert_eq!(game.settings.run.weather_index, 0);
}

#[test]
fn public_wardrobe_changes_coalesce_and_send_the_last_choice() {
    let (mut game, wire, mut net) = gate();
    let greetings = || {
        wire.outgoing
            .borrow()
            .iter()
            .filter_map(|data| {
                if let Message::Greeting(g) = Message::read(data).unwrap() {
                    Some(g.look)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(greetings(), [game.settings.look]);
    for i in 1..=480 {
        game.settings.look = Look::random(i);
        net.frame(&game, i as f64 / 240.);
    }
    let sequence = greetings();
    assert!(
        sequence.len() <= 9,
        "sent {} greetings in two seconds",
        sequence.len()
    );
    assert_eq!(sequence.last(), Some(&game.settings.look));
    game.settings.look = Look::random(900);
    net.frame(&game, 2.01);
    assert_eq!(greetings(), sequence);
    net.frame(&game, 2.25);
    assert_eq!(greetings().last(), Some(&game.settings.look));
    net.frame(&game, 4.24);
    assert_eq!(greetings().len(), sequence.len() + 1);
    net.frame(&game, 4.25);
    assert_eq!(greetings().len(), sequence.len() + 2);
}

#[test]
fn custom_solo_snow_joins_the_same_mountain_and_returns_on_disconnect() {
    let normal = gate().0.grounds().world;
    let mut game = GameSession::new_sync(UserSettings::default(), true).unwrap();
    game.snow_tune.stiffness[0].1 *= 1.1;
    let custom = game.snow_tune.clone();
    game.apply_command(UiCommand::OpenTogether);
    game.apply_command(UiCommand::Together(Action::Mountain));
    let wire = Wire::at(4);
    let mut net = None;
    assert!(
        game.lobby
            .update(&mut net, |_| Ok(Net::shared(Box::new(wire.clone()))))
    );
    let link = net.as_mut().unwrap();
    wire.queue.borrow_mut().push_back(Event::Opened);
    game.company = Some(link.frame(&game, 0.1));
    game.shared_arrival(link);
    let started = std::time::Instant::now();
    while matches!(game.screen, Screen::Loading { .. }) {
        assert!(started.elapsed() < std::time::Duration::from_secs(20));
        game.step_frame(
            1. / 60.,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(game.screen, Screen::Skiing);
    assert_eq!(
        game.grounds().world,
        normal,
        "shared mountain split by offline snow tuning"
    );
    assert_eq!(game.snow_tune, Default::default());
    assert_eq!(game.ride.sim().unwrap().snow, game.snow_tune);
    game.screen = Screen::Together;
    game.apply_command(UiCommand::Together(Action::Disconnect));
    assert!(game.lobby.update(&mut net, |_| unreachable!()));
    assert_eq!(game.snow_tune, custom);
}

#[test]
fn pad_disconnect_returns_to_solo_conditions() {
    let mut game = GameSession::new_sync(UserSettings::default(), true).unwrap();
    game.settings.run.weather_index = 4;
    game.settings.run.drop_index = 3;
    let press = |g: &mut GameSession, a| {
        g.step_frame(1. / 60., InputFrame::default(), DVec2::ZERO, a);
    };
    let down = MenuActions {
        down: true,
        ..Default::default()
    };
    let yes = MenuActions {
        confirm: true,
        ..Default::default()
    };
    press(&mut game, down);
    press(&mut game, yes);
    let wire = Wire::at(3);
    let mut net = None;
    assert!(game.lobby.update(&mut net, |way| {
        assert_eq!(*way, Way::Mountain);
        Ok(Net::shared(Box::new(wire.clone())))
    }));
    wire.queue.borrow_mut().push_back(Event::Opened);
    let link = net.as_mut().unwrap();
    game.company = Some(link.frame(&game, 0.1));
    game.shared_arrival(link);
    assert_eq!(game.screen, Screen::Skiing);
    press(
        &mut game,
        MenuActions {
            pause: true,
            ..Default::default()
        },
    );
    assert_eq!(game.screen, Screen::Pause);
    for _ in 0..game.pause_items().len() {
        if game.pause_items()[game.menus.pause_focus].command == UiCommand::GoOverview {
            break;
        }
        press(&mut game, down);
    }
    press(&mut game, yes);
    assert_eq!(game.screen, Screen::Overview);
    press(&mut game, down);
    assert_eq!(game.settings.run.weather_index, 0);
    press(
        &mut game,
        MenuActions {
            back: true,
            ..Default::default()
        },
    );
    for _ in 0..game.pause_items().len() {
        if game.pause_items()[game.menus.pause_focus].label == "Main menu" {
            break;
        }
        press(&mut game, down);
    }
    press(&mut game, yes);
    press(&mut game, down);
    press(&mut game, yes);
    assert_eq!(game.screen, Screen::Title);
    for _ in 0..game.title_items().len() {
        if game.title_items()[game.menus.title_focus].command == UiCommand::OpenTogether {
            break;
        }
        press(&mut game, down);
    }
    press(&mut game, yes);
    assert_eq!(game.screen, Screen::Together);
    press(&mut game, down);
    assert_eq!(
        game.friends_menu()[game.lobby.focus].command,
        UiCommand::Together(Action::Disconnect)
    );
    press(&mut game, yes);
    assert!(game.lobby.update(&mut net, |_| unreachable!()));
    game.ride.part();
    game.company = None;
    assert!(net.is_none() && !game.lobby.shared);
    assert_eq!(
        (
            game.settings.run.weather_index,
            game.settings.run.drop_index
        ),
        (4, 3)
    );
    assert_eq!(game.screen, Screen::Overview);
    press(&mut game, down);
    assert_eq!(game.settings.run.weather_index, 5);
    press(
        &mut game,
        MenuActions {
            back: true,
            ..Default::default()
        },
    );
    assert_eq!(game.screen, Screen::Title);
}

#[test]
fn public_trip_from_horseshoe_returns_to_the_chosen_run() {
    let mut settings = UserSettings::default();
    settings.choose_place("horseshoe");
    settings.run.drop_index = 2;
    let mut game = GameSession::new_sync(settings, true).unwrap();
    let notice = &game.title_items()[1].detail;
    assert!(notice.contains("Takes you to Alderhorn") && notice.contains("Public beta"));
    assert!(notice.contains("Cloudflare relay"));
    game.apply_command(UiCommand::RideOnline);
    let wire = Wire::at(3);
    let mut net = None;
    assert!(
        game.lobby
            .update(&mut net, |_| Ok(Net::shared(Box::new(wire.clone()))))
    );
    wire.queue.borrow_mut().push_back(Event::Opened);
    let link = net.as_mut().unwrap();
    game.company = Some(link.frame(&game, 0.1));
    game.shared_arrival(link);
    crate::capture::menus::wait_for_place(&mut game).unwrap();
    assert_eq!(game.ride.place(), firn_world::HOME);
    game.apply_command(UiCommand::QuitToTitle);
    game.apply_command(UiCommand::OpenTogether);
    game.apply_command(UiCommand::Together(Action::Disconnect));
    assert!(game.lobby.update(&mut net, |_| unreachable!()));
    crate::capture::menus::wait_for_place(&mut game).unwrap();
    assert_eq!(game.ride.place(), "horseshoe");
    assert_eq!(game.settings.run.drop_index, 2);
}
