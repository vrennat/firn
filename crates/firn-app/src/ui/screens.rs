//! All game shell screens: Loading, Title, Mountain Overview, Skiing HUD,
//! Look-Back with colored 3D line overlay, Replay bar, Pause, and Settings.

use crate::{
    camera::Mode as CamMode,
    controls::InputDevice,
    game::{GameSession, OverviewTab, Screen, UiCommand, trail::Trail},
    replay::ShotKind,
    settings::{CameraPreset, GraphicsTier, HudMode, TimeOfDay},
    ui::{
        prompts::{PromptGlyph, paint_prompt_bar},
        theme::{
            UiTheme, paint_accent_bar, paint_italic_wordmark, paint_slant_rect, slant_menu_button,
            slant_tab,
        },
    },
};
use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Shape, Stroke, Ui, pos2, vec2};
use firn_sim::{input::ControlScheme, ski::SkiPreset, skier::Assist, snapshot::SkierMode};
use glam::DVec3;
use std::f32::consts::TAU;

pub fn draw_screen(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &mut GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    match session.screen {
        Screen::Loading { .. } => draw_loading(ctx, theme, session, scale),
        Screen::Title => draw_title(ctx, theme, session, device, scale),
        Screen::Overview => draw_overview(ctx, theme, session, device, scale),
        Screen::Skiing => draw_skiing(ctx, theme, session, device, scale),
        Screen::LookBack => draw_look_back(ctx, theme, session, device, scale),
        Screen::Replay => draw_replay(ctx, theme, session, device, scale),
        Screen::Pause => draw_pause(ctx, theme, session, device, scale),
        Screen::Settings { .. } => draw_settings(ctx, theme, session, device, scale),
    }
}

fn draw_loading(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &GameSession,
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("loading_bg"),
    ));
    painter.rect_filled(screen, 0.0, Color32::from_rgb(8, 17, 36));
    // Subtle diagonal alpine sheen stripes.
    let stripe_rect = Rect::from_min_max(
        pos2(screen.left() + screen.width() * 0.56, screen.top()),
        pos2(screen.left() + screen.width() * 0.72, screen.bottom()),
    );
    paint_slant_rect(
        &painter,
        stripe_rect,
        screen.height() * 0.18,
        Color32::from_rgba_unmultiplied(28, 72, 134, 48),
        Stroke::NONE,
    );

    let progress = session.load_progress();
    let cx = screen.center().x;
    let cy = screen.center().y;
    let bar_w = (460.0 * scale).min(screen.width() * 0.72);
    let title_h = 54.0 * scale;

    paint_italic_wordmark(
        &painter,
        pos2(cx - bar_w * 0.5, cy - 108.0 * scale),
        "FIRN",
        title_h,
        theme.text_primary(),
        Color32::from_rgba_unmultiplied(0, 0, 0, 140),
    );
    paint_accent_bar(
        &painter,
        Rect::from_min_size(
            pos2(cx - bar_w * 0.5, cy - 42.0 * scale),
            vec2(bar_w, theme.bar_thickness * scale),
        ),
        theme.slant * scale,
        theme.accent(),
        theme.accent_warm(),
    );

    let bar_rect = Rect::from_min_size(
        pos2(cx - bar_w * 0.5, cy - 8.0 * scale),
        vec2(bar_w, 20.0 * scale),
    );
    paint_slant_rect(
        &painter,
        bar_rect,
        theme.slant * 0.7 * scale,
        Color32::from_rgba_unmultiplied(16, 32, 64, 240),
        Stroke::new(
            1.5 * scale,
            Color32::from_rgba_unmultiplied(90, 150, 215, 160),
        ),
    );
    let fill_w = (bar_w - 6.0 * scale) * progress.fraction.clamp(0.05, 1.0);
    let fill_rect = Rect::from_min_size(
        pos2(bar_rect.left() + 3.0 * scale, bar_rect.top() + 3.0 * scale),
        vec2(fill_w, bar_rect.height() - 6.0 * scale),
    );
    paint_slant_rect(
        &painter,
        fill_rect,
        theme.slant * 0.6 * scale,
        theme.accent(),
        Stroke::NONE,
    );

    painter.text(
        pos2(bar_rect.left(), bar_rect.bottom() + 18.0 * scale),
        Align2::LEFT_CENTER,
        &progress.stage,
        FontId::proportional(14.5 * scale),
        theme.text_primary(),
    );
    painter.text(
        pos2(bar_rect.right(), bar_rect.bottom() + 18.0 * scale),
        Align2::RIGHT_CENTER,
        format!("{:3.0}%", progress.fraction * 100.0),
        FontId::monospace(14.5 * scale),
        theme.accent(),
    );

    UiCommand::None
}

fn draw_title(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();
    let slide = theme.slide_offset(session.transition_t, scale);
    let mut cmd = UiCommand::None;

    // Subtle left gradient vignette so the white wordmark pops against bright snow.
    let bg_painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("title_scrim"),
    ));
    let scrim = Rect::from_min_max(
        screen.min,
        pos2(
            screen.left() + (430.0 * scale).min(screen.width() * 0.48),
            screen.bottom(),
        ),
    );
    paint_slant_rect(
        &bg_painter,
        scrim,
        46.0 * scale,
        Color32::from_rgba_unmultiplied(7, 16, 38, 214),
        Stroke::new(
            2.0 * scale,
            Color32::from_rgba_unmultiplied(38, 218, 255, 130),
        ),
    );

    // Top-right active conditions badge.
    let weather = session.active_weather();
    let badge_w = 248.0 * scale;
    let badge_rect = Rect::from_min_size(
        pos2(
            screen.right() - badge_w - 28.0 * scale,
            screen.top() + 22.0 * scale,
        ),
        vec2(badge_w, 48.0 * scale),
    );
    paint_slant_rect(
        &bg_painter,
        badge_rect,
        theme.slant * 0.65 * scale,
        theme.panel_bg(),
        Stroke::new(1.2, Color32::from_rgba_unmultiplied(80, 160, 230, 120)),
    );
    bg_painter.text(
        pos2(
            badge_rect.left() + 16.0 * scale,
            badge_rect.top() + 16.0 * scale,
        ),
        Align2::LEFT_CENTER,
        weather.name.to_uppercase(),
        FontId::proportional(12.5 * scale),
        theme.accent(),
    );
    bg_painter.text(
        pos2(
            badge_rect.left() + 16.0 * scale,
            badge_rect.top() + 34.0 * scale,
        ),
        Align2::LEFT_CENTER,
        format!(
            "{}  •  {}",
            session.settings.time_of_day.label(),
            session.settings.ski.name()
        ),
        FontId::proportional(11.5 * scale),
        theme.text_muted(),
    );

    let left_x = screen.left() + 44.0 * scale - slide;
    let top_y = screen.top() + 72.0 * scale;

    // Hero bold-italic vector wordmark + thick cyan/gold slanted bar.
    let fg = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Middle,
        egui::Id::unique("title_wordmark"),
    ));
    let word_h = 74.0 * scale;
    paint_italic_wordmark(
        &fg,
        pos2(left_x, top_y),
        "FIRN",
        word_h,
        theme.text_primary(),
        Color32::from_rgba_unmultiplied(6, 12, 28, 210),
    );
    paint_accent_bar(
        &fg,
        Rect::from_min_size(
            pos2(left_x, top_y + word_h + 14.0 * scale),
            vec2(310.0 * scale, 7.0 * scale),
        ),
        theme.slant * scale,
        theme.accent(),
        theme.accent_warm(),
    );
    fg.text(
        pos2(left_x + 4.0 * scale, top_y + word_h + 34.0 * scale),
        Align2::LEFT_CENTER,
        "BIG-MOUNTAIN FREERIDE",
        FontId::proportional(13.5 * scale),
        theme.text_muted(),
    );

    if let Some(err) = session.load_error() {
        fg.text(
            pos2(left_x, top_y + word_h + 56.0 * scale),
            Align2::LEFT_CENTER,
            format!("Notice: {err}"),
            FontId::proportional(12.0 * scale),
            theme.accent_alert(),
        );
    }

    // Slanted menu stack.
    egui::Area::new(egui::Id::unique("title_menu_area"))
        .fade_in(false)
        .fixed_pos(pos2(left_x, top_y + word_h + 76.0 * scale))
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0 * scale;
            let btn_w = 320.0 * scale;
            let btn_h = 54.0 * scale;

            let items: &[(&str, &str, UiCommand, Color32)] = if cfg!(target_arch = "wasm32") {
                &[
                    (
                        "MOUNTAIN OVERVIEW",
                        "Pick drop point, weather, ski & time of day",
                        UiCommand::GoOverview,
                        theme.accent(),
                    ),
                    (
                        "TEST HILL",
                        "Groomed, powder, ice, crust & mogul lanes",
                        UiCommand::DropTestHill,
                        theme.accent_warm(),
                    ),
                    (
                        "SETTINGS",
                        "Assist, controls, camera, audio & display",
                        UiCommand::OpenSettings,
                        theme.accent(),
                    ),
                ]
            } else {
                &[
                    (
                        "MOUNTAIN OVERVIEW",
                        "Pick drop point, weather, ski & time of day",
                        UiCommand::GoOverview,
                        theme.accent(),
                    ),
                    (
                        "TEST HILL",
                        "Groomed, powder, ice, crust & mogul lanes",
                        UiCommand::DropTestHill,
                        theme.accent_warm(),
                    ),
                    (
                        "SETTINGS",
                        "Assist, controls, camera, audio & display",
                        UiCommand::OpenSettings,
                        theme.accent(),
                    ),
                    (
                        "QUIT",
                        "Exit to desktop",
                        UiCommand::Quit,
                        theme.accent_alert(),
                    ),
                ]
            };

            for (i, (label, sub, action, accent)) in items.iter().enumerate() {
                if slant_menu_button(
                    ui,
                    theme,
                    btn_w,
                    btn_h,
                    label,
                    Some(sub),
                    session.title_focus == i,
                    *accent,
                    scale,
                )
                .clicked()
                {
                    cmd = action.clone();
                }
            }
        });

    paint_prompt_bar(
        ctx,
        theme,
        device,
        &[
            (PromptGlyph::Navigate, "Select"),
            (PromptGlyph::Confirm, "Confirm"),
        ],
        scale,
    );

    cmd
}

fn draw_overview(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &mut GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();
    let slide = theme.slide_offset(session.transition_t, scale);
    let mut cmd = UiCommand::None;

    // 3D-projected drop point marker on the live mountain.
    if let Some(world) = session.ride.hill.world()
        && session.settings.drop_index < world.drop_points().len()
    {
        let dp = &world.drop_points()[session.settings.drop_index];
        let aspect = screen.width() / screen.height().max(1.0);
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
                &format!("{} m", dp.position.y.round() as i32),
                theme.accent_warm(),
                scale,
            );
        }
    }

    let panel_w = (420.0 * scale).min(screen.width() * 0.39).max(320.0);
    let panel_x = screen.left() + 24.0 * scale - slide;
    let panel_y = screen.top() + 20.0 * scale;
    let panel_h = screen.height() - 78.0 * scale;

    // Panel backdrop.
    let bg = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("overview_panel_bg"),
    ));
    let frame_rect = Rect::from_min_size(pos2(panel_x, panel_y), vec2(panel_w, panel_h));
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
            paint_italic_wordmark(
                ui.painter(),
                hdr_rect.min,
                "MOUNTAIN",
                26.0 * scale,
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
            ui.add_space(8.0 * scale);

            // Three slanted section tabs.
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0 * scale;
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
            let body_h = (panel_h - 172.0 * scale).max(200.0);
            egui::ScrollArea::vertical()
                .min_scrolled_height(body_h)
                .max_height(body_h)
                .show(ui, |ui| {
                    ui.set_width(inner_w - 8.0 * scale);
                    match session.overview_tab {
                        OverviewTab::DropPoint => {
                            for (i, info) in session.drop_infos.iter().enumerate() {
                                let sub = format!(
                                    "{} m  •  {} m vert  •  {}°",
                                    info.elevation_m, info.vertical_m, info.pitch_deg
                                );
                                let accent = if info.is_test_hill {
                                    theme.accent_warm()
                                } else {
                                    theme.accent()
                                };
                                if slant_menu_button(
                                    ui,
                                    theme,
                                    inner_w - 14.0 * scale,
                                    41.0 * scale,
                                    &info.name.to_uppercase(),
                                    Some(&sub),
                                    session.settings.drop_index == i,
                                    accent,
                                    scale,
                                )
                                .clicked()
                                {
                                    cmd = UiCommand::SelectDrop(i);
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
                                if slant_menu_button(
                                    ui,
                                    theme,
                                    inner_w - 14.0 * scale,
                                    btn_h,
                                    &preset.name.to_uppercase(),
                                    Some(&preset.summary),
                                    session.settings.weather_index == i,
                                    theme.accent(),
                                    scale,
                                )
                                .clicked()
                                {
                                    cmd = UiCommand::SelectWeather(i);
                                }
                                ui.add_space(4.0 * scale);
                            }
                            let custom_selected = session.settings.weather_index == 4;
                            if slant_menu_button(
                                ui,
                                theme,
                                inner_w - 14.0 * scale,
                                btn_h,
                                "CUSTOM",
                                Some("Seeded storm history with live sliders"),
                                custom_selected,
                                theme.accent_warm(),
                                scale,
                            )
                            .clicked()
                            {
                                cmd = UiCommand::SelectWeather(4);
                            }

                            if custom_selected {
                                ui.add_space(6.0 * scale);
                                let cw = &mut session.settings.custom_weather;
                                let mut edited = false;
                                ui.spacing_mut().slider_width =
                                    (inner_w * 0.44).clamp(110.0, 185.0);
                                ui.spacing_mut().item_spacing.y = 4.0 * scale;
                                ui.horizontal(|ui| {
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
                                edited |= ui
                                    .add(
                                        egui::Slider::new(&mut cw.storm_snowfall_mm, 0.0..=120.0)
                                            .text("Snowfall (mm)"),
                                    )
                                    .changed();
                                edited |= ui
                                    .add(
                                        egui::Slider::new(&mut cw.storm_temp_c, -20.0..=2.0)
                                            .text("Temp (°C)"),
                                    )
                                    .changed();
                                edited |= ui
                                    .add(
                                        egui::Slider::new(&mut cw.wind_ms, 0.0..=25.0)
                                            .text("Wind (m/s)"),
                                    )
                                    .changed();
                                edited |= ui
                                    .add(
                                        egui::Slider::new(&mut cw.days_since_storm, 0.0..=7.0)
                                            .text("Settled (d)"),
                                    )
                                    .changed();
                                edited |= ui
                                    .add(
                                        egui::Slider::new(&mut cw.sun, 0.0..=1.0).text("Clear Sky"),
                                    )
                                    .changed();
                                edited |= ui
                                    .add(
                                        egui::Slider::new(&mut cw.rain_mm, 0.0..=40.0)
                                            .text("Rain (mm)"),
                                    )
                                    .changed();
                                if edited {
                                    cmd = UiCommand::SaveSettings;
                                }
                            }
                        }
                        OverviewTab::GearAndLight => {
                            ui.label(
                                RichText::new("SKI PRESET")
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
                            ];
                            for (ski, desc) in ski_desc {
                                if slant_menu_button(
                                    ui,
                                    theme,
                                    inner_w - 14.0 * scale,
                                    48.0 * scale,
                                    &ski.name().to_uppercase(),
                                    Some(desc),
                                    session.settings.ski == ski,
                                    theme.accent(),
                                    scale,
                                )
                                .clicked()
                                {
                                    cmd = UiCommand::SelectSki(ski);
                                }
                                ui.add_space(5.0 * scale);
                            }

                            ui.add_space(10.0 * scale);
                            ui.label(
                                RichText::new("TIME OF DAY")
                                    .size(12.0 * scale)
                                    .strong()
                                    .color(theme.accent_warm()),
                            );
                            ui.add_space(4.0 * scale);
                            for tod in TimeOfDay::ALL {
                                let sub = format!("Solar time {}", tod.hour_label());
                                if slant_menu_button(
                                    ui,
                                    theme,
                                    inner_w - 14.0 * scale,
                                    42.0 * scale,
                                    &tod.label().to_uppercase(),
                                    Some(&sub),
                                    session.settings.time_of_day == tod,
                                    theme.accent_warm(),
                                    scale,
                                )
                                .clicked()
                                {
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
                ui.spacing_mut().item_spacing.x = 8.0 * scale;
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
        let card_w = (368.0 * scale).min(screen.width() * 0.36);
        let card_h = 112.0 * scale;
        let card_rect = Rect::from_min_size(
            pos2(
                screen.right() - card_w - 28.0 * scale,
                screen.bottom() - card_h - 52.0 * scale,
            ),
            vec2(card_w, card_h),
        );
        paint_slant_rect(
            &bg,
            card_rect,
            theme.slant * 0.6 * scale,
            theme.panel_bg(),
            Stroke::new(1.5, theme.accent()),
        );
        let tx = card_rect.left() + 18.0 * scale;
        bg.text(
            pos2(tx, card_rect.top() + 20.0 * scale),
            Align2::LEFT_CENTER,
            info.name.to_uppercase(),
            FontId::proportional(16.0 * scale),
            theme.text_primary(),
        );
        bg.text(
            pos2(tx, card_rect.top() + 42.0 * scale),
            Align2::LEFT_CENTER,
            format!(
                "{} M ASL   •   {} M VERT   •   {}° PITCH",
                info.elevation_m, info.vertical_m, info.pitch_deg
            ),
            FontId::monospace(11.0 * scale),
            theme.accent_warm(),
        );
        bg.text(
            pos2(tx, card_rect.top() + 66.0 * scale),
            Align2::LEFT_CENTER,
            info.tagline,
            FontId::proportional(11.5 * scale),
            theme.text_muted(),
        );
        let weather = session.active_weather();
        bg.text(
            pos2(tx, card_rect.top() + 90.0 * scale),
            Align2::LEFT_CENTER,
            format!(
                "{}  •  {}  •  {}",
                weather.name,
                session.settings.ski.name(),
                session.settings.time_of_day.label()
            ),
            FontId::proportional(11.5 * scale),
            theme.accent(),
        );
    }

    paint_prompt_bar(
        ctx,
        theme,
        device,
        &[
            (PromptGlyph::Tabs, "Section"),
            (PromptGlyph::Navigate, "Choose"),
            (PromptGlyph::Confirm, "Drop In"),
            (PromptGlyph::ActionY, "Scout Drop"),
            (PromptGlyph::Back, "Title"),
        ],
        scale,
    );

    cmd
}

fn draw_skiing(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();
    let aspect = screen.width() / screen.height().max(1.0);
    let mut cmd = UiCommand::None;

    // 1. 3D Pin beacon marker in the world.
    if let Some(pin) = session.ride.pin() {
        let pin_y = session.ride.hill.height(pin.x, pin.z);
        let pin_world = DVec3::new(pin.x, pin_y + 1.5, pin.z);
        let dist = (session.last_snapshot.com - DVec3::new(pin.x, pin_y, pin.z)).length();
        if let Some((u, v)) = session.last_view.project_uv(pin_world, aspect)
            && (0.02..=0.98).contains(&u)
            && (0.04..=0.92).contains(&v)
        {
            let px = pos2(
                screen.left() + u * screen.width(),
                screen.top() + v * screen.height(),
            );
            paint_world_beacon(
                ctx,
                theme,
                px,
                "PIN",
                &format!("{:.0} m", dist),
                theme.accent_warm(),
                scale,
            );
        }
    }

    let fg = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("skiing_hud"),
    ));

    // 2. Minimal HUD (speed and slope angle) when enabled.
    if session.settings.hud == HudMode::Minimal && session.camera.mode != CamMode::Scout {
        let speed_kmh = (session.last_snapshot.velocity.length() * 3.6).round() as i32;
        let surf = session
            .ride
            .hill
            .surface(session.last_snapshot.com.x, session.last_snapshot.com.z);
        let slope_deg = surf.dhdx.hypot(surf.dhdz).atan().to_degrees().round() as i32;

        let hud_w = 216.0 * scale;
        let hud_h = 66.0 * scale;
        let rect = Rect::from_min_size(
            pos2(
                screen.left() + 24.0 * scale,
                screen.bottom() - hud_h - 48.0 * scale,
            ),
            vec2(hud_w, hud_h),
        );
        paint_slant_rect(
            &fg,
            rect,
            theme.slant * 0.75 * scale,
            theme.panel_bg(),
            Stroke::new(1.5, Color32::from_rgba_unmultiplied(64, 174, 240, 145)),
        );
        let stripe = Rect::from_min_max(rect.min, pos2(rect.left() + 6.0 * scale, rect.max.y));
        paint_slant_rect(
            &fg,
            stripe,
            theme.slant * 0.75 * scale,
            theme.accent(),
            Stroke::NONE,
        );

        // Speed number + label.
        fg.text(
            pos2(rect.left() + 22.0 * scale, rect.top() + 28.0 * scale),
            Align2::LEFT_CENTER,
            format!("{speed_kmh:02}"),
            FontId::monospace(30.0 * scale),
            theme.text_primary(),
        );
        fg.text(
            pos2(rect.left() + 22.0 * scale, rect.bottom() - 12.0 * scale),
            Align2::LEFT_CENTER,
            "KM/H",
            FontId::proportional(10.5 * scale),
            theme.accent(),
        );

        // Divider + slope angle.
        let div_x = rect.left() + 114.0 * scale;
        fg.line_segment(
            [
                pos2(div_x + 4.0 * scale, rect.top() + 12.0 * scale),
                pos2(div_x, rect.bottom() - 12.0 * scale),
            ],
            Stroke::new(1.2, Color32::from_rgba_unmultiplied(110, 160, 220, 110)),
        );
        fg.text(
            pos2(div_x + 16.0 * scale, rect.top() + 28.0 * scale),
            Align2::LEFT_CENTER,
            format!("{slope_deg}°"),
            FontId::monospace(26.0 * scale),
            theme.accent_warm(),
        );
        fg.text(
            pos2(div_x + 16.0 * scale, rect.bottom() - 12.0 * scale),
            Align2::LEFT_CENTER,
            "SLOPE",
            FontId::proportional(10.5 * scale),
            theme.text_muted(),
        );
    }

    // 3. Scout mode badge.
    if session.camera.mode == CamMode::Scout {
        let badge = Rect::from_min_size(
            pos2(screen.left() + 26.0 * scale, screen.top() + 22.0 * scale),
            vec2(210.0 * scale, 38.0 * scale),
        );
        paint_slant_rect(
            &fg,
            badge,
            theme.slant * 0.65 * scale,
            theme.panel_bg(),
            Stroke::new(1.5, theme.accent()),
        );
        fg.text(
            badge.center(),
            Align2::CENTER_CENTER,
            "SCOUT CAMERA",
            FontId::proportional(14.0 * scale),
            theme.accent(),
        );
    }

    // 4. Pin toast or status banner.
    let toast = if session.pin_toast_timer > 0.0 {
        Some(("PIN SET", theme.accent_warm()))
    } else {
        session
            .status_banner
            .as_ref()
            .map(|(msg, _)| (msg.as_str(), theme.accent()))
    };
    if let Some((msg, color)) = toast {
        let w = (msg.len() as f32 * 9.0 + 42.0) * scale;
        let rect = Rect::from_center_size(
            pos2(screen.center().x, screen.top() + 44.0 * scale),
            vec2(w, 34.0 * scale),
        );
        paint_slant_rect(
            &fg,
            rect,
            theme.slant * 0.6 * scale,
            theme.panel_bg(),
            Stroke::new(1.8 * scale, color),
        );
        fg.text(
            rect.center(),
            Align2::CENTER_CENTER,
            msg.to_uppercase(),
            FontId::proportional(13.5 * scale),
            color,
        );
    }

    // 5. Hold-to-restart radial ring (SPEC 14, shell.md #3).
    if session.restart_hold_progress > 0.01 {
        let center = pos2(screen.center().x, screen.bottom() - 128.0 * scale);
        let radius = 32.0 * scale;
        fg.circle_filled(center, radius + 6.0 * scale, theme.panel_bg());
        fg.circle_stroke(
            center,
            radius,
            Stroke::new(
                5.0 * scale,
                Color32::from_rgba_unmultiplied(64, 102, 152, 160),
            ),
        );
        let steps = 40;
        let sweep = session.restart_hold_progress.clamp(0.0, 1.0) * TAU;
        let mut pts = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let a = -std::f32::consts::FRAC_PI_2 + sweep * t;
            pts.push(pos2(
                center.x + a.cos() * radius,
                center.y + a.sin() * radius,
            ));
        }
        fg.add(Shape::line(
            pts,
            Stroke::new(5.5 * scale, theme.accent_warm()),
        ));
        let label = if session.ride.pin().is_some() {
            "RETURN TO PIN"
        } else {
            "RESTART"
        };
        fg.text(
            center,
            Align2::CENTER_CENTER,
            format!("{:2.0}%", session.restart_hold_progress * 100.0),
            FontId::monospace(13.0 * scale),
            theme.text_primary(),
        );
        let label_w = (label.len() as f32 * 8.2 + 22.0) * scale;
        let label_rect = Rect::from_center_size(
            pos2(center.x, center.y + radius + 20.0 * scale),
            vec2(label_w, 24.0 * scale),
        );
        paint_slant_rect(
            &fg,
            label_rect,
            4.5 * scale,
            Color32::from_rgba_unmultiplied(8, 18, 40, 232),
            Stroke::new(1.2, theme.accent_warm()),
        );
        fg.text(
            label_rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(11.5 * scale),
            theme.accent_warm(),
        );
    }

    // 6. Crash banner with instant Replay & Restart buttons.
    if !session.scout_from_overview && session.last_snapshot.mode == SkierMode::Crashed {
        let bw = 420.0 * scale;
        let bh = 96.0 * scale;
        let rect = Rect::from_center_size(
            pos2(screen.center().x, screen.bottom() - 104.0 * scale),
            vec2(bw, bh),
        );
        paint_slant_rect(
            &fg,
            rect,
            theme.slant * 0.7 * scale,
            theme.panel_bg(),
            Stroke::new(2.0 * scale, theme.accent_alert()),
        );
        paint_italic_wordmark(
            &fg,
            pos2(rect.left() + 22.0 * scale, rect.top() + 14.0 * scale),
            "CRASHED",
            22.0 * scale,
            theme.accent_alert(),
            Color32::from_rgba_unmultiplied(0, 0, 0, 180),
        );
        egui::Area::new(egui::Id::unique("crash_actions"))
            .fade_in(false)
            .fixed_pos(pos2(rect.left() + 20.0 * scale, rect.top() + 50.0 * scale))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if slant_tab(ui, theme, "RESTART NOW", true, scale).clicked() {
                        cmd = UiCommand::RestartRun;
                    }
                    if slant_tab(ui, theme, "WATCH REPLAY", false, scale).clicked() {
                        cmd = UiCommand::EnterReplay;
                    }
                    if slant_tab(ui, theme, "LOOK BACK", false, scale).clicked() {
                        cmd = UiCommand::EnterLookBack;
                    }
                });
            });
    }

    // 7. Device-aware prompt bar.
    if session.camera.mode == CamMode::Scout && session.scout_from_overview {
        paint_prompt_bar(
            ctx,
            theme,
            device,
            &[
                (PromptGlyph::Orbit, "Fly / Look"),
                (PromptGlyph::Zoom, "Up / Down"),
                (PromptGlyph::Confirm, "Drop In"),
                (PromptGlyph::Back, "Back to Overview"),
            ],
            scale,
        );
    } else if session.last_snapshot.mode == SkierMode::Crashed {
        paint_prompt_bar(
            ctx,
            theme,
            device,
            &[
                (PromptGlyph::HoldRestart, "Restart"),
                (PromptGlyph::ActionY, "Watch Replay"),
                (PromptGlyph::LookBack, "Look Back"),
                (PromptGlyph::Pause, "Pause"),
            ],
            scale,
        );
    } else {
        paint_prompt_bar(
            ctx,
            theme,
            device,
            &[
                (PromptGlyph::SetPin, "Set Pin"),
                (PromptGlyph::HoldRestart, "Return to Pin"),
                (PromptGlyph::Camera, "Camera"),
                (PromptGlyph::LookBack, "Look Back"),
                (PromptGlyph::Pause, "Pause"),
            ],
            scale,
        );
    }

    cmd
}

fn draw_look_back(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();
    let aspect = screen.width() / screen.height().max(1.0);
    let mut cmd = UiCommand::None;

    // 1. Project and paint the recorded skied line over the mountain face!
    let line_painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("lookback_line"),
    ));
    let pts = session.trail.points();
    for pair in pts.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if a.segment != b.segment {
            continue;
        }
        let Some((ua, va)) = session
            .last_view
            .project_uv(a.pos + DVec3::Y * 0.25, aspect)
        else {
            continue;
        };
        let Some((ub, vb)) = session
            .last_view
            .project_uv(b.pos + DVec3::Y * 0.25, aspect)
        else {
            continue;
        };
        let pa = pos2(
            screen.left() + ua * screen.width(),
            screen.top() + va * screen.height(),
        );
        let pb = pos2(
            screen.left() + ub * screen.width(),
            screen.top() + vb * screen.height(),
        );
        let rgba = Trail::color_for(b, session.overlay);
        let col = Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3]);
        line_painter.line_segment(
            [pa, pb],
            Stroke::new(6.0 * scale, Color32::from_rgba_unmultiplied(8, 16, 36, 175)),
        );
        line_painter.line_segment([pa, pb], Stroke::new(3.2 * scale, col));
    }

    // Start & finish endpoints on the line (avoid overlapping if close on screen).
    if let Some((_, _, start, end)) = session.trail.summary() {
        let s_uv = session.last_view.project_uv(start + DVec3::Y * 1.2, aspect);
        let e_uv = session.last_view.project_uv(end + DVec3::Y * 1.2, aspect);
        let s_px = s_uv.map(|(u, v)| {
            pos2(
                screen.left() + u * screen.width(),
                screen.top() + v * screen.height(),
            )
        });
        let e_px = e_uv.map(|(u, v)| {
            pos2(
                screen.left() + u * screen.width(),
                screen.top() + v * screen.height(),
            )
        });
        let distinct = match (s_px, e_px) {
            (Some(a), Some(b)) => a.distance(b) > 54.0 * scale,
            _ => true,
        };
        if let Some(a) = s_px
            && distinct
        {
            paint_world_beacon(ctx, theme, a, "START", "", theme.accent(), scale * 0.85);
        }
        if let Some(b) = e_px {
            paint_world_beacon(
                ctx,
                theme,
                b,
                "FINISH",
                "",
                theme.accent_warm(),
                scale * 0.85,
            );
        }
    }

    // 2. Top-left header + overlay legend card.
    let card_w = 310.0 * scale;
    let card_h = 152.0 * scale;
    let card = Rect::from_min_size(
        pos2(screen.left() + 24.0 * scale, screen.top() + 20.0 * scale),
        vec2(card_w, card_h),
    );
    let bg = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("lookback_card_bg"),
    ));
    paint_slant_rect(
        &bg,
        card,
        theme.slant * 0.65 * scale,
        theme.panel_bg(),
        Stroke::new(1.5, theme.accent()),
    );
    paint_italic_wordmark(
        &bg,
        pos2(card.left() + 18.0 * scale, card.top() + 14.0 * scale),
        "LOOK BACK",
        22.0 * scale,
        theme.text_primary(),
        Color32::from_rgba_unmultiplied(0, 0, 0, 160),
    );
    bg.text(
        pos2(card.left() + 18.0 * scale, card.top() + 48.0 * scale),
        Align2::LEFT_CENTER,
        format!("OVERLAY: {}", session.overlay.label().to_uppercase()),
        FontId::proportional(12.5 * scale),
        theme.accent_warm(),
    );

    // Gradient scale bar matching the active LineOverlay.
    let grad_rect = Rect::from_min_size(
        pos2(card.left() + 18.0 * scale, card.top() + 62.0 * scale),
        vec2(card_w - 36.0 * scale, 12.0 * scale),
    );
    let segs = 24;
    for i in 0..segs {
        let t = i as f32 / (segs - 1) as f32;
        let sample = crate::game::trail::TrailPoint {
            pos: DVec3::ZERO,
            speed: t * 25.0,
            load: t * 1800.0,
            slip: t * 8.0,
            segment: 0,
        };
        let rgba = Trail::color_for(&sample, session.overlay);
        let x0 = grad_rect.left() + (i as f32 / segs as f32) * grad_rect.width();
        let x1 = grad_rect.left() + ((i + 1) as f32 / segs as f32) * grad_rect.width();
        bg.rect_filled(
            Rect::from_min_max(pos2(x0, grad_rect.top()), pos2(x1, grad_rect.bottom())),
            0.0,
            Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], 245),
        );
    }
    let (lo_lbl, hi_lbl) = session.overlay.range_labels();
    bg.text(
        pos2(grad_rect.left(), grad_rect.bottom() + 10.0 * scale),
        Align2::LEFT_CENTER,
        lo_lbl,
        FontId::monospace(10.5 * scale),
        theme.text_muted(),
    );
    bg.text(
        pos2(grad_rect.right(), grad_rect.bottom() + 10.0 * scale),
        Align2::RIGHT_CENTER,
        hi_lbl,
        FontId::monospace(10.5 * scale),
        theme.text_muted(),
    );

    egui::Area::new(egui::Id::unique("lookback_actions"))
        .fade_in(false)
        .fixed_pos(pos2(card.left() + 16.0 * scale, card.top() + 106.0 * scale))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                if slant_tab(ui, theme, "OVERLAY", true, scale).clicked() {
                    cmd = UiCommand::CycleOverlay;
                }
                if slant_tab(ui, theme, "REPLAY", false, scale).clicked() {
                    cmd = UiCommand::EnterReplay;
                }
                if slant_tab(ui, theme, "SKI", false, scale).clicked() {
                    cmd = UiCommand::Back;
                }
            });
        });

    paint_prompt_bar(
        ctx,
        theme,
        device,
        &[
            (PromptGlyph::Orbit, "Orbit Face"),
            (PromptGlyph::Zoom, "Zoom"),
            (PromptGlyph::ActionY, "Overlay"),
            (PromptGlyph::ActionX, "Replay"),
            (PromptGlyph::Back, "Return"),
        ],
        scale,
    );

    cmd
}

fn draw_replay(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();
    let mut cmd = UiCommand::None;

    let bg = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("replay_hud_bg"),
    ));

    // Top-left REPLAY badge + active shot label.
    let shot_label = session
        .last_replay_frame
        .as_ref()
        .map(|f| {
            if f.free_orbit {
                "FREE ORBIT"
            } else {
                shot_kind_name(f.shot_kind)
            }
        })
        .unwrap_or("DIRECTOR");
    let speed = session
        .last_replay_frame
        .as_ref()
        .map_or(1.0, |f| f.playback_speed);
    let paused = session
        .replay_player
        .as_ref()
        .is_some_and(|p| p.is_paused());
    let speed_str = if paused {
        "PAUSED".to_string()
    } else if speed < 0.85 {
        format!("{speed:.2}x SLOW-MO")
    } else {
        format!("{speed:.1}x")
    };

    let hdr = Rect::from_min_size(
        pos2(screen.left() + 24.0 * scale, screen.top() + 20.0 * scale),
        vec2(280.0 * scale, 64.0 * scale),
    );
    paint_slant_rect(
        &bg,
        hdr,
        theme.slant * 0.65 * scale,
        theme.panel_bg(),
        Stroke::new(1.5, theme.accent_warm()),
    );
    paint_italic_wordmark(
        &bg,
        pos2(hdr.left() + 18.0 * scale, hdr.top() + 10.0 * scale),
        "REPLAY",
        20.0 * scale,
        theme.text_primary(),
        Color32::from_rgba_unmultiplied(0, 0, 0, 160),
    );
    bg.text(
        pos2(hdr.left() + 18.0 * scale, hdr.top() + 46.0 * scale),
        Align2::LEFT_CENTER,
        format!("{shot_label}   •   {speed_str}"),
        FontId::monospace(11.0 * scale),
        theme.accent(),
    );

    // Bottom transport & scrub bar.
    if let Some(player) = &session.replay_player {
        let clip = player.clip();
        let start = clip.start_time();
        let end = clip.end_time().max(start + 0.01);
        let mut t = player.replay_time();

        let bar_w = (screen.width() - 64.0 * scale).min(860.0 * scale);
        let bar_h = 74.0 * scale;
        let bar_rect = Rect::from_center_size(
            pos2(
                screen.center().x,
                screen.bottom() - bar_h * 0.5 - 46.0 * scale,
            ),
            vec2(bar_w, bar_h),
        );
        paint_slant_rect(
            &bg,
            bar_rect,
            theme.slant * 0.6 * scale,
            theme.panel_bg(),
            Stroke::new(1.5, Color32::from_rgba_unmultiplied(80, 160, 230, 140)),
        );

        egui::Area::new(egui::Id::unique("replay_transport"))
            .fade_in(false)
            .fixed_pos(pos2(
                bar_rect.left() + 20.0 * scale,
                bar_rect.top() + 10.0 * scale,
            ))
            .show(ctx, |ui| {
                let inner_w = bar_w - 40.0 * scale;
                ui.set_min_width(inner_w);
                ui.set_max_width(inner_w);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{:.1}s", t - start))
                            .monospace()
                            .size(12.0 * scale)
                            .color(theme.accent()),
                    );
                    let slider = egui::Slider::new(&mut t, start..=end)
                        .show_value(false)
                        .trailing_fill(true);
                    ui.spacing_mut().slider_width = (inner_w - 115.0 * scale).max(160.0);
                    if ui.add(slider).changed() {
                        cmd = UiCommand::ReplayScrub(t);
                    }
                    ui.label(
                        RichText::new(format!("{:.1}s", end - start))
                            .monospace()
                            .size(12.0 * scale)
                            .color(theme.text_muted()),
                    );
                });
                ui.add_space(4.0 * scale);
                ui.horizontal(|ui| {
                    let pp = if paused { "PLAY" } else { "PAUSE" };
                    if slant_tab(ui, theme, pp, true, scale).clicked() {
                        cmd = UiCommand::ReplayTogglePause;
                    }
                    if slant_tab(ui, theme, "SLOW-MO", speed < 0.85 && !paused, scale).clicked() {
                        cmd = UiCommand::ReplayToggleSlowMo;
                    }
                    if slant_tab(ui, theme, "PREV SHOT", false, scale).clicked() {
                        cmd = UiCommand::ReplayPrevShot;
                    }
                    if slant_tab(ui, theme, "NEXT SHOT", false, scale).clicked() {
                        cmd = UiCommand::ReplayNextShot;
                    }
                    if slant_tab(ui, theme, "FREE ORBIT", player.is_free_orbit(), scale).clicked() {
                        cmd = UiCommand::ReplayToggleOrbit;
                    }
                    if slant_tab(ui, theme, "EXIT", false, scale).clicked() {
                        cmd = UiCommand::ExitReplay;
                    }
                });
            });
    }

    paint_prompt_bar(
        ctx,
        theme,
        device,
        &[
            (PromptGlyph::Confirm, "Play/Pause"),
            (PromptGlyph::Scrub, "Scrub"),
            (PromptGlyph::SlowMo, "Slow-Mo"),
            (PromptGlyph::Tabs, "Shot"),
            (PromptGlyph::FreeOrbit, "Free Orbit"),
            (PromptGlyph::Back, "Exit"),
        ],
        scale,
    );

    cmd
}

fn draw_pause(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();
    let slide = theme.slide_offset(session.transition_t, scale);
    let mut cmd = UiCommand::None;

    let bg = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("pause_scrim"),
    ));
    bg.rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(6, 14, 30, 145));

    let card_w = 340.0 * scale;
    let left_x = screen.left() + 56.0 * scale - slide;
    let top_y = screen.top() + 58.0 * scale;

    paint_italic_wordmark(
        &bg,
        pos2(left_x, top_y),
        "PAUSED",
        42.0 * scale,
        theme.text_primary(),
        Color32::from_rgba_unmultiplied(0, 0, 0, 180),
    );
    paint_accent_bar(
        &bg,
        Rect::from_min_size(
            pos2(left_x, top_y + 52.0 * scale),
            vec2(card_w, 6.0 * scale),
        ),
        theme.slant * scale,
        theme.accent(),
        theme.accent_warm(),
    );

    egui::Area::new(egui::Id::unique("pause_menu"))
        .fade_in(false)
        .fixed_pos(pos2(left_x, top_y + 72.0 * scale))
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 7.0 * scale;
            let btn_h = 42.0 * scale;
            let mut items: Vec<(&str, UiCommand, Color32)> = vec![
                ("RESUME", UiCommand::Resume, theme.accent()),
                ("RESTART RUN", UiCommand::RestartRun, theme.accent_warm()),
                ("LOOK BACK", UiCommand::EnterLookBack, theme.accent()),
                ("WATCH REPLAY", UiCommand::EnterReplay, theme.accent()),
                ("CHANGE DROP", UiCommand::GoOverview, theme.accent()),
                ("CLEAR TRACKS", UiCommand::ClearTracks, theme.accent()),
                ("SETTINGS", UiCommand::OpenSettings, theme.accent()),
            ];
            if !cfg!(target_arch = "wasm32") {
                items.push(("QUIT", UiCommand::Quit, theme.accent_alert()));
            }
            for (i, (label, action, accent)) in items.into_iter().enumerate() {
                if slant_menu_button(
                    ui,
                    theme,
                    card_w,
                    btn_h,
                    label,
                    None,
                    session.pause_focus == i,
                    accent,
                    scale,
                )
                .clicked()
                {
                    cmd = action;
                }
            }
        });

    paint_prompt_bar(
        ctx,
        theme,
        device,
        &[
            (PromptGlyph::Navigate, "Move"),
            (PromptGlyph::Confirm, "Select"),
            (PromptGlyph::Back, "Resume"),
        ],
        scale,
    );

    cmd
}

fn draw_settings(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &mut GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();
    let slide = theme.slide_offset(session.transition_t, scale);
    let mut cmd = UiCommand::None;

    let bg = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("settings_scrim"),
    ));
    bg.rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(6, 14, 30, 178));

    let panel_w = (880.0 * scale).min(screen.width() - 56.0 * scale);
    let panel_h = (screen.height() - 96.0 * scale).min(580.0 * scale);
    let panel_rect = Rect::from_center_size(
        pos2(
            screen.center().x - slide * 0.5,
            screen.center().y - 12.0 * scale,
        ),
        vec2(panel_w, panel_h),
    );
    paint_slant_rect(
        &bg,
        panel_rect,
        theme.slant * 0.65 * scale,
        theme.panel_bg(),
        Stroke::new(1.5, theme.accent()),
    );

    egui::Area::new(egui::Id::unique("settings_area"))
        .fade_in(false)
        .fixed_pos(pos2(
            panel_rect.left() + 26.0 * scale,
            panel_rect.top() + 18.0 * scale,
        ))
        .default_size(vec2(panel_w - 52.0 * scale, panel_h - 36.0 * scale))
        .show(ctx, |ui| {
            let inner_w = panel_w - 52.0 * scale;
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            ui.set_min_height(panel_h - 36.0 * scale);

            let (hdr, _) =
                ui.allocate_exact_size(vec2(inner_w, 36.0 * scale), egui::Sense::hover());
            paint_italic_wordmark(
                ui.painter(),
                hdr.min,
                "SETTINGS",
                26.0 * scale,
                theme.text_primary(),
                Color32::from_rgba_unmultiplied(0, 0, 0, 160),
            );
            paint_accent_bar(
                ui.painter(),
                Rect::from_min_size(
                    pos2(hdr.left(), hdr.bottom() - 4.0 * scale),
                    vec2(inner_w, 4.0 * scale),
                ),
                theme.slant * scale,
                theme.accent(),
                theme.accent_warm(),
            );
            ui.add_space(12.0 * scale);

            let mut changed = false;
            let s = &mut session.settings;
            let focus = session.settings_focus;

            let body_h = (panel_h - 116.0 * scale).max(260.0);
            egui::ScrollArea::vertical()
                .min_scrolled_height(body_h)
                .max_height(body_h)
                .show(ui, |ui| {
                    ui.columns(2, |cols| {
                        cols[0].spacing_mut().slider_width = 128.0 * scale;
                        cols[1].spacing_mut().slider_width = 148.0 * scale;
                        // Left column: Gameplay & Camera
                        cols[0].label(
                            RichText::new("GAMEPLAY & CAMERA")
                                .size(12.5 * scale)
                                .strong()
                                .color(theme.accent()),
                        );
                        cols[0].add_space(6.0 * scale);

                        changed |= setting_enum_row(
                            &mut cols[0],
                            theme,
                            "Assist Level",
                            focus == 0,
                            scale,
                            &[
                                (Assist::Raw, "Raw"),
                                (Assist::SkilledLegs, "Skilled"),
                                (Assist::TrainingWheels, "Assisted"),
                            ],
                            &mut s.assist,
                        );
                        changed |= setting_enum_row(
                            &mut cols[0],
                            theme,
                            "Control Scheme",
                            focus == 1,
                            scale,
                            &[
                                (ControlScheme::ExtendFlex, "A: Extend/Flex"),
                                (ControlScheme::PopDrift, "B: Pop/Drift"),
                            ],
                            &mut s.scheme,
                        );
                        changed |= setting_enum_row(
                            &mut cols[0],
                            theme,
                            "Camera",
                            focus == 2,
                            scale,
                            &[
                                (CameraPreset::Chase, "Chase"),
                                (CameraPreset::Close, "Close"),
                                (CameraPreset::First, "First"),
                            ],
                            &mut s.camera,
                        );
                        changed |= setting_slider_row(
                            &mut cols[0],
                            theme,
                            "Field of View",
                            focus == 3,
                            scale,
                            &mut s.fov,
                            42.0..=95.0,
                            "°",
                        );
                        changed |= setting_enum_row(
                            &mut cols[0],
                            theme,
                            "Graphics Tier",
                            focus == 4,
                            scale,
                            &[
                                (GraphicsTier::High, "High"),
                                (GraphicsTier::Medium, "Medium"),
                            ],
                            &mut s.tier,
                        );
                        changed |= setting_enum_row(
                            &mut cols[0],
                            theme,
                            "HUD Display",
                            focus == 11,
                            scale,
                            &[(HudMode::Off, "Off"), (HudMode::Minimal, "Speed + Slope")],
                            &mut s.hud,
                        );
                        changed |= setting_toggle_row(
                            &mut cols[0],
                            theme,
                            "Reduced Motion",
                            focus == 12,
                            scale,
                            &mut s.reduced_motion,
                        );
                        changed |= setting_toggle_row(
                            &mut cols[0],
                            theme,
                            "Invert Look Y",
                            focus == 13,
                            scale,
                            &mut s.invert_look_y,
                        );
                        changed |= setting_toggle_row(
                            &mut cols[0],
                            theme,
                            "Invert Look X",
                            focus == 14,
                            scale,
                            &mut s.invert_look_x,
                        );

                        // Right column: Audio & Rumble
                        cols[1].label(
                            RichText::new("AUDIO & HAPTICS")
                                .size(12.5 * scale)
                                .strong()
                                .color(theme.accent_warm()),
                        );
                        cols[1].add_space(6.0 * scale);

                        changed |= setting_slider_row(
                            &mut cols[1],
                            theme,
                            "Master Volume",
                            focus == 5,
                            scale,
                            &mut s.volumes.master,
                            0.0..=1.0,
                            "",
                        );
                        changed |= setting_slider_row(
                            &mut cols[1],
                            theme,
                            "Snow Volume",
                            focus == 6,
                            scale,
                            &mut s.volumes.snow,
                            0.0..=1.0,
                            "",
                        );
                        changed |= setting_slider_row(
                            &mut cols[1],
                            theme,
                            "Wind Volume",
                            focus == 7,
                            scale,
                            &mut s.volumes.wind,
                            0.0..=1.0,
                            "",
                        );
                        changed |= setting_slider_row(
                            &mut cols[1],
                            theme,
                            "Ambience Volume",
                            focus == 8,
                            scale,
                            &mut s.volumes.ambience,
                            0.0..=1.0,
                            "",
                        );
                        changed |= setting_slider_row(
                            &mut cols[1],
                            theme,
                            "UI Volume",
                            focus == 9,
                            scale,
                            &mut s.volumes.ui,
                            0.0..=1.0,
                            "",
                        );
                        changed |= setting_slider_row(
                            &mut cols[1],
                            theme,
                            "Rumble Strength",
                            focus == 10,
                            scale,
                            &mut s.rumble,
                            0.0..=1.0,
                            "",
                        );
                    });
                });

            if changed {
                cmd = UiCommand::SaveSettings;
            }
            ui.add_space(10.0 * scale);
            if slant_tab(ui, theme, "DONE / BACK", true, scale).clicked() {
                cmd = UiCommand::Back;
            }
        });

    paint_prompt_bar(
        ctx,
        theme,
        device,
        &[
            (PromptGlyph::Navigate, "Adjust"),
            (PromptGlyph::Back, "Save & Back"),
        ],
        scale,
    );

    cmd
}

fn setting_pill(
    ui: &mut Ui,
    theme: &UiTheme,
    label: &str,
    selected: bool,
    scale: f32,
) -> egui::Response {
    let fill = if selected {
        theme.accent()
    } else {
        Color32::from_rgba_unmultiplied(22, 42, 80, 225)
    };
    let text_col = if selected {
        theme.text_dark()
    } else {
        theme.text_primary()
    };
    let stroke = if selected {
        Stroke::new(1.2, theme.accent())
    } else {
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(92, 148, 214, 140))
    };
    ui.add(
        egui::Button::new(
            RichText::new(label)
                .size(12.0 * scale)
                .strong()
                .color(text_col),
        )
        .fill(fill)
        .stroke(stroke)
        .corner_radius(3.0 * scale),
    )
}

fn setting_enum_row<T: Copy + PartialEq>(
    ui: &mut Ui,
    theme: &UiTheme,
    label: &str,
    focused: bool,
    scale: f32,
    choices: &[(T, &str)],
    value: &mut T,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let col = if focused {
            theme.accent()
        } else {
            theme.text_primary()
        };
        ui.label(RichText::new(label).size(13.0 * scale).color(col));
        ui.add_space(6.0 * scale);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(14.0 * scale);
            for &(v, txt) in choices.iter().rev() {
                if setting_pill(ui, theme, txt, *value == v, scale).clicked() {
                    *value = v;
                    changed = true;
                }
            }
        });
    });
    ui.add_space(4.0 * scale);
    changed
}

fn setting_slider_row(
    ui: &mut Ui,
    theme: &UiTheme,
    label: &str,
    focused: bool,
    scale: f32,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    suffix: &str,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let col = if focused {
            theme.accent()
        } else {
            theme.text_primary()
        };
        ui.label(RichText::new(label).size(13.0 * scale).color(col));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(14.0 * scale);
            let slider = egui::Slider::new(value, range)
                .suffix(suffix)
                .max_decimals(if suffix.is_empty() { 2 } else { 0 });
            if ui.add(slider).changed() {
                changed = true;
            }
        });
    });
    ui.add_space(4.0 * scale);
    changed
}

fn setting_toggle_row(
    ui: &mut Ui,
    theme: &UiTheme,
    label: &str,
    focused: bool,
    scale: f32,
    value: &mut bool,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let col = if focused {
            theme.accent()
        } else {
            theme.text_primary()
        };
        ui.label(RichText::new(label).size(13.0 * scale).color(col));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(14.0 * scale);
            let txt = if *value { "ON" } else { "OFF" };
            if setting_pill(ui, theme, txt, *value, scale).clicked() {
                *value = !*value;
                changed = true;
            }
        });
    });
    ui.add_space(4.0 * scale);
    changed
}

/// Paints a crisp 3D-projected pin / drop-point diamond beacon and label.
fn paint_world_beacon(
    ctx: &egui::Context,
    theme: &UiTheme,
    pos: Pos2,
    label: &str,
    detail: &str,
    color: Color32,
    scale: f32,
) {
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Middle,
        egui::Id::unique("world_beacons"),
    ));
    let r = 8.0 * scale;
    let diamond = vec![
        pos2(pos.x, pos.y - r),
        pos2(pos.x + r, pos.y),
        pos2(pos.x, pos.y + r),
        pos2(pos.x - r, pos.y),
    ];
    painter.line_segment(
        [
            pos2(pos.x, pos.y + r),
            pos2(pos.x, pos.y + r + 18.0 * scale),
        ],
        Stroke::new(2.0 * scale, color),
    );
    painter.add(Shape::convex_polygon(
        diamond,
        color,
        Stroke::new(1.5 * scale, theme.text_dark()),
    ));

    let tag = if detail.is_empty() {
        label.to_string()
    } else {
        format!("{label}  {detail}")
    };
    let w = (tag.len() as f32 * 7.2 + 18.0) * scale;
    let box_rect =
        Rect::from_center_size(pos2(pos.x, pos.y - r - 15.0 * scale), vec2(w, 22.0 * scale));
    paint_slant_rect(
        &painter,
        box_rect,
        4.0 * scale,
        theme.panel_bg(),
        Stroke::new(1.2, color),
    );
    painter.text(
        box_rect.center(),
        Align2::CENTER_CENTER,
        tag,
        FontId::proportional(11.0 * scale),
        theme.text_primary(),
    );
}

fn shot_kind_name(kind: ShotKind) -> &'static str {
    match kind {
        ShotKind::LongLensFollow => "LONG LENS FOLLOW",
        ShotKind::LowTracksidePan => "LOW TRACKSIDE PAN",
        ShotKind::HelicopterOrbit => "HELICOPTER ORBIT",
        ShotKind::SprayInLens => "SPRAY IN LENS",
        ShotKind::LandingFromBelow => "LANDING FROM BELOW",
        ShotKind::SkiTip => "SKI TIP",
        ShotKind::Helmet => "HELMET CAM",
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn narrow_overview_layout_draws_with_valid_panel_bounds() {
    let mut session = GameSession::new_sync(Default::default(), false).unwrap();
    session.apply_command(UiCommand::GoOverview);
    let ctx = egui::Context::default();
    let theme = UiTheme::load_embedded();
    for width in [640.0, 800.0, 1280.0] {
        let mut output = ctx.run_pass(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 580.0))),
                ..Default::default()
            },
            |ctx| {
                let scale = UiTheme::scale_for(ctx.content_rect());
                theme.apply_to_ctx(ctx, scale);
                draw_screen(ctx, &theme, &mut session, InputDevice::KeyboardMouse, scale);
            },
        );
        let shapes = output.shapes.len();
        output.textures_delta.clear();
        assert!(shapes > 0);
    }
}
