use super::*;
use crate::net::{
    Company, Link, Net, pretend,
    wire::{Greeting, Message, Moment},
};
use firn_sim::{
    terrain::{Obstacle, ObstacleKind},
    test_hill::TestHill,
};
use std::{cell::Cell, rc::Rc};

#[test]
fn standing_room_includes_the_exit_and_both_shoulders() {
    let hill = TestHill::with_obstacles(vec![]);
    let on = |x, z| DVec3::new(x, hill.height(x, z) + 1., z);
    let at = on(20., 100.);
    let first = nearby::search(&hill, at, &[at], 0.).unwrap();
    assert!(first.z < at.z && first.heading.dot(DVec3::Z) > 0.99);
    assert_eq!(first.speed, 0.);
    let in_way = on(first.x, first.z + 5.);
    let clear = nearby::search(&hill, at, &[at, in_way], 0.).unwrap();
    assert!((clear.x - in_way.x).abs() > 3.);
    let tree = Obstacle {
        kind: ObstacleKind::Tree,
        position: in_way,
        radius: 0.5,
        height: 5.,
        variant: 0,
    };
    let wood = TestHill::with_only(tree);
    assert_eq!(nearby::search(&wood, at, &[at], 0.), Some(clear));
    let blocked = TestHill::with_only(Obstacle {
        radius: 24.,
        variant: Obstacle::PART,
        ..tree
    });
    assert!(nearby::search(&blocked, at, &[at], 0.).is_none());
    for bad in [
        at.with_x(f64::NAN),
        at.with_y(f64::INFINITY),
        at + 100. * DVec3::Y,
        at.with_z(-1000.),
        on(20., 360.),
        on(20., 640.),
    ] {
        assert!(nearby::search(&hill, bad, &[bad], 0.).is_none(), "{bad:?}");
    }
}

fn press(g: &mut GameSession, action: fn(&mut MenuActions)) {
    let mut a = MenuActions::default();
    action(&mut a);
    g.step_frame(1. / 60., InputFrame::default(), DVec2::ZERO, a);
}

#[test]
fn private_partner_must_be_live_even_while_their_pose_fades() {
    let mut g = GameSession::new_sync(Default::default(), true).unwrap();
    g.drop_in_sync().unwrap();
    g.apply_command(UiCommand::EnterMountainMap);
    let start = g.ride.start();
    let clock = Rc::new(Cell::new(0.));
    let delay: pretend::Delay = Rc::new(|_| 0.);
    let [mine, mut friend] = pretend::pair(&clock, &delay);
    let mut net = Net::new(Box::new(mine), String::new());
    let ground = g.grounds();
    friend.send(
        Message::Greeting(Box::new(Greeting {
            world: ground.world,
            place: ground.place,
            weather: ground.weather,
            skis: g.settings.ski,
            look: g.settings.look,
        }))
        .bytes(),
    );
    let update = |g: &mut GameSession, net: &mut Net, time| {
        clock.set(time);
        g.company = Some(net.frame(g, time));
        g.shared_arrival(net);
    };
    for i in 0..20 {
        friend.send(
            Message::Skier(Box::new(Moment {
                stretch: 1,
                time: i * 50,
                knocks: Default::default(),
                skier: g.ride.snapshot().clone(),
            }))
            .bytes(),
        );
        update(&mut g, &mut net, f64::from(i) * 0.05);
    }
    assert_eq!(g.next_skier(), Some(0));
    press(&mut g, |a| a.map_skier = true);
    assert_eq!(g.map.target, Target::Rider(0));
    friend.send(Message::Away.bytes());
    update(&mut g, &mut net, 1.);
    assert!(g.company.as_ref().unwrap().at.is_some());
    assert_eq!(g.next_skier(), None);
    assert_eq!(g.map.target, Target::Lost);
    g.apply_command(UiCommand::RideNearby(0));
    press(&mut g, |a| a.map_start = true);
    assert_eq!(g.screen, Screen::MountainMap);
    assert_eq!(g.ride.start(), start);
}

#[test]
fn skier_selection_tracks_a_moving_seat_and_keeps_the_run_and_pins() {
    let mut g = GameSession::new_sync(Default::default(), true).unwrap();
    g.drop_in_sync().unwrap();
    let gate = g.ride.spawn();
    let pin = firn_sim::sim::Spawn { speed: 0., ..gate };
    g.ride.sim_mut().unwrap().set_pin(Some(pin));
    g.apply_command(UiCommand::Pause);
    g.apply_command(UiCommand::EnterMountainMap);
    g.apply_command(UiCommand::MapMark);
    let mark = g.map.waypoint;
    let before = g.ride.start();
    let world = g.ride.hill.world().unwrap();
    let at = |n| {
        let (x, z) = world.mountain().route(0).nth(n).unwrap();
        DVec3::new(x, world.height(x, z) + 1., z)
    };
    let (first, next, moved) = (at(210), at(330), at(450));
    g.lobby.shared = true;
    g.lobby.seat = Some(2);
    g.company = Some(Company {
        line: String::new(),
        at: Some(first),
    });
    g.lobby.locations = vec![next, first];
    g.lobby.riders = vec![(9, next), (3, first)];
    press(&mut g, |a| a.map_skier = true);
    assert_eq!(g.map.target, Target::Rider(3));
    press(&mut g, |a| a.map_skier = true);
    assert_eq!(g.map.target, Target::Rider(9));
    assert!(!g.can_start_map_run());
    g.apply_command(UiCommand::RideNearby(3));
    g.apply_command(UiCommand::MapStart);
    assert_eq!(g.ride.start(), before);
    g.lobby.locations = vec![first, moved];
    g.lobby.riders = vec![(3, first), (9, moved)];
    press(&mut g, |a| a.map_start = true);
    assert_eq!(g.screen, Screen::Skiing);
    let spawn = g.ride.start().1;
    assert!((3.5..15.).contains(&(spawn.x - moved.x).hypot(spawn.z - moved.z)));
    let slope = g.ride.hill.surface(spawn.x, spawn.z);
    assert!(spawn.heading.dot(DVec3::new(slope.dhdx, 0., slope.dhdz)) < 0.);
    assert_eq!(g.ride.spawn(), gate);
    assert_eq!(g.ride.pin(), Some(pin));
    assert_eq!(g.map.waypoint, mark);
    assert!(g.last_snapshot.events.contains(&SimEvent::Restart));
}

#[test]
fn a_crowded_hillside_offers_a_separate_checked_start() {
    let mut g = GameSession::new_sync(Default::default(), true).unwrap();
    g.drop_in_sync().unwrap();
    g.apply_command(UiCommand::EnterMountainMap);
    let world = g.ride.hill.world().unwrap();
    let (x, z) = world.mountain().route(0).nth(150).unwrap();
    let at = DVec3::new(x, world.height(x, z) + 1., z);
    let mut crowd = vec![at];
    while let Some(open) = nearby::search(world, at, &crowd, 0.) {
        assert!(crowd.len() < 15);
        crowd.push(DVec3::new(
            open.x,
            world.height(open.x, open.z) + 1.,
            open.z,
        ));
    }
    let start = g.ride.start();
    g.company = Some(Company {
        line: String::new(),
        at: Some(at),
    });
    g.lobby.shared = true;
    g.lobby.seat = Some(1);
    g.lobby.locations = crowd;
    g.lobby.riders = vec![(4, at)];
    g.apply_command(UiCommand::MapSkier(4));
    g.apply_command(UiCommand::RideNearby(4));
    assert_eq!(g.screen, Screen::MountainMap);
    assert_eq!(g.map.target, Target::Closest);
    assert_eq!(g.map.selected, 0);
    assert_eq!(g.ride.start(), start);
    g.lobby.locations.push(g.last_snapshot.com);
    g.apply_command(UiCommand::MapStart);
    assert_eq!(g.screen, Screen::MountainMap);
    g.lobby.locations.pop();
    g.apply_command(UiCommand::MapStart);
    assert_eq!(g.screen, Screen::Skiing);
    assert_eq!(g.ride.start().1, start.1);
}
