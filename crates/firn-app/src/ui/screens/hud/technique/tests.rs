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
    for layout in [
        SkiControls::Classic,
        SkiControls::TwoFeet,
        SkiControls::TriggerTurns,
    ] {
        game.settings.ski_controls = layout;
        for cue in [Cue::Pop, Cue::Air, Cue::Grab] {
            game.hints.cue = Some(cue);
            let pad = labels(&mut game, Gamepad, vec![]);
            let count = |word| pad.iter().filter(|s| s.as_str() == word).count();
            assert_eq!(count("R"), 1, "{layout:?} {pad:?}");
            let left = match cue {
                Cue::Pop => usize::from(layout != SkiControls::Classic),
                Cue::Air => 2,
                _ => 0,
            };
            assert_eq!(count("L"), left, "{layout:?} {pad:?}");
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
            assert!(!keyboard.iter().any(|s| s == "L" || s == "R"));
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
