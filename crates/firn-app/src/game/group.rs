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
    #[cfg(not(target_arch = "wasm32"))]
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
        settings.place.clone_from(&self.place);
        settings.drop_index = self.drop;
        settings.drops.clone_from(&self.drops);
        settings.weather_index = self.weather;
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
    pub(super) fn group_detail(&self) -> String {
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
            (&self.settings.place, self.settings.weather_index)
        };
        let name = firn_world::mountain(place).map_or("Test Hill", |m| m.name.as_str());
        self.weather_presets
            .get(index)
            .map_or_else(|| name.to_owned(), |w| format!("{name}   /   {}", w.name))
    }

    pub(super) fn unsupported_group_conditions(&self) -> Option<&'static str> {
        if self.settings.weather_index >= self.custom_weather_index() {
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
        let moved = self.settings.place != offline.place;
        offline.restore(&mut self.settings);
        self.snow_tune = offline.snow;
        self.custom_focus = 0;
        self.sync_settings_to_subsystems();
        if moved && self.settings.place != self.ride.place() {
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
            return;
        }
        group.offline.get_or_insert_with(|| Offline {
            place: self.settings.place.clone(),
            drop: self.settings.drop_index,
            drops: self.settings.drops.clone(),
            weather: self.settings.weather_index,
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
        if self.settings.place != host.place {
            self.settings.choose_place(&host.place);
        }
        self.settings.weather_index = usize::from(host.weather);
        self.snow_tune = SnowTuning::default();
        self.custom_focus = 0;
        self.begin_drop_in();
    }
}

#[cfg(all(
    test,
    not(target_arch = "wasm32"),
    any(feature = "grpc", target_os = "macos", target_os = "windows")
))]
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
        guest.settings.drop_index = 3;
        guest.settings.weather_index = guest.custom_weather_index();
        guest.settings.custom_weather.seed = 77;
        guest.snow_tune.stiffness[0].1 *= 1.1;
        let snow = guest.snow_tune.clone();
        let original = guest.settings.clone();
        let mut receive = open(&mut guest, b, false);
        assert_eq!(guest.screen, Screen::Together);
        assert_eq!(guest.settings.place, original.place);
        guest.together(Action::Meet);
        frame(&mut guest, &mut receive, 0.1);
        assert_eq!(guest.screen, Screen::Skiing);
        assert_eq!(guest.settings.weather_index, 2);
        assert_eq!(guest.snow_tune, SnowTuning::default());
        host.together(Action::Meet);
        frame(&mut host, &mut send, 0.2);
        assert_eq!(host.settings.weather_index, 2);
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
        guest.apply_command(UiCommand::GoHome);
        assert_eq!(guest.settings.place, TEST_HILL);
        assert_eq!(guest.settings.weather_index, 2);
        guest.apply_command(UiCommand::Back);
        guest.settings.show_fps = true;
        guest.settings_dirty = true;
        let store = MemoryStorage::default();
        guest.flush_settings(&store);
        let saved = UserSettings::load(&store);
        assert!(saved.show_fps);
        assert_eq!(saved.place, original.place);
        assert_eq!(saved.drops, original.drops);
        assert_eq!(saved.drop_index, 3);
        assert_eq!(saved.weather_index, original.weather_index);
        assert_eq!(saved.custom_weather.seed, 77);
        guest.apply_command(UiCommand::QuitToTitle);
        guest.apply_command(UiCommand::OpenTogether);
        guest.together(Action::Disconnect);
        assert_eq!(guest.settings.place, original.place);
        assert_eq!(guest.settings.drops, original.drops);
        assert_eq!(guest.settings.weather_index, original.weather_index);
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
                weather_index: 2,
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
            assert_eq!(guest.settings.drop_index, 1);
            assert_eq!(host.settings.drop_index, 0);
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
        assert_eq!(guest.settings.weather_index, 0, "menu selection only");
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
        assert_eq!(guest.settings.weather_index, 0);
        guest.start_recording().unwrap();
        guest.ride.advance(0.02, InputFrame::default());
        frame(&mut guest, &mut receive, 0.5);
        let tape = guest.ride.stop_recording().unwrap();
        guest.start_playback(tape).unwrap();
        frame(&mut guest, &mut receive, 0.6);
        assert!(guest.ride.is_playing_back());
        guest.ride.advance(0.05, InputFrame::default());
        frame(&mut guest, &mut receive, 0.7);
        assert_eq!(guest.settings.weather_index, 0);
        guest.apply_command(UiCommand::DropIn);
        frame(&mut guest, &mut receive, 0.8);
        assert_eq!(guest.settings.weather_index, 1);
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
            assert_eq!(guest.settings.weather_index, 0);
            assert!(!guest.company.as_ref().unwrap().line.contains("unlisted"));
        }
        hello(TEST_HILL, 3, target.world);
        guest.together(Action::Meet);
        frame(&mut guest, &mut net, 0.2);
        assert_eq!(guest.settings.weather_index, 3);
        guest.apply_command(UiCommand::QuitToTitle);
        guest.apply_command(UiCommand::OpenTogether);
        peer.happen(Event::Closed);
        guest.together(Action::Meet);
        frame(&mut guest, &mut net, 0.3);
        assert_eq!(guest.screen, Screen::Together);
        assert_eq!(guest.settings.weather_index, 0);
        assert!(!guest.lobby.group_guest());
        let company = guest.company.as_ref().unwrap();
        assert!(company.line.contains("left") && company.at.is_none());
        peer.happen(Event::Opened);
        frame(&mut guest, &mut net, 0.4);
        assert!(net.group_host().is_none());
        assert_eq!(guest.settings.weather_index, 0);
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
        assert_eq!(guest.settings.place, firn_world::HOME);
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
        assert_eq!(guest.settings.weather_index, 4);
        assert!(!guest.lobby.locks_snow_tuning());
    }

    #[test]
    fn custom_snow_requires_an_explicit_host_choice() {
        let mut host = hill();
        host.apply_command(UiCommand::SelectWeather(host.custom_weather_index()));
        host.apply_command(UiCommand::OpenTogether);
        host.together(Action::InternetHost);
        assert!(host.lobby.error.as_ref().unwrap().contains("preset"));
        assert_eq!(host.settings.weather_index, host.custom_weather_index());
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
        assert_eq!(host.settings.weather_index, 1);
        host.apply_command(UiCommand::SelectWeather(4));
        assert_eq!(host.settings.weather_index, 4);
        host.together(Action::Disconnect);
        assert_eq!(host.settings.weather_index, 1);
        assert!(!host.lobby.locks_snow_tuning());
    }
}
