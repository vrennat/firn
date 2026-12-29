//! One local guest. The skier stays in view while the two games connect.
use super::*;
use crate::game::lobby::{Action, JOIN, Lobby};

pub(super) fn draw(
    ctx: &egui::Context,
    t: &UiTheme,
    g: &mut GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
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
    let title = if entry {
        "Join a friend"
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
        let help = if device == InputDevice::KeyboardMouse {
            "Type or paste your friend’s address."
        } else {
            "Enter the address on your friend’s screen."
        };
        text(48., help, 17., t.text_muted());
        let display = Rect::from_min_size(origin + vec2(0., 87.) * s, vec2(width, 52. * s));
        bg.rect_filled(display, 4., t.well());
        let (address, font, ink) = if g.lobby.address.is_empty() {
            (
                "Host address",
                FontId::proportional(18. * s),
                t.text_muted(),
            )
        } else {
            (
                g.lobby.address.as_str(),
                FontId::monospace(23. * s),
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
        egui::Area::new(egui::Id::unique("join_keys"))
            .fade_in(false)
            .fixed_pos(origin + vec2(0., 190.) * s)
            .default_size(vec2(width, 254. * s))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = vec2(5., 5.) * s;
                let moved = pointer_moved(ui);
                for row in 0..4 {
                    ui.horizontal(|ui| {
                        for col in 0..3 {
                            let i = row * 3 + col;
                            let key = Lobby::key(i);
                            let name = if let Action::Key(ch) = key {
                                ch.to_string()
                            } else {
                                "Erase".to_owned()
                            };
                            let response = action_button(
                                ui,
                                t,
                                vec2((width - 10. * s) / 3., 43. * s),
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
                let join = action_button(ui, t, vec2(width, 47. * s), "Join", focus == JOIN, s);
                if moved && join.hovered() || join.clicked() {
                    focus = JOIN;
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
            "Join",
            UiCommand::Together(Action::Join),
        ));
    } else {
        let status = g
            .company
            .as_ref()
            .map_or("One friend on the same local network.", |c| c.line.as_str());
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
        let mut focus = g.lobby.focus;
        egui::Area::new(egui::Id::unique("together_choices"))
            .fade_in(false)
            .fixed_pos(origin + vec2(-14., 112.) * s)
            .default_size(vec2(width + 24. * s, 138. * s))
            .show(ctx, |ui| {
                command = menu_list(
                    ui,
                    t,
                    &menu,
                    &mut focus,
                    vec2(width + 24. * s, 138. * s),
                    62. * s,
                    s,
                );
            });
        g.lobby.focus = focus;
        if connected {
            text(
                281.,
                "Back lets you choose another run. Your session stays open until you disconnect or quit.",
                16.,
                t.text_muted(),
            );
        } else if menu
            .get(focus)
            .is_some_and(|item| item.command == UiCommand::Together(Action::Host))
        {
            text(
                281.,
                "Anyone on this network can join. Use a network you trust.",
                18.,
                t.accent(),
            );
        }
        if let Some(error) = &g.lobby.error {
            text(394., error, 16., t.accent_alert());
        }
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
    let (_, bounds) = warning(&mut game).expect("warn before starting a host");
    assert!(Rect::from_min_size(Pos2::ZERO, size).contains_rect(bounds));
    game.lobby.focus = 1;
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
    click_label(&ctx, &mut game, size, "Ski together");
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
    click(&mut game, "Ski together");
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
    assert_eq!(game.lobby.focus, 1);
    assert!(!game.lobby.entering);
}
