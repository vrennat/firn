//! Going online is a deliberate action on the title screen. The
//! native shell owns the socket. No addresses go into saved settings.
use super::*;
use crate::net::{Role, Way};

pub use crate::net::{HAS_INTERNET, HAS_MOUNTAIN, HAS_TAILSCALE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Mountain,
    Host,
    Address,
    Tailscale(Role),
    InternetHost,
    InternetJoin,
    CopyInvite,
    PasteInvite,
    Key(char),
    Erase,
    Join,
    Meet,
    Disconnect,
}

pub const KEYS: [char; 11] = ['1', '2', '3', '4', '5', '6', '7', '8', '9', '.', '0'];
pub const ERASE: usize = KEYS.len();
pub const JOIN: usize = ERASE + 1;
const HEX: &[u8; 16] = b"1234567890abcdef";
const PASTE: usize = HEX.len() + 1;
const CODE_JOIN: usize = PASTE + 1;

/// Going online temporarily selects a common start and conditions.
/// These choices don't replace the player's offline defaults on disk.
struct Solo {
    place: String,
    drop: usize,
    weather: usize,
    snow: SnowTuning,
}

#[derive(Default)]
pub struct Lobby {
    pub(crate) shared: bool,
    pub(super) group: Option<group::Group>,
    pub(crate) seat: Option<u8>,
    pub(crate) locations: Vec<DVec3>,
    pub(crate) riders: Vec<(u8, DVec3)>,
    solo: Option<Solo>,
    /// Focus was lost before the online start could be paused.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) pause_on_drop: bool,
    pub entering: bool,
    pub tailscale: Option<Role>,
    pub address: String,
    /// Supplied only while waiting for an invited guest.
    pub invitation: Option<String>,
    pub(crate) invite_entry: Option<String>,
    pub(crate) copied: bool,
    pub error: Option<String>,
    pub focus: usize,
    pub guest: bool,
    pending: Option<Way>,
    disconnect: bool,
}

impl Lobby {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn mountain_requested(&self) -> bool {
        self.shared || self.pending == Some(Way::Mountain)
    }

    /// F1 snow editing and A/B slots replace the snow used by a preset.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn locks_snow_tuning(&self) -> bool {
        self.mountain_requested()
            || self.group_active()
            || matches!(self.pending, Some(Way::InternetHost | Way::InternetJoin(_)))
    }

    pub(super) fn restore_solo(&self, settings: &mut UserSettings) {
        if let Some(group) = &self.group {
            group.restore(settings);
        }
        if let Some(solo) = &self.solo {
            settings.place.clone_from(&solo.place);
            settings.drop_index = solo.drop;
            settings.weather_index = solo.weather;
        }
    }

    pub(crate) fn submit(&self) -> usize {
        if self.invite_entry.is_some() {
            CODE_JOIN
        } else {
            JOIN
        }
    }

    pub(crate) fn entry_key(&self, index: usize) -> Action {
        if self.invite_entry.is_some() {
            return match index {
                CODE_JOIN => Action::Join,
                PASTE => Action::PasteInvite,
                i if i == HEX.len() => Action::Erase,
                i => Action::Key(char::from(HEX[i])),
            };
        }
        Self::key(index)
    }

    pub fn key(index: usize) -> Action {
        match index {
            JOIN => Action::Join,
            ERASE => Action::Erase,
            i => Action::Key(KEYS[i]),
        }
    }

    /// Keep the bearer code out of the address field and settings. An
    /// invalid paste cannot leave a previous invite ready for submission.
    pub(crate) fn enter_invite(&mut self, input: &str, paste: bool) {
        let Some(code) = &mut self.invite_entry else {
            return;
        };
        let text = input.trim();
        if paste {
            code.clear();
            self.focus = PASTE;
            if Way::internet_join(text).is_err() {
                self.error = Some("Paste the 32 characters from your friend’s invite.".into());
                return;
            }
        } else if code.len().saturating_add(text.len()) > 32
            || !text.bytes().all(|b| b.is_ascii_hexdigit())
        {
            self.error = Some("Use 32 characters, 0–9 and A–F.".into());
            return;
        }
        code.extend(text.chars().map(|ch| ch.to_ascii_lowercase()));
        self.error = None;
        if code.len() == 32 {
            self.focus = CODE_JOIN;
        }
    }

    pub(crate) fn host_invite(&self) -> Option<&str> {
        self.invitation.as_deref().filter(|code| {
            HAS_INTERNET
                && !self.guest
                && code.len() == 32
                && code.bytes().all(|b| b.is_ascii_hexdigit())
        })
    }

    fn copy_invite(&mut self, copy: impl FnOnce(&str) -> bool) {
        let Some(code) = self.host_invite() else {
            return;
        };
        self.copied = copy(code);
        self.error = (!self.copied).then(|| "Couldn’t copy. Share the code shown above.".into());
    }

    /// Keypad or direct typing. A connection always takes a separate action.
    pub fn type_address(&mut self, text: &str) {
        let text = text.trim();
        if text.len() > 15 - self.address.len()
            || !text.bytes().all(|c| c.is_ascii_digit() || c == b'.')
        {
            self.error = Some("Use just the four numbers and the dots.".into());
            return;
        }
        self.address.push_str(text);
        self.error = None;
    }

    /// A host shares one address. Pasting it replaces any partial typing
    /// without queueing a connection or putting the address in settings.
    pub(crate) fn paste_address(&mut self, text: &str) {
        let text = text.trim();
        if text.parse::<std::net::Ipv4Addr>().is_err() {
            self.error = Some("Couldn’t paste. The address is unchanged.".into());
            return;
        }
        self.address = text.to_owned();
        self.error = None;
        self.focus = JOIN;
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn update(
        &mut self,
        net: &mut Option<crate::net::Net>,
        open: impl FnOnce(&Way) -> Result<crate::net::Net, String>,
    ) -> bool {
        if self.disconnect {
            let error = self.error.take();
            *self = Self {
                error,
                ..Self::default()
            };
            return net.take().is_some();
        }
        let Some(way) = self.pending.take() else {
            return false;
        };
        if net.is_some() {
            return false;
        }
        let pause_on_drop = std::mem::take(&mut self.pause_on_drop);
        match open(&way) {
            Ok(link) => {
                *net = Some(link);
                *self = Self {
                    guest: way.guest(),
                    group: matches!(way, Way::InternetHost | Way::InternetJoin(_))
                        .then(|| group::Group::new(way.guest())),
                    shared: way == Way::Mountain,
                    pause_on_drop: way == Way::Mountain && pause_on_drop,
                    ..Self::default()
                };
                true
            }
            Err(e) => {
                self.error = Some(e);
                false
            }
        }
    }
}

impl GameSession {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn shared_arrival(&mut self, net: &crate::net::Net) {
        self.lobby.riders.clear();
        if !self.lobby.disconnect {
            self.lobby.riders.extend(net.map_skiers(self.ride.ground()));
        }
        self.map.check_rider(&self.lobby.riders);
        if !self.lobby.shared {
            return;
        }
        if self.lobby.seat.is_none()
            && !self.lobby.disconnect
            && let Some(reason) = net.failure()
        {
            self.lobby.error = Some(reason.into());
            self.disconnect();
            self.company = None;
            return;
        }
        self.lobby.locations.clear();
        self.lobby.locations.extend(net.mountain_positions());
        if self.lobby.disconnect {
            return;
        }
        // A replacement seat changes the next start, never the current run
        // or the solo settings captured on the first arrival.
        if self.lobby.seat.is_some() {
            if let Some(seat) = net.seat() {
                self.lobby.seat = Some(seat);
            } else {
                // Follow is suspended during a pause or a photo.
                self.ride.part();
            }
        } else if self.screen == Screen::Together
            && !self.note_open
            && let Some(seat) = net.seat()
        {
            self.lobby.seat = Some(seat);
            self.lobby.solo = Some(Solo {
                place: self.settings.place.clone(),
                drop: self.settings.drop_index,
                weather: self.settings.weather_index,
                // Snow tuning is part of the shared world ID. A local F1 edit
                // must not put two skiers on different copies of Alderhorn.
                snow: std::mem::take(&mut self.snow_tune),
            });
            self.settings.place = firn_world::HOME.into();
            self.settings.drop_index = 0;
            self.settings.weather_index = 0;
            self.begin_drop_in();
        }
    }

    fn disconnect(&mut self) {
        self.leave_group();
        self.lobby.restore_solo(&mut self.settings);
        if let Some(solo) = self.lobby.solo.take() {
            self.snow_tune = solo.snow;
        }
        self.lobby.invitation = None;
        self.lobby.disconnect = true;
    }

    pub(super) fn open_together(&mut self) {
        if self.screen != Screen::Title || cfg!(target_arch = "wasm32") {
            return;
        }
        self.lobby.focus = 0;
        self.lobby.entering = false;
        self.lobby.tailscale = None;
        self.lobby.invite_entry = None;
        self.lobby.copied = false;
        self.lobby.address.clear();
        self.lobby.error = None;
        self.play_ui(UiSound::Select);
        self.set_screen(Screen::Together);
    }

    pub(super) fn leave_lobby(&mut self) {
        self.play_ui(UiSound::Back);
        self.lobby.error = None;
        self.lobby.pending = None;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.lobby.pause_on_drop = false;
        }
        if self.lobby.entering {
            self.lobby.entering = false;
            self.lobby.address.clear();
            let action = if self.lobby.invite_entry.take().is_some() {
                Action::InternetJoin
            } else {
                self.lobby
                    .tailscale
                    .take()
                    .map_or(Action::Address, Action::Tailscale)
            };
            self.lobby.focus = self
                .friends_menu()
                .iter()
                .position(|item| item.command == UiCommand::Together(action))
                .unwrap_or_default();
        } else {
            if self.lobby.shared && self.lobby.seat.is_none() {
                self.disconnect();
            }
            self.set_screen(Screen::Title);
        }
    }

    pub fn friends_menu(&self) -> Vec<MenuItem> {
        let item = |name, action, tone| MenuItem::new(name, UiCommand::Together(action), tone);
        if self.company.is_some() {
            if self.lobby.shared && self.lobby.seat.is_none() {
                return vec![item("Disconnect", Action::Disconnect, Tone::Danger)];
            }
            let mut items = Vec::new();
            if self.lobby.host_invite().is_some() {
                items.push(
                    item("Copy invite", Action::CopyInvite, Tone::Warm)
                        .detail("Share privately with one friend"),
                );
            }
            if self.lobby.group_active() {
                let label = if self.lobby.guest {
                    "Join the host"
                } else {
                    "Start skiing"
                };
                items.push(item(label, Action::Meet, Tone::Normal).detail(self.group_detail()));
            } else if !self.lobby.invited() {
                items.push(
                    item("Meet at Bell House", Action::Meet, Tone::Normal)
                        .detail("Alderhorn   /   Bluebird powder"),
                );
            }
            items.push(item("Disconnect", Action::Disconnect, Tone::Danger));
            items
        } else {
            let mut items = vec![
                item("Host a run", Action::Host, Tone::Normal)
                    .detail("Show your local address to share with a friend"),
                item("Join a friend", Action::Address, Tone::Normal)
                    .detail("Enter your friend’s local network address"),
            ];
            if HAS_MOUNTAIN {
                items.insert(
                    0,
                    item("Go online", Action::Mountain, Tone::Warm)
                        .detail("Shared Alderhorn   /   Start at Bell House"),
                );
            }
            if HAS_TAILSCALE {
                items.extend([
                    item(
                        "Host with Tailscale",
                        Action::Tailscale(Role::Host),
                        Tone::Normal,
                    )
                    .detail("Allow only your friend’s Tailscale address"),
                    item(
                        "Join with Tailscale",
                        Action::Tailscale(Role::Join),
                        Tone::Normal,
                    )
                    .detail("Enter the host’s Tailscale address"),
                ]);
            }
            if HAS_INTERNET {
                items.extend([
                    item("Create invite", Action::InternetHost, Tone::Warm)
                        .detail("Private online game for two"),
                    item("Use invite", Action::InternetJoin, Tone::Warm)
                        .detail("Paste or enter your friend’s invite"),
                ]);
            }
            items
        }
    }

    pub(super) fn step_together(&mut self, a: MenuActions) {
        if a.back && !(a.backspace && self.lobby.entering) {
            self.leave_lobby();
        } else if !self.lobby.entering {
            let items = self.friends_menu();
            let mut focus = self.lobby.focus;
            let cmd = self.step_list(&items, &mut focus, a);
            self.lobby.focus = focus;
            self.apply_command(cmd);
        } else if a.backspace || a.action_x {
            self.together(Action::Erase);
        } else if a.action_y {
            self.together(Action::Join);
        } else if a.confirm {
            self.together(self.lobby.entry_key(self.lobby.focus));
        } else {
            let i = self.lobby.focus;
            let join = self.lobby.submit();
            self.lobby.focus = if a.up {
                if i == join {
                    join - 2
                } else if i < 3 {
                    join
                } else {
                    i - 3
                }
            } else if a.down {
                if i == join { 1 } else { (i + 3).min(join) }
            } else if i < join && (a.left || a.right) {
                i / 3 * 3 + (i + if a.left { 2 } else { 1 }) % 3
            } else {
                i
            };
            if i != self.lobby.focus {
                self.play_ui(UiSound::Move);
            }
        }
    }

    pub(super) fn together(&mut self, action: Action) {
        if self.screen != Screen::Together || self.lobby.pending.is_some() || self.lobby.disconnect
        {
            return;
        }
        let connected = self.company.is_some();
        let entering = self.lobby.entering && !connected;
        self.lobby.error = None;
        match action {
            Action::Mountain if HAS_MOUNTAIN && !entering && !connected => {
                self.lobby.pending = Some(Way::Mountain);
            }
            Action::Host if !entering && !connected => self.lobby.pending = Some(Way::Host),
            Action::InternetHost if HAS_INTERNET && !entering && !connected => {
                if let Some(reason) = self.unsupported_group_conditions() {
                    self.lobby.error = Some(reason.into());
                    return;
                }
                self.lobby.pending = Some(Way::InternetHost);
            }
            Action::InternetJoin if HAS_INTERNET && !entering && !connected => {
                self.lobby.entering = true;
                self.lobby.invite_entry = Some(String::new());
                self.lobby.focus = PASTE;
            }
            Action::CopyInvite if connected => self.lobby.copy_invite(crate::clipboard::copy),
            Action::PasteInvite if entering && self.lobby.invite_entry.is_some() => {
                self.lobby
                    .enter_invite(&crate::clipboard::paste().unwrap_or_default(), true);
            }
            Action::Address | Action::Tailscale(_) if !entering && !connected => {
                self.lobby.tailscale = match action {
                    Action::Tailscale(role) if HAS_TAILSCALE => Some(role),
                    Action::Tailscale(_) => return,
                    _ => None,
                };
                self.lobby.entering = true;
                self.lobby.focus = 0;
                self.lobby.address.clear();
            }
            Action::Key(ch) if entering && self.lobby.invite_entry.is_some() => {
                self.lobby.enter_invite(&ch.to_string(), false);
            }
            Action::Key(ch) if entering => self.lobby.type_address(&ch.to_string()),
            Action::Erase if entering => {
                if let Some(code) = &mut self.lobby.invite_entry {
                    code.pop();
                } else {
                    self.lobby.address.pop();
                }
            }
            Action::Join if entering && self.lobby.invite_entry.is_none() => {
                if self.lobby.address.parse::<std::net::Ipv4Addr>().is_err() {
                    let mut parts = self.lobby.address.split('.');
                    let help = if parts.clone().count() != 4 || parts.clone().any(str::is_empty) {
                        "Enter four numbers separated by dots."
                    } else if parts.any(|p| p.len() > 1 && p.starts_with('0')) {
                        "Remove the leading zeros."
                    } else {
                        "Each number must be between 0 and 255."
                    };
                    self.lobby.error = Some(help.into());
                    return;
                }
                self.lobby.pending = Some(match self.lobby.tailscale {
                    Some(role) => match Way::tailscale(role, &self.lobby.address) {
                        Ok(way) => way,
                        Err(text) => {
                            self.lobby.error = Some(text.into());
                            return;
                        }
                    },
                    None => Way::Join(self.lobby.address.clone()),
                });
            }
            Action::Join if entering => {
                let Some(code) = &mut self.lobby.invite_entry else {
                    return;
                };
                match Way::internet_join(code) {
                    Ok(way) => {
                        code.clear();
                        self.lobby.pending = Some(way);
                    }
                    Err(text) => {
                        self.lobby.error = Some(text.into());
                        return;
                    }
                }
            }
            Action::Meet if connected && self.lobby.group.is_some() => {
                self.meet_group();
                return;
            }
            Action::Meet if connected => {
                // The two machines may have last visited different worlds.
                if self.settings.place != firn_world::HOME {
                    self.settings.choose_place(firn_world::HOME);
                }
                self.settings.drop_index = 0;
                self.settings.weather_index = 0;
                self.settings_dirty = true;
                self.begin_drop_in();
                return;
            }
            Action::Disconnect if connected => self.disconnect(),
            _ => return,
        }
        self.play_ui(UiSound::Select);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::net::{Company, Net, pretend};
    use std::{cell::Cell, rc::Rc};

    #[cfg(any(feature = "grpc", target_os = "macos", target_os = "windows"))]
    #[test]
    fn online_join_is_explicit_and_the_pad_can_enter_and_clear_an_invite() {
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        game.apply_command(UiCommand::OpenTogether);
        // Wrapping up lands on Use invite. Paste is a separate, focused action.
        let up = MenuActions {
            up: true,
            ..Default::default()
        };
        let yes = MenuActions {
            confirm: true,
            ..Default::default()
        };
        game.step_together(up);
        let join_focus = game.lobby.focus;
        game.step_together(yes);
        assert_eq!(game.lobby.entry_key(game.lobby.focus), Action::PasteInvite);
        assert!(game.lobby.entering && game.lobby.address.is_empty());
        game.step_together(up);
        game.step_together(yes);
        assert_eq!(game.lobby.invite_entry.as_deref(), Some("e"));
        game.step_together(MenuActions {
            action_x: true,
            ..Default::default()
        });
        assert_eq!(game.lobby.invite_entry.as_deref(), Some(""));
        game.step_together(MenuActions {
            action_y: true,
            ..Default::default()
        });
        assert!(game.lobby.error.is_some());
        assert!(!game.lobby.update(&mut None, |_| unreachable!()));
        let code = "Ab3C".repeat(8);
        for invalid in ["192.0.2.2", "code", &"a".repeat(33), &"g".repeat(32)] {
            game.lobby.enter_invite(&code, true);
            game.lobby.enter_invite(invalid, true);
            assert!(game.lobby.error.is_some());
            assert_eq!(game.lobby.invite_entry.as_deref(), Some(""));
            game.together(Action::Join);
            assert!(!game.lobby.update(&mut None, |_| unreachable!()));
        }
        game.lobby.enter_invite(&code, true);
        assert!(!game.lobby.update(&mut None, |_| unreachable!()));
        game.step_together(yes);
        game.apply_command(UiCommand::Back);
        assert!(!game.lobby.update(&mut None, |_| unreachable!()));
        assert!(game.lobby.invite_entry.is_none());
        assert_eq!(game.lobby.focus, join_focus);
        game.step_together(yes);
        for ch in code.chars() {
            game.together(Action::Key(ch));
        }
        assert_eq!(game.lobby.entry_key(game.lobby.focus), Action::Join);
        game.step_together(yes);
        assert_eq!(game.lobby.invite_entry.as_deref(), Some(""));
        let clock = Rc::new(Cell::new(0.));
        let delay: pretend::Delay = Rc::new(|_| 0.004);
        let [mine, _other] = pretend::pair(&clock, &delay);
        assert!(game.lobby.update(&mut None, |way| {
            assert!(way.guest() && way == &Way::internet_join(&code).unwrap());
            Ok(Net::new(Box::new(mine), "Joining".into()))
        }));
        assert!(game.lobby.guest && game.lobby.invite_entry.is_none());
        assert!(!game.lobby.entering && game.lobby.address.is_empty());
    }

    #[cfg(any(feature = "grpc", target_os = "macos", target_os = "windows"))]
    #[test]
    fn online_host_shows_only_the_active_invite() {
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        game.apply_command(UiCommand::OpenTogether);
        game.together(Action::InternetHost);
        let clock = Rc::new(Cell::new(0.));
        let delay: pretend::Delay = Rc::new(|_| 0.004);
        let [mine, _other] = pretend::pair(&clock, &delay);
        let mut link = None;
        assert!(game.lobby.update(&mut link, |way| {
            assert!(matches!(way, Way::InternetHost));
            Ok(Net::new(Box::new(mine), "Waiting".into()))
        }));
        assert!(!game.lobby.guest);
        game.company = Some(Company {
            line: "Waiting".into(),
            at: None,
        });
        let can_copy = |g: &GameSession| {
            g.friends_menu()
                .iter()
                .any(|item| item.command == UiCommand::Together(Action::CopyInvite))
        };
        assert!(!can_copy(&game));
        game.lobby.invitation = Some("abc".into());
        assert!(!can_copy(&game));
        game.lobby.invitation = Some("b".repeat(32));
        assert!(can_copy(&game));
        let mut clipboard = String::new();
        game.lobby.copy_invite(|code| {
            clipboard.push_str(code);
            true
        });
        assert!(game.lobby.copied);
        assert!(game.lobby.invitation.as_deref() == Some(clipboard.as_str()));
        game.lobby.copy_invite(|_| false);
        assert!(!game.lobby.copied && game.lobby.error.is_some());
        game.lobby.invitation = None;
        assert!(!can_copy(&game));
        game.lobby.copy_invite(|_| unreachable!());
        assert!(!game.lobby.copied);
        game.lobby.invitation = Some("a".repeat(32));
        game.together(Action::Disconnect);
        assert!(!can_copy(&game));
        assert!(game.lobby.update(&mut link, |_| unreachable!()));
        assert!(link.is_none() && game.lobby.invitation.is_none());
    }

    #[test]
    fn host_is_explicit_and_errors_can_be_retried_without_a_restart() {
        let mut g = GameSession::new_sync(UserSettings::default(), false).unwrap();
        let mut link = None;
        g.apply_command(UiCommand::OpenTogether);
        assert!(!g.lobby.update(&mut link, |_| unreachable!()));
        g.apply_command(UiCommand::Together(Action::Host));
        assert!(!g.lobby.update(&mut link, |way| {
            assert_eq!(*way, Way::Host);
            Err("port busy".into())
        }));
        assert_eq!(g.lobby.error.as_deref(), Some("port busy"));
        assert!(!g.lobby.update(&mut link, |_| unreachable!()));
        g.apply_command(UiCommand::Together(Action::Host));
        g.apply_command(UiCommand::Back);
        assert!(!g.lobby.update(&mut link, |_| unreachable!()));
        assert_eq!(g.screen, Screen::Title);
    }

    #[test]
    fn joining_needs_an_address_and_leaving_releases_the_link() {
        let mut g = GameSession::new_sync(UserSettings::default(), true).unwrap();
        let mut link = None;
        g.apply_command(UiCommand::OpenTogether);
        g.apply_command(UiCommand::Together(Action::Address));
        let nav = |g: &mut GameSession, set: fn(&mut MenuActions)| {
            let mut a = MenuActions::default();
            set(&mut a);
            g.step_frame(0.016, InputFrame::default(), DVec2::ZERO, a);
        };
        nav(&mut g, |a| a.right = true);
        nav(&mut g, |a| a.confirm = true);
        assert_eq!(g.lobby.address, "2");
        nav(&mut g, |a| a.action_x = true);
        assert!(g.lobby.address.is_empty());
        g.lobby.type_address("192.0.2.999");
        nav(&mut g, |a| a.action_y = true);
        assert!(g.lobby.error.is_some());
        for _ in 0..3 {
            nav(&mut g, |a| {
                a.back = true;
                a.backspace = true;
            });
        }
        g.lobby.type_address("18");
        assert_eq!(g.lobby.address, "192.0.2.18");
        assert!(!g.lobby.update(&mut link, |_| unreachable!()));
        nav(&mut g, |a| a.action_y = true);
        let clock = Rc::new(Cell::new(0.));
        let delay: pretend::Delay = Rc::new(|_| 0.004);
        let [mine, _other] = pretend::pair(&clock, &delay);
        assert!(g.lobby.update(&mut link, |w| {
            assert_eq!(*w, Way::Join("192.0.2.18".into()));
            Ok(Net::new(Box::new(mine), "waiting".into()))
        }));
        assert!(link.is_some() && g.lobby.guest && g.lobby.address.is_empty());
        g.company = Some(Company {
            line: "waiting".into(),
            at: None,
        });
        g.settings.drop_index = 6;
        g.settings.weather_index = 3;
        nav(&mut g, |a| a.confirm = true);
        assert_eq!(g.settings.weather_index, 0);
        assert_eq!(g.settings.drop_index, 0);
        assert_eq!(g.screen, Screen::Skiing);
        g.screen = Screen::Title;
        g.apply_command(UiCommand::OpenTogether);
        nav(&mut g, |a| a.down = true);
        nav(&mut g, |a| a.confirm = true);
        assert!(g.lobby.update(&mut link, |_| unreachable!()));
        assert!(!g.lobby.guest && link.is_none());
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    #[test]
    fn tailscale_pad_needs_a_role_the_peers_address_and_explicit_confirmation() {
        let mut g = GameSession::new_sync(UserSettings::default(), false).unwrap();
        g.apply_command(UiCommand::OpenTogether);
        let nav = |g: &mut GameSession, set: fn(&mut MenuActions)| {
            let mut a = MenuActions::default();
            set(&mut a);
            g.step_frame(0.016, InputFrame::default(), DVec2::ZERO, a);
        };
        for role in [Role::Host, Role::Join] {
            for _ in 0..if role == Role::Host {
                2 + usize::from(HAS_MOUNTAIN)
            } else {
                1
            } {
                nav(&mut g, |a| a.down = true);
            }
            nav(&mut g, |a| a.confirm = true);
            assert_eq!(g.lobby.tailscale, Some(role));
            assert!(g.lobby.entering && g.lobby.pending.is_none());
            g.lobby.paste_address("192.168.0.5");
            nav(&mut g, |a| a.action_y = true);
            assert!(g.lobby.error.is_some() && g.lobby.pending.is_none());
            g.lobby.paste_address("100.81.3.4");
            assert!(g.lobby.pending.is_none());
            nav(&mut g, |a| a.action_y = true);
            assert_eq!(
                g.lobby.pending,
                Some(Way::tailscale(role, "100.81.3.4").unwrap())
            );
            nav(&mut g, |a| a.back = true);
            assert!(!g.lobby.update(&mut None, |_| unreachable!()));
            assert!(!g.lobby.entering && g.lobby.tailscale.is_none());

            let focus = g.lobby.focus;
            nav(&mut g, |a| a.confirm = true);
            g.lobby.paste_address("100.81.3.4");
            nav(&mut g, |a| a.confirm = true);
            let clock = Rc::new(Cell::new(0.));
            let delay: pretend::Delay = Rc::new(|_| 0.004);
            let [mine, _other] = pretend::pair(&clock, &delay);
            let mut link = None;
            assert!(g.lobby.update(&mut link, |way| {
                assert_eq!(*way, Way::tailscale(role, "100.81.3.4").unwrap());
                Ok(Net::new(Box::new(mine), "waiting".into()))
            }));
            assert!(link.is_some());
            assert_eq!(g.lobby.guest, role == Role::Join);
            assert!(g.lobby.address.is_empty() && g.lobby.tailscale.is_none());
            g.lobby.focus = focus;
        }
    }
}
