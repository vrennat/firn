use super::*;

pub(super) fn draw_overview(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &mut GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();
    let slide = theme.slide_offset(session.transition_t, scale);
    let units = session.settings.units;
    let mut cmd = UiCommand::None;

    let panel_w = (420.0 * scale).min(screen.width() * 0.39).max(320.0);
    let panel_x = screen.left() + 24.0 * scale - slide;
    let panel_y = screen.top() + 20.0 * scale;
    let panel_h = screen.height() - 78.0 * scale;
    let frame_rect = Rect::from_min_size(pos2(panel_x, panel_y), vec2(panel_w, panel_h));

    // 3D-projected route lines and drop-point beacons on the live mountain.
    if let Some(world) = session.ride.hill.world()
        && session.settings.drop_index < world.drop_points().len()
    {
        use firn_sim::terrain::Terrain;
        let aspect = screen.width() / screen.height().max(1.0);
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
                if (idx == selected) != (pass == 1) {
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
                    Color32::from_rgba_unmultiplied(110, 185, 240, 62)
                };
                let mut pts = Vec::new();
                let start = dp.position + DVec3::Y * 0.65;
                pts.push((start, line_of_sight(start)));
                for (x, z) in mountain.route(idx).step_by(14).take(90) {
                    let p = DVec3::new(x, world.height(x, z) + 0.65, z);
                    pts.push((p, line_of_sight(p)));
                }
                for pair in pts.windows(2) {
                    let ((a, sa), (b, sb)) = (pair[0], pair[1]);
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
                &dp.name.to_uppercase(),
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
                &dp.name.to_uppercase(),
                &session.settings.units.height_text(dp.position.y),
                theme.accent_warm(),
                scale,
            );
        }
    }

    // Panel backdrop.
    let bg = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("overview_panel_bg"),
    ));
    paint_slant_rect(
        &bg,
        frame_rect,
        theme.slant * 0.65 * scale,
        theme.panel_bg(),
        Stroke::new(1.5, Color32::from_rgba_unmultiplied(72, 152, 224, 130)),
    );

    // Header + tabs + body inside the left panel.
    egui::Area::new(egui::Id::unique("overview_panel"))
        .fade_in(false)
        .fixed_pos(pos2(panel_x + 18.0 * scale, panel_y + 14.0 * scale))
        .default_size(vec2(panel_w - 32.0 * scale, panel_h - 28.0 * scale))
        .show(ctx, |ui| {
            let inner_w = panel_w - 32.0 * scale;
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            ui.set_min_height(panel_h - 28.0 * scale);

            // Bold italic header.
            let (hdr_rect, _) =
                ui.allocate_exact_size(vec2(inner_w, 34.0 * scale), egui::Sense::hover());
            let place = (session.settings.mountain()).map_or("Test Hill", |m| m.name.as_str());
            let back = vec2(112.0 * scale, 30.0 * scale);
            let height = wordmark_height(place, 26.0 * scale, inner_w - back.x - 12.0 * scale);
            paint_italic_wordmark(
                ui.painter(),
                hdr_rect.min,
                place,
                height,
                theme.text_primary(),
                Color32::from_rgba_unmultiplied(0, 0, 0, 160),
            );
            paint_accent_bar(
                ui.painter(),
                Rect::from_min_size(
                    pos2(hdr_rect.left(), hdr_rect.bottom() - 4.0 * scale),
                    vec2(inner_w, 4.0 * scale),
                ),
                theme.slant * scale,
                theme.accent(),
                theme.accent_warm(),
            );
            let back = Rect::from_min_size(pos2(hdr_rect.right() - back.x, hdr_rect.top()), back);
            let button = egui::UiBuilder::new().max_rect(back.translate(vec2(0.0, -4.0 * scale)));
            ui.scope_builder(button, |ui| {
                if slant_tab(ui, theme, "MOUNTAINS", false, scale).clicked() {
                    cmd = UiCommand::GoPlaces;
                }
            });
            ui.add_space(8.0 * scale);

            // Three slanted section tabs.
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = (6.0 * scale).round_ui();
                for tab in OverviewTab::ALL {
                    if slant_tab(ui, theme, tab.label(), session.overview_tab == tab, scale)
                        .clicked()
                    {
                        cmd = UiCommand::SelectOverviewTab(tab);
                    }
                }
            });
            ui.add_space(10.0 * scale);

            // Scrollable tab body leaving room for the fixed action footer.
            let scroll = std::mem::take(&mut session.scroll_to_focus);
            let body_h = (panel_h - 184.0 * scale).max(200.0);
            egui::ScrollArea::vertical()
                // Keep the buttons below in one place whatever the tab holds.
                .auto_shrink(false)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                .min_scrolled_height(body_h)
                .max_height(body_h)
                .show(ui, |ui| {
                    ui.set_width(inner_w - 8.0 * scale);
                    match session.overview_tab {
                        OverviewTab::DropPoint => {
                            for (i, info) in session.drop_infos.iter().enumerate() {
                                let sub = format!(
                                    "{}  •  {} vert  •  {}°",
                                    units.height_text(info.elevation_m.into()),
                                    units.height_text(info.vertical_m.into()),
                                    info.pitch_deg
                                );
                                let accent = if info.is_test_hill {
                                    theme.accent_warm()
                                } else {
                                    theme.accent()
                                };
                                let response = slant_menu_button(
                                    ui,
                                    theme,
                                    inner_w - 16.0 * scale,
                                    41.0 * scale,
                                    &info.name.to_uppercase(),
                                    Some(&sub),
                                    session.settings.drop_index == i,
                                    accent,
                                    scale,
                                );
                                if scroll && session.settings.drop_index == i {
                                    response.scroll_to_me(None);
                                }
                                if response.clicked() {
                                    cmd = UiCommand::SelectDrop(i);
                                }
                                if response.double_clicked() {
                                    session.settings.drop_index = i;
                                    cmd = UiCommand::DropIn;
                                }
                                ui.add_space(4.0 * scale);
                            }
                        }
                        OverviewTab::Conditions => {
                            let btn_h = if session.settings.weather_index == 4 {
                                40.0 * scale
                            } else {
                                48.0 * scale
                            };
                            for (i, preset) in session.weather_presets.iter().enumerate() {
                                let response = slant_menu_button(
                                    ui,
                                    theme,
                                    inner_w - 14.0 * scale,
                                    btn_h,
                                    &preset.name.to_uppercase(),
                                    Some(&preset.summary),
                                    session.settings.weather_index == i,
                                    theme.accent(),
                                    scale,
                                );
                                if scroll && session.settings.weather_index == i {
                                    response.scroll_to_me(None);
                                }
                                if response.clicked() {
                                    cmd = UiCommand::SelectWeather(i);
                                }
                                ui.add_space(4.0 * scale);
                            }
                            let custom_selected = session.settings.weather_index == 4;
                            let custom = slant_menu_button(
                                ui,
                                theme,
                                inner_w - 14.0 * scale,
                                btn_h,
                                "CUSTOM",
                                Some("Seeded storm history with live sliders"),
                                custom_selected,
                                theme.accent_warm(),
                                scale,
                            );
                            if scroll && custom_selected && session.custom_focus == 0 {
                                custom.scroll_to_me(None);
                            }
                            if custom.clicked() {
                                cmd = UiCommand::SelectWeather(4);
                            }

                            if custom_selected {
                                ui.add_space(6.0 * scale);
                                let cw = &mut session.settings.custom_weather;
                                let mut edited = false;
                                ui.spacing_mut().item_spacing.y = (4.0 * scale).round_ui();
                                let focus = |ui: &Ui, row, response: &egui::Response| {
                                    if session.custom_focus == row {
                                        let r = response.rect.expand(2.0);
                                        ui.painter().rect_stroke(
                                            r,
                                            2.0,
                                            Stroke::new(1.0, theme.accent()),
                                            egui::StrokeKind::Outside,
                                        );
                                        if scroll {
                                            ui.scroll_to_rect(r, None);
                                        }
                                    }
                                };
                                let seed = ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new("Seed")
                                            .size(12.0 * scale)
                                            .color(theme.accent_warm()),
                                    );
                                    edited |= ui
                                        .add(egui::DragValue::new(&mut cw.seed).speed(1))
                                        .changed();
                                    if ui.button("Randomize").clicked() {
                                        cw.seed = cw
                                            .seed
                                            .wrapping_mul(6364136223846793005)
                                            .wrapping_add(1442695040888963407)
                                            % 100_000;
                                        edited = true;
                                    }
                                });
                                focus(ui, 1, &seed.response);
                                for (i, (label, value, range, step)) in
                                    crate::game::weather_sliders(cw).into_iter().enumerate()
                                {
                                    let (rect, row) = ui.allocate_exact_size(
                                        vec2(inner_w - 14.0 * scale, 26.0 * scale),
                                        egui::Sense::hover(),
                                    );
                                    let focused = session.custom_focus == i + 2;
                                    let cy = rect.center().y;
                                    ui.painter().text(
                                        pos2(rect.left() + 4.0 * scale, cy),
                                        Align2::LEFT_CENTER,
                                        label,
                                        FontId::proportional(13.0 * scale),
                                        if focused {
                                            theme.text_primary()
                                        } else {
                                            theme.text_muted()
                                        },
                                    );
                                    let decimals = match step {
                                        s if s >= 1.0 => 0,
                                        s if s >= 0.5 => 1,
                                        _ => 2,
                                    };
                                    ui.painter().text(
                                        pos2(rect.right() - 6.0 * scale, cy),
                                        Align2::RIGHT_CENTER,
                                        format!("{value:.decimals$}"),
                                        FontId::monospace(13.0 * scale),
                                        theme.text_primary(),
                                    );
                                    let track = Rect::from_min_max(
                                        pos2(rect.left() + rect.width() * 0.32, cy - 4.0 * scale),
                                        pos2(rect.right() - 66.0 * scale, cy + 4.0 * scale),
                                    );
                                    let (min, max) = (*range.start(), *range.end());
                                    let fraction = ((*value - min) / (max - min)) as f32;
                                    let id = ui.scope_id().with(label);
                                    if let Some(f) =
                                        slant_slider(ui, theme, id, track, fraction, focused, scale)
                                    {
                                        let steps = (f64::from(f) * (max - min) / step).round();
                                        let picked = (min + steps * step).clamp(min, max);
                                        edited |= picked != *value;
                                        *value = picked;
                                    }
                                    focus(ui, i + 2, &row);
                                }
                                if edited {
                                    cmd = UiCommand::SaveSettings;
                                }
                            }
                        }
                        OverviewTab::GearAndLight => {
                            ui.label(
                                RichText::new("SKIS   (LEFT / RIGHT)")
                                    .size(12.0 * scale)
                                    .strong()
                                    .color(theme.accent()),
                            );
                            ui.add_space(4.0 * scale);
                            let ski_desc = [
                                (
                                    SkiPreset::Carver,
                                    "170 cm  •  68 mm waist  •  14 m R  •  Full camber",
                                ),
                                (
                                    SkiPreset::AllMountain,
                                    "180 cm  •  96 mm waist  •  18 m R  •  Tip rocker",
                                ),
                                (
                                    SkiPreset::Powder,
                                    "186 cm  •  115 mm waist  •  24 m R  •  Dual rocker",
                                ),
                                (
                                    SkiPreset::Compact,
                                    "165 cm  •  96 mm waist  •  15 m R  •  Tip rocker",
                                ),
                                (
                                    SkiPreset::Float,
                                    "195 cm  •  115 mm waist  •  21 m R  •  Tip rocker",
                                ),
                            ];
                            for (ski, desc) in ski_desc {
                                if !session.settings.progress.ski(ski) {
                                    continue;
                                }
                                let row = slant_menu_button(
                                    ui,
                                    theme,
                                    inner_w - 14.0 * scale,
                                    48.0 * scale,
                                    &ski.name().to_uppercase(),
                                    Some(desc),
                                    session.settings.ski == ski,
                                    theme.accent(),
                                    scale,
                                );
                                if scroll && !session.focus_light && session.settings.ski == ski {
                                    row.scroll_to_me(None);
                                }
                                if row.clicked() {
                                    cmd = UiCommand::SelectSki(ski);
                                }
                                ui.add_space(5.0 * scale);
                            }

                            ui.add_space(10.0 * scale);
                            ui.label(
                                RichText::new("TIME OF DAY   (UP / DOWN)")
                                    .size(12.0 * scale)
                                    .strong()
                                    .color(theme.accent_warm()),
                            );
                            ui.add_space(4.0 * scale);
                            for tod in TimeOfDay::ALL {
                                let sub = format!("Solar time {}", tod.hour_label());
                                let row = slant_menu_button(
                                    ui,
                                    theme,
                                    inner_w - 14.0 * scale,
                                    42.0 * scale,
                                    &tod.label().to_uppercase(),
                                    Some(&sub),
                                    session.settings.time_of_day == tod,
                                    theme.accent_warm(),
                                    scale,
                                );
                                if scroll
                                    && session.focus_light
                                    && session.settings.time_of_day == tod
                                {
                                    row.scroll_to_me(None);
                                }
                                if row.clicked() {
                                    cmd = UiCommand::SelectTimeOfDay(tod);
                                }
                                ui.add_space(4.0 * scale);
                            }
                        }
                    }
                });

            ui.add_space(10.0 * scale);
            // Primary action footer: DROP IN + SCOUT.
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = (8.0 * scale).round_ui();
                let drop_w = inner_w * 0.62;
                let scout_w = inner_w - drop_w - 12.0 * scale;
                if slant_menu_button(
                    ui,
                    theme,
                    drop_w,
                    46.0 * scale,
                    "DROP IN",
                    None,
                    true,
                    theme.accent_warm(),
                    scale,
                )
                .clicked()
                {
                    cmd = UiCommand::DropIn;
                }
                if slant_menu_button(
                    ui,
                    theme,
                    scout_w,
                    46.0 * scale,
                    "SCOUT",
                    None,
                    false,
                    theme.accent(),
                    scale,
                )
                .clicked()
                {
                    cmd = UiCommand::ScoutDrop;
                }
            });
        });

    // Bottom-right drop summary telemetry card so the 3D mountain stays wide open.
    if let Some(info) = session.drop_infos.get(session.settings.drop_index) {
        let slant = theme.slant * 0.6 * scale;
        let room_right = (screen.right() - frame_rect.right() - 48.0 * scale).max(240.0 * scale);
        let card_w = (400.0 * scale).min(screen.width() * 0.44).min(room_right);
        let pad_x = 18.0 * scale;
        let pad_y = 14.0 * scale;
        let text_w = (card_w - pad_x * 2.0 - slant * 0.5).max(120.0 * scale);
        let title_g = bg.layout(
            info.name.to_uppercase(),
            FontId::proportional(16.0 * scale),
            theme.text_primary(),
            text_w,
        );
        let stats_g = bg.layout(
            format!(
                "{} ASL   •   {} VERT   •   {}° PITCH",
                units.height_text(info.elevation_m.into()),
                units.height_text(info.vertical_m.into()),
                info.pitch_deg
            )
            .to_uppercase(),
            FontId::monospace(11.0 * scale),
            theme.accent_warm(),
            text_w,
        );
        let tagline_g = bg.layout(
            info.tagline.clone(),
            FontId::proportional(12.0 * scale),
            theme.text_muted(),
            text_w,
        );
        let weather = session.active_weather();
        let footer_g = bg.layout(
            format!(
                "{}  •  {}  •  {}",
                weather.name,
                session.settings.ski.name(),
                session.settings.time_of_day.label()
            ),
            FontId::proportional(11.5 * scale),
            theme.accent(),
            text_w,
        );
        let gap_sm = 5.0 * scale;
        let gap_md = 8.0 * scale;
        let card_h = pad_y * 2.0
            + title_g.size().y
            + gap_sm
            + stats_g.size().y
            + gap_md
            + tagline_g.size().y
            + gap_md
            + footer_g.size().y;
        let card_rect = Rect::from_min_size(
            pos2(
                screen.right() - card_w - 24.0 * scale - slant,
                screen.bottom() - card_h - 52.0 * scale,
            ),
            vec2(card_w, card_h),
        );
        paint_slant_rect(
            &bg,
            card_rect,
            slant,
            theme.panel_bg(),
            Stroke::new(1.5, theme.accent()),
        );
        let tx = card_rect.left() + pad_x + slant * 0.35;
        let mut ty = card_rect.top() + pad_y;
        let h = title_g.size().y;
        bg.galley(pos2(tx, ty), title_g, theme.text_primary());
        ty += h + gap_sm;
        let h = stats_g.size().y;
        bg.galley(pos2(tx, ty), stats_g, theme.accent_warm());
        ty += h + gap_md;
        let h = tagline_g.size().y;
        bg.galley(pos2(tx, ty), tagline_g, theme.text_muted());
        ty += h + gap_md;
        bg.galley(pos2(tx, ty), footer_g, theme.accent());
    }

    paint_prompt_bar(
        ctx,
        theme,
        device,
        session.pad_style(),
        &[
            (PromptGlyph::Tabs, "Section"),
            (PromptGlyph::Navigate, "Choose"),
            (PromptGlyph::Confirm, "Drop In"),
            (PromptGlyph::ActionY, "Scout Drop"),
            (PromptGlyph::ActionX, "Settings"),
            (PromptGlyph::Back, "Mountains"),
        ],
        scale,
    );

    cmd
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::settings::UiSize;

    #[test]
    fn long_drop_taglines_wrap_inside_the_card_and_window() {
        let mut session = GameSession::new_sync(Default::default(), false).unwrap();
        session.apply_command(UiCommand::GoOverview);
        session.transition_t = 1.0;
        session.drop_infos[0].tagline =
            "Three hits on the left. Hold your line through the landings or take the low road past the spruce island to the base."
                .into();
        for size in [vec2(960.0, 600.0), vec2(1280.0, 720.0), vec2(1512.0, 945.0)] {
            for ui_size in [UiSize::Small, UiSize::Normal, UiSize::Large] {
                session.settings.ui_size = ui_size;
                let ctx = egui::Context::default();
                let (mut texts, _) =
                    painted_by(&ctx, &mut session, size, vec![], |ctx, theme, s, scale| {
                        draw_overview(ctx, theme, s, InputDevice::KeyboardMouse, scale)
                    });
                let window = Rect::from_min_size(Pos2::ZERO, size).expand(0.5);
                texts.retain(|(t, _)| !t.is_empty());
                for (text, rect) in &texts {
                    assert!(
                        window.contains_rect(*rect),
                        "overview text clipped: {text:?} rect={rect:?} window={window:?} at {size:?} {ui_size:?}"
                    );
                }
            }
        }
    }
}
