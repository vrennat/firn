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
    let s = scale.min(room.height() / 638.).min(room.width() / 620.);
    let (panel, bg) = paint_left_scrim(ctx, "together_scrim", 515. * s);
    let origin = panel.min + vec2(50. - t.slide_offset(g.transition_t, 1.), 42.) * s;
    let width = 353. * s;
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
    text(0., "Alderhorn   /   Local network", 16., t.accent());
    text(32., title, 37., t.text_primary());
    let mut command = UiCommand::None;
    let mut actions = vec![
        (PromptGlyph::Navigate, "Choose", UiCommand::None),
        (PromptGlyph::Confirm, "Select", UiCommand::None),
    ];
    if entry {
        ctx.input(|i| {
            for e in &i.events {
                if let egui::Event::Text(value) | egui::Event::Paste(value) = e
                    && value.chars().any(|ch| ch.is_ascii_digit() || ch == '.')
                {
                    g.lobby.type_address(value);
                    g.lobby.focus = JOIN;
                }
            }
        });
        text(
            94.,
            "Enter the address on your friend’s screen.",
            17.,
            t.text_muted(),
        );
        let display = Rect::from_min_size(origin + vec2(0., 136.) * s, vec2(width, 56. * s));
        bg.rect_filled(display, 4., t.well());
        let (address, ink) = if g.lobby.address.is_empty() {
            ("Host address", t.text_muted())
        } else {
            (g.lobby.address.as_str(), t.text_primary())
        };
        bg.text(
            display.center(),
            Align2::CENTER_CENTER,
            address,
            FontId::proportional(25. * s),
            ink,
        );
        let mut focus = g.lobby.focus;
        egui::Area::new(egui::Id::unique("join_keys"))
            .fade_in(false)
            .fixed_pos(origin + vec2(0., 202.) * s)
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
                            if moved && response.hovered() {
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
                if moved && join.hovered() {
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
            .map_or("One friend on the same home network.", |c| c.line.as_str());
        text(
            101.,
            status,
            18.,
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
            .fixed_pos(origin + vec2(-13., 188.) * s)
            .show(ctx, |ui| {
                command = menu_list(
                    ui,
                    t,
                    &menu,
                    &mut focus,
                    vec2(width + 26. * s, 124. * s),
                    54. * s,
                    s,
                );
            });
        g.lobby.focus = focus;
        if connected {
            text(339., "Bell House   /   Bluebird powder", 19., t.accent());
            text(
                376.,
                "Meet on the same snow at the bell, or go back and choose a run. You’ll stay connected until you disconnect or quit.",
                17.,
                t.text_muted(),
            );
        } else {
            text(337., "Use a trusted network", 19., t.accent());
            text(
                374.,
                "Hosting shows your local address. Anyone on this network can take the open spot. Share the address with your friend.",
                17.,
                t.text_muted(),
            );
        }
    }
    if let Some(error) = &g.lobby.error {
        text(468., error, 16., t.accent_alert());
    }
    actions.push((PromptGlyph::Back, "Back", UiCommand::Back));
    let bar = action_bar(ctx, t, device, g.pad_style(), &actions, s);
    if bar != UiCommand::None { bar } else { command }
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
