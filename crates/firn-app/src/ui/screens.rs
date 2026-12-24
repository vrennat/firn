//! All game shell screens: Loading, Title, Mountain Overview, Skiing HUD,
//! Look-Back with colored 3D line overlay, Replay bar, Pause, and Settings.

mod hud;
mod overview;
mod playback;
mod settings;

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
use egui::emath::GuiRounding;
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
        Screen::Overview => overview::draw_overview(ctx, theme, session, device, scale),
        Screen::Skiing => hud::draw_skiing(ctx, theme, session, device, scale),
        Screen::LookBack => playback::draw_look_back(ctx, theme, session, device, scale),
        Screen::Replay => playback::draw_replay(ctx, theme, session, device, scale),
        Screen::Pause => draw_pause(ctx, theme, session, device, scale),
        Screen::Settings { .. } => settings::draw_settings(ctx, theme, session, device, scale),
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
            ui.spacing_mut().item_spacing.y = (10.0 * scale).round_ui();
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
            ui.spacing_mut().item_spacing.y = (7.0 * scale).round_ui();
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

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn narrow_overview_layout_draws_with_valid_panel_bounds() {
    let mut session = GameSession::new_sync(Default::default(), false).unwrap();
    session.apply_command(UiCommand::GoOverview);
    let ctx = egui::Context::default();
    let theme = UiTheme::load_embedded();
    for width in [640.0, 640.0, 800.0, 800.0, 1280.0] {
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
        assert!(
            !output.shapes.iter().any(|s| matches!(&s.shape,
                egui::Shape::Text(t) if t.galley.text() == "Unaligned"
            )),
            "egui layout diagnostics at {width}"
        );
    }
}
