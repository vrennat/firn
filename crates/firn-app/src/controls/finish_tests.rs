//! A controller on the finish screen of a song.
use super::{tests::test_controls, *};
use crate::{
    game::{GameSession, Screen, UiCommand, photo},
    rhythm::{Rhythm, load_next, song_at_its_end},
};

const DT: f64 = 1. / 60.;

fn pad(press: fn(&mut PadSnapshot)) -> PadSnapshot {
    let mut pad = PadSnapshot::default();
    press(&mut pad);
    pad
}

fn a() -> PadSnapshot {
    pad(|p| p.south = true)
}

fn b() -> PadSnapshot {
    pad(|p| p.east = true)
}

struct Player {
    controls: Controls,
    game: GameSession,
    rhythm: Rhythm,
}

impl Player {
    /// The song ends on the first frame.
    fn new() -> Self {
        Self::with_playlist(&[])
    }

    fn with_playlist(songs: &[&str]) -> Self {
        let (game, rhythm) = song_at_its_end(songs);
        Self {
            controls: test_controls(HashSet::new()),
            game,
            rhythm,
        }
    }

    /// Holds these buttons for some frames, in the order of a frame of the game.
    fn hold(&mut self, pad: PadSnapshot, frames: usize) {
        for _ in 0..frames {
            let g = &mut self.game;
            let pad = self.controls.select_pad(&[(0, pad)]);
            let options = InputOptions {
                riding: g.wants_active_haptics(),
                framing: g.photo.is_some(),
                ..Default::default()
            };
            let (input, look, mut actions) = self.controls.frame_with_pad(pad, DT, options);
            if g.afterglow_open {
                self.rhythm.picker_input(g, std::mem::take(&mut actions));
            }
            if !self.rhythm.drive(g, input, actions.pause, DT) {
                g.step_frame(DT, input, look, actions);
            }
            let was_over = g.results.is_some();
            self.rhythm.frame(g, true, true);
            if g.results.is_some() && !was_over {
                self.controls.disarm_after_modal();
            }
        }
    }

    fn press(&mut self, pad: PadSnapshot) {
        self.hold(PadSnapshot::default(), 2);
        self.hold(pad, 2);
        self.hold(PadSnapshot::default(), 2);
    }

    fn finished(&self) -> bool {
        let g = &self.game;
        g.screen == Screen::Pause && g.results.is_some() && g.on_ridge() && !g.afterglow_open
    }

    fn choose(&mut self, command: &UiCommand) {
        let items = self.game.pause_items();
        let row = items.iter().position(|i| i.command == *command).unwrap();
        while self.game.menus.pause_focus != row {
            self.press(pad(|p| p.dpad_down = true));
        }
        self.press(a());
    }
}

#[test]
fn a_button_held_since_the_ride_chooses_nothing_until_it_is_pressed_again() {
    for button in [a(), b()] {
        let mut p = Player::new();
        p.hold(button, 90);
        assert!(p.finished() && p.game.encore.is_none());
        p.press(button);
        if button.south {
            assert!(p.game.afterglow_open && p.game.results.is_some());
        } else {
            assert!(p.game.screen == Screen::Title && p.game.results.is_none());
        }

        // Nor does a press while the screen has just opened, or keeping it down.
        let mut p = Player::new();
        p.hold(PadSnapshot::default(), 6);
        p.hold(button, 60);
        assert!(p.finished() && p.game.encore.is_none());
    }
}

#[test]
fn replay_and_photo_mode_come_back_to_the_results() {
    let mut p = Player::new();
    p.hold(PadSnapshot::default(), 40);
    assert!(p.finished());
    for _ in 0..2 {
        p.choose(&UiCommand::EnterReplay);
        assert_eq!(p.game.screen, Screen::Replay);
        p.hold(PadSnapshot::default(), 30);
        p.press(b());
        assert!(p.finished());

        p.choose(&UiCommand::Photo(photo::Command::Open));
        assert!(p.game.photo.is_some());
        p.hold(PadSnapshot::default(), 30);
        p.press(b());
        assert!(p.game.photo.is_none() && p.finished());
    }
    p.press(b());
    assert_eq!(p.game.screen, Screen::Title);
}

#[test]
fn a_playlist_goes_on_by_itself_and_a_song_that_is_gone_does_not_stop_it_for_good() {
    let mut p = Player::with_playlist(&["/gone/one.wav", "/gone/two.wav"]);
    p.hold(PadSnapshot::default(), 60);
    let next = |p: &Player| p.game.results.as_ref().unwrap().next.clone().unwrap();
    assert!(p.finished() && p.rhythm.listed() == 2);
    assert_eq!(next(&p), "one");
    let row = &p.game.pause_items()[0];
    assert_eq!((row.label, &*row.detail), ("Next song", "In 5 s   ·   one"));
    p.hold(PadSnapshot::default(), 285);
    assert_eq!(p.rhythm.listed(), 1);
    while p.rhythm.starting() {
        std::thread::sleep(std::time::Duration::from_millis(1));
        p.hold(PadSnapshot::default(), 1);
    }
    // The results stay, and now the player decides.
    assert_eq!(next(&p), "two");
    p.hold(PadSnapshot::default(), 400);
    assert!(p.finished() && p.rhythm.listed() == 1);
}

#[test]
fn any_press_stops_the_countdown_and_does_nothing_else() {
    for button in [
        a(),
        b(),
        pad(|p| p.start = true),
        pad(|p| p.west = true),
        pad(|p| p.north = true),
        pad(|p| p.lb = true),
        pad(|p| p.dpad_down = true),
        pad(|p| p.ly = -1.),
    ] {
        let mut p = Player::with_playlist(&["/gone/one.wav"]);
        p.hold(PadSnapshot::default(), 60);
        p.hold(button, 5);
        p.hold(PadSnapshot::default(), 400);
        assert!(p.finished() && p.game.photo.is_none(), "{button:?}");
        assert_eq!(p.rhythm.listed(), 1, "{button:?}");
        assert_eq!(p.game.menus.pause_focus, 0, "{button:?}");
    }
    // A button or stick held since the ride is no press.
    for held in [a(), pad(|p| p.ly = 1.)] {
        let mut p = Player::with_playlist(&["/gone/one.wav"]);
        p.hold(held, 345);
        assert_eq!(p.rhythm.listed(), 0, "{held:?}");
    }
}

#[test]
fn the_countdown_waits_for_a_player_who_is_looking_elsewhere() {
    let mut p = Player::with_playlist(&["/gone/one.wav"]);
    p.hold(PadSnapshot::default(), 200);
    p.rhythm.frame(&mut p.game, false, true);
    p.hold(PadSnapshot::default(), 200);
    assert!(p.finished() && p.rhythm.listed() == 1);
}

#[test]
fn a_song_that_has_loaded_waits_until_settings_are_closed() {
    let mut p = Player::new();
    p.hold(PadSnapshot::default(), 40);
    p.choose(&UiCommand::OpenSettings);
    assert!(matches!(p.game.screen, Screen::Settings { .. }));
    load_next(&mut p.rhythm);
    p.hold(PadSnapshot::default(), 30);
    assert!(matches!(p.game.screen, Screen::Settings { .. }));
    assert!(p.rhythm.starting() && p.game.results.is_some());
    p.hold(b(), 2);
    assert_eq!(p.game.screen, Screen::Skiing);
    assert!(!p.rhythm.starting() && p.game.results.is_none());
}
