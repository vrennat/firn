use super::*;
mod conditions;
mod gear;
pub(super) mod summary;

pub(super) fn draw_overview(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &mut GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();
    // The two fixed bars share a scale even in a short, wide window.
    let scale = scale.min(screen.height() / 575.).min(screen.width() / 880.);
    let slide = theme.slide_offset(session.transition_t, scale);
    let (start_label, back_label) = match session.overview_return.back {
        Screen::MountainMap => ("Drop in", "Map"),
        Screen::Pause => ("Apply & restart", "Cancel"),
        _ => ("Drop in", "Title"),
    };
    let mut cmd = UiCommand::None;

    let panel_w = (447.0 * scale).min(screen.width() * 0.45);
    let panel_x = screen.left() + 24.0 * scale - slide;
    let panel_y = screen.top() + 20.0 * scale;
    let panel_h = screen.height() - 98.0 * scale;
    let frame_rect = Rect::from_min_size(pos2(panel_x, panel_y), vec2(panel_w, panel_h));

    session.camera.overview_layout(
        screen.aspect_ratio(),
        (panel_w + 24. * scale) / screen.width().max(1.),
    );

    // The map selects the line. Here the player can see the actual conditions.
    let (_, bg) = paint_left_scrim(ctx, "overview_panel_bg", panel_w + 24. * scale);
    egui::Area::new(egui::Id::unique("overview_panel"))
        .fade_in(false)
        .fixed_pos(pos2(panel_x + 16.0 * scale, panel_y + 14.0 * scale))
        .default_size(vec2(panel_w - 32.0 * scale, panel_h - 28.0 * scale))
        .show(ctx, |ui| {
            let inner_w = panel_w - 32.0 * scale;
            ui.spacing_mut().item_spacing.y = (4.0 * scale).round_ui();
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            ui.set_min_height(panel_h - 28.0 * scale);

            let (header, _) =
                ui.allocate_exact_size(vec2(inner_w, 36. * scale), egui::Sense::hover());
            let place = session
                .settings
                .mountain()
                .map_or("Test Hill", |m| m.name.as_str());
            let width = inner_w - 20. * scale;
            let title = ui.painter().layout_no_wrap(
                place.to_owned(),
                FontId::proportional(26. * scale),
                theme.text_primary(),
            );
            let fit = (width / title.size().x).min(1.);
            ui.painter().text(
                header.left_center() + vec2(12. * scale, 0.),
                Align2::LEFT_CENTER,
                place,
                FontId::proportional(26. * scale * fit),
                theme.text_primary(),
            );
            ui.add_space(6. * scale);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = (6.0 * scale).round_ui();
                for tab in OverviewTab::ALL {
                    if tab_button(
                        ui,
                        theme,
                        tab.label(),
                        session.menus.overview_tab == tab,
                        scale,
                    )
                    .clicked()
                    {
                        cmd = UiCommand::SelectOverviewTab(tab);
                    }
                }
            });
            ui.add_space(10.0 * scale);

            // Scrollable tab body leaving room for the fixed action footer.
            let scroll = std::mem::take(&mut session.menus.scroll_to_focus);
            let summary_w = inner_w - 39. * scale;
            let summary_h = 62. * scale;
            let body_h = panel_h - 126. * scale - summary_h;
            let picked = match session.menus.overview_tab {
                OverviewTab::Conditions => {
                    conditions::draw(ui, theme, session, body_h, scroll, scale)
                }
                OverviewTab::GearAndLight => gear::draw(ui, theme, session, device, body_h, scale),
            };
            if picked != UiCommand::None {
                cmd = picked;
            }

            let summary = Rect::from_min_size(
                pos2(
                    panel_x + 30. * scale,
                    frame_rect.bottom() - summary_h - 8. * scale,
                ),
                vec2(summary_w, summary_h),
            );
            summary::draw(&bg, theme, session, summary, scale);
        });

    let choose = match session.menus.overview_tab {
        OverviewTab::GearAndLight => Some((PromptGlyph::Vertical, "Row")),
        OverviewTab::Conditions if session.lobby.shared => None,
        OverviewTab::Conditions if session.menus.custom_focus > 0 => {
            Some((PromptGlyph::Navigate, "Adjust"))
        }
        _ => Some((PromptGlyph::Navigate, "Choose")),
    };
    let mut actions = Vec::with_capacity(6);
    actions.extend([
        (PromptGlyph::Confirm, start_label, UiCommand::DropIn),
        (PromptGlyph::ActionY, "Scout", UiCommand::ScoutDrop),
        (PromptGlyph::Tabs, "Section", UiCommand::None),
    ]);
    if let Some((glyph, label)) = choose {
        actions.push((glyph, label, UiCommand::None));
    }
    actions.extend([
        (PromptGlyph::ActionX, "Settings", UiCommand::OpenSettings),
        (PromptGlyph::Back, back_label, UiCommand::Back),
    ]);
    let action = action_bar(ctx, theme, device, session.pad_style(), &actions, scale);
    if action != UiCommand::None {
        return action;
    }

    cmd
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::settings::{TEST_HILL, UiSize, UserSettings};

    #[test]
    fn setup_shows_only_actions_available_on_the_shared_mountain() {
        let mut game = GameSession::new_sync(Default::default(), false).unwrap();
        game.screen = Screen::Overview;
        game.menus.overview_tab = OverviewTab::Conditions;
        let ctx = egui::Context::default();
        let size = vec2(800., 450.);
        game.settings.ui.ui_size = UiSize::Large;
        for shared in [false, true, false] {
            game.lobby.shared = shared;
            painted(&ctx, &mut game, size, vec![]);
            let (texts, _) = painted(&ctx, &mut game, size, vec![]);
            let has = |label: &str| texts.iter().any(|(s, _)| s == label);
            assert!(has(&game.weather_presets[0].name));
            assert_eq!(has("Custom"), !shared);
            assert_eq!(has("Choose"), !shared);
            assert_eq!(has("Shared mountain"), shared);
            assert!(has("Scout") && has("Drop in"));
            if shared {
                let conditions = game.settings.run.weather_index;
                game.apply_command(UiCommand::SelectWeather(1));
                assert_eq!(game.settings.run.weather_index, conditions);
                let light = TimeOfDay::ALL
                    .into_iter()
                    .find(|&t| t != game.settings.run.time_of_day)
                    .unwrap();
                game.apply_command(UiCommand::SelectTimeOfDay(light));
                assert_ne!(game.settings.run.time_of_day, light);
                assert_eq!(game.settings.run.weather_index, conditions);
            }
        }
    }

    #[test]
    fn setup_keeps_the_run_name_without_repeating_the_map_description() {
        let mut game = GameSession::new_sync(Default::default(), false).unwrap();
        game.screen = Screen::Overview;
        let ctx = egui::Context::default();
        let size = vec2(1512., 949.);
        for tab in OverviewTab::ALL {
            game.menus.overview_tab = tab;
            painted(&ctx, &mut game, size, vec![]);
            let (texts, _) = painted(&ctx, &mut game, size, vec![]);
            let drop = &game.drop_infos[game.settings.run.drop_index];
            assert!(!drop.tagline.is_empty());
            assert!(texts.iter().any(|(s, _)| s == &drop.name));
            assert!(!texts.iter().any(|(s, _)| s == &drop.tagline));
        }
    }

    #[test]
    fn short_setup_keeps_ski_shapes_and_daylight_visible() {
        use crate::progression::Mode;
        let mut settings = UserSettings::default();
        settings.choose_place(TEST_HILL);
        settings.progress.mode = Mode::Earn;
        settings.ui.reduced_motion = true;
        settings.ui.ui_size = UiSize::Large;
        let mut game = GameSession::new_sync(settings, false).unwrap();
        game.screen = Screen::Overview;
        game.menus.overview_tab = OverviewTab::GearAndLight;
        let ctx = egui::Context::default();
        let size = vec2(800., 450.);
        painted(&ctx, &mut game, size, vec![]);
        let theme = UiTheme::load_embedded();
        let out = ctx.run_pass(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                ..Default::default()
            },
            |ctx| {
                let scale = UiTheme::scale_for(ctx.content_rect(), UiSize::Large);
                theme.apply_to_ctx(ctx, scale);
                draw_overview(ctx, &theme, &mut game, InputDevice::KeyboardMouse, scale);
            },
        );
        // The three starter pairs have a stripe at each tip. Check the
        // actual drawings, since a full-size hit area can hide a tiny icon.
        let mut skis = 0;
        let mut suns = 0;
        for shape in &out.shapes {
            match &shape.shape {
                Shape::Mesh(m) if m.vertices.iter().any(|v| v.color == gear::SKI_STRIPE) => {
                    assert!(m.calc_bounds().width() > 60.);
                    skis += 1;
                }
                Shape::Circle(c) if c.fill == gear::SUN => {
                    assert!(c.radius > 1.5);
                    suns += 1;
                }
                _ => {}
            }
        }
        assert_eq!((skis, suns), (6, 5));
    }

    #[test]
    fn pointer_can_scout_go_back_and_drop_in() {
        let mut settings = UserSettings::default();
        settings.choose_place(TEST_HILL);
        settings.ui.reduced_motion = true;
        let mut game = GameSession::new_sync(settings, false).unwrap();
        let ctx = egui::Context::default();
        let size = vec2(1280., 720.);
        click_label(&ctx, &mut game, size, "Mountain map");
        assert_eq!(game.screen, Screen::MountainMap);
        click_label(&ctx, &mut game, size, "Run setup");
        assert_eq!(game.screen, Screen::Overview);
        click_label(&ctx, &mut game, size, "Skis & light");
        assert_eq!(game.menus.overview_tab, OverviewTab::GearAndLight);
        click_label(&ctx, &mut game, size, "Scout");
        assert!(game.scout_from_overview);
        click_label(&ctx, &mut game, size, "Back to setup");
        click_label(&ctx, &mut game, size, "Map");
        assert_eq!(game.screen, Screen::MountainMap);
        click_label(&ctx, &mut game, size, "Drop in");
        assert_eq!(game.screen, Screen::Skiing);
    }

    #[test]
    fn choosing_custom_weather_reveals_seed_and_sliders_above_the_actions() {
        for (size, ui_size) in [
            (vec2(960., 540.), UiSize::Large),
            (vec2(1024., 768.), UiSize::Large),
            (vec2(1280., 720.), UiSize::default()),
            (vec2(1920., 1080.), UiSize::Large),
            (vec2(2560., 1440.), UiSize::default()),
            (vec2(3840., 2160.), UiSize::default()),
        ] {
            let ctx = egui::Context::default();
            let mut game = GameSession::new_sync(Default::default(), false).unwrap();
            game.settings.ui.ui_size = ui_size;
            game.screen = Screen::Overview;
            game.apply_command(UiCommand::SelectOverviewTab(OverviewTab::Conditions));
            game.apply_command(UiCommand::SelectWeather(game.custom_weather_index()));
            painted(&ctx, &mut game, size, vec![]);
            let (texts, _) = painted(&ctx, &mut game, size, vec![]);
            let rect = |name: &str| {
                texts
                    .iter()
                    .find(|(t, _)| t == name)
                    .unwrap_or_else(|| panic!("missing {name} at {size:?}"))
                    .1
            };
            assert!(rect("Seed").top() > rect("Conditions").bottom());
            let seed = game.settings.run.custom_weather.seed;
            let value = rect(&seed.to_string());
            let randomize = rect("Randomize");
            let label = rect("Snowfall (mm)");
            for item in [value, randomize] {
                let offset = (rect("Seed").center().y - item.center().y).abs();
                assert!(
                    item.height() >= label.height() * 0.85
                        && item.bottom() < label.top()
                        && offset <= 2.,
                    "{size:?}: {item:?} vs {label:?}"
                );
            }
            assert!(value.right() < randomize.left());
            assert!(
                rect("Rain (mm)").bottom() < rect("Drop in").top(),
                "{size:?}"
            );
            click_label(&ctx, &mut game, size, "Randomize");
            assert_ne!(game.settings.run.custom_weather.seed, seed);
            assert_eq!(game.menus.custom_focus, 1);
        }
    }
}
