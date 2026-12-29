use super::*;
use crate::game::OverviewOrigin;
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
    let units = session.settings.units;
    let back_label = match session.overview_return {
        OverviewOrigin::Title => "Title",
        OverviewOrigin::Pause(_) => "Pause",
        OverviewOrigin::Places => "Mountains",
    };
    let mut cmd = UiCommand::None;

    let panel_w = (447.0 * scale).min(screen.width() * 0.45);
    let panel_x = screen.left() + 24.0 * scale - slide;
    let panel_y = screen.top() + 20.0 * scale;
    let panel_h = screen.height() - 98.0 * scale;
    let frame_rect = Rect::from_min_size(pos2(panel_x, panel_y), vec2(panel_w, panel_h));

    // 3D-projected route lines and drop-point beacons on the live mountain.
    if let Some(world) = session.ride.hill.world()
        && session.settings.drop_index < world.drop_points().len()
    {
        use firn_sim::terrain::Terrain;
        let aspect = screen.width() / screen.height().max(1.0);
        session
            .camera
            .overview_layout(aspect, (panel_w + 24. * scale) / screen.width().max(1.));
        let route_painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Background,
            egui::Id::unique("overview_routes"),
        ));
        let (pointer_pos, primary_clicked) =
            ctx.input(|i| (i.pointer.hover_pos(), i.pointer.primary_clicked()));
        let eye = session.last_view.eye;
        let line_of_sight = |p: DVec3| -> bool {
            let to = eye - p;
            let dist = to.length();
            if dist < 8.0 {
                return true;
            }
            for step in [0.12, 0.26, 0.44, 0.65, 0.84] {
                let q = p + to * step;
                if world.height(q.x, q.z) > q.y + 1.8 {
                    return false;
                }
            }
            true
        };
        let mountain = world.mountain();
        let selected = session.settings.drop_index;
        let mut hovered_marker: Option<(usize, Pos2)> = None;
        // Draw sibling drop lines softly first, then the active drop line crisp on top.
        for pass in 0..2 {
            for idx in 0..world.drop_points().len() {
                if !session.lists_drop(idx) || (idx == selected) != (pass == 1) {
                    continue;
                }
                let dp = &world.drop_points()[idx];
                let core = if idx == selected {
                    if mountain.drops[idx].on_piste {
                        theme.accent()
                    } else {
                        theme.accent_warm()
                    }
                } else {
                    Color32::from_rgba_unmultiplied(38, 69, 85, 90)
                };
                let points = session.camera.overview_route(idx);
                let mut seen = points.first().is_some_and(|p| line_of_sight(*p));
                for pair in points.windows(2) {
                    let (a, b) = (pair[0], pair[1]);
                    let sa = seen;
                    let sb = line_of_sight(b);
                    seen = sb;
                    let Some((ua, va)) = session.last_view.project_uv(a, aspect) else {
                        continue;
                    };
                    let Some((ub, vb)) = session.last_view.project_uv(b, aspect) else {
                        continue;
                    };
                    if !((-0.1..=1.1).contains(&ua)
                        && (-0.1..=1.1).contains(&ub)
                        && (-0.1..=1.1).contains(&va)
                        && (-0.1..=1.1).contains(&vb))
                    {
                        continue;
                    }
                    let pa = pos2(
                        screen.left() + ua * screen.width(),
                        screen.top() + va * screen.height(),
                    );
                    let pb = pos2(
                        screen.left() + ub * screen.width(),
                        screen.top() + vb * screen.height(),
                    );
                    let vis = sa && sb;
                    if idx == selected {
                        if vis {
                            route_painter.line_segment(
                                [pa, pb],
                                Stroke::new(
                                    5.4 * scale,
                                    Color32::from_rgba_unmultiplied(6, 13, 30, 175),
                                ),
                            );
                        }
                        let col = if vis { core } else { core.gamma_multiply(0.24) };
                        route_painter.line_segment([pa, pb], Stroke::new(2.6 * scale, col));
                    } else if vis {
                        route_painter.line_segment([pa, pb], Stroke::new(1.3 * scale, core));
                    }
                }
                if idx == selected
                    && let Some(end) = points.last()
                    && let Some((u, v)) = session.last_view.project_uv(*end, aspect)
                {
                    let px = screen.min + screen.size() * vec2(u, v);
                    route_painter.circle(
                        px,
                        4.5 * scale,
                        core,
                        Stroke::new(1.8 * scale, Color32::from_rgb(6, 13, 30)),
                    );
                }
                if idx != selected
                    && let Some((u, v)) = session
                        .last_view
                        .project_uv(dp.position + DVec3::Y * 4.0, aspect)
                    && (0.35..=0.96).contains(&u)
                    && (0.08..=0.86).contains(&v)
                    && line_of_sight(dp.position + DVec3::Y * 4.0)
                {
                    let px = pos2(
                        screen.left() + u * screen.width(),
                        screen.top() + v * screen.height(),
                    );
                    let hit = pointer_pos
                        .is_some_and(|p| !frame_rect.contains(p) && p.distance(px) <= 14.0 * scale);
                    if hit {
                        hovered_marker = Some((idx, px));
                    }
                    route_painter.circle(
                        px,
                        if hit { 7.0 } else { 5.0 } * scale,
                        Color32::from_rgba_unmultiplied(8, 18, 38, 195),
                        Stroke::new(
                            (if hit { 2.0 } else { 1.2 }) * scale,
                            if hit {
                                theme.accent()
                            } else {
                                theme.accent().gamma_multiply(0.65)
                            },
                        ),
                    );
                }
            }
        }

        if let Some((idx, px)) = hovered_marker {
            let dp = &world.drop_points()[idx];
            paint_world_beacon(
                ctx,
                theme,
                px,
                &dp.name,
                &session.settings.units.height_text(dp.position.y),
                theme.accent(),
                scale,
            );
            if primary_clicked {
                cmd = UiCommand::SelectDrop(idx);
            }
        }

        let dp = &world.drop_points()[selected];
        if let Some((u, v)) = session
            .last_view
            .project_uv(dp.position + DVec3::Y * 5.0, aspect)
            && screen.left() + u * screen.width() > frame_rect.right() + 36. * scale
            && (0.05..=0.95).contains(&u)
            && (0.08..=0.88).contains(&v)
        {
            let px = pos2(
                screen.left() + u * screen.width(),
                screen.top() + v * screen.height(),
            );
            paint_world_beacon(
                ctx,
                theme,
                px,
                &units.height_text(session.drop_infos[selected].elevation_m.into()),
                "",
                theme.accent_warm(),
                scale,
            );
        }
    }

    // Keep every fact about the line on one side of the face.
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
            let place = if session.parks_only {
                "Terrain parks"
            } else {
                place
            };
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
                    if tab_button(ui, theme, tab.label(), session.overview_tab == tab, scale)
                        .clicked()
                    {
                        cmd = UiCommand::SelectOverviewTab(tab);
                    }
                }
            });
            ui.add_space(10.0 * scale);

            // Scrollable tab body leaving room for the fixed action footer.
            let scroll = std::mem::take(&mut session.scroll_to_focus);
            let summary_w = inner_w - 39. * scale;
            let summary_h = summary::height(&bg, theme, session, summary_w, scale);
            let body_h = panel_h - 126. * scale - summary_h;
            let picked = match session.overview_tab {
                OverviewTab::DropPoint => runs(ui, theme, session, body_h, scroll, scale),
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

    let choose = match session.overview_tab {
        OverviewTab::GearAndLight => (PromptGlyph::Vertical, "Row"),
        OverviewTab::Conditions if session.custom_focus > 0 => (PromptGlyph::Navigate, "Adjust"),
        _ => (PromptGlyph::Navigate, "Choose"),
    };
    let action = action_bar(
        ctx,
        theme,
        device,
        session.pad_style(),
        &[
            (PromptGlyph::Confirm, "Drop in", UiCommand::DropIn),
            (PromptGlyph::ActionY, "Scout", UiCommand::ScoutDrop),
            (PromptGlyph::Tabs, "Section", UiCommand::None),
            (choose.0, choose.1, UiCommand::None),
            (PromptGlyph::ActionX, "Settings", UiCommand::OpenSettings),
            (PromptGlyph::Back, back_label, UiCommand::Back),
        ],
        scale,
    );
    if action != UiCommand::None {
        return action;
    }

    cmd
}

fn runs(
    ui: &mut Ui,
    theme: &UiTheme,
    session: &mut GameSession,
    body_h: f32,
    scroll: bool,
    scale: f32,
) -> UiCommand {
    let width = ui.available_width();
    let units = session.settings.units;
    let mut cmd = UiCommand::None;
    // A short viewport should end on whole rows when the focus wraps to the
    // top or bottom. Round the pitch once so fractional scale cannot add up.
    let count = (0..session.drop_infos.len())
        .filter(|&i| session.lists_drop(i))
        .count()
        .max(1) as f32;
    let gap = ui.spacing().item_spacing.y;
    let slots = ((body_h + gap) / (26. * scale + gap))
        .floor()
        .clamp(1., count);
    let pitch = ((body_h + gap) / slots).floor().min(51. * scale + gap);
    let row_h = pitch - gap;
    let list_h = slots * pitch - gap;
    egui::ScrollArea::vertical()
        .id_salt(("runs", session.parks_only))
        .auto_shrink(false)
        .animated(false)
        .min_scrolled_height(list_h)
        .max_height(list_h)
        .show(ui, |ui| {
            ui.set_width(width - 8. * scale);
            for (i, info) in session.drop_infos.iter().enumerate() {
                if !session.lists_drop(i) {
                    continue;
                }
                let selected = session.settings.drop_index == i;
                let response =
                    choice_row(ui, theme, vec2(width - 12. * scale, row_h), selected, scale);
                let p = ui.painter();
                let r = response.rect.shrink2(vec2(14. * scale, 0.));
                let ink = if selected {
                    theme.text_primary()
                } else {
                    theme.text_muted()
                };
                p.text(
                    r.left_center(),
                    Align2::LEFT_CENTER,
                    &info.name,
                    FontId::proportional(19. * scale),
                    ink,
                );
                if let Some(profile) = &info.profile {
                    // Park lanes share a start and end. Show the authored grade
                    // here, and keep the distance with the selected line.
                    use firn_world::park::parts::Level;
                    let detail = match profile.level {
                        Some(Level::Green) => "Green".into(),
                        Some(Level::Blue) => "Blue".into(),
                        Some(Level::Red) => "Red".into(),
                        Some(Level::Black) => "Black".into(),
                        None => units.distance_text(profile.length_m),
                    };
                    p.text(
                        r.right_center(),
                        Align2::RIGHT_CENTER,
                        detail,
                        FontId::proportional(14. * scale),
                        ink,
                    );
                }
                if scroll && selected {
                    response.scroll_to_me(None);
                }
                if selected && response.double_clicked() {
                    cmd = UiCommand::DropIn;
                } else if response.clicked() {
                    cmd = UiCommand::SelectDrop(i);
                }
            }
        });
    cmd
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::settings::{TEST_HILL, UiSize, UserSettings};

    #[test]
    fn pointer_can_scout_go_back_and_drop_in() {
        let mut settings = UserSettings::default();
        settings.choose_place(TEST_HILL);
        settings.reduced_motion = true;
        let mut game = GameSession::new_sync(settings, false).unwrap();
        let ctx = egui::Context::default();
        let size = vec2(1280., 720.);
        click_label(&ctx, &mut game, size, "Choose a run");
        assert_eq!(game.screen, Screen::Overview);
        click_label(&ctx, &mut game, size, "Conditions");
        assert_eq!(game.overview_tab, OverviewTab::Conditions);
        click_label(&ctx, &mut game, size, "Runs");
        click_label(&ctx, &mut game, size, "Scout");
        assert!(game.scout_from_overview);
        click_label(&ctx, &mut game, size, "Back to runs");
        click_label(&ctx, &mut game, size, "Title");
        assert_eq!(game.screen, Screen::Title);
        assert_eq!(
            game.title_items()[game.title_focus].command,
            UiCommand::GoOverview
        );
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
            game.settings.ui_size = ui_size;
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
            let seed = game.settings.custom_weather.seed;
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
            assert_ne!(game.settings.custom_weather.seed, seed);
            assert_eq!(game.custom_focus, 1);
        }
    }

    #[test]
    fn choosing_a_run_exposes_its_terrain_and_the_selected_drop() {
        for place in [firn_world::HOME, "firn"] {
            check_selection(place);
        }
    }

    fn check_selection(place: &str) {
        let mut settings = crate::settings::UserSettings::default();
        settings.choose_place(place);
        let mut game = GameSession::new_sync(settings, false).unwrap();
        let first = game.drop_infos[1].name.clone();
        let second = game.drop_infos[4].name.clone();
        game.screen = Screen::Overview;
        let ctx = egui::Context::default();
        let size = vec2(1280., 720.);
        click_label(&ctx, &mut game, size, &first);
        assert_eq!(game.settings.drop_index, 1);
        assert_eq!(game.screen, Screen::Overview);
        // Two quick clicks in different rows should only move the selection.
        click_label(&ctx, &mut game, size, &second);
        assert_eq!(game.screen, Screen::Overview);
        assert_eq!(game.settings.drop_index, 4);
        for i in 0..game.drop_infos.len() {
            game.apply_command(UiCommand::SelectDrop(i));
            // The scroll area applies a focus change on the next pass.
            painted(&ctx, &mut game, size, vec![]);
            let (texts, _) = painted(&ctx, &mut game, size, vec![]);
            let info = &game.drop_infos[i];
            let text = |label: &str| {
                texts
                    .iter()
                    .find(|(t, r)| t == label && (label == "Drop in" || r.left() < size.x * 0.45))
                    .unwrap_or_else(|| panic!("missing {label}"))
                    .1
            };
            assert!(text(&info.name).bottom() <= text(&info.tagline).top() + 1.);
            assert!(text(&info.tagline).bottom() < text("Drop in").top());
        }
        let fresh = egui::Context::default();
        click_label(&fresh, &mut game, size, &first);
        let (texts, _) = painted(&fresh, &mut game, size, vec![]);
        let at = texts.iter().find(|(t, _)| t == &first).unwrap().1.center();
        assert_eq!(click_at(&fresh, &mut game, size, at), UiCommand::DropIn);
        assert_eq!(game.settings.drop_index, 1);
    }

    #[test]
    fn every_terrain_note_fits_between_the_runs_and_the_stats() {
        for (size, ui_size) in [
            (vec2(960., 540.), UiSize::Large),
            (vec2(1024., 768.), UiSize::Large),
            (vec2(1280., 720.), UiSize::Normal),
            (vec2(2560., 1440.), UiSize::Normal),
            (vec2(3840., 2160.), UiSize::Large),
        ] {
            let ctx = egui::Context::default();
            for place in firn_world::mountains() {
                let mut settings = UserSettings::default();
                settings.choose_place(&place.id);
                settings.ui_size = ui_size;
                let mut game = GameSession::new_sync(settings, false).unwrap();
                game.screen = Screen::Overview;
                assert_eq!(game.drop_infos.len(), place.drops.len());
                for (i, drop) in place.drops.iter().enumerate() {
                    game.apply_command(UiCommand::SelectDrop(i));
                    painted(&ctx, &mut game, size, vec![]);
                    let (texts, _) = painted(&ctx, &mut game, size, vec![]);
                    let note = texts.iter().find(|(s, _)| *s == drop.note).unwrap().1;
                    let stats = texts
                        .iter()
                        .find(|(s, _)| s.contains("vertical"))
                        .unwrap()
                        .1;
                    let name = texts
                        .iter()
                        .find(|(s, _)| *s == drop.name)
                        .unwrap_or_else(|| panic!("{} not visible at {size:?}", drop.name))
                        .1;
                    assert!(
                        name.bottom() <= note.top() && note.bottom() <= stats.top(),
                        "{} at {size:?} · {name:?} / {note:?} / {stats:?}",
                        drop.name
                    );
                }
            }
        }
    }
}
