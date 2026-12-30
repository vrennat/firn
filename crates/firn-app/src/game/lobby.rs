//! Joining a friend is a deliberate action on the title screen. The
//! native shell owns the socket. No addresses go into saved settings.
use super::*;
use crate::net::{Role, Way};

pub const HAS_TAILSCALE: bool = cfg!(any(target_os = "macos", target_os = "windows"));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Host,
    Address,
    Tailscale(Role),
    Key(char),
    Erase,
    Join,
    Meet,
    Disconnect,
}

pub const KEYS: [char; 11] = ['1', '2', '3', '4', '5', '6', '7', '8', '9', '.', '0'];
pub const ERASE: usize = KEYS.len();
pub const JOIN: usize = ERASE + 1;

#[derive(Default)]
pub struct Lobby {
    pub entering: bool,
    pub tailscale: Option<Role>,
    pub address: String,
    pub error: Option<String>,
    pub focus: usize,
    pub guest: bool,
    pending: Option<Way>,
    disconnect: bool,
}

impl Lobby {
    pub fn key(index: usize) -> Action {
        match index {
            JOIN => Action::Join,
            ERASE => Action::Erase,
            i => Action::Key(KEYS[i]),
        }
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
            *self = Self::default();
            return net.take().is_some();
        }
        let Some(way) = self.pending.take() else {
            return false;
        };
        if net.is_some() {
            return false;
        }
        match open(&way) {
            Ok(link) => {
                *net = Some(link);
                *self = Self {
                    guest: way.guest(),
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
    pub(super) fn open_together(&mut self) {
        if self.screen != Screen::Title || cfg!(target_arch = "wasm32") {
            return;
        }
        self.lobby.focus = 0;
        self.lobby.entering = false;
        self.lobby.tailscale = None;
        self.lobby.address.clear();
        self.lobby.error = None;
        self.play_ui(UiSound::Select);
        self.set_screen(Screen::Together);
    }

    pub(super) fn leave_lobby(&mut self) {
        self.play_ui(UiSound::Back);
        self.lobby.error = None;
        self.lobby.pending = None;
        if self.lobby.entering {
            self.lobby.entering = false;
            self.lobby.address.clear();
            self.lobby.focus = match self.lobby.tailscale.take() {
                Some(Role::Host) => 2,
                Some(Role::Join) => 3,
                None => 1,
            };
        } else {
            self.set_screen(Screen::Title);
        }
    }

    pub fn friends_menu(&self) -> Vec<MenuItem> {
        let item = |name, action, tone| MenuItem::new(name, UiCommand::Together(action), tone);
        if self.company.is_some() {
            vec![
                item("Meet at Bell House", Action::Meet, Tone::Normal)
                    .detail("Alderhorn   /   Bluebird powder"),
                item("Disconnect", Action::Disconnect, Tone::Danger),
            ]
        } else {
            let mut items = vec![
                item("Host a run", Action::Host, Tone::Normal)
                    .detail("Show your local address to share with a friend"),
                item("Join a friend", Action::Address, Tone::Normal)
                    .detail("Enter the address from their screen"),
            ];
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
            self.together(Lobby::key(self.lobby.focus));
        } else {
            let i = self.lobby.focus;
            self.lobby.focus = if a.up {
                if i == JOIN {
                    10
                } else if i < 3 {
                    JOIN
                } else {
                    i - 3
                }
            } else if a.down {
                if i == JOIN { 1 } else { (i + 3).min(JOIN) }
            } else if i < JOIN && (a.left || a.right) {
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
            Action::Host if !entering && !connected => self.lobby.pending = Some(Way::Host),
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
            Action::Key(ch) if entering => self.lobby.type_address(&ch.to_string()),
            Action::Erase if entering => {
                self.lobby.address.pop();
            }
            Action::Join if entering => {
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
            Action::Disconnect if connected => self.lobby.disconnect = true,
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
            for _ in 0..if role == Role::Host { 2 } else { 1 } {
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
