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
    let (panel, bg) = paint_panel(ctx, theme, "Controls", session.transition_t, scale, 32.);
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
                (Pop, "Crouch, then flick up to pop"),
                (SkiLead, "Slide one ski ahead of the other"),
                (Go, "Push off or tuck for speed"),
                (Slow, "Brake, or tip both sticks inward for a wedge"),
                (Switch, "Ski backwards or face forward again"),
                (SetPin, "Set a restart pin"),
                (HoldRestart, restart),
            ],
            "Two Feet   •   Tip both sticks to turn. The right trigger adds speed and the left brakes.",
        ),
        Guide::Skiing if layout == SkiControls::TriggerTurns => (
            &[
                (Turn, "Turn left or right"),
                (Shift, "Pivot the skis with the left stick"),
                (Slow, "Brake"),
                (Go, "Push off"),
                (Tuck, "Tuck for speed"),
                (Pop, "Preload, then flick up or release Space to pop"),
                (Switch, "Ski backwards or face forward again"),
                (SetPin, "Set a restart pin"),
                (HoldRestart, restart),
            ],
            "Trigger Turns   •   Right stick down tucks and preloads. To stop, pivot and squeeze the matching trigger.",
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
        Guide::Tricks if layout == SkiControls::TriggerTurns => (
            &[
                (Pop, "Preload, then flick up or release Space to pop"),
                (Spin, "Spin left or right in the air"),
                (
                    Pressure,
                    "Squeeze either trigger in the air to spin that way",
                ),
                (Flip, "Pull back or push forward in the air to flip"),
                (Grab, "Grab in the air and release before landing"),
                (Turn, "On a rail, tap to turn or hold to spin off"),
                (Switch, "Land a 180 backwards, then turn forward"),
            ],
            "Trigger Turns   •   Release both triggers before a new squeeze. Spin or flip with the right stick and grab with the left.",
        ),
        Guide::Tricks => (
            &[
                (Pop, "Crouch, then flick up or release the key to pop"),
                (Spin, "Hold at takeoff to spin"),
                (Flip, "Pull back or push forward in the air to flip"),
                (Grab, "Grab in the air and release before landing"),
                (Turn, "On a rail, tap to turn or hold to spin off"),
                (Switch, "Land a 180 backwards, then turn forward"),
            ],
            if layout == SkiControls::Classic {
                "In a pipe, pop as you climb the wall. Start your spin or flip as you clear the lip."
            } else {
                "Hold the left stick sideways at takeoff to spin. Reach with the right stick to grab."
            },
        ),
        Guide::Camera => (
            &[
                (Look, "Look around"),
                (Camera, "Change camera on snow"),
                (ReplayView, "Change camera in replay"),
                (MountainMap, "Open or close the mountain map"),
                (FreeOrbit, "Free camera in replay"),
                (Scrub, "Move through a replay"),
                (Navigate, "Move through menus"),
                (Tabs, "Change section or replay shot"),
                #[cfg(not(target_arch = "wasm32"))]
                (Feedback, "Write a feedback note"),
                (Pause, "Pause"),
            ],
            "Preview your starting view in Camera settings. Replay includes all six views.",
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
    let row_h = ((panel.bottom() - top - 74. * scale) / rows.len() as f32).min(50. * scale);
    let cols = [left + width * 0.51, left + width * 0.76];
    let style = session.pad_style();
    let pad = match style {
        PadStyle::Xbox => "Xbox",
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
        pos2(left, panel.bottom() - 28. * scale),
        Align2::LEFT_CENTER,
        tip,
        FontId::proportional(14. * scale),
        theme.text_muted(),
    );
    let action = action_bar(
        ctx,
        theme,
        device,
        style,
        &[
            (Tabs, "Section", UiCommand::None),
            (Back, "Done", UiCommand::Back),
        ],
        scale,
    );
    if action == UiCommand::None {
        cmd
    } else {
        action
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn trigger_turns_explains_both_sticks_and_fresh_trigger_spins_on_small_screens() {
    let mut game = GameSession::new_sync(Default::default(), false).unwrap();
    game.settings.ski_controls = SkiControls::TriggerTurns;
    game.settings.ui_size = crate::settings::UiSize::Large;
    game.transition_t = 1.;
    let ctx = egui::Context::default();
    let size = vec2(800., 450.);
    for (page, phrases) in [
        (
            Guide::Skiing,
            ["left stick", "tucks and preloads", "matching trigger"],
        ),
        (
            Guide::Tricks,
            [
                "Release both triggers",
                "spin that way",
                "grab with the left",
            ],
        ),
    ] {
        game.guide = page;
        let (labels, _) = painted_by(&ctx, &mut game, size, vec![], |ctx, theme, g, scale| {
            draw_controls(ctx, theme, g, InputDevice::Gamepad, scale)
        });
        for phrase in phrases {
            let (_, bounds) = labels
                .iter()
                .find(|(text, _)| text.contains(phrase))
                .unwrap_or_else(|| panic!("missing {phrase}"));
            assert!(
                Rect::from_min_size(Pos2::ZERO, size).contains_rect(*bounds),
                "{phrase} {bounds:?}"
            );
        }
    }
}
