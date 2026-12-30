//! Settings and the single-row preview share controls, focus and input.
mod row;

use super::*;
use crate::{
    options::{Control, OptionId, OptionsTab, Value},
    settings::{CameraPreset, GraphicsTier, Resolution},
    ui::prompts::paint_badge,
};

pub(super) fn draw_settings(
    ctx: &egui::Context,
    theme: &UiTheme,
    game: &mut GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();
    let s = scale.min(screen.width() / 896.).min(screen.height() / 525.);
    let tab = game.options_tab;
    let preview = game.settings_preview;
    let active = game.confirm.is_none();
    let mut command = UiCommand::None;

    // Seven rows fit even with large text at 960 × 540. Explanations
    // always occupy the same space, so changing focus cannot move a slider.
    let width = 848. * s;
    let panel = if preview {
        Rect::from_center_size(
            pos2(screen.center().x, screen.top() + 62. * s),
            vec2(width, 94. * s),
        )
    } else {
        let p = ctx.layer_painter(egui::LayerId::background());
        p.rect_filled(screen, 0., theme.scrim());
        let height = (514. * s).min(screen.height() - 106. * s);
        let center =
            screen.center() - vec2(0.5 * theme.slide_offset(game.transition_t, s), 36. * s);
        Rect::from_center_size(center, vec2(width, height))
    };
    let inner = panel.shrink2(vec2(if preview { 8. } else { 20. }, 0.) * s);
    let refresh = game.display_refresh();

    egui::Area::new(egui::Id::unique("options").with(preview))
        .fade_in(false)
        .fixed_pos(panel.min)
        .default_size(panel.size())
        .show(ctx, |ui| {
            if !active {
                ui.disable();
            }
            ui.set_min_size(panel.size());
            ui.painter().rect_filled(
                panel,
                10.,
                if preview {
                    theme.panel_bg()
                } else {
                    theme.panel_solid()
                },
            );
            if !preview {
                let title = inner.min + vec2(10., 32.) * s;
                ui.painter().text(
                    title,
                    Align2::LEFT_CENTER,
                    "Settings",
                    FontId::proportional(28. * s),
                    theme.text_primary(),
                );
                if let Some(status) = summary(ctx, game) {
                    ui.painter().text(
                        pos2(inner.right() - 10. * s, title.y),
                        Align2::RIGHT_CENTER,
                        status,
                        FontId::proportional(15. * s),
                        theme.text_muted(),
                    );
                }
                let tabs = Rect::from_min_size(
                    inner.min + vec2(0., 56.) * s,
                    vec2(inner.width(), 34. * s),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(tabs), |ui| {
                    ui.horizontal(|ui| {
                        for t in OptionsTab::ALL {
                            if tab_button(ui, theme, t.label(), t == tab, s).clicked() {
                                command = UiCommand::SelectOptionsTab(t);
                            }
                        }
                    });
                });
            }
            let rows = tab.options();
            let top = inner.top() + if preview { 4. } else { 101. } * s;
            let bottom = inner.bottom() - if preview { 44. } else { 54. } * s;
            let pitch = if preview {
                bottom - top
            } else {
                ((bottom - top) / rows.len() as f32).min(66. * s)
            };
            let area = |i: usize| {
                let y = if preview { top } else { top + i as f32 * pitch };
                Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), pitch - 2. * s))
            };

            // A pointer travelling from a control to Preview crosses other
            // settings. Only a press should change which one opens.
            if !preview && active && ui.input(|i| i.pointer.primary_pressed()) {
                for (i, &id) in rows.iter().enumerate() {
                    if ui.rect_contains_pointer(area(i))
                        && !matches!(id.control(&game.settings, refresh), Control::Unavailable(_))
                    {
                        game.options_focus = i;
                        break;
                    }
                }
            }
            for (i, &id) in rows.iter().enumerate() {
                let focused = i == game.options_focus;
                if preview && !focused {
                    continue;
                }
                if let Some(value) = row::draw(ui, theme, game, id, area(i), focused && active, s)
                    && active
                    && id.set(&mut game.settings, value, refresh)
                {
                    game.options_focus = i;
                    command = UiCommand::OptionChanged(id);
                }
            }
            let p = ui.painter();
            if !preview {
                p.hline(
                    inner.x_range(),
                    bottom + 3. * s,
                    Stroke::new(1., theme.outline()),
                );
            }
            let id = rows[game.options_focus];
            let y = inner.bottom() - 26. * s;
            let mut start = pos2(inner.left() + 16. * s, y);
            let shortcut = match (device, id) {
                (InputDevice::KeyboardMouse, OptionId::Fullscreen) => Some(PromptGlyph::Fullscreen),
                (InputDevice::KeyboardMouse, OptionId::MasterVolume) => Some(PromptGlyph::Volume),
                _ => None,
            };
            if let Some(glyph) = shortcut {
                start.x +=
                    paint_badge(p, theme, start, glyph, device, game.pad_style(), s) + 10. * s;
            }
            let end = inner.right() - if preview { 229. } else { 16. } * s;
            let line = p.layout(
                explanation(ctx, game, id),
                FontId::proportional(15. * s),
                theme.text_muted(),
                end - start.x,
            );
            p.galley(
                start - vec2(0., line.size().y / 2.),
                line,
                theme.text_muted(),
            );
            if preview
                && active
                && let Some(action) =
                    preview_actions(ui, theme, game, device, pos2(end + 10. * s, y), s)
            {
                command = action;
            }
        });

    if active && !preview {
        let mut actions = vec![
            (PromptGlyph::Tabs, "Section", UiCommand::None),
            (PromptGlyph::Navigate, "Choose & adjust", UiCommand::None),
        ];
        if tab == OptionsTab::Controls {
            actions.push((
                PromptGlyph::ActionY,
                "View controls",
                UiCommand::OpenControls,
            ));
        } else if tab.has_preview() {
            actions.push((
                PromptGlyph::ActionY,
                "Preview",
                UiCommand::ToggleSettingsPreview,
            ));
        }
        actions.push((
            PromptGlyph::ActionX,
            "Reset section",
            UiCommand::Ask(Confirm::ResetOptions(tab)),
        ));
        actions.push((PromptGlyph::Back, "Done", UiCommand::Back));
        let picked = action_bar(ctx, theme, device, game.pad_style(), &actions, s);
        if picked != UiCommand::None {
            command = picked;
        }
    }
    command
}

/// Keep the ski tips and the trail clear even on a short display. The
/// direction glyphs double as mouse targets for changing the active row.
fn preview_actions(
    ui: &Ui,
    theme: &UiTheme,
    game: &GameSession,
    device: InputDevice,
    mut at: Pos2,
    s: f32,
) -> Option<UiCommand> {
    let mut picked = None;
    for (key, width, action) in [
        (
            PromptGlyph::SettingUp,
            40.,
            UiCommand::StepSetting { down: false },
        ),
        (
            PromptGlyph::SettingDown,
            40.,
            UiCommand::StepSetting { down: true },
        ),
        (PromptGlyph::Back, 117., UiCommand::Back),
    ] {
        let cell = Rect::from_center_size(at + vec2(width * 0.5, 0.) * s, vec2(width, 34.) * s);
        let hit = ui
            .interact(
                cell,
                ui.scope_id().with(("preview", key)),
                egui::Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let p = ui.painter();
        p.rect_filled(
            cell,
            5.,
            if hit.hovered() {
                theme.panel_hi()
            } else {
                theme.well()
            },
        );
        let w = key.width(device, game.pad_style(), s);
        let left = if key == PromptGlyph::Back {
            p.text(
                cell.right_center() - vec2(10. * s, 0.),
                Align2::RIGHT_CENTER,
                "Settings",
                FontId::proportional(15. * s),
                theme.text_primary(),
            );
            cell.left_center() + vec2(9. * s, 0.)
        } else {
            cell.center() - vec2(w * 0.5, 0.)
        };
        paint_badge(p, theme, left, key, device, game.pad_style(), s);
        if hit.clicked() {
            picked = Some(action);
        }
        at.x = cell.right() + 4. * s;
    }
    picked
}

fn dimensions(ctx: &egui::Context, game: &GameSession) -> String {
    let full = ctx.viewport_rect().size() * ctx.pixels_per_point();
    let native = [full.x.round() as u32, full.y.round() as u32];
    let [w, h] = game.render_cfg.picture_size(native);
    let sizes = format!("Scene  {w} × {h}    ·    UI  {} × {}", native[0], native[1]);
    if game.render_cfg.dynamic {
        format!("Auto  {:.0}%    ·    {sizes}", game.render_cfg.scale * 100.)
    } else {
        sizes
    }
}

fn summary(ctx: &egui::Context, game: &GameSession) -> Option<String> {
    if let Some((message, _)) = &game.status_banner {
        return Some(message.clone());
    }
    let summary = match game.options_tab {
        OptionsTab::Controls => game.controller_name().map(format_controller_label),
        OptionsTab::Display => Some(dimensions(ctx, game)),
        OptionsTab::Camera => {
            let names = game
                .settings
                .camera
                .on_snow()
                .iter()
                .copied()
                .map(CameraPreset::label)
                .collect::<Vec<_>>();
            Some(format!("On snow    {}", names.join("   ·   ")))
        }
        OptionsTab::Audio if game.settings.volumes.master == 0. => Some("All sound muted".into()),
        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        OptionsTab::Audio if game.settings.volumes.music == 0. => Some("Music muted".into()),
        _ => None,
    };
    if game.settings.show_fps && game.fps > 0. {
        let fps = format!("{:.0} fps", game.fps);
        Some(match summary {
            Some(context) => format!("{context}    ·    {fps}"),
            None => fps,
        })
    } else {
        summary
    }
}

fn explanation(ctx: &egui::Context, game: &GameSession, id: OptionId) -> String {
    let settings = &game.settings;
    let camera = settings.camera;
    match id {
        OptionId::SkiLayout if settings.ski_controls == crate::settings::SkiControls::Carve => {
            "Steer with the left stick. Squeeze the left trigger to carve tighter. Brake with the right bumper.".into()
        }
        OptionId::Camera => match camera {
            CameraPreset::Action => "Close behind you with a wide lens and a clear view of your line.",
            CameraPreset::Chase => "Further back with straighter edges and less roll through turns.",
            CameraPreset::First => "Look down the line from your helmet, with the ski tips in view.",
            CameraPreset::Chest => "A lower first-person view with more of your arms, skis and lean in each turn.",
            CameraPreset::Ski => "Ride low beside the ski tails for a close look at the snow.",
            CameraPreset::Drone => "Follow from above to see more of the terrain ahead.",
        }.into(),
        OptionId::FieldOfView => {
            let [from, to] = game.camera.ski_fov(CamMode::from_preset(camera));
            if settings.reduced_motion || (from - to).abs() < 0.5 {
                format!("{} stays near {from:.0}°. The offset applies to all views.", camera.label())
            } else {
                format!("{} widens from {from:.0}° to {to:.0}° with speed. The offset applies to all views.", camera.label())
            }
        }
        OptionId::Resolution if game.settings_preview => dimensions(ctx, game),
        OptionId::Resolution if settings.resolution != Resolution::Automatic => {
            "This percentage scales both width and height. The interface stays at full size.".into()
        }
        OptionId::Graphics => match settings.tier {
            GraphicsTier::High => "The finest terrain and the highest limit for snow and lighting detail.",
            GraphicsTier::Medium => "Lighter terrain, snow and lighting. Distant shadows are still available.",
            GraphicsTier::Low => "Lightest terrain and snow. Distant shadows, soft shading and light shafts stay off.",
        }.into(),
        OptionId::FrameRate if settings.vsync != Some(false) => {
            "VSync holds each frame for a whole number of refreshes. The targets vary by display.".into()
        }
        _ => id.help().into(),
    }
}
