//! Conditions shared by an invited pair.
use super::*;
use std::collections::BTreeMap;

/// Created only when an InternetHost or InternetJoin request succeeds.
/// A direct connection can also set Lobby::guest. It never grants control.
#[derive(Default)]
pub(super) struct Group {
    offline: Option<Offline>,
    meet: bool,
    departed: bool,
    rejoining: bool,
    pub(super) join_on_arrival: bool,
    destination: Option<(String, usize)>,
}

struct Offline {
    place: String,
    drop: usize,
    drops: BTreeMap<String, usize>,
    weather: usize,
    snow: SnowTuning,
}

impl Offline {
    fn restore(&self, settings: &mut UserSettings) {
        settings.run.place.clone_from(&self.place);
        settings.run.drop_index = self.drop;
        settings.run.drops.clone_from(&self.drops);
        settings.run.weather_index = self.weather;
    }
}

impl Group {
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn new(join_on_arrival: bool) -> Self {
        Self {
            join_on_arrival,
            ..Self::default()
        }
    }

    pub(super) fn restore(&self, settings: &mut UserSettings) {
        if let Some(offline) = &self.offline {
            offline.restore(settings);
        }
    }
}

impl lobby::Lobby {
    pub(crate) fn rejoining(&self) -> bool {
        self.group.as_ref().is_some_and(|g| g.rejoining)
    }

    pub(crate) fn waiting(&self) -> bool {
        self.group.as_ref().is_some_and(|g| g.join_on_arrival)
    }

    pub(crate) fn host_ready(&self) -> bool {
        self.group.as_ref().is_some_and(|g| g.destination.is_some())
    }

    pub(super) fn follow_host(&mut self) {
        if let Some(group) = &mut self.group {
            group.join_on_arrival = true;
        }
    }

    pub(crate) fn invited(&self) -> bool {
        self.group.is_some()
    }

    pub(crate) fn group_active(&self) -> bool {
        self.group.as_ref().is_some_and(|group| !group.departed)
    }

    pub(crate) fn group_guest(&self) -> bool {
        self.guest && self.group_active()
    }
}

impl GameSession {
    pub(crate) fn group_detail(&self) -> String {
        let (place, index) = if self.lobby.guest {
            let Some(target) = self
                .lobby
                .group
                .as_ref()
                .and_then(|group| group.destination.as_ref())
            else {
                return "Waiting for the host’s mountain".into();
            };
            (&target.0, target.1)
        } else {
            (&self.settings.run.place, self.settings.run.weather_index)
        };
        let name = firn_world::mountain(place).map_or("Test Hill", |m| m.name.as_str());
        self.weather_presets
            .get(index)
            .map_or_else(|| name.to_owned(), |w| format!("{name}   /   {}", w.name))
    }

    pub(super) fn unsupported_group_conditions(&self) -> Option<&'static str> {
        if self.settings.run.weather_index >= self.custom_weather_index() {
            Some("Choose a weather preset before hosting.")
        } else if self.snow_tune != SnowTuning::default() {
            Some("Restore default snow tuning before hosting.")
        } else {
            None
        }
    }

    pub(super) fn meet_group(&mut self) {
        // Resolve against the next network frame, including a possible leave.
        if let Some(group) = &mut self.lobby.group {
            group.meet = true;
        }
    }

    pub(super) fn leave_group(&mut self) {
        if let Some(offline) = self.lobby.group.take().and_then(|group| group.offline) {
            self.restore_group_defaults(offline);
        }
    }

    fn restore_group_defaults(&mut self, offline: Offline) {
        let moved = self.settings.run.place != offline.place;
        offline.restore(&mut self.settings);
        self.snow_tune = offline.snow;
        self.menus.custom_focus = 0;
        self.sync_settings_to_subsystems();
        if moved && self.settings.run.place != self.ride.place() {
            self.enter_place(PostLoadTarget::Title);
        }
    }

    pub(crate) fn group_run(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if self.ride.began_with_playback() {
            return false;
        }
        !self.scout_from_overview
            && self.expedition.is_none()
            && !self.ride.is_playing_back()
            && self.ride.sim().is_some()
            && matches!(
                self.ride.hill,
                crate::ride::Hill::Mountain(_) | crate::ride::Hill::Fixture(_)
            )
    }

    /// A pose is the live host signal. A hello alone is also sent by the
    /// background worker while the host is in a menu or changing windows.
    pub(crate) fn group_skiing(&self) -> bool {
        self.screen == Screen::Skiing
            && self.camera.mode != CamMode::Scout
            && !self.holds_skiers()
            && self.group_run()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn group_arrival(&mut self, net: &crate::net::Net, can_drop: bool) {
        let Some(group) = &mut self.lobby.group else {
            return;
        };
        let meet = std::mem::take(&mut group.meet) && self.screen == Screen::Together;
        group.departed = net.group_departed();
        if group.rejoining != net.rejoining() {
            group.rejoining = net.rejoining();
            self.lobby.focus = 0;
        }
        group.join_on_arrival &= self.screen == Screen::Together;
        let destination = net
            .group_host()
            .filter(|_| self.lobby.guest)
            .map(|(host, _)| (host.place.as_str(), usize::from(host.weather)));
        if destination != group.destination.as_ref().map(|(p, i)| (p.as_str(), *i)) {
            group.destination = destination.map(|(p, i)| (p.to_owned(), i));
        }
        let safe = can_drop
            && self.company.is_some()
            && self.name_editor.is_none()
            && !self.note_open
            && self.photo.is_none()
            && !self.quit_requested
            && self.confirm.is_none()
            && self.expedition.is_none()
            && !self.ride.is_recording()
            && !self.ride.is_playing_back();
        if group.departed {
            // Finish a live run on its own terrain. Restore as soon as we are
            // out of it, including when the other player left in the lobby.
            if safe
                && matches!(self.screen, Screen::Title | Screen::Together)
                && let Some(offline) = group.offline.take()
            {
                self.restore_group_defaults(offline);
            }
            // A failed attempt in the lobby can be retried immediately. A run
            // keeps its own snow and camera until the player returns here.
            if safe && self.screen == Screen::Together {
                let reason = net.failure().unwrap();
                let page = if reason == crate::net::OTHER_VERSION {
                    lobby::Page::Mismatch
                } else if self.lobby.guest {
                    lobby::Page::Retry
                } else {
                    lobby::Page::Private
                };
                self.disconnect();
                self.lobby.page = page;
                self.lobby.error = Some(reason.into());
                self.company = None;
            }
            return;
        }
        group.offline.get_or_insert_with(|| Offline {
            place: self.settings.run.place.clone(),
            drop: self.settings.run.drop_index,
            drops: self.settings.run.drops.clone(),
            weather: self.settings.run.weather_index,
            snow: self.snow_tune.clone(),
        });
        if !safe {
            return;
        }
        if !self.lobby.guest {
            if meet {
                if let Some(reason) = self.unsupported_group_conditions() {
                    self.lobby.error = Some(reason.into());
                } else {
                    self.begin_drop_in();
                }
            }
            return;
        }
        let Some((host, skiing)) = net.group_host() else {
            // Company already carries the waiting or incompatibility reason.
            return;
        };
        // Run numbers, pins and lap starts are local. Identical greetings
        // must not rebuild the ride or move a skier back to the gate.
        let join = group.join_on_arrival && skiing;
        if meet || join {
            group.join_on_arrival = false;
        }
        if !meet && !join && (!skiing || !self.group_skiing() || net.same_world()) {
            return;
        }
        if self.settings.run.place != host.place {
            self.settings.choose_place(&host.place);
        }
        self.settings.run.weather_index = usize::from(host.weather);
        self.snow_tune = SnowTuning::default();
        self.menus.custom_focus = 0;
        let at = if join { net.arrival_position() } else { None };
        self.begin_drop_in_near(at);
    }
}

#[cfg(all(test, not(target_arch = "wasm32"), not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::net::{
        Event, Net, pretend,
        wire::{Greeting, Message},
    };
    use crate::settings::MemoryStorage;
    use lobby::Action;
    use std::{cell::Cell, rc::Rc};

    fn pair() -> [pretend::Pretend; 2] {
        let delay: pretend::Delay = Rc::new(|_| 0.);
        pretend::pair(&Rc::new(Cell::new(0.)), &delay)
    }

    fn hill() -> GameSession {
        let mut settings = UserSettings::default();
        settings.choose_place(TEST_HILL);
        GameSession::new_sync(settings, false).unwrap()
    }

    fn frame(game: &mut GameSession, net: &mut Net, now: f64) {
        game.company = Some(net.frame(game, now));
        game.shared_arrival(net);
        game.group_arrival(net, true);
    }

    fn open(game: &mut GameSession, link: pretend::Pretend, host: bool) -> Net {
        game.apply_command(UiCommand::OpenTogether);
        if host {
            game.together(Action::InternetHost);
        } else {
            game.together(Action::InternetJoin);
            game.lobby.enter_invite(&"a".repeat(32), true);
            game.together(Action::Join);
        }
        let mut net = None;
        assert!(
            game.lobby
                .update(&mut net, |_| Ok(Net::new(Box::new(link), "Waiting".into())))
        );
        let mut net = net.unwrap();
        frame(game, &mut net, 0.);
        net
    }

    #[test]
    fn pause_can_resume_or_end_the_run_and_the_invitation_together() {
        for host in [false, true] {
            let [mine, _peer] = pair();
            let mut game = hill();
            let net = open(&mut game, mine, host);
            game.begin_drop_in();
            let start = game.ride.start();
            game.apply_command(UiCommand::Pause);
            let ask = UiCommand::Ask(Confirm::LeaveGroup);
            assert!(game.pause_items().iter().any(|i| i.command == ask));
            assert_eq!(
                Confirm::LeaveGroup.prompt(&game).1,
                if host { "End group" } else { "Leave group" }
            );
            game.apply_command(ask.clone());
            assert_eq!(game.menus.confirm_choice, 0);
            game.apply_command(UiCommand::ChooseConfirm(0));
            assert_eq!(game.screen, Screen::Skiing);
            assert_eq!(game.ride.start(), start);
            assert!(game.lobby.group_active());
            game.apply_command(UiCommand::Pause);
            game.apply_command(ask);
            game.apply_command(UiCommand::ChooseConfirm(1));
            assert_eq!(game.screen, Screen::Title);
            assert!(!game.lobby.invited() && game.company.is_none());
            let mut link = Some(net);
            assert!(game.lobby.update(&mut link, |_| unreachable!()));
            assert!(link.is_none());
        }
    }

    #[test]
    fn main_menu_keeps_the_group_until_the_host_confirms_end() {
        let [mine, _peer] = pair();
        let mut game = hill();
        let _net = open(&mut game, mine, true);
        game.begin_drop_in();
        game.apply_command(UiCommand::Pause);
        game.apply_command(UiCommand::Ask(Confirm::Leave));
        game.apply_command(UiCommand::ChooseConfirm(1));
        assert!(game.lobby.group_active());
        game.apply_command(UiCommand::OpenTogether);
        let end = game.friends_menu().last().unwrap().command.clone();
        game.apply_command(end.clone());
        assert_eq!(game.confirm, Some(Confirm::LeaveGroup));
        game.apply_command(UiCommand::ChooseConfirm(0));
        assert_eq!(game.screen, Screen::Together);
        assert!(game.lobby.group_active());
        game.apply_command(end);
        game.apply_command(UiCommand::ChooseConfirm(1));
        assert!(!game.lobby.invited());
    }

    #[test]
    fn rejoin_waits_for_the_host_and_rejection_returns_to_empty_entry() {
        let [a, peer] = pair();
        let mut guest = hill();
        let mut net = open(&mut guest, a, false);
        assert!(guest.lobby.waiting());
        assert_eq!(guest.friends_menu()[0].command, UiCommand::None);
        peer.happen(Event::Rejoining);
        frame(&mut guest, &mut net, 0.1);
        assert!(guest.lobby.rejoining());
        assert_eq!(guest.friends_menu()[0].command, UiCommand::None);
        peer.happen(Event::Failed("Invite expired"));
        frame(&mut guest, &mut net, 0.2);
        let mut link = Some(net);
        assert!(guest.lobby.update(&mut link, |_| unreachable!()));
        assert!(link.is_none());
        assert_eq!(guest.lobby.error.as_deref(), Some("Invite expired"));
        assert_eq!(guest.lobby.invite_entry.as_deref(), Some(""));
        assert_eq!(
            guest.friends_menu()[0].command,
            UiCommand::Together(Action::PasteInvite)
        );
        guest.lobby.enter_invite(&"f".repeat(32), true);
        assert_eq!(
            guest.friends_menu()[0].command,
            UiCommand::Together(Action::Join)
        );
        assert!(!guest.lobby.update(&mut link, |_| unreachable!()));
    }

    #[test]
    fn different_build_returns_to_private_group_without_retrying() {
        let [a, peer] = pair();
        let mut guest = hill();
        let mut net = open(&mut guest, a, false);
        peer.happen(Event::Failed(crate::net::OTHER_VERSION));
        frame(&mut guest, &mut net, 0.1);
        let mut link = Some(net);
        assert!(guest.lobby.update(&mut link, |_| unreachable!()));
        assert_eq!(guest.lobby.page, lobby::Page::Mismatch);
        guest.apply_command(guest.friends_menu()[0].command.clone());
        assert_eq!(guest.lobby.page, lobby::Page::Private);
        assert!(guest.lobby.error.is_none() && link.is_none());
    }

    #[test]
    fn late_invitee_starts_near_the_live_host_only_once_and_keeps_the_gate() {
        let [a, b] = pair();
        let mut host = GameSession::new_sync(UserSettings::default(), true).unwrap();
        let mut guest = GameSession::new_sync(UserSettings::default(), true).unwrap();
        let mut send = open(&mut host, a, true);
        host.together(Action::Meet);
        frame(&mut host, &mut send, 0.1);
        let world = host.ride.hill.world().unwrap();
        let (x, z) = world.mountain().route(0).nth(450).unwrap();
        let spot = firn_sim::sim::Spawn {
            x,
            z,
            speed: 0.,
            ..host.ride.spawn()
        };
        host.ride.restart(Some(spot));
        host.finish_restart();
        let mut receive = open(&mut guest, b, false);
        let at = host.last_snapshot.com;
        let gate = guest
            .departure(guest.ride.hill.world().unwrap(), 0)
            .unwrap();
        assert!((gate.x - at.x).hypot(gate.z - at.z) > 100.);
        let pin = firn_sim::sim::Spawn { speed: 0., ..gate };
        guest.settings.set_run_pin(firn_world::HOME, Some(pin));
        frame(&mut host, &mut send, 0.2);
        frame(&mut guest, &mut receive, 0.21);
        assert_eq!(guest.screen, Screen::Skiing);
        let gap = guest.last_snapshot.com.distance(at);
        assert!(
            (3.5..17.).contains(&gap),
            "late guest started {gap:.2} m away"
        );
        assert_eq!(guest.ride.spawn(), gate);
        assert_eq!(guest.ride.sim().unwrap().pin(), Some(pin));
        assert_eq!(guest.settings.run_pin(firn_world::HOME), Some(pin));
        let start = guest.ride.start();
        host.apply_command(UiCommand::RestartRun);
        frame(&mut host, &mut send, 0.3);
        frame(&mut guest, &mut receive, 0.31);
        assert_eq!(guest.ride.start(), start);
        guest.apply_command(UiCommand::RestartRun);
        // A restart compensates for pitch before the skis are placed.
        // The saved bearing is the one we should see on the snow.
        let restarted = guest.ride.start().1;
        assert_eq!(
            (restarted.x, restarted.z, restarted.speed),
            (pin.x, pin.z, pin.speed)
        );
        assert_eq!(guest.ride.pin(), Some(pin));
        for ski in &guest.last_snapshot.skis {
            let aim = ski.pose.forward().with_y(0.).normalize();
            assert!(aim.distance(pin.heading) < 1e-9, "{aim:?}");
        }
        guest.ride.sim_mut().unwrap().set_pin(None);
        guest.apply_command(UiCommand::RestartRun);
        assert_eq!(guest.ride.start().1, gate);
    }

    #[test]
    fn only_a_fresh_host_on_valid_snow_can_move_the_first_drop() {
        use crate::net::wire::Moment;
        let [a, peer] = pair();
        let mut guest = GameSession::new_sync(UserSettings::default(), true).unwrap();
        let mut receive = open(&mut guest, a, false);
        let world = guest.ride.hill.world().unwrap();
        let gate = guest.departure(world, 0).unwrap();
        let (x, z) = world.mountain().route(0).nth(450).unwrap();
        guest.ride.restart(Some(firn_sim::sim::Spawn {
            x,
            z,
            speed: 0.,
            ..gate
        }));
        let ground = guest.grounds();
        let hello = Greeting {
            world: ground.world,
            place: ground.place,
            weather: ground.weather,
            skis: guest.settings.ski,
            look: guest.settings.look,
        };
        let skier = guest.ride.snapshot().clone();
        let at = skier.com;
        let pose = Message::Skier(Box::new(Moment {
            stretch: 1,
            time: 0,
            knocks: Default::default(),
            skier,
        }))
        .bytes();
        let held = |guest: &mut GameSession, net: &mut Net, now| {
            guest.company = Some(net.frame(guest, now));
            guest.group_arrival(net, false);
            assert_eq!(guest.screen, Screen::Together);
        };
        peer.happen(Event::Message(
            Message::Greeting(Box::new(hello.clone())).bytes(),
        ));
        peer.happen(Event::Message(pose.clone()));
        held(&mut guest, &mut receive, 0.1);
        assert!(receive.arrival_position().unwrap().distance(at) < 0.1);
        held(&mut guest, &mut receive, 0.11);
        assert!(receive.arrival_position().is_none());
        peer.happen(Event::Message(pose.clone()));
        peer.happen(Event::Message(Message::Away.bytes()));
        held(&mut guest, &mut receive, 0.12);
        assert!(receive.arrival_position().is_none());
        let weather = guest.preset_grounds(firn_world::HOME, 2).unwrap();
        peer.happen(Event::Message(
            Message::Greeting(Box::new(Greeting {
                world: weather.world,
                weather: 2,
                ..hello.clone()
            }))
            .bytes(),
        ));
        peer.happen(Event::Message(pose.clone()));
        held(&mut guest, &mut receive, 0.13);
        assert!(receive.arrival_position().is_none());
        let greeting = Message::Greeting(Box::new(hello)).bytes();
        peer.happen(Event::Message(greeting.clone()));
        for _ in 1..crate::net::BATCH {
            peer.happen(Event::Message(pose.clone()));
        }
        peer.happen(Event::Message(Message::Away.bytes()));
        frame(&mut guest, &mut receive, 0.14);
        assert_eq!(
            guest.screen,
            Screen::Together,
            "the next batch can revoke a pose"
        );
        frame(&mut guest, &mut receive, 0.15);
        assert_eq!(guest.screen, Screen::Together);
        peer.happen(Event::Message(pose));
        peer.happen(Event::Message(greeting));
        frame(&mut guest, &mut receive, 0.16);
        assert_eq!(guest.screen, Screen::Skiing);
        assert_ne!(guest.ride.start().1, gate);
        for point in [
            at + DVec3::Y * 100.,
            at.with_z(-100.),
            DVec3::new(gate.x, guest.ride.hill.height(gate.x, gate.z) + 1., gate.z),
        ] {
            guest.begin_drop_in_near(Some(point));
            assert_eq!(guest.ride.start().1, gate);
        }
    }

    #[test]
    fn naming_a_friend_defers_the_first_drop_without_consuming_it() {
        let [a, b] = pair();
        let mut host = hill();
        let mut guest = hill();
        let mut send = open(&mut host, a, true);
        let mut receive = open(&mut guest, b, false);
        frame(&mut host, &mut send, 0.05);
        receive.play_frame(&mut guest, 0.06, true, |_| Default::default());
        guest.together(Action::NameFriend);
        guest.name_editor.as_mut().unwrap().insert("Jules");
        guest.name_input(MenuActions {
            action_y: true,
            ..Default::default()
        });
        host.together(Action::Meet);
        frame(&mut host, &mut send, 0.10);
        frame(&mut host, &mut send, 0.15);
        receive.play_frame(&mut guest, 0.16, true, |_| Default::default());
        assert_eq!(guest.screen, Screen::Together);
        crate::ui::screens::painted(
            &egui::Context::default(),
            &mut guest,
            egui::vec2(800., 450.),
            vec![],
        );
        assert_eq!(guest.lobby.friend.as_ref().unwrap().name, "Jules");
        receive.play_frame(&mut guest, 0.20, true, |_| Default::default());
        assert_eq!(guest.screen, Screen::Skiing);
        assert_eq!(guest.grounds(), host.grounds());
    }

    #[test]
    fn pasted_invite_follows_a_skiing_host_only_on_first_arrival() {
        let [a, b] = pair();
        let mut host = hill();
        let mut guest = hill();
        host.apply_command(UiCommand::SelectWeather(2));
        let mut send = open(&mut host, a, true);
        let mut receive = open(&mut guest, b, false);
        assert_eq!(guest.screen, Screen::Together);
        host.together(Action::Meet);
        frame(&mut host, &mut send, 0.10);
        frame(&mut host, &mut send, 0.15);
        guest.company = Some(receive.frame(&guest, 0.16));
        guest.group_arrival(&receive, false);
        assert_eq!(guest.screen, Screen::Together);
        frame(&mut guest, &mut receive, 0.20);
        assert_eq!(guest.screen, Screen::Skiing);
        assert_eq!(guest.grounds(), host.grounds());
        guest.apply_command(UiCommand::QuitToTitle);
        guest.apply_command(UiCommand::OpenTogether);
        frame(&mut host, &mut send, 0.30);
        frame(&mut guest, &mut receive, 0.35);
        assert_eq!(guest.screen, Screen::Together);
        assert!(guest.group_detail().contains(&host.active_weather().name));
    }

    #[test]
    fn meet_keeps_the_hosts_preset_and_guests_offline_defaults() {
        let [a, b] = pair();
        let mut host = hill();
        host.apply_command(UiCommand::SelectWeather(2));
        let mut send = open(&mut host, a, true);
        let mut guest = GameSession::new_sync(UserSettings::default(), false).unwrap();
        guest.settings.run.drop_index = 3;
        guest.settings.run.weather_index = guest.custom_weather_index();
        guest.settings.run.custom_weather.seed = 77;
        guest.snow_tune.stiffness[0].1 *= 1.1;
        let snow = guest.snow_tune.clone();
        let original = guest.settings.clone();
        let mut receive = open(&mut guest, b, false);
        assert_eq!(guest.screen, Screen::Together);
        assert_eq!(guest.settings.run.place, original.run.place);
        guest.together(Action::Meet);
        frame(&mut guest, &mut receive, 0.1);
        assert_eq!(guest.screen, Screen::Skiing);
        assert_eq!(guest.settings.run.weather_index, 2);
        assert_eq!(guest.snow_tune, SnowTuning::default());
        host.together(Action::Meet);
        frame(&mut host, &mut send, 0.2);
        assert_eq!(host.settings.run.weather_index, 2);
        assert_eq!(host.ride.place(), TEST_HILL);
        assert_eq!(host.screen, Screen::Skiing);
        assert_eq!(guest.grounds(), host.grounds());
        guest.apply_command(UiCommand::Pause);
        guest.apply_command(UiCommand::GoOverview);
        guest.apply_command(UiCommand::SelectOverviewTab(OverviewTab::Conditions));
        guest.apply_command(UiCommand::SelectWeather(5));
        guest.step_overview(
            0.,
            DVec2::ZERO,
            MenuActions {
                down: true,
                ..Default::default()
            },
        );
        guest.apply_command(UiCommand::Visit(firn_world::HOME));
        assert_eq!(guest.settings.run.place, TEST_HILL);
        assert_eq!(guest.settings.run.weather_index, 2);
        guest.apply_command(UiCommand::Back);
        guest.settings.ui.show_fps = true;
        guest.settings_dirty = true;
        let store = MemoryStorage::default();
        guest.flush_settings(&store);
        let saved = UserSettings::load(&store);
        assert!(saved.ui.show_fps);
        assert_eq!(saved.run.place, original.run.place);
        assert_eq!(saved.run.drops, original.run.drops);
        assert_eq!(saved.run.drop_index, 3);
        assert_eq!(saved.run.weather_index, original.run.weather_index);
        assert_eq!(saved.run.custom_weather.seed, 77);
        guest.apply_command(UiCommand::QuitToTitle);
        guest.apply_command(UiCommand::OpenTogether);
        guest.together(Action::Disconnect);
        assert_eq!(guest.settings.run.place, original.run.place);
        assert_eq!(guest.settings.run.drops, original.run.drops);
        assert_eq!(guest.settings.run.weather_index, original.run.weather_index);
        assert_eq!(guest.snow_tune, snow);
        assert!(!guest.lobby.locks_snow_tuning());
    }

    #[test]
    fn a_map_start_restart_and_menu_visit_keep_independent_runs_until_the_host_moves() {
        let [a, b] = pair();
        let mut host = GameSession::new_sync(UserSettings::default(), true).unwrap();
        host.apply_command(UiCommand::SelectWeather(2));
        assert_ne!(
            host.grounds().weather,
            2,
            "the backdrop has not been baked yet"
        );
        let mut send = open(&mut host, a, true);
        let mut guest = GameSession::new_sync(
            UserSettings {
                run: crate::game::Prefs {
                    weather_index: 2,
                    ..Default::default()
                },
                ..Default::default()
            },
            true,
        )
        .unwrap();
        let mut receive = open(&mut guest, b, false);
        guest.together(Action::Meet);
        frame(&mut guest, &mut receive, 0.1);
        assert_eq!(guest.screen, Screen::Skiing);
        host.drop_in_sync().unwrap();
        for cmd in [
            UiCommand::EnterMountainMap,
            UiCommand::MapRun(1),
            UiCommand::MapStart,
            UiCommand::RestartRun,
        ] {
            guest.apply_command(cmd);
        }
        let start = guest.ride.start().0;
        for (i, cmd) in [
            UiCommand::RestartRun,
            UiCommand::QuitToTitle,
            UiCommand::OpenTogether,
            UiCommand::Together(Action::Meet),
        ]
        .into_iter()
        .enumerate()
        {
            host.apply_command(cmd);
            let now = 3. * (i + 1) as f64;
            frame(&mut host, &mut send, now);
            frame(&mut guest, &mut receive, now);
            assert_eq!(guest.ride.start().0, start);
            assert_eq!(guest.settings.run.drop_index, 1);
            assert_eq!(host.settings.run.drop_index, 0);
            assert_eq!(guest.grounds(), host.grounds());
            if host.screen == Screen::Title {
                let company = guest.company.as_ref().unwrap();
                assert!(company.line.contains("menus") && company.at.is_none());
            }
        }
        guest.apply_command(UiCommand::EnterMountainMap);
        host.apply_command(UiCommand::QuitToTitle);
        host.apply_command(UiCommand::DropTestHill);
        frame(&mut host, &mut send, 14.);
        frame(&mut guest, &mut receive, 14.);
        assert_eq!(guest.screen, Screen::MountainMap);
        assert_eq!(guest.ride.start().0, start);
        guest.apply_command(UiCommand::Back);
        frame(&mut guest, &mut receive, 14.1);
        assert_eq!(guest.ride.place(), TEST_HILL);
        assert_eq!(guest.grounds(), host.grounds());
    }

    #[test]
    fn change_waits_for_live_participation_and_does_not_interrupt_a_tape() {
        let [a, b] = pair();
        let mut host = hill();
        let mut guest = hill();
        let mut send = open(&mut host, a, true);
        let mut receive = open(&mut guest, b, false);
        guest.together(Action::Meet);
        frame(&mut guest, &mut receive, 0.1);
        host.apply_command(UiCommand::Back);
        host.apply_command(UiCommand::SelectWeather(1));
        frame(&mut host, &mut send, 0.2);
        frame(&mut guest, &mut receive, 0.2);
        assert_eq!(guest.settings.run.weather_index, 0, "menu selection only");
        host.apply_command(UiCommand::DropIn);
        frame(&mut host, &mut send, 0.3);
        guest.apply_command(UiCommand::Pause);
        frame(&mut guest, &mut receive, 0.3);
        assert_eq!(guest.screen, Screen::Pause);
        guest.apply_command(UiCommand::Resume);
        guest.group_arrival(&receive, false);
        guest.note_open = true;
        frame(&mut guest, &mut receive, 0.4);
        guest.note_open = false;
        assert_eq!(guest.settings.run.weather_index, 0);
        guest.start_recording().unwrap();
        guest.ride.advance(0.02, InputFrame::default());
        frame(&mut guest, &mut receive, 0.5);
        let tape = guest.ride.stop_recording().unwrap();
        guest.start_playback(tape).unwrap();
        frame(&mut guest, &mut receive, 0.6);
        assert!(guest.ride.is_playing_back());
        guest.ride.advance(0.05, InputFrame::default());
        frame(&mut guest, &mut receive, 0.7);
        assert_eq!(guest.settings.run.weather_index, 0);
        guest.apply_command(UiCommand::DropIn);
        frame(&mut guest, &mut receive, 0.8);
        assert_eq!(guest.settings.run.weather_index, 1);
        assert_eq!(guest.grounds(), host.grounds());
        let start = guest.ride.start().0;
        frame(&mut host, &mut send, 3.);
        frame(&mut guest, &mut receive, 3.);
        assert_eq!(guest.ride.start().0, start);
    }

    #[test]
    fn reject_unknown_places_unavailable_presets_and_inconsistent_snow_then_restore_on_leave() {
        let [link, peer] = pair();
        let mut guest = hill();
        let mut net = open(&mut guest, link, false);
        let target = guest.preset_grounds(TEST_HILL, 3).unwrap();
        let hello = |place: &str, weather, world| {
            let greeting = Greeting {
                place: place.into(),
                weather,
                world,
                skis: SkiPreset::AllMountain,
                look: Default::default(),
            };
            peer.happen(Event::Message(
                Message::Greeting(Box::new(greeting)).bytes(),
            ));
        };
        for (place, weather, world) in [
            ("unlisted", 3, target.world),
            (TEST_HILL, 255, target.world),
            (TEST_HILL, 3, target.world ^ 1),
        ] {
            hello(place, weather, world);
            guest.together(Action::Meet);
            frame(&mut guest, &mut net, 0.1);
            assert!(net.group_host().is_none());
            assert_eq!(guest.screen, Screen::Together);
            assert_eq!(guest.settings.run.weather_index, 0);
            let reason = &guest.company.as_ref().unwrap().line;
            assert!(!reason.contains("unlisted"));
            assert!(reason.contains(if place == "unlisted" {
                "mountain is missing"
            } else if weather == 255 {
                "default snow"
            } else {
                assert!(reason.contains(crate::version::release()));
                "versions or snow settings"
            }));
        }
        hello(TEST_HILL, 3, target.world);
        guest.together(Action::Meet);
        frame(&mut guest, &mut net, 0.2);
        assert_eq!(guest.settings.run.weather_index, 3);
        guest.apply_command(UiCommand::QuitToTitle);
        guest.apply_command(UiCommand::OpenTogether);
        peer.happen(Event::Closed);
        guest.together(Action::Meet);
        frame(&mut guest, &mut net, 0.3);
        assert_eq!(guest.screen, Screen::Together);
        assert_eq!(guest.settings.run.weather_index, 0);
        assert!(!guest.lobby.group_guest());
        assert!(guest.company.is_none());
        assert!(guest.lobby.error.as_ref().unwrap().contains("left"));
        peer.happen(Event::Opened);
        frame(&mut guest, &mut net, 0.4);
        assert!(net.group_host().is_none());
        assert_eq!(guest.settings.run.weather_index, 0);
    }

    #[test]
    fn invite_loads_the_hosts_mountain_before_putting_the_guest_on_snow() {
        let skier = |id| {
            let mut settings = UserSettings::default();
            settings.choose_place(id);
            GameSession::new_sync(settings, true).unwrap()
        };
        for (from, to) in [
            (firn_world::HOME, "horseshoe"),
            ("horseshoe", firn_world::HOME),
        ] {
            let [a, b] = pair();
            let mut host = skier(to);
            let mut guest = skier(from);
            let mut send = open(&mut host, a, true);
            let mut receive = open(&mut guest, b, false);
            frame(&mut guest, &mut receive, 0.05);
            assert!(
                guest
                    .group_detail()
                    .contains(&firn_world::mountain(to).unwrap().name)
            );
            assert_eq!(guest.ride.place(), from);
            host.together(Action::Meet);
            frame(&mut host, &mut send, 0.10);
            frame(&mut host, &mut send, 0.15);
            frame(&mut guest, &mut receive, 0.20);
            assert_eq!(
                guest.screen,
                Screen::Loading {
                    next: PostLoadTarget::DropIn
                }
            );
            crate::capture::menus::wait_for_place(&mut guest).unwrap();
            assert_eq!(guest.screen, Screen::Skiing);
            assert_eq!(guest.ride.place(), to);
            assert_eq!(guest.grounds(), host.grounds());
            let p = guest.last_snapshot.com;
            let above = p.y - guest.ride.hill.height(p.x, p.z);
            assert!((0.0..2.0).contains(&above), "{to}: {above} m above snow");
        }
    }

    #[test]
    fn losing_focus_during_a_group_load_pauses_the_arrival() {
        let [a, b] = pair();
        let mut host = GameSession::new_sync(UserSettings::default(), false).unwrap();
        let _send = open(&mut host, a, true);
        let mut guest = hill();
        let mut receive = open(&mut guest, b, false);
        guest.together(Action::Meet);
        frame(&mut guest, &mut receive, 0.1);
        assert_eq!(guest.settings.run.place, firn_world::HOME);
        assert_eq!(
            guest.screen,
            Screen::Loading {
                next: PostLoadTarget::DropIn
            }
        );
        guest.focus_lost();
        assert!(guest.lobby.pause_on_drop);
    }

    #[test]
    fn a_guest_gate_and_a_valid_hello_do_not_turn_a_direct_link_into_an_invite() {
        let [a, b] = pair();
        let mut host = hill();
        host.apply_command(UiCommand::SelectWeather(3));
        let mut send = open(&mut host, a, true);
        host.apply_command(UiCommand::DropIn);
        frame(&mut host, &mut send, 0.1);
        let mut guest = hill();
        guest.lobby.guest = true;
        guest.begin_drop_in();
        let start = guest.ride.start().0;
        let mut direct = Net::new(Box::new(b), "Waiting".into());
        frame(&mut guest, &mut direct, 0.1);
        assert!(!direct.same_world());
        assert_eq!(guest.ride.start().0, start);
        guest.apply_command(UiCommand::SelectWeather(4));
        assert_eq!(guest.settings.run.weather_index, 4);
        assert!(!guest.lobby.locks_snow_tuning());
    }

    #[test]
    fn custom_snow_requires_an_explicit_host_choice() {
        let mut host = hill();
        host.apply_command(UiCommand::SelectWeather(host.custom_weather_index()));
        host.apply_command(UiCommand::OpenTogether);
        host.together(Action::InternetHost);
        assert!(host.lobby.error.as_ref().unwrap().contains("preset"));
        assert_eq!(host.settings.run.weather_index, host.custom_weather_index());
        assert!(!host.lobby.update(&mut None, |_| unreachable!()));
        host.apply_command(UiCommand::SelectWeather(1));
        host.snow_tune.stiffness[0].1 *= 1.1;
        host.together(Action::InternetHost);
        assert!(host.lobby.error.as_ref().unwrap().contains("snow"));
        assert!(!host.lobby.update(&mut None, |_| unreachable!()));
        host.snow_tune = SnowTuning::default();
        host.apply_command(UiCommand::Back);
        let [a, _b] = pair();
        let _send = open(&mut host, a, true);
        assert!(host.lobby.locks_snow_tuning());
        host.apply_command(UiCommand::SelectWeather(host.custom_weather_index()));
        assert_eq!(host.settings.run.weather_index, 1);
        host.apply_command(UiCommand::SelectWeather(4));
        assert_eq!(host.settings.run.weather_index, 4);
        host.together(Action::Disconnect);
        assert_eq!(host.settings.run.weather_index, 1);
        assert!(!host.lobby.locks_snow_tuning());
    }
}
