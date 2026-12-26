//! All game shell screens: Loading, Title, Mountains, Mountain Overview, Skiing HUD,
//! Look-Back with colored 3D line overlay, Replay bar, Pause, and Settings.

mod company;
mod confirm;
mod expedition;
mod help;
mod hud;
mod overview;
mod places;
mod playback;
mod race;
mod settings;
mod wardrobe;

use crate::{
    camera::Mode as CamMode,
    controls::InputDevice,
    game::{
        Confirm, GameSession, MenuItem, OverviewTab, PlacesTab, Screen, Tone, UiCommand,
        trail::Trail,
    },
    replay::ShotKind,
    settings::{HudMode, TimeOfDay},
    ui::{
        prompts::{PromptGlyph, paint_prompt_bar},
        theme::{
            UiTheme, menu_button, paint_accent_bar, paint_italic_wordmark, paint_slant_rect,
            pointer_moved, slant_menu_button, slant_tab, wordmark_height,
        },
    },
};
use egui::emath::GuiRounding;
use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Shape, Stroke, Ui, pos2, vec2};
use firn_sim::{
    ski::SkiPreset,
    skier::{Landed, Trick},
    snapshot::SkierMode,
};
use glam::DVec3;
use std::f32::consts::TAU;

pub fn draw_screen(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &mut GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let below = match session.screen {
        Screen::Loading { .. } => draw_loading(ctx, theme, session, scale),
        Screen::Expedition => expedition::draw(ctx, theme, session, device, scale),
        Screen::Title => draw_title(ctx, theme, session, device, scale),
        Screen::Places => places::draw_places(
            ctx,
            theme,
            session,
            crate::game::places::places(),
            device,
            scale,
        ),
        Screen::Overview => overview::draw_overview(ctx, theme, session, device, scale),
        Screen::Skiing => hud::draw_skiing(ctx, theme, session, device, scale),
        Screen::LookBack => playback::draw_look_back(ctx, theme, session, device, scale),
        Screen::Replay => playback::draw_replay(ctx, theme, session, device, scale),
        Screen::Pause => draw_pause(ctx, theme, session, device, scale),
        Screen::Settings { .. } => settings::draw_settings(ctx, theme, session, device, scale),
        Screen::Controls { .. } => help::draw_controls(ctx, theme, session, device, scale),
        Screen::Wardrobe { .. } => wardrobe::draw_wardrobe(ctx, theme, session, device, scale),
    };
    if !matches!(session.screen, Screen::Loading { .. }) {
        paint_toast(ctx, theme, session, scale);
    }
    company::paint(ctx, theme, session, scale);
    if session.settings.show_fps {
        paint_fps(ctx, theme, session, scale);
    }
    match session.confirm {
        Some(confirm) => confirm::draw_confirm(ctx, theme, session, confirm, device, scale),
        None => below,
    }
}

/// Brief notice at the top of whichever screen is showing.
fn paint_toast(ctx: &egui::Context, theme: &UiTheme, session: &GameSession, scale: f32) {
    let (msg, color) = if session.pin_toast_timer > 0.0 {
        ("PIN SET".to_owned(), theme.accent_warm())
    } else if let Some((msg, _)) = &session.status_banner {
        (msg.to_uppercase(), theme.accent())
    } else {
        return;
    };
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("toast"),
    ));
    let galley = painter.layout_no_wrap(msg, FontId::proportional(13.5 * scale), color);
    let screen = ctx.content_rect();
    let rect = Rect::from_center_size(
        pos2(screen.center().x, screen.top() + 32.0 * scale),
        vec2(galley.size().x + 42.0 * scale, 34.0 * scale),
    );
    paint_slant_rect(
        &painter,
        rect,
        theme.slant * 0.6 * scale,
        theme.panel_solid(),
        Stroke::new(1.8 * scale, color),
    );
    painter.galley(rect.center() - galley.size() * 0.5, galley, color);
}

#[cfg(target_arch = "wasm32")]
fn limits(_: &GameSession) -> Option<String> {
    None
}
/// What is aimed for, the size of the picture, and what is in the way of more.
#[cfg(not(target_arch = "wasm32"))]
fn limits(session: &GameSession) -> Option<String> {
    let p = session.pacing.as_ref()?;
    let mut text = format!(
        "of {:.0}  picture {:.0}%",
        p.goal.period().recip(),
        p.size * 100.0
    );
    if let Some(who) = p.held_by(session.fps) {
        text += "  limit: ";
        text += who;
    }
    Some(text)
}
/// Frames a second and, small, what is aimed for and what is in the way of it.
fn paint_fps(ctx: &egui::Context, theme: &UiTheme, session: &GameSession, scale: f32) {
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("fps"),
    ));
    let line = |text: String, size: f32, color| {
        painter.layout_no_wrap(text, FontId::monospace(size * scale), color)
    };
    let mut lines = vec![line(
        format!("{:.0} FPS", session.fps),
        11.0,
        theme.text_primary(),
    )];
    lines.extend(limits(session).map(|text| line(text, 8.5, theme.text_muted())));
    let at = ctx.content_rect().min + vec2(6.0, 4.0) * scale;
    let size = lines.iter().fold(vec2(0.0, 0.0), |all, l| {
        vec2(all.x.max(l.size().x), all.y + l.size().y)
    });
    painter.rect_filled(
        Rect::from_min_size(at, size).expand(3.0 * scale),
        2.0 * scale,
        theme.panel_bg(),
    );
    let mut y = at.y;
    for line in lines {
        let height = line.size().y;
        painter.galley(pos2(at.x, y), line, Color32::WHITE);
        y += height;
    }
}

/// Dims the scene and paints the large centred panel shared by Settings and
/// Controls. Returns its area and a painter for its layer.
fn paint_panel(
    ctx: &egui::Context,
    theme: &UiTheme,
    title: &str,
    transition_t: f32,
    scale: f32,
) -> (Rect, egui::Painter) {
    let screen = ctx.content_rect();
    let slide = theme.slide_offset(transition_t, scale);
    let bg = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("panel_bg"),
    ));
    bg.rect_filled(screen, 0.0, theme.scrim());
    let size = vec2(
        (880.0 * scale).min(screen.width() - 56.0 * scale),
        (580.0 * scale).min(screen.height() - 84.0 * scale),
    );
    let panel = Rect::from_center_size(
        pos2(
            screen.center().x - slide * 0.5,
            screen.center().y - 14.0 * scale,
        ),
        size,
    );
    paint_slant_rect(
        &bg,
        panel,
        theme.slant * 0.65 * scale,
        theme.panel_bg(),
        Stroke::new(1.5, theme.accent()),
    );
    let left = panel.left() + 26.0 * scale;
    paint_italic_wordmark(
        &bg,
        pos2(left, panel.top() + 18.0 * scale),
        title,
        26.0 * scale,
        theme.text_primary(),
        Color32::from_black_alpha(160),
    );
    paint_accent_bar(
        &bg,
        Rect::from_min_size(
            pos2(left, panel.top() + 54.0 * scale),
            vec2(size.x - 52.0 * scale, 4.0 * scale),
        ),
        theme.slant * scale,
        theme.accent(),
        theme.accent_warm(),
    );
    (panel, bg)
}

/// Draws a slider along `track`. Returns the fraction under a pressed pointer.
fn slant_slider(
    ui: &mut Ui,
    theme: &UiTheme,
    id: egui::Id,
    track: Rect,
    fraction: f32,
    lit: bool,
    scale: f32,
) -> Option<f32> {
    let slant = 3.0 * scale;
    paint_slant_rect(
        ui.painter(),
        track,
        slant,
        theme.well(),
        Stroke::new(1.0, theme.outline()),
    );
    let x = track.left() + track.width() * fraction;
    if fraction > 0.0 {
        let filled = Rect::from_min_max(track.min, pos2(x, track.bottom()));
        paint_slant_rect(ui.painter(), filled, slant, theme.accent(), Stroke::NONE);
    }
    // Wider than it looks, so the ends are easy to reach.
    let grab = track.expand2(vec2(10.0, 9.0) * scale);
    let resp = ui.interact(grab, id, egui::Sense::click_and_drag());
    let knob_h = if lit || resp.hovered() { 24.0 } else { 20.0 };
    paint_slant_rect(
        ui.painter(),
        Rect::from_center_size(pos2(x, track.center().y), vec2(8.0, knob_h) * scale),
        5.0 * scale,
        theme.text_primary(),
        Stroke::new(1.0, theme.text_dark()),
    );
    resp.interact_pointer_pos()
        .map(|p| ((p.x - track.left()) / track.width()).clamp(0.0, 1.0))
}

/// Draws a vertical menu. The pointer moves the same focus as the keyboard and
/// pad, so only one entry is ever lit. Rows shrink to fit `size.y`.
fn menu_list(
    ui: &mut Ui,
    theme: &UiTheme,
    items: &[MenuItem],
    focus: &mut usize,
    size: egui::Vec2,
    row_h: f32,
    scale: f32,
) -> UiCommand {
    menu_list_with_side(ui, theme, items, focus, size, row_h, None, scale)
}

fn menu_list_with_side(
    ui: &mut Ui,
    theme: &UiTheme,
    items: &[MenuItem],
    focus: &mut usize,
    size: egui::Vec2,
    row_h: f32,
    side: Option<(UiCommand, &'static str, UiCommand)>,
    scale: f32,
) -> UiCommand {
    let mut cmd = UiCommand::None;
    let gap = (row_h * 0.17).round_ui();
    let row_h = row_h.min(size.y / items.len() as f32 - gap).max(22.0);
    ui.spacing_mut().item_spacing.y = gap;
    let moved = pointer_moved(ui);
    for (i, item) in items.iter().enumerate() {
        let accent = match item.tone {
            Tone::Normal => theme.accent(),
            Tone::Warm => theme.accent_warm(),
            Tone::Danger => theme.accent_alert(),
        };
        let sub = (!item.detail.is_empty()).then_some(item.detail.as_str());
        if let Some((ref target, side_label, ref side_cmd)) = side
            && item.command == *target
        {
            let side_w = 108.0 * scale;
            let main_w = (size.x - side_w - 6.0 * scale).max(120.0 * scale);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = (6.0 * scale).round_ui();
                let resp = menu_button(
                    ui,
                    theme,
                    vec2(main_w, row_h),
                    item.label,
                    sub,
                    *focus == i,
                    accent,
                    scale,
                );
                if moved && resp.hovered() {
                    *focus = i;
                }
                if resp.clicked() {
                    *focus = i;
                    cmd = item.command.clone();
                }
                if menu_button(
                    ui,
                    theme,
                    vec2(side_w, row_h),
                    side_label,
                    None,
                    false,
                    theme.accent_alert(),
                    scale,
                )
                .clicked()
                {
                    cmd = side_cmd.clone();
                }
            });
            continue;
        }
        let resp = menu_button(
            ui,
            theme,
            vec2(size.x, row_h),
            item.label,
            sub,
            *focus == i,
            accent,
            scale,
        );
        if moved && resp.hovered() {
            *focus = i;
        }
        if resp.clicked() {
            *focus = i;
            cmd = item.command.clone();
        }
    }
    cmd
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

    const TIPS: [&str; 6] = [
        "Set a pin above a line you like. Holding restart brings you straight back.",
        "Right stick down before a lip, flick it up on top. The longer, the higher.",
        "Lean on the outside ski on firm snow. Spread your weight in powder.",
        "Shaded slopes stay cold. After a storm, look there for the best powder.",
        "Pause and look back to see your line coloured by speed, load or slip.",
        "Scout a drop first: fly down the face before you commit to it.",
    ];
    let tip = ctx.input(|i| i.time / 6.0) as usize % TIPS.len();
    painter.text(
        pos2(cx, screen.bottom() - 56.0 * scale),
        Align2::CENTER_CENTER,
        TIPS[tip],
        FontId::proportional(13.5 * scale),
        theme.text_muted(),
    );

    UiCommand::None
}

/// Dark slanted left panel shared by Title and Pause so menus always read cleanly
/// over bright snow. Returns the panel rectangle.
fn paint_left_scrim(ctx: &egui::Context, id: &'static str, scale: f32) -> (Rect, egui::Painter) {
    let screen = ctx.content_rect();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique(id),
    ));
    let scrim = Rect::from_min_max(
        screen.min,
        pos2(
            screen.left() + (430.0 * scale).min(screen.width() * 0.48),
            screen.bottom(),
        ),
    );
    paint_slant_rect(
        &painter,
        scrim,
        46.0 * scale,
        Color32::from_rgba_unmultiplied(7, 16, 38, 218),
        Stroke::new(
            2.0 * scale,
            Color32::from_rgba_unmultiplied(38, 218, 255, 130),
        ),
    );
    (scrim, painter)
}

fn draw_title(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &mut GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();
    let slide = theme.slide_offset(session.transition_t, scale);
    let mut cmd = UiCommand::None;

    let (_, bg_painter) = paint_left_scrim(ctx, "title_scrim", scale);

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

    paint_controller_status(
        ctx,
        theme,
        session,
        badge_rect.bottom() + 8.0 * scale,
        scale,
    );

    let left_x = screen.left() + 44.0 * scale - slide;
    let top_y = screen.top() + 52.0 * scale;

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

    let mut menu_top = top_y + word_h + 76.0 * scale;
    if let Some(err) = session.load_error() {
        fg.text(
            pos2(left_x, top_y + word_h + 56.0 * scale),
            Align2::LEFT_CENTER,
            format!("Notice: {err}"),
            FontId::proportional(12.0 * scale),
            theme.accent_alert(),
        );
        egui::Area::new(egui::Id::unique("title_retry_area"))
            .fade_in(false)
            .fixed_pos(pos2(left_x, top_y + word_h + 68.0 * scale))
            .show(ctx, |ui| {
                if slant_tab(ui, theme, "RETRY MOUNTAIN", true, scale).clicked() {
                    cmd = UiCommand::RetryLoad;
                }
            });
        menu_top = top_y + word_h + 108.0 * scale;
    }

    let items = session.title_items();
    let mut focus = session.title_focus;
    let room = screen.bottom() - 48.0 * scale - menu_top;
    egui::Area::new(egui::Id::unique("title_menu_area"))
        .fade_in(false)
        .fixed_pos(pos2(left_x, menu_top))
        .show(ctx, |ui| {
            let size = vec2(320.0 * scale, room);
            let picked = menu_list(ui, theme, &items, &mut focus, size, 54.0 * scale, scale);
            if picked != UiCommand::None {
                cmd = picked;
            }
        });
    session.title_focus = focus;

    if session.load_error().is_some() {
        paint_prompt_bar(
            ctx,
            theme,
            device,
            session.pad_style(),
            &[
                (PromptGlyph::Navigate, "Choose"),
                (PromptGlyph::Confirm, "Select"),
                (PromptGlyph::ActionY, "Retry Load"),
            ],
            scale,
        );
    } else {
        paint_prompt_bar(
            ctx,
            theme,
            device,
            session.pad_style(),
            &[
                (PromptGlyph::Navigate, "Choose"),
                (PromptGlyph::Confirm, "Select"),
            ],
            scale,
        );
    }

    cmd
}

fn draw_pause(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &mut GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();
    let slide = theme.slide_offset(session.transition_t, scale);
    let mut cmd = UiCommand::None;

    let (panel, bg) = paint_left_scrim(ctx, "pause_scrim", scale);

    let card_w = (340.0 * scale).min(panel.width() - 72.0 * scale);
    let left_x = screen.left() + 44.0 * scale - slide;
    let top_y = screen.top() + 52.0 * scale;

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

    let items = session.pause_items();
    let pinned = session.ride.pin().is_some() && session.expedition.is_none();
    let mut focus = session.pause_focus;
    let menu_top = top_y + 74.0 * scale;
    let room = screen.bottom() - 48.0 * scale - menu_top;
    egui::Area::new(egui::Id::unique("pause_menu"))
        .fade_in(false)
        .fixed_pos(pos2(left_x, menu_top))
        .show(ctx, |ui| {
            let size = vec2(card_w, room);
            let side = pinned.then_some((UiCommand::RestartRun, "CLEAR", UiCommand::ClearPin));
            cmd = menu_list_with_side(
                ui,
                theme,
                &items,
                &mut focus,
                size,
                48.0 * scale,
                side,
                scale,
            );
        });
    session.pause_focus = focus;

    paint_run_card(&bg, theme, session, screen, scale);
    paint_controller_status(ctx, theme, session, screen.top() + 22.0 * scale, scale);

    let mut prompts = vec![
        (PromptGlyph::Navigate, "Choose"),
        (PromptGlyph::Confirm, "Select"),
    ];
    if pinned {
        prompts.push((PromptGlyph::ActionY, "Clear Pin"));
    }
    prompts.push((PromptGlyph::Back, "Resume"));
    paint_prompt_bar(ctx, theme, device, session.pad_style(), &prompts, scale);

    cmd
}

/// Where you are and how the run is going, at the bottom right of the pause menu.
fn paint_run_card(
    painter: &egui::Painter,
    theme: &UiTheme,
    session: &GameSession,
    screen: Rect,
    scale: f32,
) {
    let size = vec2(368.0, 164.0) * scale;
    let card = Rect::from_min_size(
        pos2(
            screen.right() - size.x - 28.0 * scale,
            screen.bottom() - size.y - 56.0 * scale,
        ),
        size,
    );
    paint_slant_rect(
        painter,
        card,
        theme.slant * 0.65 * scale,
        theme.panel_bg(),
        Stroke::new(1.2, theme.outline()),
    );
    let left = card.left() + 22.0 * scale;
    let place = session.expedition.as_ref().map_or_else(
        || {
            session
                .drop_infos
                .get(session.settings.drop_index)
                .map_or("", |d| d.name.as_str())
        },
        |e| e.line_name(),
    );
    painter.text(
        pos2(left, card.top() + 22.0 * scale),
        Align2::LEFT_CENTER,
        place.to_uppercase(),
        FontId::proportional(16.0 * scale),
        theme.text_primary(),
    );
    painter.text(
        pos2(left, card.top() + 42.0 * scale),
        Align2::LEFT_CENTER,
        session.setup_summary(),
        FontId::proportional(11.5 * scale),
        theme.accent(),
    );
    let stats = session.stats;
    let units = session.settings.units;
    let seconds = stats.time as u64;
    for (i, (label, value)) in [
        ("TIME", format!("{}:{:02}", seconds / 60, seconds % 60)),
        ("TOP SPEED", units.speed_text(stats.top_speed)),
        ("VERTICAL", units.height_text(stats.vertical)),
        ("DISTANCE", units.distance_text(stats.distance)),
    ]
    .into_iter()
    .enumerate()
    {
        let x = left + (i % 2) as f32 * 168.0 * scale;
        let y = card.top() + (70.0 + (i / 2) as f32 * 46.0) * scale;
        painter.text(
            pos2(x, y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(10.5 * scale),
            theme.text_muted(),
        );
        painter.text(
            pos2(x, y + 18.0 * scale),
            Align2::LEFT_CENTER,
            value,
            FontId::monospace(18.0 * scale),
            theme.text_primary(),
        );
    }
}

/// Formats a raw controller name for the compact status badge, stripping
/// verbose browser Gamepad API vendor suffixes and ellipsizing long names.
fn format_controller_label(raw: &str) -> String {
    let trimmed = raw
        .split(" (STANDARD GAMEPAD")
        .next()
        .unwrap_or(raw)
        .split(" (Vendor:")
        .next()
        .unwrap_or(raw)
        .trim();
    let max_chars = 30;
    if trimmed.chars().count() <= max_chars {
        trimmed.to_owned()
    } else {
        let mut out: String = trimmed.chars().take(max_chars - 1).collect();
        out.push('…');
        out
    }
}

/// Paints a compact top-right badge showing the connected controller's name,
/// or "No controller" in muted text when none is connected.
fn paint_controller_status(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &GameSession,
    top_y: f32,
    scale: f32,
) {
    let screen = ctx.content_rect();
    let badge_w = 248.0 * scale;
    let badge_h = 34.0 * scale;
    let rect = Rect::from_min_size(
        pos2(screen.right() - badge_w - 28.0 * scale, top_y),
        vec2(badge_w, badge_h),
    );
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Middle,
        egui::Id::unique("controller_status_badge"),
    ));
    let connected = session.controller_name().is_some();
    let border = if connected {
        Stroke::new(1.2, Color32::from_rgba_unmultiplied(80, 160, 230, 130))
    } else {
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(90, 120, 160, 85))
    };
    paint_slant_rect(
        &painter,
        rect,
        theme.slant * 0.65 * scale,
        theme.panel_bg(),
        border,
    );
    let cy = rect.center().y;
    let dot_pos = pos2(rect.left() + 18.0 * scale, cy);
    let dot_col = if connected {
        theme.accent()
    } else {
        Color32::from_rgba_unmultiplied(120, 145, 175, 130)
    };
    painter.circle_filled(dot_pos, 4.0 * scale, dot_col);
    let (label, text_col) = match session.controller_name() {
        Some(name) => (format_controller_label(name), theme.text_primary()),
        None => ("No controller".to_owned(), theme.text_muted()),
    };
    painter.text(
        pos2(rect.left() + 30.0 * scale, cy),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(11.5 * scale),
        text_col,
    );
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
    let galley = painter.layout_no_wrap(
        tag,
        FontId::proportional(11.0 * scale),
        theme.text_primary(),
    );
    let w = galley.size().x + 24.0 * scale;
    let box_rect =
        Rect::from_center_size(pos2(pos.x, pos.y - r - 15.0 * scale), vec2(w, 22.0 * scale));
    paint_slant_rect(
        &painter,
        box_rect,
        4.0 * scale,
        theme.panel_bg(),
        Stroke::new(1.2, color),
    );
    painter.galley(
        box_rect.center() - galley.size() * 0.5,
        galley,
        Color32::WHITE,
    );
}

/// Runs one frame and returns every text painted, with its area.
#[cfg(all(test, not(target_arch = "wasm32")))]
fn painted(
    ctx: &egui::Context,
    session: &mut GameSession,
    size: egui::Vec2,
    events: Vec<egui::Event>,
) -> (Vec<(String, Rect)>, UiCommand) {
    painted_by(ctx, session, size, events, |ctx, theme, session, scale| {
        draw_screen(ctx, theme, session, InputDevice::KeyboardMouse, scale)
    })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
fn painted_by(
    ctx: &egui::Context,
    session: &mut GameSession,
    size: egui::Vec2,
    events: Vec<egui::Event>,
    mut draw: impl FnMut(&egui::Context, &UiTheme, &mut GameSession, f32) -> UiCommand,
) -> (Vec<(String, Rect)>, UiCommand) {
    let theme = UiTheme::load_embedded();
    let mut cmd = UiCommand::None;
    let mut output = ctx.run_pass(
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            events,
            ..Default::default()
        },
        |ctx| {
            let scale = UiTheme::scale_for(ctx.content_rect(), session.settings.ui_size);
            theme.apply_to_ctx(ctx, scale);
            cmd = draw(ctx, &theme, session, scale);
        },
    );
    output.textures_delta.clear();
    let texts = output
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Text(t) => Some((
                t.galley.text().to_owned(),
                Rect::from_min_size(t.pos, t.galley.size()),
            )),
            _ => None,
        })
        .collect();
    (texts, cmd)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn every_menu_fits_the_window_at_every_size() {
    use crate::{game::ReturnTo, options::OptionsTab, settings::UiSize};
    let mut session = GameSession::new_sync(Default::default(), false).unwrap();
    // The longest pause menu includes "Remove Pin".
    let spawn = session.ride.spawn();
    session.ride.sim_mut().unwrap().set_pin(Some(spawn));
    let return_to = ReturnTo::Pause;
    let mut screens = vec![
        (Screen::Title, None),
        (Screen::Pause, None),
        (Screen::Pause, Some(Confirm::ClearTracks)),
        (Screen::Controls { return_to }, None),
    ];
    screens.extend(OptionsTab::ALL.map(|_| (Screen::Settings { return_to }, None)));
    for size in [vec2(960.0, 600.0), vec2(1280.0, 720.0), vec2(1512.0, 945.0)] {
        for ui_size in [UiSize::Small, UiSize::Normal, UiSize::Large] {
            session.settings.ui_size = ui_size;
            for (i, &(screen, confirm)) in screens.iter().enumerate() {
                session.screen = screen;
                session.confirm = confirm;
                session.options_tab = OptionsTab::ALL[i.saturating_sub(4)];
                let ctx = egui::Context::default();
                painted(&ctx, &mut session, size, vec![]);
                let (texts, _) = painted(&ctx, &mut session, size, vec![]);
                assert!(texts.len() > 5);
                let window = Rect::from_min_size(Pos2::ZERO, size).expand(0.5);
                for (text, rect) in &texts {
                    assert!(
                        window.contains_rect(*rect),
                        "{text:?} is off screen on {screen:?} at {size:?} {ui_size:?}: {rect:?}"
                    );
                }
                if screen == Screen::Pause && confirm.is_none() {
                    let bar = size.y - 36.0;
                    let quit = texts.iter().find(|(t, _)| t == "QUIT").unwrap();
                    assert!(quit.1.bottom() < bar, "menu runs under the prompt bar");
                }
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn the_wardrobe_fits_the_window_and_every_choice_can_be_reached() {
    use crate::{
        game::wardrobe::{Dress, Tab},
        settings::UiSize,
    };
    let mut session = GameSession::new_sync(Default::default(), false).unwrap();
    session.apply_command(UiCommand::OpenWardrobe);
    session.transition_t = 1.0;
    for size in [vec2(960.0, 600.0), vec2(1280.0, 720.0), vec2(1512.0, 945.0)] {
        for ui_size in [UiSize::Small, UiSize::Normal, UiSize::Large] {
            session.settings.ui_size = ui_size;
            for tab in Tab::all() {
                session.apply_command(UiCommand::Dress(Dress::Tab(tab)));
                for row in 0..tab.rows().len() {
                    session.apply_command(UiCommand::Dress(Dress::Focus(row)));
                    session.scroll_to_focus = true;
                    let ctx = egui::Context::default();
                    painted(&ctx, &mut session, size, vec![]);
                    session.scroll_to_focus = true;
                    for _ in 0..40 {
                        painted(&ctx, &mut session, size, vec![]);
                    }
                    let (texts, _) = painted(&ctx, &mut session, size, vec![]);
                    let at = format!("{tab:?} at {size:?} {ui_size:?}");
                    let window = Rect::from_min_size(Pos2::ZERO, size).expand(0.5);
                    // Rows may be scrolled away, the one in focus may not.
                    let name = tab.rows()[row].label(tab);
                    for name in ["DONE", "RANDOM", "UNDO", tab.label(), name] {
                        let mut all = texts.iter().filter(|(t, _)| t == name);
                        let seen = all.any(|(_, r)| window.contains_rect(*r));
                        assert!(seen, "{name:?} is off screen, {at}");
                    }
                }
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn pointer_moves_focus_clicks_entries_and_cannot_reach_behind_a_dialog() {
    let mut session = GameSession::new_sync(Default::default(), false).unwrap();
    session.screen = Screen::Pause;
    session.transition_t = 1.0;
    let ctx = egui::Context::default();
    let size = vec2(1280.0, 720.0);
    // The first frame only measures new areas.
    painted(&ctx, &mut session, size, vec![]);
    let (texts, _) = painted(&ctx, &mut session, size, vec![]);
    let at = texts
        .iter()
        .find(|(t, _)| t == "SETTINGS")
        .unwrap()
        .1
        .center();
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    let click = |session: &mut GameSession| {
        painted(&ctx, session, size, vec![egui::Event::PointerMoved(at)]);
        painted(&ctx, session, size, vec![button(true)]);
        painted(&ctx, session, size, vec![button(false)]).1
    };
    assert_eq!(click(&mut session), UiCommand::OpenSettings);
    let hovered = session.pause_focus;
    assert_eq!(session.pause_items()[hovered].label, "SETTINGS");

    // A resting pointer leaves the focus to the keyboard and pad.
    session.pause_focus = 0;
    painted(&ctx, &mut session, size, vec![]);
    assert_eq!(session.pause_focus, 0);

    session.confirm = Some(Confirm::ClearTracks);
    painted(&ctx, &mut session, size, vec![]);
    assert_eq!(click(&mut session), UiCommand::None);
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn all_six_times_and_three_skis_can_be_selected_above_drop_in() {
    use crate::settings::UiSize;
    let mut session = GameSession::new_sync(Default::default(), false).unwrap();
    session.settings.choose_place(crate::settings::TEST_HILL);
    session.apply_command(UiCommand::GoOverview);
    session.transition_t = 1.;
    session.apply_command(UiCommand::SelectOverviewTab(OverviewTab::GearAndLight));
    for size in [
        vec2(640., 580.),
        vec2(960., 540.),
        vec2(1066., 884.),
        vec2(1280., 720.),
        vec2(1512., 949.),
        vec2(1920., 1080.),
    ] {
        for ui_size in [UiSize::Small, UiSize::Normal, UiSize::Large] {
            session.settings.ui_size = ui_size;
            let ctx = egui::Context::default();
            painted(&ctx, &mut session, size, vec![]);
            let (text, _) = painted(&ctx, &mut session, size, vec![]);
            let find = |label: &str| {
                text.iter()
                    .find(|(s, _)| s == label)
                    .unwrap_or_else(|| panic!("missing {label} at {size:?} {ui_size:?}"))
                    .1
            };
            let bottom = find("DROP IN").top();
            let visible = Rect::from_min_max(Pos2::ZERO, pos2(size.x * 0.5, bottom));
            let lights = TimeOfDay::ALL
                .into_iter()
                .map(|t| (t.label(), UiCommand::SelectTimeOfDay(t)));
            let skis = SkiPreset::ALL
                .into_iter()
                .map(|s| (s.name(), UiCommand::SelectSki(s)));
            for (label, command) in lights.chain(skis) {
                let rect = find(label);
                assert!(
                    visible.contains_rect(rect),
                    "{label} {rect:?} at {size:?} {ui_size:?}"
                );
                let pos = rect.center();
                let click = |pressed| egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                };
                painted(
                    &ctx,
                    &mut session,
                    size,
                    vec![egui::Event::PointerMoved(pos)],
                );
                painted(&ctx, &mut session, size, vec![click(true)]);
                let picked = painted(&ctx, &mut session, size, vec![click(false)]).1;
                assert_eq!(picked, command, "{label} at {size:?} {ui_size:?}");
                session.apply_command(picked);
                if let UiCommand::SelectTimeOfDay(time) = command {
                    assert!(visible.contains_rect(find(time.hour_label())));
                    assert_eq!(session.render_cfg.night, time == TimeOfDay::Night);
                }
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn narrow_overview_layout_draws_with_valid_panel_bounds() {
    let mut session = GameSession::new_sync(Default::default(), false).unwrap();
    session.settings.choose_place(crate::settings::TEST_HILL);
    session.apply_command(UiCommand::GoOverview);
    assert_eq!(session.screen, Screen::Overview);
    let ctx = egui::Context::default();
    let theme = UiTheme::load_embedded();
    for width in [640.0, 640.0, 800.0, 800.0, 1280.0] {
        let mut output = ctx.run_pass(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 580.0))),
                ..Default::default()
            },
            |ctx| {
                let scale = UiTheme::scale_for(ctx.content_rect(), session.settings.ui_size);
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

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn title_and_pause_show_controller_status() {
    use crate::ui::prompts::PadStyle;

    let mut session = GameSession::new_sync(Default::default(), false).unwrap();
    let ctx = egui::Context::default();
    let theme = UiTheme::load_embedded();

    let render_texts = |session: &mut GameSession| -> Vec<String> {
        let mut output = ctx.run_pass(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0))),
                ..Default::default()
            },
            |ctx| {
                let scale = UiTheme::scale_for(ctx.content_rect(), session.settings.ui_size);
                theme.apply_to_ctx(ctx, scale);
                draw_screen(ctx, &theme, session, InputDevice::Gamepad, scale);
            },
        );
        let texts = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        output.textures_delta.clear();
        texts
    };

    // Disconnected on Title -> "No controller"
    assert!(
        render_texts(&mut session)
            .iter()
            .any(|t| t == "No controller")
    );
    // Connected DualSense on Title -> shows name and PlayStation prompts
    session.set_controller(
        Some("DualSense Wireless Controller"),
        PadStyle::from_controller_name("DualSense Wireless Controller"),
    );
    let title_texts = render_texts(&mut session);
    assert!(
        title_texts
            .iter()
            .any(|t| t == "DualSense Wireless Controller")
    );
    assert!(title_texts.iter().any(|t| t == "PLAYSTATION"));

    // Pause screen shows connected controller name, then "No controller" once removed.
    session.screen = Screen::Pause;
    assert!(
        render_texts(&mut session)
            .iter()
            .any(|t| t == "DualSense Wireless Controller")
    );
    session.set_controller(None, PadStyle::Xbox);
    assert!(
        render_texts(&mut session)
            .iter()
            .any(|t| t == "No controller")
    );
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn conditions_screen_works_for_any_number_of_weather_presets() {
    use crate::{controls::MenuActions, settings::UiSize};
    use firn_sim::input::InputFrame;
    use glam::DVec2;

    for count in [2usize, 4, 8] {
        let mut session = GameSession::new_sync(Default::default(), false).unwrap();
        session.settings.choose_place(crate::settings::TEST_HILL);
        let base = session.weather_presets[0].clone();
        if count != 4 {
            session.weather_presets = (0..count)
                .map(|i| {
                    let mut p = base.clone();
                    p.name = format!("Weather {i}");
                    p.summary =
                        "Three cold storm days, a clear calm night and a sunny morning".into();
                    p
                })
                .collect();
        }
        session.apply_command(UiCommand::GoOverview);
        session.apply_command(UiCommand::SelectOverviewTab(OverviewTab::Conditions));
        session.transition_t = 1.0;

        // Selecting an index past the presets lands cleanly on Custom.
        session.apply_command(UiCommand::SelectWeather(count + 5));
        assert_eq!(session.settings.weather_index, count);
        assert_eq!(session.active_weather().name, "Custom");

        // Stepping down visits every custom field (seed + 6 sliders) then wraps to 0.
        let down = MenuActions {
            down: true,
            ..Default::default()
        };
        for _ in 0..7 {
            session.step_frame(0.01, InputFrame::default(), DVec2::ZERO, down);
            assert_eq!(session.settings.weather_index, count);
        }
        session.step_frame(0.01, InputFrame::default(), DVec2::ZERO, down);
        assert_eq!(session.settings.weather_index, 0);

        for size in [
            vec2(1066.0, 884.0),
            vec2(1280.0, 720.0),
            vec2(1512.0, 945.0),
        ] {
            for ui_size in [UiSize::Normal, UiSize::Large] {
                session.settings.ui_size = ui_size;
                let ctx = egui::Context::default();
                painted(&ctx, &mut session, size, vec![]);
                let (texts, _) = painted(&ctx, &mut session, size, vec![]);
                for (text, _) in &texts {
                    assert!(
                        !text.ends_with('…') && !text.ends_with("..."),
                        "ellipsis in Conditions text {text:?} (count={count}, {size:?}, {ui_size:?})"
                    );
                }
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn overview_opened_from_pause_returns_to_pause_on_back() {
    let mut session = GameSession::new_sync(Default::default(), false).unwrap();
    session.apply_command(UiCommand::DropTestHill);
    let live_eye = session.last_view.eye;
    session.screen = Screen::Pause;
    session.apply_command(UiCommand::GoOverview);
    assert_eq!(session.screen, Screen::Overview);
    assert!(session.overview_from_pause);

    // Visiting Settings and coming back keeps the Pause return target.
    session.apply_command(UiCommand::OpenSettings);
    session.apply_command(UiCommand::Back);
    assert_eq!(session.screen, Screen::Overview);
    session.apply_command(UiCommand::Back);
    assert_eq!(session.screen, Screen::Pause);
    assert!(!session.overview_from_pause);
    assert_eq!(session.last_view.eye, live_eye);

    // Opened from Places, Back still returns to Places.
    session.apply_command(UiCommand::GoPlaces);
    session.apply_command(UiCommand::GoOverview);
    assert!(!session.overview_from_pause);
    session.apply_command(UiCommand::Back);
    assert_eq!(session.screen, Screen::Places);
}
