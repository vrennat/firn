//! All game shell screens: Loading, Title, Mountains, Mountain Overview, Skiing HUD,
//! Mountain map, Replay bar, Pause, and Settings.

mod company;
mod confirm;
mod expedition;
mod help;
mod hud;
mod map;
pub(crate) use map::Charts;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use map::prepare_chart;
mod name;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod navigation;
mod overview;
mod photo;
mod playback;
mod race;
mod seafarer;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use seafarer::cover as seafarer_cover;
#[cfg(not(target_arch = "wasm32"))]
mod reports;
mod settings;
#[cfg(not(target_arch = "wasm32"))]
mod sharing;
mod together;
#[cfg(not(target_arch = "wasm32"))]
mod update;
mod wardrobe;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use hud::{
    corner::{on_snow, speed_value},
    technique::landing::combo as trick_name,
};

use crate::{
    camera::Mode as CamMode,
    controls::InputDevice,
    game::{Confirm, GameSession, MenuItem, OverviewTab, Screen, Tone, UiCommand},
    replay::ShotKind,
    settings::{HudMode, TimeOfDay},
    ui::{
        prompts::{PromptGlyph, action_bar, paint_prompt_bar},
        theme::{
            UiTheme, action_button, choice_row, menu_button, paint_italic_wordmark, pointer_moved,
            tab_button,
        },
    },
};
use egui::emath::GuiRounding;
use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Shape, Stroke, Ui, pos2, vec2};
use firn_sim::{ski::SkiPreset, skier::Landed, snapshot::SkierMode};
use glam::DVec3;
use std::f32::consts::TAU;

pub fn draw_screen(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &mut GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    #[cfg(not(target_arch = "wasm32"))]
    if session.archive.is_some() {
        return reports::draw(ctx, theme, session, device, scale);
    }
    #[cfg(not(target_arch = "wasm32"))]
    if session.asks_to_share() {
        return sharing::draw(ctx, theme, session, device, scale);
    }
    if session.name_editor.is_some() {
        if !session.note_open {
            name::draw(ctx, theme, session, device, scale);
        }
        return UiCommand::None;
    }
    if session.photo.is_some() {
        let command = photo::draw(ctx, theme, session, device, scale);
        paint_toast(ctx, theme, session, scale);
        paint_version(ctx, theme, session, scale);
        return command;
    }
    let below = match session.screen {
        Screen::Loading { .. } => draw_loading(ctx, theme, session, scale),
        Screen::Expedition => expedition::draw(ctx, theme, session, device, scale),
        Screen::Title => draw_title(ctx, theme, session, device, scale),
        Screen::Together => together::draw(ctx, theme, session, device, scale),
        Screen::Overview => overview::draw_overview(ctx, theme, session, device, scale),
        Screen::Skiing => hud::draw_skiing(ctx, theme, session, device, scale),
        Screen::MountainMap if !session.covers_run() => UiCommand::None,
        Screen::MountainMap => map::draw(ctx, theme, session, device, scale),
        Screen::Replay => playback::draw_replay(ctx, theme, session, device, scale),
        Screen::Pause => draw_pause(ctx, theme, session, device, scale),
        Screen::Settings { .. } => settings::draw_settings(ctx, theme, session, device, scale),
        Screen::Controls { .. } => help::draw_controls(ctx, theme, session, device, scale),
        Screen::Wardrobe { .. } => wardrobe::draw_wardrobe(ctx, theme, session, device, scale),
    };
    if !matches!(
        session.screen,
        Screen::Loading { .. } | Screen::Settings { .. }
    ) || session.settings_preview
    {
        paint_toast(ctx, theme, session, scale);
    }
    let mut top = paint_version(ctx, theme, session, scale);
    if session.settings.ui.show_fps
        && (!matches!(session.screen, Screen::Settings { .. }) || session.settings_preview)
    {
        top = paint_fps(ctx, theme, session, scale, top);
    }
    company::paint(ctx, theme, session, scale, top);
    let fade = session.lift_fade().max(session.water_fade());
    if fade > 0. {
        let night = session
            .ride
            .public_light(session.last_snapshot.time)
            .map_or(f32::from(session.render_cfg.night), |(_, night)| night);
        let tint = |day: f32, dark: f32| (day + night * (dark - day)).round() as u8;
        let shade = Color32::from_rgb(tint(171., 66.), tint(193., 86.), tint(213., 111.));
        let p = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::unique("lift_fade"),
        ));
        p.rect_filled(ctx.content_rect(), 0., shade.gamma_multiply(fade));
    }
    match session.confirm {
        Some(confirm) => confirm::draw_confirm(ctx, theme, session, confirm, device, scale),
        None => below,
    }
}

/// Also present on the frame saved with feedback, even with the skiing HUD off.
/// Return the first free row for the other top-right indicators.
pub(super) fn paint_version(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &GameSession,
    scale: f32,
) -> f32 {
    if session.settings.ui.build_label_menus_only
        && matches!(session.screen, Screen::Skiing | Screen::Replay)
        && !session.note_open
        && session.confirm.is_none()
        && session.photo.is_none()
    {
        return ctx.content_rect().top() + 8. * scale;
    }
    let p = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::unique("version"),
    ));
    let screen = ctx.content_rect();
    // Stay above the map's north arrow even with large menus in a small window.
    let s = map::sheet_scale(screen, scale);
    let line = p.layout_no_wrap(
        crate::version::SCREEN_LABEL.as_str().to_owned(),
        FontId::monospace(12. * s),
        theme.text_primary(),
    );
    let text = Align2::RIGHT_TOP.anchor_size(screen.right_top() + vec2(-24., 8.) * s, line.size());
    let plate = text.expand2(vec2(7., 2.) * s);
    p.rect_filled(plate, 4. * s, theme.bar_bg().gamma_multiply(0.9));
    p.galley(text.min, line, theme.text_primary());
    plate.bottom() + 5. * s
}

/// Brief notice at the top of whichever screen is showing.
fn paint_toast(ctx: &egui::Context, theme: &UiTheme, session: &GameSession, scale: f32) {
    let Some((msg, left)) = &session.status_banner else {
        return;
    };
    let color = theme.text_primary();
    let mut painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("toast"),
    ));
    painter.set_opacity(crate::game::hints::ease(*left / 0.25));
    let galley = painter.layout_no_wrap(msg.clone(), FontId::proportional(13.5 * scale), color);
    let screen = ctx.content_rect();
    // Leave the camera choices and preview controls unobstructed.
    let y = if session.settings_preview { 136. } else { 32. };
    let rect = Rect::from_center_size(
        pos2(screen.center().x, screen.top() + y * scale),
        vec2(galley.size().x + 42.0 * scale, 34.0 * scale),
    );
    painter.rect_filled(rect, 6., theme.panel_bg());
    painter.galley(rect.center() - galley.size() * 0.5, galley, color);
}

/// The longest that each line of the frame statistics gets, and its size.
const FPS_LONGEST: [(&str, f32); 2] = [
    ("000 FPS  ·  Target 000", 13.),
    ("Scale 100%  ·  Display limit", 11.),
];

/// Keep the overlay narrow enough to stay clear of the line ahead.
fn fps_lines(session: &GameSession) -> (String, Option<String>) {
    let fps = format!("{:>3.0} FPS", session.fps);
    #[cfg(not(target_arch = "wasm32"))]
    if !session.settings.ui.fps_only
        && let Some(p) = &session.pacing
    {
        let target = p.goal.period().recip();
        let first = format!("{fps}  ·  Target {target:.0}");
        let mut second = format!("Scale {:>3.0}%", p.size * 100.0);
        // A player-chosen scale below 100% says nothing about GPU load
        // when the target is being met.
        if let Some(who) = p.held_by
            && (session.render_cfg.dynamic || f64::from(session.fps).round() < target.round())
        {
            second += match who {
                "graphics chip" => "  ·  GPU limit",
                "processor" => "  ·  CPU limit",
                _ => "  ·  Display limit",
            };
        }
        return (first, Some(second));
    }
    (fps, None)
}
/// Frames a second and, small, what is aimed for and what is in the way of it.
fn paint_fps(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &GameSession,
    scale: f32,
    top: f32,
) -> f32 {
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("fps"),
    ));
    let line = |text: String, size: f32, color| {
        painter.layout_no_wrap(text, FontId::monospace(size * scale), color)
    };
    let (rate, details) = fps_lines(session);
    let mut lines = vec![line(rate, 13., theme.text_primary())];
    lines.extend(details.map(|text| line(text, 11., theme.text_muted())));
    let screen = ctx.content_rect();
    let mut size = lines.iter().fold(vec2(0.0, 0.0), |all, l| {
        vec2(all.x.max(l.size().x), all.y + l.size().y)
    });
    if lines.len() > 1 {
        // The panel keeps its width while what it says changes.
        for (longest, points) in FPS_LONGEST {
            size.x = size
                .x
                .max(line(longest.into(), points, Color32::WHITE).size().x);
        }
    }
    let left = session.screen == Screen::Skiing
        && session.expedition.is_none()
        && session.camera.mode != CamMode::Scout;
    let at = if session.settings_preview {
        screen.left_bottom() + vec2(24. * scale, -24. * scale - size.y)
    } else if left {
        screen.min + vec2(24., 22.) * scale
    } else if session.screen == Screen::MountainMap {
        // Keep the compass and scale in the right key readable.
        pos2(screen.center().x - size.x * 0.5, screen.top() + 14. * scale)
    } else {
        pos2(screen.right() - 24. * scale - size.x, top + 7. * scale)
    };
    painter.rect_filled(
        Rect::from_min_size(at, size).expand(7. * scale),
        5.,
        theme.panel_bg(),
    );
    let mut y = at.y;
    for line in lines {
        let height = line.size().y;
        painter.galley(pos2(at.x, y), line, Color32::WHITE);
        y += height;
    }
    if left || session.settings_preview {
        top
    } else {
        y + 12. * scale
    }
}

/// Dims the scene and paints a centred panel. Reserve extra height at the
/// bottom when the screen has a clickable action bar.
fn paint_panel(
    ctx: &egui::Context,
    theme: &UiTheme,
    title: &str,
    transition_t: f32,
    scale: f32,
    extra_footer: f32,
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
        (580.0 * scale).min(screen.height() - (84. + extra_footer) * scale),
    );
    let panel = Rect::from_center_size(
        pos2(
            screen.center().x - slide * 0.5,
            screen.center().y - (14. + extra_footer * 0.5) * scale,
        ),
        size,
    );
    bg.rect_filled(panel, 10., theme.panel_solid());
    bg.text(
        panel.min + vec2(26., 14.) * scale,
        Align2::LEFT_TOP,
        title,
        FontId::proportional(30. * scale),
        theme.text_primary(),
    );
    (panel, bg)
}

/// Draws a slider along `track`. Returns the fraction under a pressed pointer.
fn slider_track(
    ui: &mut Ui,
    theme: &UiTheme,
    id: egui::Id,
    track: Rect,
    fraction: f32,
    lit: bool,
    scale: f32,
) -> Option<f32> {
    let p = ui.painter();
    let track = Rect::from_center_size(track.center(), vec2(track.width(), 5. * scale));
    let x = track.left() + track.width() * fraction;
    let center = pos2(x, track.center().y);
    let grab = track.expand2(vec2(10., 12.) * scale);
    let resp = ui.interact(grab, id, egui::Sense::click_and_drag());
    let active = lit || resp.hovered() || resp.dragged();
    p.rect_filled(track, 3., theme.outline());
    if fraction > 0. {
        p.rect_filled(
            Rect::from_min_max(track.min, pos2(x, track.bottom())),
            3.,
            theme.accent(),
        );
    }
    p.circle_filled(
        center,
        (if active { 8. } else { 6. }) * scale,
        theme.text_primary(),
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
    let mut cmd = UiCommand::None;
    let gap = (row_h * 0.07).round_ui();
    let divider = items.iter().any(|i| i.command == UiCommand::OpenWardrobe);
    let break_h = if divider { 12. * scale } else { 0. };
    let row_h = row_h
        .min((size.y - break_h) / items.len() as f32 - gap)
        .max(22.0);
    ui.spacing_mut().item_spacing.y = gap;
    let moved = pointer_moved(ui);
    for (i, item) in items.iter().enumerate() {
        if item.command == UiCommand::OpenWardrobe {
            ui.add_space(break_h);
        }
        let accent = match item.tone {
            Tone::Normal => theme.accent(),
            Tone::Warm => theme.accent_warm(),
            Tone::Danger => theme.accent_alert(),
        };
        let sub = (!item.detail.is_empty()).then_some(item.detail.as_str());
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
    painter.rect_filled(screen, 0., theme.panel_solid());
    let progress = session.load_progress();
    let width = (480. * scale).min(screen.width() * 0.72);
    let start = screen.center() - vec2(width / 2., 78. * scale);
    paint_italic_wordmark(
        &painter,
        start,
        "FIRN",
        46. * scale,
        theme.text_primary(),
        Color32::TRANSPARENT,
    );

    let bar = Rect::from_min_size(start + vec2(0., 86.) * scale, vec2(width, 4. * scale));
    let fraction = progress.fraction.clamp(0., 1.);
    painter.rect_filled(bar, 3., theme.panel_hi());
    painter.rect_filled(
        Rect::from_min_size(bar.min, vec2(width * fraction, bar.height())),
        3.,
        theme.accent(),
    );
    painter.text(
        bar.left_bottom() + vec2(0., 16.) * scale,
        Align2::LEFT_TOP,
        &progress.stage,
        FontId::proportional(16. * scale),
        theme.text_primary(),
    );
    painter.text(
        bar.right_bottom() + vec2(0., 16.) * scale,
        Align2::RIGHT_TOP,
        format!("{:.0}%", fraction * 100.),
        FontId::monospace(15. * scale),
        theme.accent(),
    );
    let cx = screen.center().x;
    const TIPS: [&str; 6] = [
        "Set a pin above a line you like. Holding restart brings you straight back.",
        "Right stick down before a lip, flick it up on top. The longer, the higher.",
        "Lean on the outside ski on firm snow. Spread your weight in powder.",
        "Shaded slopes stay cold. After a storm, look there for the best powder.",
        "Open the mountain map to see your line by speed, load or slip.",
        "Scout a run to fly down the face before you commit to it.",
    ];
    let tip = ctx.input(|i| i.time / 6.0) as usize % TIPS.len();
    painter.text(
        pos2(cx, screen.bottom() - 56.0 * scale),
        Align2::CENTER_CENTER,
        TIPS[tip],
        FontId::proportional(15. * scale),
        theme.text_muted(),
    );

    UiCommand::None
}

/// The left edge must carry small text even on a sunlit slope. Fade to
/// the untouched scene before the skier, including in a short window.
fn paint_left_scrim(ctx: &egui::Context, id: &'static str, width: f32) -> (Rect, egui::Painter) {
    fading_left_scrim(ctx, id, width, 1.)
}

/// What is painted on it afterwards is as faint as the shade itself.
fn fading_left_scrim(
    ctx: &egui::Context,
    id: &'static str,
    width: f32,
    opacity: f32,
) -> (Rect, egui::Painter) {
    let screen = ctx.content_rect();
    let mut painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique(id),
    ));
    painter.set_opacity(opacity);
    let mut shade = egui::Mesh::default();
    for (i, (t, a)) in [
        (0., 247),
        // Hold the shade through the right-aligned distances and park grades.
        (0.53, 240),
        (0.86, 236),
        (0.95, 233),
        (1.02, 212),
        (1.16, 112),
        (1.32, 24),
        (1.4, 0),
    ]
    .into_iter()
    .enumerate()
    {
        let x = screen.left() + width * t;
        let c = Color32::from_rgba_unmultiplied(9, 19, 26, a);
        shade.colored_vertex(pos2(x, screen.top()), c);
        shade.colored_vertex(pos2(x, screen.bottom()), c);
        if i != 0 {
            let n = i as u32 * 2;
            shade.add_triangle(n - 2, n - 1, n);
            shade.add_triangle(n, n - 1, n + 1);
        }
    }
    painter.add(Shape::mesh(shade));
    (
        Rect::from_min_size(screen.min, vec2(width, screen.height())),
        painter,
    )
}

fn draw_title(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &mut GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    if session.afterglow_open {
        return UiCommand::None;
    }
    let screen = ctx.content_rect();
    let scale = scale.min(screen.height() / 614.).min(screen.width() / 940.);
    let (panel, bg) = paint_left_scrim(
        ctx,
        "title_scrim",
        (407. * scale).min(screen.width() * 0.45),
    );
    let left = panel.left() + 40. * scale - theme.slide_offset(session.transition_t, scale);
    let width = panel.width() - 86. * scale;
    let x = left + 15. * scale;
    let s = scale.min(screen.height() / 720.);
    let logo_h = 52. * s;
    let top = screen.top() + 28. * s;
    paint_italic_wordmark(
        &bg,
        pos2(x, top),
        "FIRN",
        logo_h,
        theme.text_primary(),
        Color32::TRANSPARENT,
    );

    let credit = bg.text(
        pos2(x, top + logo_h + 11. * s),
        Align2::LEFT_TOP,
        "Music by",
        FontId::proportional(18. * s),
        theme.accent(),
    );
    seafarer::wordmark(&bg, credit, s, theme.accent());

    let mut cmd = UiCommand::None;
    let mut menu_top = credit.bottom() + 15. * s;
    if let Some(err) = session.load_error() {
        let note = bg.layout(
            err.to_owned(),
            FontId::proportional(14. * scale),
            theme.accent_alert(),
            width,
        );
        menu_top += note.size().y + 8. * s;
        bg.galley(
            pos2(x, menu_top - note.size().y - 8. * s),
            note,
            theme.accent_alert(),
        );
        egui::Area::new(egui::Id::unique("title_retry_area"))
            .fade_in(false)
            .fixed_pos(pos2(x, menu_top))
            .show(ctx, |ui| {
                if tab_button(ui, theme, "Retry mountain", true, scale).clicked() {
                    cmd = UiCommand::RetryLoad;
                }
            });
        menu_top += 48. * scale;
    } else {
        let place = session
            .settings
            .mountain()
            .map_or("Test Hill", |m| m.name.as_str());
        let run = &session.drop_infos[session
            .settings
            .run
            .drop_index
            .min(session.drop_infos.len() - 1)];
        let location = if run.is_test_hill {
            "Practice".to_owned()
        } else {
            format!("{place}   /   {}", run.name)
        };
        let location = match session.settings.progress.next() {
            Some((remaining, name)) => {
                let target = if remaining == 1 {
                    "Finish a run or land a clean trick".to_owned()
                } else {
                    format!("{remaining} more finishes or clean tricks")
                };
                format!("{location}\n{target}  ·  {name}")
            }
            None => location,
        };
        let text = bg.layout(
            location,
            FontId::proportional(15.5 * scale),
            theme.text_muted(),
            width,
        );
        let height = text.size().y;
        bg.galley(pos2(x, menu_top), text, theme.text_muted());
        menu_top += height + 23. * s;
    }
    let items = session.title_items();
    let shortcuts = items
        .iter()
        .position(|item| item.command == UiCommand::OpenControls)
        .unwrap();
    let room = screen.bottom() - 114. * scale - menu_top;
    let mut focus = session.menus.title_focus;
    egui::Area::new(egui::Id::unique("title_menu_area"))
        .fade_in(false)
        .fixed_pos(pos2(left, menu_top))
        .show(ctx, |ui| {
            if session.confirm.is_some() {
                ui.disable();
            }
            let picked = menu_list(
                ui,
                theme,
                &items[..shortcuts],
                &mut focus,
                vec2(width, room),
                46. * scale,
                scale,
            );
            ui.add_space(12. * scale);
            let moved = pointer_moved(ui);
            ui.spacing_mut().item_spacing.x = 0.;
            ui.horizontal(|ui| {
                for (index, item) in items.iter().enumerate().skip(shortcuts) {
                    let small = scale * 0.82;
                    let width = if item.command == UiCommand::OpenControls {
                        88.
                    } else {
                        116.
                    };
                    let response = menu_button(
                        ui,
                        theme,
                        vec2(width, 40.) * scale,
                        item.label,
                        None,
                        focus == index,
                        if item.tone == Tone::Danger {
                            theme.accent_alert()
                        } else {
                            theme.accent()
                        },
                        small,
                    );
                    if response.clicked() || (moved && response.hovered()) {
                        focus = index;
                    }
                    if response.clicked() {
                        cmd = item.command.clone();
                    }
                }
            });
            if picked != UiCommand::None {
                cmd = picked;
            }
        });
    if session.confirm.is_none() {
        session.menus.title_focus = focus;
        #[cfg(not(target_arch = "wasm32"))]
        if cmd == UiCommand::None {
            cmd = update::draw(ctx, theme, session, device, scale);
        }
    }
    let mut prompts = vec![
        (PromptGlyph::Navigate, "Choose"),
        (PromptGlyph::Confirm, "Select"),
    ];
    if session.load_error().is_some() {
        prompts.push((PromptGlyph::ActionY, "Retry load"));
    }
    if session.confirm.is_none() {
        crate::ui::prompts::paint_title_prompts(
            ctx,
            theme,
            device,
            session.pad_style(),
            &prompts,
            x,
            scale,
        );
    }
    cmd
}

/// Keep the run stats and the optional soundtrack above them on the same grid.
pub(crate) fn pause_scale(screen: Rect, scale: f32) -> f32 {
    scale.min(screen.height() / 540.).min(screen.width() / 900.)
}

fn draw_pause(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &mut GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    if session.afterglow_open {
        return UiCommand::None;
    }
    let screen = ctx.content_rect();
    let scale = pause_scale(screen, scale);
    let slide = theme.slide_offset(session.transition_t, scale);
    let mut cmd = UiCommand::None;

    let shown = session.results.as_ref().map_or(1., |r| r.shown());
    let (panel, bg) = fading_left_scrim(
        ctx,
        "pause_scrim",
        (407. * scale).min(screen.width() * 0.45),
        shown,
    );

    let card_w = (340.0 * scale).min(panel.width() - 72.0 * scale);
    let left_x = screen.left() + 40.0 * scale - slide;
    let top_y = screen.top() + 54.0 * scale;
    bg.text(
        pos2(left_x + 15. * scale, top_y),
        Align2::LEFT_TOP,
        if session.choosing_replay() {
            "Watch replay"
        } else if session.results.is_some() {
            "Song finished"
        } else if session.on_ridge() {
            "Afterglow"
        } else {
            "Paused"
        },
        FontId::proportional(38. * scale),
        theme.text_primary(),
    );

    let items = session.pause_items();
    let mut focus = session.menus.pause_focus;
    let menu_top = top_y + 74.0 * scale;
    let room = screen.bottom() - 66.0 * scale - menu_top;
    egui::Area::new(egui::Id::unique("pause_menu"))
        .fade_in(false)
        .fixed_pos(pos2(left_x, menu_top))
        .show(ctx, |ui| {
            ui.set_opacity(shown);
            if session.confirm.is_some() {
                ui.disable();
            }
            cmd = menu_list(
                ui,
                theme,
                &items,
                &mut focus,
                vec2(card_w, room),
                48.0 * scale,
                scale,
            );
        });
    if session.confirm.is_none() {
        session.menus.pause_focus = focus;
    }

    if let Some(results) = &session.results {
        // The picture of a note can be sent, and the names of songs stay here.
        let named = !session.note_open;
        super::results::paint(&bg, theme, results, named, screen, scale);
    } else if !session.on_ridge() && !session.choosing_replay() {
        paint_run_card(&bg, theme, session, screen, scale);
    }

    if session.confirm.is_some() {
        return cmd;
    }
    // The prompts come last, when a press counts.
    if session.results.as_ref().is_some_and(|r| !r.ready()) {
        return UiCommand::None;
    }
    let settled = session.results.as_ref().is_none_or(|r| r.settled());
    if let Some(results) = &mut session.results
        && results.countdown.is_some()
    {
        // The menu hears the mapped buttons. Any other key and a click stop it too.
        if ctx.input(|i| {
            let key = |e: &egui::Event| matches!(e, egui::Event::Key { pressed: true, .. });
            i.pointer.any_pressed() || i.events.iter().any(key)
        }) {
            results.countdown = None;
        }
        let stop = [(PromptGlyph::Back, "Stop the countdown", UiCommand::None)];
        let style = session.pad_style();
        action_bar(ctx, theme, device, style, &stop, scale * 0.875);
        return UiCommand::None;
    }
    let mut prompts = vec![
        (PromptGlyph::Navigate, "Choose", UiCommand::None),
        (PromptGlyph::Confirm, "Select", UiCommand::None),
    ];
    if let Some((label, command)) = session.pause_pin_action() {
        prompts.push((PromptGlyph::SetPin, label, command));
    }
    #[cfg(not(target_arch = "wasm32"))]
    prompts.push((PromptGlyph::Feedback, "Feedback", UiCommand::None));
    prompts.push((
        PromptGlyph::Back,
        if session.choosing_replay() {
            "Back"
        } else if session.results.is_some() {
            "Main menu"
        } else {
            "Resume"
        },
        if session.choosing_replay() {
            UiCommand::Back
        } else {
            UiCommand::Resume
        },
    ));
    let shortcut = action_bar(
        ctx,
        theme,
        device,
        session.pad_style(),
        &prompts,
        scale * 0.875,
    );
    if !settled {
        UiCommand::None
    } else if shortcut != UiCommand::None {
        shortcut
    } else {
        cmd
    }
}

/// Where you are and how the run is going, at the bottom right of the pause menu.
fn paint_run_card(
    painter: &egui::Painter,
    theme: &UiTheme,
    session: &GameSession,
    screen: Rect,
    scale: f32,
) {
    let size = vec2(368.0, 256.0) * scale;
    let card = Rect::from_min_size(
        pos2(
            screen.right() - size.x - 28.0 * scale,
            screen.bottom() - size.y - 66.0 * scale,
        ),
        size,
    );
    painter.rect_filled(card, 7., theme.panel_bg());
    let left = card.left() + 22.0 * scale;
    let place = session.expedition.as_ref().map_or_else(
        || {
            session
                .drop_infos
                .get(session.settings.run.drop_index)
                .map_or("", |d| d.name.as_str())
        },
        |e| e.line_name(),
    );
    painter.text(
        pos2(left, card.top() + 22.0 * scale),
        Align2::LEFT_CENTER,
        place,
        FontId::proportional(18.0 * scale),
        theme.text_primary(),
    );
    painter.text(
        pos2(left, card.top() + 42.0 * scale),
        Align2::LEFT_CENTER,
        session.setup_summary(),
        FontId::proportional(13.5 * scale),
        theme.accent(),
    );
    let stats = session.segment.stats;
    let units = session.settings.ui.units;
    let seconds = stats.time as u64;
    for (i, (label, value)) in [
        ("Time", format!("{}:{:02}", seconds / 60, seconds % 60)),
        ("Top speed", units.speed_text(stats.top_speed)),
        ("Vertical", units.height_text(stats.vertical)),
        ("Distance", units.distance_text(stats.distance)),
        ("Banked score", session.segment.score.banked.to_string()),
        ("Best combo", session.segment.score.best.to_string()),
        ("Technique", session.segment.score.technique.to_string()),
        ("Freestyle", session.segment.score.freestyle.to_string()),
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
            FontId::proportional(13. * scale),
            theme.text_muted(),
        );
        painter.text(
            pos2(x, y + 18.0 * scale),
            Align2::LEFT_CENTER,
            value,
            FontId::proportional(18. * scale),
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

    if label.is_empty() && detail.is_empty() {
        return;
    }
    let tag = if detail.is_empty() {
        label.to_owned()
    } else {
        format!("{label}  {detail}")
    };
    let screen = ctx.content_rect().shrink(6. * scale);
    let galley = painter.layout(
        tag,
        FontId::proportional(13. * scale),
        theme.text_primary(),
        (screen.width() - 21. * scale).max(1.),
    );
    let size = galley.size() + vec2(21., 10.) * scale;
    let half = size.x * 0.5;
    let center = pos2(
        pos.x.max(screen.left() + half).min(screen.right() - half),
        (pos.y - r - 19. * scale).max(screen.top() + size.y * 0.5),
    );
    painter.rect_filled(Rect::from_center_size(center, size), 5., theme.panel_bg());
    painter.galley(center - galley.size() * 0.5, galley, Color32::WHITE);
}

/// Runs one frame and returns every text painted, with its area.
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) fn painted(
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
            let scale = UiTheme::scale_for(ctx.content_rect(), session.settings.ui.ui_size);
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
                if t.angle == 0. {
                    Rect::from_min_size(t.pos, t.galley.size())
                } else {
                    t.visual_bounding_rect()
                },
            )),
            _ => None,
        })
        .collect();
    (texts, cmd)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
fn click_at(
    ctx: &egui::Context,
    session: &mut GameSession,
    size: egui::Vec2,
    at: Pos2,
) -> UiCommand {
    let button = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    painted(ctx, session, size, vec![egui::Event::PointerMoved(at)]);
    painted(ctx, session, size, vec![button(true)]);
    painted(ctx, session, size, vec![button(false)]).1
}

#[cfg(all(test, not(target_arch = "wasm32")))]
fn click_label(ctx: &egui::Context, game: &mut GameSession, size: egui::Vec2, label: &str) {
    // The first pass measures a newly opened area.
    painted(ctx, game, size, vec![]);
    let (texts, _) = painted(ctx, game, size, vec![]);
    let pos = texts
        .iter()
        .find(|(t, _)| t == label)
        .expect(label)
        .1
        .center();
    let command = click_at(ctx, game, size, pos);
    assert_ne!(command, UiCommand::None, "{label}");
    game.apply_command(command);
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
    let label = session
        .pause_items()
        .into_iter()
        .find(|item| item.command == UiCommand::OpenSettings)
        .unwrap()
        .label;
    let at = texts.iter().find(|(t, _)| t == label).unwrap().1.center();
    assert_eq!(
        click_at(&ctx, &mut session, size, at),
        UiCommand::OpenSettings
    );
    let hovered = session.menus.pause_focus;
    assert_eq!(
        session.pause_items()[hovered].command,
        UiCommand::OpenSettings
    );

    // A resting pointer leaves the focus to the keyboard and pad.
    session.menus.pause_focus = 0;
    painted(&ctx, &mut session, size, vec![]);
    assert_eq!(session.menus.pause_focus, 0);

    session.confirm = Some(Confirm::ClearTracks);
    painted(&ctx, &mut session, size, vec![]);
    assert_eq!(click_at(&ctx, &mut session, size, at), UiCommand::None);
}
