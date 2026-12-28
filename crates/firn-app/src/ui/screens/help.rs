//! The controls guide uses the same device glyphs as the on-snow prompts.
use super::*;
use crate::{
    game::Guide,
    settings::SkiControls,
    ui::prompts::{PadStyle, paint_badge},
};

fn page_name(page: Guide) -> &'static str {
    match page {
        Guide::Skiing => "Skiing",
        Guide::Tricks => "Tricks & rails",
        Guide::Camera => "Camera & menus",
    }
}

pub(super) fn draw_controls(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    use PromptGlyph::*;
    let mut cmd = UiCommand::None;
    let scale = scale
        .min(ctx.content_rect().width() / 876.)
        .min(ctx.content_rect().height() / 570.);
    let (panel, bg) = paint_panel(ctx, theme, "Controls", session.transition_t, scale);
    let left = panel.left() + 26. * scale;
    let width = panel.width() - 52. * scale;

    let restart = if session.ride.pin().is_some() {
        "Hold to return to your pin"
    } else {
        "Hold to restart the run"
    };
    let layout = session.settings.ski_controls;
    let (rows, tip): (&[(PromptGlyph, &str)], &str) = match session.guide {
        Guide::Skiing if layout == SkiControls::TwoFeet => (
            &[
                (Turn, "Roll each ski with its stick"),
                (Pressure, "Press harder on the ski you want to load"),
                (
                    Sticks("OPPOSITE UP / DOWN"),
                    "Slide one ski ahead of the other",
                ),
                (Go, "Push off or tuck. You can also hold both triggers"),
                (Slow, "Brake, or tip both sticks inward for a wedge"),
                (Switch, "Ski backwards or face forward again"),
                (SetPin, "Set a restart pin"),
                (HoldRestart, restart),
            ],
            "Two Feet   •   Turn right with both sticks, then press the left trigger to load the outside ski.",
        ),
        Guide::Skiing if layout == SkiControls::TwinEdges => (
            &[
                (Turn, "One thumb to steer, both for a deeper turn"),
                (Sticks("LS + RS"), "Tip one stick further to roll that ski"),
                (Go, "Push off, then tuck for speed"),
                (Slow, "Wedge to slow down"),
                (Switch, "Ski backwards or face forward again"),
                (Stand, "Stand tall"),
                (SetPin, "Set a restart pin"),
                (HoldRestart, restart),
            ],
            "Twin Edges   •   Keep the triggers for speed and braking. Flick the right stick up to pop.",
        ),
        Guide::Skiing => (
            &[
                (Turn, "Steer and carve"),
                (Go, "Push off, then tuck for speed"),
                (Slow, "Wedge to slow down"),
                (Switch, "Ski backwards or face forward again"),
                (Shift, "Shift your weight"),
                (Stand, "Stand tall"),
                (SetPin, "Set a restart pin"),
                (HoldRestart, restart),
            ],
            "To stop quickly, brake and steer hard across the slope.",
        ),
        Guide::Tricks => (
            &[
                (Pop, "Crouch, then pop off the snow or a rail"),
                (Spin, "Hold at takeoff to spin"),
                (Flip, "Pull back or push forward in the air to flip"),
                (Grab, "Grab in the air and release before landing"),
                (Turn, "On a rail, tap to turn or hold to spin off"),
                (Switch, "Land a 180 backwards, then turn forward"),
            ],
            if layout == SkiControls::Classic {
                "In a pipe, pop as you climb the wall. Start your spin or flip as you clear the lip."
            } else {
                "Carry a turn off the lip. Centre the sticks, then use the left to rotate and the right to grab."
            },
        ),
        Guide::Camera => (
            &[
                (Look, "Look around"),
                (Camera, "Change camera"),
                (MountainMap, "Open or close the mountain map"),
                (FreeOrbit, "Free camera in replay"),
                (Scrub, "Move through a replay"),
                (Navigate, "Move through menus"),
                (Tabs, "Change section or replay shot"),
                #[cfg(not(target_arch = "wasm32"))]
                (Feedback, "Write a feedback note"),
                (Pause, "Pause"),
            ],
            "Open Settings from pause to adjust the camera, stick sensitivity and button hints.",
        ),
    };

    egui::Area::new(egui::Id::unique("guide_tabs"))
        .fade_in(false)
        .fixed_pos(pos2(left, panel.top() + 64. * scale))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                for page in Guide::ALL {
                    if tab_button(ui, theme, page_name(page), session.guide == page, scale)
                        .clicked()
                    {
                        cmd = UiCommand::SelectGuide(page);
                    }
                }
            });
        });

    let top = panel.top() + 126. * scale;
    let row_h = ((panel.bottom() - top - 114. * scale) / rows.len() as f32).min(50. * scale);
    let cols = [left + width * 0.51, left + width * 0.76];
    let style = session.pad_style();
    let pad = match style {
        PadStyle::Xbox => "Controller",
        PadStyle::PlayStation => "PlayStation",
    };
    for (x, label, active) in [
        (left, "Action", false),
        (cols[0], pad, device == InputDevice::Gamepad),
        (cols[1], "Keyboard", device == InputDevice::KeyboardMouse),
    ] {
        bg.text(
            pos2(x, top),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(14. * scale),
            if active {
                theme.accent()
            } else {
                theme.text_muted()
            },
        );
    }
    for (i, &(glyph, action)) in rows.iter().enumerate() {
        let y = top + 18. * scale + row_h * i as f32;
        bg.hline(left..=left + width, y, Stroke::new(1., theme.outline()));
        let cy = y + row_h * 0.5;
        bg.text(
            pos2(left, cy),
            Align2::LEFT_CENTER,
            action,
            FontId::proportional(16. * scale),
            theme.text_primary(),
        );
        for (x, d) in [
            (cols[0], InputDevice::Gamepad),
            (cols[1], InputDevice::KeyboardMouse),
        ] {
            let glyph = glyph.skiing(layout, d);
            paint_badge(&bg, theme, pos2(x, cy), glyph, d, style, scale);
        }
    }

    bg.text(
        pos2(left, panel.bottom() - 74. * scale),
        Align2::LEFT_CENTER,
        tip,
        FontId::proportional(14. * scale),
        theme.text_muted(),
    );
    egui::Area::new(egui::Id::unique("controls_actions"))
        .fade_in(false)
        .fixed_pos(pos2(left, panel.bottom() - 50. * scale))
        .show(ctx, |ui| {
            if action_button(ui, theme, vec2(94., 34.) * scale, "Done", true, scale).clicked() {
                cmd = UiCommand::Back;
            }
        });
    paint_prompt_bar(
        ctx,
        theme,
        device,
        style,
        &[(Tabs, "Section"), (Back, "Back")],
        scale,
    );
    cmd
}
