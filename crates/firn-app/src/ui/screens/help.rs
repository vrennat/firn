//! Controls reference card, for both input devices and the chosen scheme.

use super::*;
use crate::ui::prompts::{PadStyle, paint_badge};

pub(super) fn draw_controls(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let mut cmd = UiCommand::None;
    let (panel, bg) = paint_panel(ctx, theme, "CONTROLS", session.transition_t, scale);
    let left = panel.left() + 26.0 * scale;
    let width = panel.width() - 52.0 * scale;
    let pop_drift = session.settings.scheme == ControlScheme::PopDrift;
    let restart = if session.ride.pin().is_some() {
        "Hold to return to your pin"
    } else {
        "Hold to restart the run"
    };
    let rows: [(PromptGlyph, &str); 12] = [
        (PromptGlyph::Turn, "Turn: tip and steer the skis"),
        (PromptGlyph::Lean, "Lean forward or back"),
        (
            PromptGlyph::Extend,
            if pop_drift {
                "Crouch, then release to pop"
            } else {
                "Extend: press the skis into the snow"
            },
        ),
        (
            PromptGlyph::Flex,
            if pop_drift {
                "Drift and slash"
            } else {
                "Flex: lighten the skis so they pivot"
            },
        ),
        (PromptGlyph::Confirm, "Push with your poles when slow"),
        (PromptGlyph::HoldRestart, restart),
        (PromptGlyph::SetPin, "Drop a pin to restart from"),
        (PromptGlyph::Look, "Look around"),
        (PromptGlyph::Camera, "Change camera"),
        (PromptGlyph::LookBack, "Look back at your line"),
        (PromptGlyph::Pause, "Pause"),
        (PromptGlyph::Navigate, "Move through menus"),
    ];

    let top = panel.top() + 76.0 * scale;
    let bottom = panel.bottom() - 118.0 * scale;
    let row_h = (bottom - top - 24.0 * scale) / rows.len() as f32;
    let columns = [left, left + width * 0.23, left + width * 0.48];
    let style = session.pad_style();
    let pad_name = match style {
        PadStyle::Xbox => "CONTROLLER",
        PadStyle::PlayStation => "PLAYSTATION",
    };
    for (x, title, active) in [
        (columns[0], pad_name, device == InputDevice::Gamepad),
        (columns[1], "KEYBOARD", device == InputDevice::KeyboardMouse),
        (columns[2], "ACTION", false),
    ] {
        bg.text(
            pos2(x, top + 8.0 * scale),
            Align2::LEFT_CENTER,
            title,
            FontId::proportional(12.0 * scale),
            if active {
                theme.accent()
            } else {
                theme.text_muted()
            },
        );
    }
    for (i, (glyph, action)) in rows.into_iter().enumerate() {
        let y = top + 24.0 * scale + row_h * (i as f32 + 0.5);
        if i % 2 == 0 {
            bg.rect_filled(
                Rect::from_center_size(
                    pos2(left + width * 0.5, y),
                    vec2(width + 12.0 * scale, row_h),
                ),
                0.0,
                theme.well().gamma_multiply(0.55),
            );
        }
        for (x, d) in [
            (columns[0], InputDevice::Gamepad),
            (columns[1], InputDevice::KeyboardMouse),
        ] {
            paint_badge(&bg, theme, pos2(x, y), glyph, d, style, scale);
        }
        bg.text(
            pos2(columns[2], y),
            Align2::LEFT_CENTER,
            action,
            FontId::proportional(14.0 * scale),
            theme.text_primary(),
        );
    }

    let tip = if pop_drift {
        "To stop fast: hold drift, throw the skis sideways, then let go of drift to bite."
    } else {
        "To stop fast: flex to lighten the skis, turn hard to swing them sideways, then extend to bite."
    };
    bg.text(
        pos2(left, panel.bottom() - 90.0 * scale),
        Align2::LEFT_CENTER,
        tip,
        FontId::proportional(13.0 * scale),
        theme.accent_warm(),
    );
    egui::Area::new(egui::Id::unique("controls_actions"))
        .fade_in(false)
        .fixed_pos(pos2(left, panel.bottom() - 52.0 * scale))
        .show(ctx, |ui| {
            if slant_tab(ui, theme, "DONE", true, scale).clicked() {
                cmd = UiCommand::Back;
            }
        });

    paint_prompt_bar(
        ctx,
        theme,
        device,
        style,
        &[(PromptGlyph::Back, "Back")],
        scale,
    );
    cmd
}
