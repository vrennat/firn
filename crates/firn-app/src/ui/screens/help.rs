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
    let expedition = session.expedition.is_some();
    let mut rows = vec![
        (
            "How do I stop?",
            "Braking alone only makes a wedge. Hold it and turn hard across the slope to stop fast.",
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
                "Pass at least 9 of the 12 gates, then reach the finish on your skis.",
                None,
            ),
            (
                "What if I fall?",
                "A fall or a fourth missed gate ends the leg. Trying again costs one recovery.",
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
                "Link carves, hangtime, slides and tricks up to ×5. Ride 5 s to bank. Falls break the combo.",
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
    let layout = session.settings.controls.ski_controls;
    const HAND: (PromptGlyph, &str) = (Grab, "Hold either bumper for Safety (key down)");
    const PICK: (PromptGlyph, &str) = (Orbit, "Mute across, Tail down (keys left, right)");
    const SHIFTY: (PromptGlyph, &str) = (Orbit, "Up for Truck Driver. Roll Safety for Shifty");
    const APPROACH: (PromptGlyph, &str) = (Turn, "Steer before a rail to line up");
    const STANCE: (PromptGlyph, &str) = (Turn, "Turn on a rail. Let go to hold the angle");
    const EXIT: (PromptGlyph, &str) = (Pop, "Pop off a rail, box or table");
    let (rows, tip): (&[(PromptGlyph, &str)], &str) = match session.menus.guide {
        Guide::Basics => (
            &[],
            "Choose Classic or Advanced in Settings under Controls.",
        ),
        Guide::Skiing if layout == SkiControls::Advanced => (
            &[
                (Turn, "Steer and carve"),
                (Go, "Push off, then tuck for speed"),
                (Shift, "Swing the skis sideways"),
                (Slow, "Squeeze to brake harder"),
                (HardStop, "Brake hard. Turn across to stop"),
                (Pop, "Crouch, then flick up to pop"),
                (Switch, "Ski backwards or face forward again"),
                (SetPin, "Set a restart pin"),
                (HoldRestart, restart),
            ],
            "Advanced   •   Hold the right stick sideways to slide. Squeeze the left trigger to dig in the edges.",
        ),
        Guide::Skiing => (
            &[
                (Turn, "Steer and carve"),
                (Go, "Push off, then tuck for speed"),
                (Slow, "Brake in a wedge"),
                (Pop, "Crouch, then flick up to pop"),
                (Switch, "Ski backwards or face forward again"),
                (Shift, "Shift your weight into or out of a turn"),
                (Stand, "Stand tall"),
                (SetPin, "Set a restart pin"),
                (HoldRestart, restart),
            ],
            "To stop quickly, brake and steer hard across the slope.",
        ),
        Guide::Tricks if layout == SkiControls::Advanced => (
            &[
                (Pop, "Crouch, then flick up or release the key to pop"),
                (Spin, "Push sideways to spin. Hold against it to reverse"),
                (Flip, "Pull back or push forward in the air to flip"),
                HAND,
                PICK,
                SHIFTY,
                APPROACH,
                STANCE,
                EXIT,
                (Switch, "Land a 180 backwards, then turn forward"),
            ],
            "Advanced   •   Let go of the brake before the lip. To spin, push sideways as you pop or in the air.",
        ),
        Guide::Tricks => (
            &[
                (Pop, "Crouch, then flick up or release the key to pop"),
                (Spin, "Push sideways to spin. Hold against it to reverse"),
                (Flip, "Pull back or push forward in the air to flip"),
                HAND,
                PICK,
                SHIFTY,
                APPROACH,
                STANCE,
                EXIT,
                (Switch, "Land a 180 backwards, then turn forward"),
            ],
            "Wind up sideways in a crouch, then pop at the lip. On a short hop, let go on cue to land backwards.",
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
                "Preview your starting view in Camera settings. Replay includes all five views."
            } else if cfg!(any(windows, target_os = "macos")) {
                "Replay has five cameras. Save run writes an MP4 with ski sounds to Pictures/Firn."
            } else {
                "Replay has five cameras. Save run writes a silent MP4 to Pictures/Firn."
            },
        ),
    };

    egui::Area::new(egui::Id::unique("guide_tabs"))
        .fade_in(false)
        .fixed_pos(pos2(left, panel.top() + 64. * scale))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                for page in Guide::ALL {
                    if tab_button(
                        ui,
                        theme,
                        page_name(page),
                        session.menus.guide == page,
                        scale,
                    )
                    .clicked()
                    {
                        cmd = UiCommand::SelectGuide(page);
                    }
                }
            });
        });

    let style = session.pad_style();
    if session.menus.guide == Guide::Basics {
        paint_basics(&bg, theme, session, device, panel, scale);
    } else {
        paint_bindings(&bg, theme, session, device, panel, rows, scale);
    }

    if session.menus.guide == Guide::Tricks {
        bg.text(
            pos2(left, panel.bottom() - 46. * scale),
            Align2::LEFT_CENTER,
            "Hold hard to slide off the side. A box gives you more time to turn.",
            FontId::proportional(14. * scale),
            theme.text_muted(),
        );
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
            let glyph = glyph.skiing(session.settings.controls.ski_controls, device);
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
    let layout = session.settings.controls.ski_controls;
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
    game.settings.ui.ui_size = UiSize::Large;
    game.menus.guide = Guide::Basics;
    game.transition_t = 1.;
    for expedition in [false, true] {
        game.expedition = expedition.then(|| Expedition::new(7, SkiPreset::AllMountain));
        for layout in [SkiControls::Classic, SkiControls::Advanced] {
            game.settings.controls.ski_controls = layout;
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
fn help_pairs_the_advanced_buttons_and_shows_the_grab_stick() {
    use SkiControls::{Advanced, Classic};
    let mut game = GameSession::new_sync(Default::default(), false).unwrap();
    game.settings.ui.ui_size = crate::settings::UiSize::Large;
    game.transition_t = 1.;
    let size = vec2(800., 450.);
    for (style, trigger, brake) in [
        (PadStyle::Xbox, "LT", "RB"),
        (PadStyle::PlayStation, "L2", "R1"),
    ] {
        game.set_controller(Some("Pad"), style);
        let ctx = egui::Context::default();
        for (layout, guide) in [
            (Advanced, Guide::Skiing),
            (Classic, Guide::Skiing),
            (Advanced, Guide::Tricks),
            (Classic, Guide::Tricks),
        ] {
            game.settings.controls.ski_controls = layout;
            game.menus.guide = guide;
            let (labels, _) = painted_by(&ctx, &mut game, size, vec![], |ctx, theme, g, scale| {
                draw_controls(ctx, theme, g, InputDevice::Gamepad, scale)
            });
            let rect = |phrase: &str| {
                labels
                    .iter()
                    .find(|(s, _)| s.contains(phrase))
                    .unwrap_or_else(|| panic!("{layout:?} missing {phrase}"))
                    .1
            };
            if guide == Guide::Skiing {
                let buttons = match layout {
                    Advanced => &[("Squeeze to brake", trigger), ("Brake hard.", brake)][..],
                    Classic => &[("Brake in a wedge", trigger)][..],
                };
                for &(action, button) in buttons {
                    let (row, glyph) = (rect(action), rect(button));
                    assert!(
                        row.right() < glyph.left()
                            && (row.center().y - glyph.center().y).abs() < 2.
                    );
                }
            } else {
                {
                    let spin = rect("Hold against it to reverse");
                    let flip = rect("Pull back or push forward");
                    assert!(rect("Crouch, then flick").bottom() < spin.top());
                    assert!(spin.bottom() < flip.top());
                    assert!(flip.bottom() < rect("either bumper for Safety").top());
                }
                let across = rect("either bumper for Safety");
                let vertical = rect("Mute across, Tail down");
                let shifty = rect("Roll Safety for Shifty");
                let entry = rect("before a rail to line up");
                let stance = rect("Let go to hold the angle");
                let exit = rect("Pop off a rail");
                let defaults = rect("Hold hard to slide off the side");
                assert!(shifty.bottom() < entry.top() && entry.bottom() < stance.top());
                assert!(stance.bottom() < exit.top());
                assert!(rect("Land a 180").bottom() < defaults.top());
                for row in [entry, stance, exit, defaults] {
                    for (_, other) in &labels {
                        assert!(row == *other || !row.shrink(0.5).intersects(*other));
                    }
                }
                assert!(across.bottom() < vertical.top());
                assert!(vertical.bottom() < shifty.top());
                for name in [if style == PadStyle::Xbox { "LB" } else { "L1" }, brake] {
                    assert!(labels.iter().any(|(text, glyph)| text == name
                        && across.right() < glyph.left()
                        && (across.center().y - glyph.center().y).abs() < 2.));
                }
                for row in [vertical, shifty] {
                    assert!(labels.iter().any(|(text, glyph)| text == "R"
                        && row.right() < glyph.left()
                        && (row.center().y - glyph.center().y).abs() < 2.));
                }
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
    game.settings.ui.ui_size = crate::settings::UiSize::Large;
    game.menus.guide = Guide::Camera;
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

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn camera_help_describes_the_platforms_clip_audio() {
    let mut game = GameSession::new_sync(Default::default(), false).unwrap();
    game.settings.ui.ui_size = crate::settings::UiSize::Large;
    game.menus.guide = Guide::Camera;
    game.transition_t = 1.;
    let ctx = egui::Context::default();
    let size = vec2(800., 450.);
    let (labels, _) = painted_by(&ctx, &mut game, size, vec![], |ctx, theme, g, scale| {
        draw_controls(ctx, theme, g, InputDevice::KeyboardMouse, scale)
    });
    let (tip, bounds) = labels
        .iter()
        .find(|(text, _)| text.contains("Pictures/Firn"))
        .expect("desktop clip destination");
    assert!(Rect::from_min_size(Pos2::ZERO, size).contains_rect(*bounds));
    let audio = cfg!(any(windows, target_os = "macos"));
    assert_eq!(tip.contains("ski sounds"), audio);
    assert_eq!(tip.contains("silent"), !audio);
}
