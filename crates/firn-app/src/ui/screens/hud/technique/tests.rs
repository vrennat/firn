use super::*;
use crate::{
    settings::{SkiControls, TEST_HILL, UserSettings},
    ui::prompts::PadStyle,
};
use InputDevice::{Gamepad, KeyboardMouse};
use egui::Event;

fn skier() -> GameSession {
    let mut settings = UserSettings::default();
    settings.choose_place(TEST_HILL);
    let mut game = GameSession::new_sync(settings, false).unwrap();
    game.begin_drop_in();
    game
}

#[test]
fn the_live_counter_names_multiple_flips_in_both_directions() {
    let mut game = skier();
    let theme = UiTheme::load_embedded();
    game.hints.flight.on = true;
    for (turns, expected) in [
        (-0.25, "Backflip"),
        (-1.49, "Backflip"),
        (-1.5, "Double Backflip"),
        (-3., "Triple Backflip"),
        (0.25, "Frontflip"),
        (2., "Double Frontflip"),
        (2.5, "Triple Frontflip"),
    ] {
        game.hints.flight.turned = [0., turns * std::f64::consts::TAU];
        assert_eq!(live_result(&game, &theme).unwrap().name, expected);
    }
}

#[test]
fn corner_ink_stays_close_to_the_speed_and_controls() {
    let mut game = skier();
    game.hints.cue = Some(Cue::Start);
    game.hints.opacity = 1.;
    let ctx = egui::Context::default();
    let theme = UiTheme::load_embedded();
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(1280., 720.));
    let input = egui::RawInput {
        screen_rect: Some(screen),
        ..Default::default()
    };
    let mut output = ctx.run_pass(input, |ctx| {
        draw_skiing(ctx, &theme, &game, Gamepad, 1.);
    });
    output.textures_delta.clear();
    let labels = output.shapes.iter().filter_map(|item| match &item.shape {
        Shape::Text(text) => Some(text.galley.text()),
        _ => None,
    });
    let unit = game.settings.ui.units.speed(0.).1;
    assert!(labels.clone().any(|t| t == unit));
    assert!(labels.into_iter().any(|t| t == "Turn"));
    // Both labels are visible. Neither corner should darken the open
    // snow above them or the margin underneath them.
    for item in output.shapes {
        let bounds = item.shape.visual_bounding_rect();
        if bounds.intersects(screen) && bounds.bottom() > 620. {
            assert!(bounds.top() >= 620. && bounds.bottom() < 716., "{bounds:?}");
        }
    }
}

#[test]
fn mouse_motion_does_not_switch_pop_or_air_glyphs_on_any_layout() {
    let mut game = skier();
    game.set_controller(Some("Pad"), PadStyle::PlayStation);
    game.hints.opacity = 1.;
    let ctx = egui::Context::default();
    let labels = |g: &mut GameSession, device, events| {
        painted_by(&ctx, g, vec2(960., 540.), events, |ctx, theme, g, scale| {
            draw_skiing(ctx, theme, g, device, scale)
        })
        .0
        .into_iter()
        .map(|(s, _)| s)
        .collect::<Vec<_>>()
    };
    for layout in [SkiControls::Classic, SkiControls::Advanced] {
        game.settings.controls.ski_controls = layout;
        for cue in [Cue::Start, Cue::Pop, Cue::Air, Cue::Grab] {
            game.hints.cue = Some(cue);
            let pad = labels(&mut game, Gamepad, vec![]);
            let count = |word| pad.iter().filter(|s| s.as_str() == word).count();
            let (left, right) = match cue {
                Cue::Start => {
                    let advanced = layout == SkiControls::Advanced;
                    assert_eq!(count("Slide"), usize::from(advanced));
                    assert_eq!(count("L2"), 1);
                    (1, usize::from(advanced))
                }
                Cue::Air | Cue::Grab => {
                    assert_eq!((count("L1"), count("R1")), (1, 1), "{layout:?} {pad:?}");
                    (if cue == Cue::Air { 2 } else { 0 }, 0)
                }
                _ => (0, 1),
            };
            assert_eq!(
                (count("L"), count("R")),
                (left, right),
                "{layout:?} {pad:?}"
            );
            let wiggle = || Event::PointerMoved(pos2(80., 120.));
            assert_eq!(labels(&mut game, KeyboardMouse, vec![wiggle()]), pad);
            assert_eq!(labels(&mut game, Gamepad, vec![]), pad);
            let key = Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            };
            let keyboard = labels(&mut game, KeyboardMouse, vec![wiggle(), key]);
            assert!(
                !keyboard
                    .iter()
                    .any(|s| matches!(s.as_str(), "L" | "R" | "L1" | "R1"))
            );
            if cue == Cue::Start {
                assert!(keyboard.iter().any(|s| s == "Go"));
            }
            if cue == Cue::Pop {
                assert!(keyboard.iter().any(|s| s == "Space"));
                assert!(keyboard.iter().any(|s| s == "Release to pop"));
                assert_eq!(count("Flick up to pop"), 1);
            }
        }
    }
    game.hints.cue = Some(Cue::Pop);
    labels(&mut game, Gamepad, vec![]);
    game.set_controller(None, PadStyle::Xbox);
    assert!(
        labels(
            &mut game,
            KeyboardMouse,
            vec![Event::PointerMoved(pos2(81., 120.))]
        )
        .iter()
        .any(|s| s == "Space")
    );
}
#[test]
fn combo_grade_sits_clear_of_the_controls() {
    use firn_sim::skier::{Grab, Trick};
    let mut game = skier();
    game.hints.cue = Some(Cue::Rail);
    game.hints.feature = 1.;
    game.hints.opacity = 1.;
    let trick = Trick {
        flips: -1,
        spins: 0,
        grab: Some(Grab::Tail),
    };
    game.segment.trick_note = Some((trick, Landed::Sketchy, 1.));
    let ctx = egui::Context::default();
    let size = vec2(1280., 720.);
    let texts = painted(&ctx, &mut game, size, vec![]).0;
    let find = |label: &str| {
        texts
            .iter()
            .find(|(t, _)| t == label)
            .unwrap_or_else(|| panic!("Missing {label} in {texts:?}"))
            .1
    };
    let title = find("Backflip + Tail");
    let grade = find("Sketchy");
    let result = title.union(grade);
    assert!((result.center().x - size.x / 2.).abs() < 24.);
    assert!(result.top() > size.y * 0.85);
    assert!(!title.intersects(grade));
    assert!(result.right() + 12. < find("Tap to turn").left());
}

#[test]
fn landing_stays_below_the_sightline_and_clear_of_both_corners() {
    use crate::settings::UiSize;
    use firn_sim::skier::{Grab, Trick};
    let mut game = skier();
    game.settings.ui.ui_size = UiSize::Large;
    game.hints.feature = 1.;
    game.hints.opacity = 1.;
    game.hints.cue = Some(Cue::Air);
    let ctx = egui::Context::default();
    for (trick, landed, title, grade) in [
        (
            Trick {
                spins: 2,
                flips: -1,
                grab: Some(Grab::Safety),
            },
            Landed::Clean,
            "Backflip + 360° + Safety",
            "Clean",
        ),
        (
            Trick {
                spins: -5,
                flips: 2,
                grab: Some(Grab::TruckDriver),
            },
            Landed::Sketchy,
            "Double Frontflip + 900° + Truck Driver",
            "Sketchy",
        ),
        (
            Trick {
                spins: -1,
                flips: 0,
                grab: None,
            },
            Landed::Clean,
            "180°",
            "Clean",
        ),
    ] {
        game.segment.trick_note = Some((trick, landed, 1.));
        for [w, h] in [
            [960., 540.],
            [1024., 768.],
            [1280., 720.],
            [2560., 1440.],
            [3440., 1440.],
        ] {
            let size = vec2(w, h);
            for device in [Gamepad, KeyboardMouse] {
                let labels = painted_by(&ctx, &mut game, size, vec![], |ctx, theme, g, scale| {
                    draw_skiing(ctx, theme, g, device, scale)
                })
                .0;
                let rect = |label: &str| {
                    labels
                        .iter()
                        .find(|(t, _)| t == label)
                        .unwrap_or_else(|| panic!("Missing {label} in {labels:?}"))
                        .1
                };
                let name = rect(title);
                let rating = rect(grade);
                let whole = name.union(rating);
                assert!(
                    whole.top() > 0.78 * h && whole.bottom() < h,
                    "{whole:?}, {size:?}"
                );
                assert!((whole.center().x - w / 2.).abs() < w * 0.1);
                assert!(!name.intersects(rating));
                for (other, bounds) in &labels {
                    if other != title && other != grade {
                        assert!(
                            !whole.expand(6.).intersects(*bounds),
                            "{other} at {bounds:?} under {whole:?} in {size:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn the_trick_outranks_its_verdict_on_a_single_dark_surface() {
    use firn_sim::skier::Trick;
    let mut game = skier();
    game.hints.feature = 1.;
    let trick = Trick {
        flips: -1,
        spins: 3,
        grab: None,
    };
    let theme = UiTheme::load_embedded();
    let ctx = egui::Context::default();
    for (landed, label, ink) in [
        (Landed::Clean, "Clean", theme.accent()),
        (Landed::Sketchy, "Sketchy", theme.accent_warm()),
        (Landed::Bail, "Bail", theme.accent_alert()),
    ] {
        game.segment.trick_note = Some((trick, landed, 1.));
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280., 720.))),
            ..Default::default()
        };
        let mut output = ctx.run_pass(input, |ctx| {
            draw_skiing(ctx, &theme, &game, Gamepad, 1.);
        });
        output.textures_delta.clear();
        let find = |label: &str| {
            output
                .shapes
                .iter()
                .find_map(|item| match &item.shape {
                    Shape::Text(t) if t.galley.text() == label => {
                        let area = Rect::from_min_size(t.pos, t.galley.size());
                        Some((area, t.galley.job.sections[0].format.color))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("Missing {label}"))
        };
        let (name, name_ink) = find("Backflip + 540°");
        let (grade, grade_ink) = find(label);
        assert!(name.height() > grade.height() * 1.25);
        assert_eq!((name_ink, grade_ink), (theme.text_primary(), ink));
        let behind: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|item| match &item.shape {
                Shape::Rect(r) if r.rect.contains(grade.center()) => Some(r),
                _ => None,
            })
            .collect();
        assert_eq!(behind.len(), 1, "{label} has its own box");
        assert_eq!(behind[0].fill, theme.bar_bg());
        assert!(behind[0].rect.contains_rect(name.union(grade)));
    }
}

#[test]
fn grades_follow_the_hud_even_with_button_help_off() {
    use firn_sim::skier::Trick;
    let mut game = skier();
    game.settings.ui.button_hints = false;
    game.hints.feature = 1.;
    let ctx = egui::Context::default();
    let clean = |game: &mut GameSession| {
        painted(&ctx, game, vec2(1280., 720.), vec![])
            .0
            .iter()
            .any(|(s, _)| s == "Clean")
    };
    assert!(!clean(&mut game));
    game.segment.trick_note = Some((
        Trick {
            spins: 2,
            ..Default::default()
        },
        Landed::Clean,
        1.,
    ));
    assert!(clean(&mut game));
    game.settings.ui.hud = HudMode::Off;
    assert!(!clean(&mut game));
    game.settings.ui.hud = HudMode::Minimal;
    game.last_snapshot.mode = SkierMode::Airborne;
    assert!(!clean(&mut game));
}

#[test]
fn first_carve_shows_one_amount_then_distinguishes_gain_from_total() {
    let mut game = skier();
    let ctx = egui::Context::default();
    for size in [vec2(800., 450.), vec2(1280., 720.), vec2(1920., 1080.)] {
        let mut draw = |links: u32, pending, name: &str, gain| {
            game.segment.score.pending = pending;
            game.segment.score.links = links;
            game.segment.score.multiplier = links.max(1);
            game.segment.score.last = Some((name.into(), gain));
            painted_by(&ctx, &mut game, size, vec![], |ctx, theme, g, scale| {
                draw_skiing(ctx, theme, g, Gamepad, scale)
            })
            .0
            .into_iter()
            .filter(|(label, _)| {
                label.contains("Carve")
                    || label.contains("carve")
                    || label.contains("Banked")
                    || label.contains("100")
                    || label.contains("250")
                    || label.starts_with('×')
            })
            .map(|(label, rect)| {
                assert!(Rect::from_min_size(Pos2::ZERO, size).contains_rect(rect));
                label
            })
            .collect::<Vec<_>>()
        };
        assert_eq!(draw(1, 100, "Carve", 100), ["Carve", "100"]);
        assert_eq!(draw(2, 250, "Carve", 150), ["Carve  +150", "250", "×2"]);
        assert_eq!(
            draw(2, 250, "Skidded switch carve", 150),
            ["Skidded switch carve  +150", "250", "×2"]
        );
        assert_eq!(draw(0, 0, "Banked", 250), ["Banked  +250"]);
    }
}
