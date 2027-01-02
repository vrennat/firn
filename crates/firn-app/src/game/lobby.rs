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
    Network,
    BackToGroup,
    WaitForHost,
    CreateAndCopy,
    ShowCode,
    InternetHost,
    InternetJoin,
    CopyInvite,
    PasteInvite,
    TypeInvite,
    ReplaceInvite,
    Key(char),
    Erase,
    Join,
    Meet,
    NameFriend,
    Disconnect,
}

pub const KEYS: [char; 11] = ['1', '2', '3', '4', '5', '6', '7', '8', '9', '.', '0'];
pub const ERASE: usize = KEYS.len();
pub const JOIN: usize = ERASE + 1;
mod invite;
pub(crate) use invite::HEX;

struct Solo {
    place: String,
    drop: usize,
    weather: usize,
    snow: SnowTuning,
}

/// A local caption for the person on one private connection. It has no
/// relationship to a network address, account or saved skier.
#[derive(Default)]
pub(crate) struct Friend {
    pub name: String,
    pub landing: Option<crate::net::Landing>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Page {
    #[default]
    Private,
    Network,
    Public,
    Mismatch,
    Retry,
}

#[derive(Default)]
pub struct Lobby {
    pub(crate) page: Page,
    copy_on_arrival: bool,
    pub(crate) show_code: bool,
    pub(crate) friend: Option<Friend>,
    pub(crate) shared: bool,
    pub(crate) sky_ms: Option<u32>,
    pub(super) group: Option<group::Group>,
    pub(crate) seat: Option<u8>,
    pub(crate) public_skiers: Option<usize>,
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
    pub(crate) cursor: Option<usize>,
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
            settings.run.place.clone_from(&solo.place);
            settings.run.drop_index = solo.drop;
            settings.run.weather_index = solo.weather;
        }
    }

    pub fn key(index: usize) -> Action {
        match index {
            JOIN => Action::Join,
            ERASE => Action::Erase,
            i => Action::Key(KEYS[i]),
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

    /// Only the explicit create-and-copy request may write the clipboard
    /// on arrival. A replacement invite after a guest leaves must not.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn receive_invite(&mut self, invite: Option<&str>, copy: impl FnOnce(&str) -> bool) {
        if self.disconnect || self.invitation.as_deref() == invite {
            return;
        }
        self.invitation = invite.map(str::to_owned);
        self.copied = false;
        self.show_code = false;
        self.error = None;
        if self.host_invite().is_some() && std::mem::take(&mut self.copy_on_arrival) {
            self.copy_invite(copy);
        }
        self.focus = 0;
    }

    fn copy_invite(&mut self, copy: impl FnOnce(&str) -> bool) {
        let Some(code) = self.host_invite() else {
            return;
        };
        self.copied = copy(code);
        self.show_code = !self.copied;
        self.focus = 0;
        self.error =
            (!self.copied).then(|| "Copy failed. Read the code to your friend privately.".into());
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
            let retry = self.page == Page::Retry;

            *self = Self {
                page: if self.shared && error.is_some() {
                    Page::Public
                } else if self.page == Page::Mismatch || retry {
                    self.page
                } else {
                    Page::Private
                },
                entering: retry,
                invite_entry: retry.then(String::new),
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
                    copy_on_arrival: self.copy_on_arrival,
                    group: matches!(way, Way::InternetHost | Way::InternetJoin(_))
                        .then(|| group::Group::new(way.guest())),
                    shared: way == Way::Mountain,
                    pause_on_drop: way == Way::Mountain && pause_on_drop,
                    ..Self::default()
                };
                true
            }
            Err(e) => {
                self.copy_on_arrival = false;
                if matches!(way, Way::InternetJoin(_)) {
                    self.page = Page::Retry;
                    self.focus = 0;
                }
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
        self.lobby.public_skiers = net.public_skiers();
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
                place: self.settings.run.place.clone(),
                drop: self.settings.run.drop_index,
                weather: self.settings.run.weather_index,
                // Snow tuning is part of the shared world ID. A local F1 edit
                // must not put two skiers on different copies of Alderhorn.
                snow: std::mem::take(&mut self.snow_tune),
            });
            self.settings.run.place = firn_world::HOME.into();
            self.settings.run.drop_index = 0;
            self.settings.run.weather_index = 0;
            self.menus.gear_row = GearRow::Skis;
            self.begin_drop_in();
        }
    }

    pub(crate) fn forget_friend(&mut self) {
        self.lobby.friend = None;
        if let Some(editor) = &mut self.name_editor
            && editor.friend
        {
            // A Copy event still belongs to this frame's editor, even if
            // a reusable invitation just became visible behind it.
            editor.draft.clear();
            editor.finish = Some(name::Key::Cancel);
        }
    }

    pub(super) fn disconnect(&mut self) {
        self.forget_friend();
        self.leave_group();
        self.lobby.restore_solo(&mut self.settings);
        if let Some(solo) = self.lobby.solo.take() {
            self.snow_tune = solo.snow;
        }
        self.lobby.invitation = None;
        self.lobby.public_skiers = None;
        if self.lobby.shared {
            self.company = None;
        }
        self.lobby.disconnect = true;
    }

    pub(super) fn ride_online(&mut self) {
        if self.screen == Screen::Title && self.company.is_none() && HAS_MOUNTAIN {
            self.open_together();
            self.together(Action::Mountain);
        }
    }

    pub(super) fn open_together(&mut self) {
        if self.screen != Screen::Title || cfg!(target_arch = "wasm32") {
            return;
        }
        self.lobby.focus = 0;
        self.lobby.entering = false;
        self.lobby.tailscale = None;
        self.lobby.invite_entry = None;
        self.lobby.cursor = None;
        self.lobby.page = Page::Private;
        self.lobby.show_code = false;
        self.lobby.address.clear();
        self.lobby.error = None;
        self.play_ui(UiSound::Select);
        self.set_screen(Screen::Together);
    }

    pub(super) fn leave_lobby(&mut self) {
        self.play_ui(UiSound::Back);
        self.lobby.error = None;
        self.lobby.pending = None;
        self.lobby.copy_on_arrival = false;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.lobby.pause_on_drop = false;
        }
        if self.lobby.cursor.take().is_some() {
            self.lobby.invite_entry = Some(String::new());
            self.lobby.focus = 1;
        } else if self.lobby.entering {
            self.lobby.entering = false;
            self.lobby.address.clear();
            let action = if self.lobby.invite_entry.take().is_some() {
                self.lobby.page = Page::Private;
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
        } else if self.lobby.page == Page::Network && self.company.is_none() {
            self.lobby.page = Page::Private;
            self.lobby.focus = 2;
        } else {
            if self.lobby.shared && self.lobby.seat.is_none() {
                self.disconnect();
            }
            self.set_screen(Screen::Title);
        }
    }

    pub fn friends_menu(&self) -> Vec<MenuItem> {
        let item = |name, action, tone| MenuItem::new(name, UiCommand::Together(action), tone);
        if self.lobby.page == Page::Mismatch {
            return vec![item("Back to group", Action::BackToGroup, Tone::Normal)];
        }
        if let Some(code) = &self.lobby.invite_entry {
            return if code.len() == 32 {
                vec![
                    item("Join", Action::Join, Tone::Warm)
                        .detail("You’ll follow your friend onto the snow."),
                    item("Replace code", Action::ReplaceInvite, Tone::Normal),
                ]
            } else {
                vec![
                    item(
                        if self.lobby.error.is_some() {
                            "Paste again"
                        } else {
                            "Paste invite"
                        },
                        Action::PasteInvite,
                        Tone::Warm,
                    )
                    .detail(if cfg!(target_os = "macos") {
                        "⌘ V"
                    } else {
                        "Ctrl + V"
                    }),
                    item("Type the code", Action::TypeInvite, Tone::Normal),
                ]
            };
        }
        if self.company.is_some() {
            if self.lobby.shared && self.lobby.seat.is_none() {
                return vec![item("Disconnect", Action::Disconnect, Tone::Danger)];
            }
            let mut items = Vec::new();
            if self.lobby.rejoining() {
                items.push(MenuItem::new("Keep trying", UiCommand::None, Tone::Normal));
            } else if self.lobby.group_guest() {
                if self.lobby.waiting() {
                    items.push(MenuItem::new("Wait here", UiCommand::None, Tone::Normal));
                } else {
                    items.push(
                        item("Follow host", Action::WaitForHost, Tone::Normal)
                            .detail(self.group_detail()),
                    );
                }
            } else if self.lobby.group_active() {
                items.push(
                    item("Start skiing", Action::Meet, Tone::Normal).detail(self.group_detail()),
                );
            } else if !self.lobby.invited() {
                items.push(
                    item("Meet at Bell House", Action::Meet, Tone::Normal)
                        .detail("Alderhorn   /   Bluebird powder"),
                );
            }
            if self.lobby.host_invite().is_some() {
                let label = if self.lobby.copied {
                    "Copy again"
                } else if self.lobby.error.is_some() {
                    "Try again"
                } else {
                    "Copy invite"
                };
                let copy = item(label, Action::CopyInvite, Tone::Normal);
                if self.lobby.error.is_some() {
                    items.insert(0, copy);
                } else {
                    items.push(copy);
                }
                items.push(item(
                    if self.lobby.show_code {
                        "Hide code"
                    } else {
                        "Show code"
                    },
                    Action::ShowCode,
                    Tone::Normal,
                ));
            }
            if !self.lobby.shared
                && let Some(friend) = &self.lobby.friend
            {
                let caption = if self.note_open || friend.name.is_empty() {
                    "For trick messages on this device"
                } else {
                    &friend.name
                };
                items.push(item("Name friend", Action::NameFriend, Tone::Normal).detail(caption));
            }
            let leave = if self.lobby.rejoining() {
                "Stop trying and leave"
            } else if self.lobby.invited() {
                if self.lobby.guest {
                    "Leave group"
                } else {
                    "End group"
                }
            } else {
                "Disconnect"
            };
            let disconnect = if self.lobby.invited() {
                MenuItem::new(leave, UiCommand::Ask(Confirm::LeaveGroup), Tone::Danger)
            } else {
                item(leave, Action::Disconnect, Tone::Danger)
            };
            items.push(if self.lobby.shared {
                disconnect.detail("Choose solo weather and snow")
            } else {
                disconnect
            });
            items
        } else if self.lobby.page == Page::Public {
            vec![
                item("Try again", Action::Mountain, Tone::Warm)
                    .detail("Public Alderhorn   /   Start at Bell House"),
            ]
        } else if self.lobby.page == Page::Private && HAS_INTERNET {
            vec![
                item("Create and copy invite", Action::CreateAndCopy, Tone::Warm).detail(format!(
                    "Host on {}",
                    self.settings
                        .mountain()
                        .map_or("Test Hill", |m| m.name.as_str())
                )),
                item("Join a friend", Action::InternetJoin, Tone::Warm)
                    .detail("Paste or type a code to join their mountain."),
                item("Other ways to play", Action::Network, Tone::Normal).detail(
                    if HAS_TAILSCALE {
                        "Local network or Tailscale"
                    } else {
                        "Local network"
                    },
                ),
            ]
        } else {
            let mut items = vec![
                item("Host on this network", Action::Host, Tone::Normal)
                    .detail("Show your local address to share with a friend"),
                item("Join on this network", Action::Address, Tone::Normal)
                    .detail("Enter your friend’s local address"),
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
        } else if self.lobby.entering && (a.backspace || a.action_x) {
            self.together(Action::Erase);
        } else if self.lobby.cursor.is_some() {
            let focus = self.lobby.focus;
            if let Some(action) = self.lobby.invite_keys(a) {
                self.together(action);
            }
            if self.lobby.focus != focus {
                self.play_ui(UiSound::Move);
            }
        } else if !self.lobby.entering || self.lobby.invite_entry.is_some() {
            let items = self.friends_menu();
            let mut focus = self.lobby.focus;
            let cmd = self.step_list(&items, &mut focus, a);
            self.lobby.focus = focus;
            self.apply_command(cmd);
        } else if a.action_y {
            self.together(Action::Join);
        } else if a.confirm {
            self.together(Lobby::key(self.lobby.focus));
        } else {
            let i = self.lobby.focus;
            let join = JOIN;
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
                self.lobby.page = Page::Public;
                self.lobby.pending = Some(Way::Mountain);
            }
            Action::Host if !entering && !connected => self.lobby.pending = Some(Way::Host),
            Action::BackToGroup if !connected => {
                self.lobby.page = Page::Private;
                self.lobby.focus = 0;
            }
            Action::WaitForHost if connected && self.lobby.group_guest() => {
                self.lobby.follow_host();
                self.lobby.focus = 0;
            }
            Action::Network if !connected && !entering => {
                self.lobby.page = Page::Network;
                self.lobby.focus = 0;
            }
            Action::ShowCode if self.lobby.host_invite().is_some() => {
                self.lobby.show_code = !self.lobby.show_code;
            }
            Action::CreateAndCopy | Action::InternetHost
                if HAS_INTERNET && !entering && !connected =>
            {
                if let Some(reason) = self.unsupported_group_conditions() {
                    self.lobby.error = Some(reason.into());
                    return;
                }
                self.lobby.copy_on_arrival = action == Action::CreateAndCopy;
                self.lobby.pending = Some(Way::InternetHost);
            }
            Action::InternetJoin if HAS_INTERNET && !entering && !connected => {
                self.lobby.entering = true;
                self.lobby.invite_entry = Some(String::new());
                self.lobby.focus = 0;
            }
            Action::ReplaceInvite | Action::TypeInvite
                if entering && self.lobby.invite_entry.is_some() =>
            {
                self.lobby.invite_entry = Some(String::new());
                self.lobby.cursor = (action == Action::TypeInvite).then_some(0);
                self.lobby.focus = 0;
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
                if self.lobby.invite_entry.is_some() {
                    self.lobby.erase_digit();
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
                if self.settings.run.place != firn_world::HOME {
                    self.settings.choose_place(firn_world::HOME);
                }
                self.settings.run.drop_index = 0;
                self.settings.run.weather_index = 0;
                self.settings_dirty = true;
                self.begin_drop_in();
                return;
            }
            Action::NameFriend if connected && !self.lobby.shared => {
                let Some(friend) = &self.lobby.friend else {
                    return;
                };
                self.name_editor = Some(name::Editor::friend(&friend.name));
            }
            Action::Disconnect if connected && self.lobby.shared && self.lobby.seat.is_some() => {
                // Only an explicit departure from a joined mountain opens setup.
                // Back from setup belongs to the solo title, not the join list.
                self.disconnect();
                self.menus.custom_focus = 0;
                self.menus.title_focus = 0;
                self.set_screen(Screen::Title);
                self.apply_command(UiCommand::GoOverview);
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

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn online_join_is_explicit_and_the_pad_can_enter_and_clear_an_invite() {
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        game.apply_command(UiCommand::OpenTogether);
        // Paste is a separate, focused action.
        let up = MenuActions {
            up: true,
            ..Default::default()
        };
        let yes = MenuActions {
            confirm: true,
            ..Default::default()
        };
        game.step_together(MenuActions {
            down: true,
            ..Default::default()
        });
        let join_focus = game.lobby.focus;
        game.step_together(yes);
        assert_eq!(
            game.friends_menu()[game.lobby.focus].command,
            UiCommand::Together(Action::PasteInvite)
        );
        assert!(game.lobby.entering && game.lobby.address.is_empty());
        game.step_together(up);
        game.step_together(yes);
        game.step_together(up);
        game.step_together(yes);
        assert_eq!(game.lobby.invite_entry.as_deref(), Some("c"));
        game.step_together(MenuActions {
            action_x: true,
            ..Default::default()
        });
        assert_eq!(game.lobby.invite_entry.as_deref(), Some(""));
        game.step_together(MenuActions {
            action_y: true,
            ..Default::default()
        });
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
        assert_eq!(
            game.friends_menu()[game.lobby.focus].command,
            UiCommand::Together(Action::Join)
        );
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

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn creating_an_invite_copies_once_and_keeps_start_in_reach() {
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        game.apply_command(UiCommand::OpenTogether);
        game.step_together(MenuActions {
            confirm: true,
            ..Default::default()
        });
        let [mine, _other] = pretend::pair(
            &Rc::new(Cell::new(0.)),
            &(Rc::new(|_| 0.) as pretend::Delay),
        );
        let mut net = None;
        assert!(game.lobby.update(&mut net, |way| {
            assert!(matches!(way, Way::InternetHost));
            Ok(Net::new(Box::new(mine), "Waiting".into()))
        }));
        game.company = Some(Company {
            line: "Waiting".into(),
            at: None,
        });
        let code = "1234abcd".repeat(4);
        game.lobby.receive_invite(Some(&code), |text| text == code);
        assert!(game.lobby.copied && !game.lobby.show_code);
        let selected = |g: &GameSession| g.friends_menu()[g.lobby.focus].command.clone();
        assert_eq!(selected(&game), UiCommand::Together(Action::Meet));
        game.lobby.receive_invite(Some(&code), |_| unreachable!());
        game.together(Action::ShowCode);
        assert!(game.lobby.show_code);
        game.lobby.receive_invite(None, |_| unreachable!());
        assert_eq!(selected(&game), UiCommand::Together(Action::Meet));
        game.lobby
            .receive_invite(Some(&"d".repeat(32)), |_| unreachable!());
        assert!(!game.lobby.copied && !game.lobby.show_code);
        game.lobby.copy_invite(|_| false);
        assert!(game.lobby.show_code);
        assert_eq!(selected(&game), UiCommand::Together(Action::CopyInvite));
        game.lobby.copy_invite(|_| true);
        assert_eq!(selected(&game), UiCommand::Together(Action::Meet));
    }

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
        g.settings.run.drop_index = 6;
        g.settings.run.weather_index = 3;
        nav(&mut g, |a| a.confirm = true);
        assert_eq!(g.settings.run.weather_index, 0);
        assert_eq!(g.settings.run.drop_index, 0);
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
        for (role, row) in [(Role::Host, 2), (Role::Join, 3)] {
            // Direct connections are in a menu of their own, below the invitations.
            for _ in 0..2 {
                nav(&mut g, |a| a.down = true);
            }
            nav(&mut g, |a| a.confirm = true);
            for _ in 0..row {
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
        }
    }
}
