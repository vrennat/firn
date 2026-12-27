//! Controls reference card, for both input devices.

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
    let restart = if session.ride.pin().is_some() {
        "Hold to return to your pin"
    } else {
        "Hold to restart the run"
    };
    let rows = [
        (PromptGlyph::Turn, "Steer and carve"),
        (PromptGlyph::Go, "Push off, then tuck for speed"),
        (PromptGlyph::Slow, "Wedge to slow down. Steer hard to stop"),
        (PromptGlyph::Switch, "Ski backwards or turn forward again"),
        (PromptGlyph::Pop, "Crouch, then pop off snow or a rail"),
        (PromptGlyph::Shift, "Shift your weight"),
        (
            PromptGlyph::Spin,
            "Hold at takeoff to spin. Land a 180 in switch",
        ),
        (
            PromptGlyph::Flip,
            "Pull back or push forward in the air to flip",
        ),
        (PromptGlyph::Grab, "Grab in the air. Release before landing"),
        (PromptGlyph::Stand, "Stand tall"),
        (
            PromptGlyph::Turn,
            "On a rail, tap to turn, hold to spin and pop to that side",
        ),
        (PromptGlyph::HoldRestart, restart),
        (PromptGlyph::SetPin, "Drop a pin to restart from"),
        (PromptGlyph::Look, "Look around"),
        (PromptGlyph::Camera, "Change camera"),
        (PromptGlyph::FreeOrbit, "Free camera in replay"),
        #[cfg(not(target_arch = "wasm32"))]
        (PromptGlyph::Feedback, "Feedback"),
        (PromptGlyph::Pause, "Pause"),
        (PromptGlyph::Navigate, "Move through menus"),
    ];

    let top = panel.top() + 66.0 * scale;
    let bottom = panel.bottom() - 108.0 * scale;
    let row_h = (bottom - top - 24.0 * scale) / rows.len() as f32;
    // Keycaps are 21 points tall. At large UI sizes on short displays
    // the panel runs out of room before the controls do.
    let keys = scale.min(row_h / 23.);
    let text_size = (14.0 * scale).min(row_h * 0.74);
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
            paint_badge(&bg, theme, pos2(x, y), glyph, d, style, keys);
        }
        bg.text(
            pos2(columns[2], y),
            Align2::LEFT_CENTER,
            action,
            FontId::proportional(text_size),
            theme.text_primary(),
        );
    }

    let tip = "In a pipe, pop as you climb the wall. Start your spin or flip as you clear the lip.";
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
