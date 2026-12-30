//! Help answers common questions first, then lists the controls. Every page
//! uses the same device glyphs as the on-snow prompts.
use super::*;
use crate::{
    game::Guide,
    settings::SkiControls,
    ui::prompts::{PadStyle, paint_badge},
};

/// A question, its answer and the control that does it.
type Answer = (&'static str, &'static str, Option<PromptGlyph>);

/// Keep each answer to two lines on the smallest screen. Expedition turns
/// off restarts, pins and lifts, so it answers different questions.
fn basics(session: &GameSession, device: InputDevice) -> Vec<Answer> {
    use PromptGlyph::*;
    let pad = device == InputDevice::Gamepad;
    let trigger_turns = pad && session.settings.ski_controls == SkiControls::TriggerTurns;
    let expedition = session.expedition.is_some();
    let mut rows = vec![
        (
            "How do I stop?",
            if trigger_turns {
                "Brake to slow. To stop fast, push the left stick across and squeeze the trigger on that side."
            } else {
                "Braking alone only makes a wedge. Hold it and turn hard across the slope to stop fast."
            },
            Some(Slow),
        ),
        (
            "How do I jump?",
            if pad {
                "Crouch before the lip, then flick up on top. Just letting go only stands you up."
            } else {
                "Hold to crouch before the lip, then let go on top to pop."
            },
            Some(Pop),
        ),
        (
            "Why was it sketchy?",
            "Let go of spins, flips and grabs before the snow. Land pointing the way you travel.",
            None,
        ),
        (
            "Why am I backwards?",
            "A 180 can land you backwards, and that still counts. Press once to face forward.",
            Some(Switch),
        ),
    ];
    if expedition {
        rows.extend([
            (
                "How do I clear a leg?",
                "Ski through at least three of the four gates, then reach the finish on your skis.",
                None,
            ),
            (
                "What if I fall?",
                "A fall or a second missed gate ends the leg. Trying it again costs one recovery.",
                None,
            ),
            (
                "Can I restart?",
                "Restarts, pins and lifts are off here. Retry line in Pause also costs a recovery.",
                Some(Pause),
            ),
        ]);
    } else {
        rows.extend([
            (
                "How do I score?",
                "Link carves, slides and tricks up to ×5. Ride out 5 s to bank. Falls break the combo.",
                None,
            ),
            (
                "Where do I restart?",
                "Hold for the top of this run, or your pin if it has one. You can remove the pin in Pause.",
                Some(HoldRestart),
            ),
            (
                "How do I get back up?",
                "Board at a gondola’s lower station, or pick a run on the map and choose Go to start.",
                Some(Gondola),
            ),
        ]);
    }
    // Profiles with everything unlocked have nothing left to earn.
    if session.settings.progress.next().is_some() {
        rows.push((
            "How do I unlock gear?",
            if expedition {
                "Every leg you clear and every clean trick counts towards the next item."
            } else {
                "Every clean trick counts towards the next item. So does finishing the run you picked."
            },
            None,
        ));
    }
    rows
}

fn page_name(page: Guide) -> &'static str {
    match page {
        Guide::Basics => "Basics",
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
    let (panel, bg) = paint_panel(ctx, theme, "Help", session.transition_t, scale, 32.);
    let left = panel.left() + 26. * scale;

    let restart = if session.ride.pin().is_some() {
        "Hold to return to your pin"
    } else {
        "Hold to restart the run"
    };
    let layout = session.settings.ski_controls;
    let (rows, tip): (&[(PromptGlyph, &str)], &str) = match session.guide {
        Guide::Basics => (
            &[],
            "Choose Classic, Trigger Turns, Two Feet or Carve in Settings under Controls.",
        ),
        Guide::Skiing if layout == SkiControls::Carve => (
            &[
                (Turn, "Steer"),
                (Pressure, "Lean into the turn to carve tighter"),
                (Go, "Push off, then tuck for speed"),
                (Slow, "Brake to slow down. Hold and turn hard to stop."),
                (Pop, "Crouch, then flick up to pop"),
                (Shift, "Shift your weight"),
                (Switch, "Ski backwards or face forward again"),
                (SetPin, "Set a restart pin"),
                (HoldRestart, restart),
            ],
            "Carve   •   Steer with the left stick and squeeze the left trigger to tighten your turn.",
        ),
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
        Guide::Tricks if layout == SkiControls::Carve => (
            &[
                (Pop, "Crouch, then flick up or release the key to pop"),
                (Spin, "Wind up at takeoff or turn in the air to spin"),
                (Flip, "Pull back or push forward in the air to flip"),
                (Grab, "Reach left for mute or right for tail"),
                (Grab, "Reach up for truck driver or down for safety"),
                (Turn, "On a box, tap to angle or hold to spin"),
                (Switch, "Land a 180 backwards, then turn forward"),
            ],
            "Carve   •   Release the left trigger to wind up. After a carve, center the left stick and push sideways early in the air.",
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
                (Turn, "On a box, tap to angle or hold to spin"),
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
                (Turn, "On a box, tap to angle or hold to spin"),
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
                (LookBehind, "Hold to look behind while skiing"),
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
            if cfg!(target_arch = "wasm32") {
                "Preview your starting view in Camera settings. Replay includes all six views."
            } else {
                "Replay includes all six cameras. Save clip writes a silent MP4 to Pictures/Firn."
            },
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

    let style = session.pad_style();
    if session.guide == Guide::Basics {
        paint_basics(&bg, theme, session, device, panel, scale);
    } else {
        paint_bindings(&bg, theme, session, device, panel, rows, scale);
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

/// Only the device in hand has a glyph here. The other pages compare both.
fn paint_basics(
    bg: &egui::Painter,
    theme: &UiTheme,
    session: &GameSession,
    device: InputDevice,
    panel: Rect,
    scale: f32,
) {
    let rows = basics(session, device);
    let left = panel.left() + 26. * scale;
    let right = panel.right() - 26. * scale;
    let answer = left + (right - left) * 0.26;
    // Two sticks in a chord are the widest control on this page.
    let key = right - 128. * scale;
    let top = panel.top() + 108. * scale;
    let row_h = ((panel.bottom() - top - 50. * scale) / rows.len() as f32).min(54. * scale);
    for (i, (question, text, glyph)) in rows.into_iter().enumerate() {
        let y = top + row_h * i as f32;
        bg.hline(left..=right, y, Stroke::new(1., theme.outline()));
        let cy = y + row_h * 0.5;
        bg.text(
            pos2(left, cy),
            Align2::LEFT_CENTER,
            question,
            FontId::proportional(16. * scale),
            theme.text_primary(),
        );
        let lines = bg.layout(
            text.to_owned(),
            FontId::proportional(15. * scale),
            theme.text_muted(),
            key - answer - 14. * scale,
        );
        bg.galley(
            pos2(answer, cy - lines.size().y * 0.5),
            lines,
            theme.text_muted(),
        );
        if let Some(glyph) = glyph {
            let glyph = glyph.skiing(session.settings.ski_controls, device);
            let style = session.pad_style();
            paint_badge(bg, theme, pos2(key, cy), glyph, device, style, scale);
        }
    }
}

fn paint_bindings(
    bg: &egui::Painter,
    theme: &UiTheme,
    session: &GameSession,
    device: InputDevice,
    panel: Rect,
    rows: &[(PromptGlyph, &str)],
    scale: f32,
) {
    let left = panel.left() + 26. * scale;
    let width = panel.width() - 52. * scale;
    let layout = session.settings.ski_controls;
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
            // The extra rear-view row can leave less than one icon's height
            // on a short display. Keep the arrows off the next binding.
            let height = if glyph == PromptGlyph::Look { 32. } else { 27. };
            let badge = scale.min(row_h / height);
            paint_badge(bg, theme, pos2(x, cy), glyph, d, style, badge);
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn basics_fit_every_layout_and_device_on_small_and_large_screens() {
    use crate::{game::expedition::Expedition, progression::Mode, settings::UiSize};
    use InputDevice::{Gamepad, KeyboardMouse};
    let mut game = GameSession::new_sync(Default::default(), false).unwrap();
    game.settings.progress.mode = Mode::Earn;
    game.settings.ui_size = UiSize::Large;
    game.guide = Guide::Basics;
    game.transition_t = 1.;
    for expedition in [false, true] {
        game.expedition = expedition.then(|| Expedition::new(7, SkiPreset::AllMountain));
        for layout in [
            SkiControls::Classic,
            SkiControls::TriggerTurns,
            SkiControls::TwoFeet,
            SkiControls::Carve,
        ] {
            game.settings.ski_controls = layout;
            for (device, pad) in [
                (KeyboardMouse, PadStyle::Xbox),
                (Gamepad, PadStyle::Xbox),
                (Gamepad, PadStyle::PlayStation),
            ] {
                game.set_controller(Some("Pad"), pad);
                for size in [vec2(800., 450.), vec2(876., 1000.), vec2(1862., 1169.)] {
                    let case = format!("{layout:?} {device:?} {pad:?} {size} {expedition}");
                    let ctx = egui::Context::default();
                    let frame = |game: &mut GameSession| {
                        painted_by(&ctx, game, size, vec![], |ctx, theme, g, scale| {
                            draw_controls(ctx, theme, g, device, scale)
                        })
                        .0
                    };
                    // The first pass measures the tabs and the action bar.
                    frame(&mut game);
                    let labels = frame(&mut game);
                    let rows = basics(&game, device);
                    assert_eq!(rows.len(), 8, "{case}");
                    for text in rows.iter().flat_map(|row| [row.0, row.1]) {
                        assert!(labels.iter().any(|(t, _)| t == text), "{text}: {case}");
                    }
                    let screen = Rect::from_min_size(Pos2::ZERO, size);
                    for (i, (text, rect)) in labels.iter().enumerate() {
                        assert!(screen.contains_rect(*rect), "{text} {rect:?}: {case}");
                        for (other, r) in &labels[i + 1..] {
                            assert!(
                                !rect.shrink(0.5).intersects(r.shrink(0.5)),
                                "{text} covers {other}: {case}"
                            );
                        }
                    }
                }
            }
        }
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

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn carve_help_pairs_the_trigger_and_brake_and_names_the_grabs() {
    let mut game = GameSession::new_sync(Default::default(), false).unwrap();
    game.settings.ski_controls = SkiControls::Carve;
    game.settings.ui_size = crate::settings::UiSize::Large;
    game.transition_t = 1.;
    let size = vec2(800., 450.);
    for (style, trigger, brake) in [
        (PadStyle::Xbox, "LT", "RB"),
        (PadStyle::PlayStation, "L2", "R1"),
    ] {
        game.set_controller(Some("Pad"), style);
        let ctx = egui::Context::default();
        for guide in [Guide::Skiing, Guide::Tricks] {
            game.guide = guide;
            let (labels, _) = painted_by(&ctx, &mut game, size, vec![], |ctx, theme, g, scale| {
                draw_controls(ctx, theme, g, InputDevice::Gamepad, scale)
            });
            let rect = |phrase: &str| labels.iter().find(|(s, _)| s.contains(phrase)).unwrap().1;
            if guide == Guide::Skiing {
                for (action, button) in [("Lean into", trigger), ("Brake to slow", brake)] {
                    let (row, glyph) = (rect(action), rect(button));
                    assert!(
                        row.right() < glyph.left()
                            && (row.center().y - glyph.center().y).abs() < 2.
                    );
                }
            } else {
                assert!(rect("mute").bottom() < rect("truck driver").top());
            }
            for (text, bounds) in labels {
                assert!(
                    Rect::from_min_size(Pos2::ZERO, size).contains_rect(bounds),
                    "{text} {bounds:?}"
                );
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn look_behind_help_pairs_the_correct_buttons_on_a_small_screen() {
    let mut game = GameSession::new_sync(Default::default(), false).unwrap();
    game.settings.ui_size = crate::settings::UiSize::Large;
    game.guide = Guide::Camera;
    game.transition_t = 1.;
    let size = vec2(800., 450.);
    for (style, button) in [(PadStyle::Xbox, "RS"), (PadStyle::PlayStation, "R3")] {
        game.set_controller(Some("Pad"), style);
        let ctx = egui::Context::default();
        let (labels, _) = painted_by(&ctx, &mut game, size, vec![], |ctx, theme, g, scale| {
            draw_controls(ctx, theme, g, InputDevice::Gamepad, scale)
        });
        let rect = |text| labels.iter().find(|(name, _)| name == text).unwrap().1;
        let row = rect("Hold to look behind while skiing");
        assert!(rect("Look around").bottom() < row.top());
        assert!(row.bottom() < rect("Change camera on snow").top());
        for key in [button, "B"] {
            let badge = rect(key);
            assert!(badge.left() > row.right() && badge.right() < size.x);
            assert!((badge.center().y - row.center().y).abs() < 2.);
        }
    }
}
