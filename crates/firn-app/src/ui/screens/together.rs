//! Shared mountain and private groups. The skier stays in view while the two games connect.
use super::*;
use crate::game::lobby::{Action, HAS_INTERNET, HAS_TAILSCALE, JOIN};
use crate::net::Role;

pub(super) fn draw(
    ctx: &egui::Context,
    t: &UiTheme,
    g: &mut GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    // The first pass with Feedback open is the saved picture. Don't
    // paint credentials or let this keypad read the note editor's events.
    if g.note_open {
        return UiCommand::None;
    }
    let room = ctx.content_rect();
    let s = scale.min(room.height() / 605.).min(room.width() / 930.);
    let (panel, bg) = paint_left_scrim(ctx, "together_scrim", 448. * s);
    let origin = panel.min + vec2(42. - t.slide_offset(g.transition_t, 1.), 38.) * s;
    let width = 365. * s;
    let text = |y, value: &str, size, ink| {
        let galley = bg.layout(value.to_owned(), FontId::proportional(size * s), ink, width);
        bg.galley(origin + vec2(0., y) * s, galley, ink);
    };
    let entry = g.lobby.entering;
    let connected = g.company.is_some();
    let online = g.lobby.invite_entry.is_some();
    let join_key = g.lobby.submit();
    let role = g.lobby.tailscale;
    let submit = if role == Some(Role::Host) {
        "Host"
    } else {
        "Join"
    };
    let title = if online {
        "Use invite"
    } else if entry {
        match role {
            Some(Role::Host) => "Host with Tailscale",
            Some(Role::Join) => "Join with Tailscale",
            None => "Join a friend",
        }
    } else {
        "Ski together"
    };
    text(0., title, 31., t.text_primary());
    let mut command = UiCommand::None;
    let mut actions = vec![
        (PromptGlyph::Navigate, "Choose", UiCommand::None),
        (PromptGlyph::Confirm, "Select", UiCommand::None),
    ];
    if entry {
        ctx.input(|i| {
            for e in &i.events {
                match e {
                    egui::Event::Paste(value) if online => g.lobby.enter_invite(value, true),
                    egui::Event::Text(value) if online => {
                        if value.bytes().any(|b| b.is_ascii_hexdigit()) {
                            g.lobby.enter_invite(value, false);
                            g.lobby.focus = join_key;
                        }
                    }
                    egui::Event::Paste(value) => g.lobby.paste_address(value),
                    egui::Event::Text(value)
                        if value.chars().any(|ch| ch.is_ascii_digit() || ch == '.') =>
                    {
                        g.lobby.type_address(value);
                        g.lobby.focus = JOIN;
                    }
                    _ => {}
                }
            }
        });
        let help = if online {
            "Paste or enter the 32-character invite.\nCloudflare relays gameplay for up to 1 hour."
        } else if role.is_some() {
            "Enter your friend’s Tailscale IPv4 address."
        } else if device == InputDevice::KeyboardMouse {
            "Type or paste your friend’s address."
        } else {
            "Enter the address on your friend’s screen."
        };
        text(45., help, if online { 16. } else { 17. }, t.text_muted());
        let display = Rect::from_min_size(origin + vec2(0., 87.) * s, vec2(width, 52. * s));
        bg.rect_filled(display, 4., t.well());
        let value = g.lobby.invite_entry.as_deref().unwrap_or(&g.lobby.address);
        let (address, font, ink) = if value.is_empty() {
            (
                if online {
                    "Invite code"
                } else if role.is_some() {
                    "Friend’s Tailscale IP"
                } else {
                    "Host address"
                },
                FontId::proportional(18. * s),
                t.text_muted(),
            )
        } else {
            (
                value,
                FontId::monospace(if online { 17. } else { 23. } * s),
                t.text_primary(),
            )
        };
        bg.text(display.center(), Align2::CENTER_CENTER, address, font, ink);
        // Keep validation next to the entry, with room for wrapped network
        // errors. The keys don't move when correcting an invalid address.
        if let Some(error) = &g.lobby.error {
            bg.rect_stroke(
                display,
                4.,
                Stroke::new(1.4 * s, t.accent_alert()),
                egui::StrokeKind::Inside,
            );
            text(146., error, 15., t.accent_alert());
        }
        let mut focus = g.lobby.focus;
        egui::Area::new(egui::Id::unique("join_keys").with(online))
            .fade_in(false)
            .fixed_pos(origin + vec2(0., 190.) * s)
            .default_size(vec2(width, 254. * s))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = vec2(5., 5.) * s;
                let moved = pointer_moved(ui);
                for row in 0..join_key / 3 {
                    ui.horizontal(|ui| {
                        for col in 0..3 {
                            let i = row * 3 + col;
                            let key = g.lobby.entry_key(i);
                            let name = match key {
                                Action::Key(ch) => ch.to_string(),
                                Action::PasteInvite => "Paste".to_owned(),
                                _ => "Erase".to_owned(),
                            };
                            let response = action_button(
                                ui,
                                t,
                                vec2((width - 10. * s) / 3., if online { 33. } else { 43. } * s),
                                &name,
                                i == focus,
                                s,
                            );
                            if moved && response.hovered() || response.clicked() {
                                focus = i;
                            }
                            if response.clicked() {
                                command = UiCommand::Together(key);
                            }
                        }
                    });
                }
                ui.add_space(5. * s);
                let join = action_button(ui, t, vec2(width, 47. * s), submit, focus == join_key, s);
                if moved && join.hovered() || join.clicked() {
                    focus = join_key;
                }
                if join.clicked() {
                    command = UiCommand::Together(Action::Join);
                }
            });
        g.lobby.focus = focus;
        actions.push((
            PromptGlyph::ActionX,
            "Erase",
            UiCommand::Together(Action::Erase),
        ));
        actions.push((
            PromptGlyph::ActionY,
            submit,
            UiCommand::Together(Action::Join),
        ));
    } else {
        let invite = g.lobby.host_invite().filter(|_| connected);
        let intro = if crate::net::HAS_MOUNTAIN {
            "Shared mountain or one friend"
        } else if HAS_INTERNET {
            "Local network, Tailscale or Internet."
        } else if HAS_TAILSCALE {
            "Two players on a local network or Tailscale."
        } else {
            "One friend on the same local network."
        };
        let status = if let Some(code) = invite {
            let display = Rect::from_min_size(origin + vec2(0., 87.) * s, vec2(width, 52. * s));
            bg.rect_filled(display, 4., t.well());
            bg.text(
                display.center(),
                Align2::CENTER_CENTER,
                code,
                FontId::monospace(17. * s),
                t.text_primary(),
            );
            if g.lobby.copied {
                "Invite copied"
            } else {
                "Your private invite"
            }
        } else {
            g.company.as_ref().map_or(intro, |c| c.line.as_str())
        };
        text(
            49.,
            status,
            if connected { 20. } else { 17. },
            if connected {
                t.accent()
            } else {
                t.text_muted()
            },
        );
        let menu = g.friends_menu();
        let compact = menu.len() > 4;
        let top = if invite.is_some() {
            154.
        } else if compact {
            82.
        } else {
            112.
        };
        let menu_height = menu.len() as f32
            * if menu.len() > 6 {
                45.
            } else if compact {
                52.
            } else {
                68.
            };
        let height = menu_height * s;
        let hint_y = top + menu_height + 10.;
        let mut focus = g.lobby.focus;
        egui::Area::new(egui::Id::unique("together_choices"))
            .fade_in(false)
            .fixed_pos(origin + vec2(-14., top) * s)
            .default_size(vec2(width + 24. * s, height))
            .show(ctx, |ui| {
                command = menu_list(
                    ui,
                    t,
                    &menu,
                    &mut focus,
                    vec2(width + 24. * s, height),
                    62. * s,
                    s,
                );
            });
        if invite.is_some() {
            if command == UiCommand::None && ctx.input(|i| i.events.contains(&egui::Event::Copy)) {
                command = UiCommand::Together(Action::CopyInvite);
            }
            text(
                hint_y,
                if crate::net::HAS_MOUNTAIN {
                    "One friend at a time. Reuse this invite for 15 minutes between guests. The group lasts up to 1 hour."
                } else {
                    "Only the first person with this invite can join. It expires in 2 minutes. Cloudflare relays gameplay for up to 1 hour."
                },
                16.,
                t.text_muted(),
            );
        } else if connected && g.lobby.shared {
            let status = if g.lobby.seat.is_some() {
                "Everyone shares Bluebird powder. Choose a run or meet another skier on the map."
            } else {
                "You’ll start at Bell House when connected. Back cancels."
            };
            text(281., status, 16., t.text_muted());
        } else if connected {
            text(
                281.,
                "Back lets you choose another run. Your session stays open until you disconnect or quit.",
                16.,
                t.text_muted(),
            );
        } else if menu
            .get(focus)
            .is_some_and(|item| item.command == UiCommand::Together(Action::Mountain))
        {
            text(
                hint_y,
                "Public for up to 16. Cloudflare shares your skier and tracks with others. No names or chat.",
                16.,
                t.accent(),
            );
        } else if menu
            .get(focus)
            .is_some_and(|item| item.command == UiCommand::Together(Action::Host))
        {
            text(
                hint_y,
                "Anyone on this network can join. Use a network you trust.",
                18.,
                t.accent(),
            );
        } else if menu
            .get(focus)
            .is_some_and(|item| matches!(item.command, UiCommand::Together(Action::Tailscale(_))))
        {
            text(
                hint_y,
                "Join the same Tailscale network. Each player enters the other’s Tailscale IPv4 address.",
                17.,
                t.accent(),
            );
        } else if menu.get(focus).is_some_and(|item| {
            matches!(
                item.command,
                UiCommand::Together(Action::InternetHost | Action::InternetJoin)
            )
        }) {
            text(
                hint_y,
                if crate::net::HAS_MOUNTAIN {
                    "One guest at a time. A free spot waits 15 minutes.\nCloudflare relays gameplay for up to 1 hour."
                } else {
                    "One friend can join within 2 minutes.\nCloudflare relays gameplay for up to 1 hour."
                },
                17.,
                t.accent(),
            );
        }
        if let Some(error) = &g.lobby.error {
            text(457., error, 16., t.accent_alert());
        }
        g.lobby.focus = focus;
    }
    actions.push((PromptGlyph::Back, "Back", UiCommand::Back));
    let bar = action_bar(ctx, t, device, g.pad_style(), &actions, s);
    if bar != UiCommand::None { bar } else { command }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn only_host_shows_the_network_warning_before_selection() {
    let mut game = GameSession::new_sync(Default::default(), false).unwrap();
    game.apply_command(UiCommand::OpenTogether);
    let ctx = egui::Context::default();
    let size = vec2(800., 450.);
    let warning = |game: &mut GameSession| {
        painted(&ctx, game, size, vec![])
            .0
            .into_iter()
            .find(|(text, _)| text == "Anyone on this network can join. Use a network you trust.")
    };
    game.lobby.focus = usize::from(crate::net::HAS_MOUNTAIN);
    let (_, bounds) = warning(&mut game).expect("warn before starting a host");
    assert!(Rect::from_min_size(Pos2::ZERO, size).contains_rect(bounds));
    game.lobby.focus += 1;
    assert!(warning(&mut game).is_none());
    game.apply_command(UiCommand::Together(Action::Address));
    assert!(game.lobby.entering);
    assert!(warning(&mut game).is_none());
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn the_address_pad_takes_clicks_and_text_on_a_small_screen() {
    let mut game = GameSession::new_sync(Default::default(), false).unwrap();
    game.settings.reduced_motion = true;
    let ctx = egui::Context::default();
    let size = vec2(960., 540.);
    click_label(&ctx, &mut game, size, "Private group");
    click_label(&ctx, &mut game, size, "Join a friend");
    click_label(&ctx, &mut game, size, "1");
    click_label(&ctx, &mut game, size, "9");
    painted(
        &ctx,
        &mut game,
        size,
        vec![egui::Event::Text("2.0.2.11".into())],
    );
    assert_eq!(game.lobby.address, "192.0.2.11");
    click_label(&ctx, &mut game, size, "Erase");
    assert_eq!(game.lobby.address, "192.0.2.1");
    click_label(&ctx, &mut game, size, "Back");
    assert!(!game.lobby.entering);
    assert_eq!(game.screen, Screen::Together);
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn pasting_a_hosts_address_replaces_partial_typing_and_waits_for_join() {
    let mut game = GameSession::new_sync(Default::default(), false).unwrap();
    game.settings.reduced_motion = true;
    let ctx = egui::Context::default();
    let size = vec2(960., 540.);
    let click = |g: &mut GameSession, text| click_label(&ctx, g, size, text);
    click(&mut game, "Private group");
    click(&mut game, "Join a friend");
    click(&mut game, "1");
    click(&mut game, "9");
    let paste = |g: &mut GameSession, text: &str| {
        painted(&ctx, g, size, vec![egui::Event::Paste(text.into())]);
    };
    paste(&mut game, "192.0.2.14\n");
    assert_eq!(game.lobby.address, "192.0.2.14");
    assert_eq!(game.lobby.focus, JOIN);
    assert!(!game.lobby.update(&mut None, |_| unreachable!()));
    click(&mut game, "Erase");
    paste(&mut game, "not an address");
    assert_eq!(game.lobby.address, "192.0.2.1");
    assert!(game.lobby.error.is_some());
    assert!(!game.lobby.update(&mut None, |_| unreachable!()));
    paste(&mut game, " 192.0.2.29 ");
    assert!(game.lobby.error.is_none());
    assert_eq!(game.lobby.address, "192.0.2.29");
    assert!(!game.lobby.update(&mut None, |_| unreachable!()));
    click(&mut game, "Join");
    let mut asked = false;
    game.lobby.update(&mut None, |way| {
        asked = true;
        assert_eq!(*way, crate::net::Way::Join("192.0.2.29".into()));
        Err("Host unavailable".into())
    });
    assert!(asked);
    assert_eq!(game.lobby.address, "192.0.2.29");
    assert_eq!(game.lobby.error.as_deref(), Some("Host unavailable"));
    click(&mut game, "Back");
    assert_eq!(game.lobby.focus, 1 + usize::from(crate::net::HAS_MOUNTAIN));
    assert!(!game.lobby.entering);
}

#[cfg(all(test, any(target_os = "macos", target_os = "windows")))]
#[test]
fn compact_tailscale_choices_and_keypad_work_for_both_input_families() {
    use crate::net::Way;
    let mut g = GameSession::new_sync(Default::default(), false).unwrap();
    g.settings.reduced_motion = true;
    g.apply_command(UiCommand::OpenTogether);
    let size = vec2(800., 450.);
    let bounds = Rect::from_min_size(Pos2::ZERO, size);
    let ctx = egui::Context::default();
    for (i, title, submit, role) in [
        (2, "Host with Tailscale", "Host", Role::Host),
        (3, "Join with Tailscale", "Join", Role::Join),
    ] {
        let i = i + usize::from(crate::net::HAS_MOUNTAIN);
        g.lobby.focus = i;
        for device in [InputDevice::KeyboardMouse, InputDevice::Gamepad] {
            let paint = |g: &mut GameSession| {
                painted_by(&ctx, g, size, vec![], |ctx, theme, g, s| {
                    draw(ctx, theme, g, device, s)
                })
                .0
            };
            paint(&mut g);
            let words = paint(&mut g);
            let find = |t: &str| {
                words
                    .iter()
                    .find(|(s, _)| s.starts_with(t))
                    .unwrap_or_else(|| panic!("missing {t}"))
                    .1
            };
            let warning = find("Join the same Tailscale");
            assert!(bounds.contains_rect(warning));
            assert!(find("Enter the host’s Tailscale").bottom() < warning.top());
            assert!(bounds.contains_rect(find(title)));
        }
        click_label(&ctx, &mut g, size, title);
        assert_eq!(g.lobby.tailscale, Some(role));
        assert!(!g.lobby.update(&mut None, |_| unreachable!()));
        painted(
            &ctx,
            &mut g,
            size,
            vec![egui::Event::Text("100.82.11.23".into())],
        );
        assert_eq!(g.lobby.focus, JOIN);
        assert!(!g.lobby.update(&mut None, |_| unreachable!()));
        click_label(&ctx, &mut g, size, submit);
        let mut requested = false;
        g.lobby.update(&mut None, |way| {
            requested = true;
            assert_eq!(*way, Way::tailscale(role, "100.82.11.23").unwrap());
            Err("Check Tailscale is on and use your friend’s Tailscale IPv4.".into())
        });
        assert!(requested);
        for device in [InputDevice::KeyboardMouse, InputDevice::Gamepad] {
            let words = painted_by(&ctx, &mut g, size, vec![], |ctx, theme, g, s| {
                draw(ctx, theme, g, device, s)
            })
            .0;
            let find = |t: &str| {
                words
                    .iter()
                    .find(|(s, _)| s.starts_with(t))
                    .unwrap_or_else(|| panic!("missing {t}"))
                    .1
            };
            assert!(
                words
                    .iter()
                    .any(|(t, r)| t == "1" && find("Check Tailscale").bottom() < r.top())
            );
            assert!(bounds.contains_rect(find(submit)));
        }
        click_label(&ctx, &mut g, size, "Back");
        assert!(g.lobby.address.is_empty());
        assert_eq!(g.lobby.focus, i);
    }
}

#[cfg(all(
    test,
    any(
        all(feature = "grpc", not(target_arch = "wasm32")),
        target_os = "macos",
        target_os = "windows"
    )
))]
#[test]
fn online_invites_fit_the_small_screen_and_paste_never_starts_a_connection() {
    let mut game = GameSession::new_sync(Default::default(), false).unwrap();
    game.settings.reduced_motion = true;
    let ctx = egui::Context::default();
    let size = vec2(800., 450.);
    let bounds = Rect::from_min_size(Pos2::ZERO, size);
    let code = "1a92bf03".repeat(4);
    game.apply_command(UiCommand::OpenTogether);
    game.lobby.focus = game.friends_menu().len() - 1;
    for device in [InputDevice::KeyboardMouse, InputDevice::Gamepad] {
        let paint = |g: &mut GameSession| {
            painted_by(&ctx, g, size, vec![], |ctx, t, g, s| {
                draw(ctx, t, g, device, s)
            })
            .0
        };
        paint(&mut game);
        let words = paint(&mut game);
        let bounds_of = |prefix: &str| words.iter().find(|(t, _)| t.starts_with(prefix)).unwrap().1;
        let (prefix, wait) = if crate::net::HAS_MOUNTAIN {
            ("One guest at a time", "15 minutes")
        } else {
            ("One friend can join", "2 minutes")
        };
        let disclosure = bounds_of(prefix);
        assert!(bounds.contains_rect(disclosure));
        assert!(words.iter().any(|(text, _)| text.contains(wait)
            && text.contains("Cloudflare")
            && text.contains("1 hour")));
        assert!(bounds_of("Paste or enter").bottom() < disclosure.top());
        assert!(bounds.contains_rect(bounds_of("Create invite")));
    }
    click_label(&ctx, &mut game, size, "Use invite");
    click_label(&ctx, &mut game, size, "a");
    painted(&ctx, &mut game, size, vec![egui::Event::Text("Be2".into())]);
    assert_eq!(game.lobby.invite_entry.as_deref(), Some("abe2"));
    painted(
        &ctx,
        &mut game,
        size,
        vec![egui::Event::Paste(format!(" {}\n", code.to_uppercase()))],
    );
    assert_eq!(game.lobby.invite_entry.as_deref(), Some(code.as_str()));
    assert!(!game.lobby.update(&mut None, |_| unreachable!()));
    let words = painted(&ctx, &mut game, size, vec![]).0;
    let find = |name: &str| words.iter().find(|(t, _)| t == name).unwrap().1;
    let join = find("Join");
    assert!(find(&code).bottom() < find("1").top());
    let info = words
        .iter()
        .find(|(text, _)| text.starts_with("Paste or enter"))
        .unwrap()
        .1;
    assert!(info.bottom() < find(&code).top());
    assert!(bounds.contains_rect(join));
    assert!(find("Paste").bottom() < join.top());
    assert_eq!(
        click_at(&ctx, &mut game, size, find("Paste").center()),
        UiCommand::Together(Action::PasteInvite)
    );
    click_label(&ctx, &mut game, size, "Join");
    let mut asked = false;
    game.lobby.update(&mut None, |way| {
        asked = true;
        assert!(way.guest());
        Err("Invite expired. Ask your friend for another.".into())
    });
    assert!(asked);
    assert!(
        !painted(&ctx, &mut game, size, vec![])
            .0
            .iter()
            .any(|(s, _)| s == &code)
    );
    click_label(&ctx, &mut game, size, "Back");
    game.company = Some(crate::net::Company {
        line: "Waiting".into(),
        at: None,
    });
    game.lobby.invitation = Some(code.clone());
    painted(&ctx, &mut game, size, vec![]);
    let words = painted(&ctx, &mut game, size, vec![]).0;
    let find = |name: &str| words.iter().find(|(t, _)| t == name).unwrap().1;
    assert!(bounds.contains_rect(find(&code)));
    assert!(find(&code).bottom() < find("Copy invite").top());
    assert_eq!(
        click_at(&ctx, &mut game, size, find("Copy invite").center()),
        UiCommand::Together(Action::CopyInvite)
    );
    let copy = |g: &mut GameSession| painted(&ctx, g, size, vec![egui::Event::Copy]).1;
    assert_eq!(copy(&mut game), UiCommand::Together(Action::CopyInvite));
    game.lobby.invitation = None;
    assert_eq!(copy(&mut game), UiCommand::None);
    let words = painted(&ctx, &mut game, size, vec![]).0;
    assert!(!words.iter().any(|(s, _)| s == &code || s == "Copy invite"));
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn lobby_feedback_picture_excludes_invites_and_endpoints() {
    let mut game = GameSession::new_sync(Default::default(), false).unwrap();
    game.settings.reduced_motion = true;
    let ctx = egui::Context::default();
    let mut leaks = Vec::new();
    let mut check = |game: &mut GameSession, source, secret: &str| {
        let visible = |g: &mut GameSession| {
            painted(&ctx, g, vec2(960., 540.), vec![])
                .0
                .iter()
                .any(|(text, _)| text.contains(secret))
        };
        assert!(visible(game), "missing live {source}");
        game.note_open = true;
        if visible(game) {
            leaks.push(source);
        }
        game.note_open = false;
        assert!(visible(game), "lost live {source}");
    };
    let address = "192.0.2.77";
    let code = "102abcdf".repeat(4);
    game.apply_command(UiCommand::OpenTogether);
    game.apply_command(UiCommand::Together(Action::Address));
    game.lobby.type_address(address);
    check(&mut game, "address", address);
    game.apply_command(UiCommand::Back);
    if HAS_INTERNET {
        game.apply_command(UiCommand::Together(Action::InternetJoin));
        game.lobby.enter_invite(&code, true);
        check(&mut game, "guest", &code);
        game.apply_command(UiCommand::Back);
    }
    game.company = Some(crate::net::Company {
        line: format!("Waiting at {address}"),
        at: None,
    });
    check(&mut game, "lobby status", address);
    if HAS_INTERNET {
        game.lobby.invitation = Some(code.clone());
        check(&mut game, "host", &code);
    }
    game.apply_command(UiCommand::Back);
    check(&mut game, "partner status", address);
    assert!(leaks.is_empty(), "feedback draws {leaks:?}");
}

#[cfg(all(test, feature = "grpc", not(target_arch = "wasm32")))]
#[test]
fn public_join_is_first_explicit_and_disclosed_on_a_small_screen() {
    let mut game = GameSession::new_sync(Default::default(), false).unwrap();
    game.settings.reduced_motion = true;
    let ctx = egui::Context::default();
    let size = vec2(800., 450.);
    let bounds = Rect::from_min_size(Pos2::ZERO, size);
    game.apply_command(UiCommand::OpenTogether);
    assert_eq!(
        game.friends_menu()[game.lobby.focus].command,
        UiCommand::Together(Action::Mountain)
    );
    assert!(!game.lobby.update(&mut None, |_| unreachable!()));
    for device in [InputDevice::KeyboardMouse, InputDevice::Gamepad] {
        let paint = |g: &mut GameSession| {
            painted_by(&ctx, g, size, vec![], |ctx, theme, g, s| {
                draw(ctx, theme, g, device, s)
            })
            .0
        };
        paint(&mut game);
        let words = paint(&mut game);
        let find = |prefix: &str| {
            words
                .iter()
                .find(|(s, _)| s.starts_with(prefix))
                .unwrap_or_else(|| panic!("missing {prefix}"))
                .1
        };
        let notice = find("Public for up to 16");
        for label in [
            "Go online",
            "Shared Alderhorn",
            "Create invite",
            "Use invite",
            "Paste or enter",
        ] {
            let row = find(label);
            assert!(
                bounds.contains_rect(row) && row.bottom() < notice.top(),
                "{label} {row:?} {notice:?}"
            );
        }
        assert!(bounds.contains_rect(notice));
        assert!(notice.bottom() < find("Back").top());
    }
    game.apply_command(UiCommand::Back);
    painted(&ctx, &mut game, size, vec![]);
    let words = painted(&ctx, &mut game, size, vec![]).0;
    assert!(
        words
            .iter()
            .any(|(s, r)| s.contains("Cloudflare relays") && bounds.contains_rect(*r))
    );
    assert!(!game.lobby.mountain_requested());
    click_label(&ctx, &mut game, size, "Ride with others");
    assert!(game.lobby.mountain_requested());
    let mut attempted = false;
    game.lobby.update(&mut None, |way| {
        attempted = true;
        assert_eq!(*way, crate::net::Way::Mountain);
        Err("Can’t connect. Try again.".into())
    });
    assert!(attempted);
    let words = painted(&ctx, &mut game, size, vec![]).0;
    let find = |prefix: &str| words.iter().find(|(s, _)| s.starts_with(prefix)).unwrap().1;
    let error = find("Can’t connect.");
    assert!(bounds.contains_rect(error));
    assert!(find("Public for up to 16").bottom() < error.top());
    assert!(error.bottom() < find("Back").top());
}
