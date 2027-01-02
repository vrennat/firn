//! The mouse pointer: hidden and held while skiing, free over the menus.

use winit::{
    event::WindowEvent,
    window::{CursorGrabMode, Window},
};

use crate::game::{GameSession, Screen};

pub(super) trait CursorWindow {
    fn grab(&self, mode: CursorGrabMode) -> bool;
    fn visible(&self, visible: bool);
}

impl CursorWindow for Window {
    fn grab(&self, mode: CursorGrabMode) -> bool {
        (mode == CursorGrabMode::None || self.has_focus()) && self.set_cursor_grab(mode).is_ok()
    }

    fn visible(&self, visible: bool) {
        self.set_cursor_visible(visible);
    }
}

/// The OS can stop reporting cursor positions while grabbed. Use one motion
/// source per drag so the same movement never turns the camera twice.
#[derive(Default)]
pub(super) struct SkiCursor {
    hidden: bool,
    pub(super) inside: bool,
    pub(super) occluded: bool,
    pub(super) suspended: bool,
    grab: Option<CursorGrabMode>,
    pub(super) dragging: bool,
    last: Option<(f64, f64)>,
}

impl SkiCursor {
    pub(super) fn wanted(&self, session: &GameSession, focused: bool, tuning: bool) -> bool {
        focused
            && !self.occluded
            && !self.suspended
            && !tuning
            && !session.quit_requested
            && session.screen == Screen::Skiing
            && session.camera.mode != crate::camera::Mode::Scout
            && !session.holds_skiers()
            && session.confirm.is_none()
            && session.last_snapshot.mode != firn_sim::snapshot::SkierMode::Crashed
            && !session
                .expedition
                .as_ref()
                .is_some_and(|e| e.outcome.is_some())
            && !(session.settings.ui.button_hints
                && matches!(session.hints.cue, Some(crate::game::hints::Cue::Lift(_))))
    }

    pub(super) fn sync(&mut self, window: &impl CursorWindow, hide: bool) {
        if self.hidden != hide {
            self.drag(false);
            self.hidden = hide;
            window.visible(!hide);
        }
        // Browser pointer lock requires a user gesture. Only hide over the canvas.
        if hide && self.inside && !cfg!(target_arch = "wasm32") {
            use CursorGrabMode::{Confined, Locked};
            // Do not keep requesting an unsupported grab every frame.
            self.grab.get_or_insert_with(|| {
                [Locked, Confined]
                    .into_iter()
                    .find(|&mode| window.grab(mode))
                    .unwrap_or(CursorGrabMode::None)
            });
        } else if let Some(mode) = self.grab
            && (mode == CursorGrabMode::None || window.grab(CursorGrabMode::None))
        {
            self.grab = None;
        }
    }

    pub(super) fn apply_icon(&self, ctx: &egui::Context) {
        // egui-winit can restore its own cursor on re-entry or after a hover.
        if self.hidden {
            ctx.set_cursor_icon(egui::CursorIcon::None);
        }
    }

    pub(super) fn release(&mut self, window: &impl CursorWindow) {
        self.drag(false);
        self.sync(window, false);
    }

    pub(super) fn on_window_event(&mut self, window: &impl CursorWindow, event: &WindowEvent) {
        // A hidden or minimised window may not get another redraw.
        match event {
            WindowEvent::Focused(false) => self.release(window),
            WindowEvent::Resized(size) if size.width == 0 || size.height == 0 => {
                self.release(window);
            }
            WindowEvent::Occluded(occluded) => {
                self.occluded = *occluded;
                if *occluded {
                    self.release(window);
                }
            }
            WindowEvent::CursorEntered { .. } => self.inside = true,
            WindowEvent::CursorLeft { .. } => {
                self.inside = false;
                self.last = None;
            }
            _ => {}
        }
    }

    pub(super) fn drag(&mut self, pressed: bool) {
        self.dragging = pressed;
        self.last = None;
    }

    pub(super) fn relative(&self) -> bool {
        // Windows also pins a confined cursor to the centre while hidden.
        self.hidden
            && (self.grab == Some(CursorGrabMode::Locked)
                || cfg!(windows) && self.grab == Some(CursorGrabMode::Confined))
    }

    pub(super) fn moved(&mut self, at: (f64, f64)) -> Option<(f64, f64)> {
        if !self.dragging || self.relative() {
            return None;
        }
        let (x, y) = self.last.replace(at)?;
        Some((at.0 - x, at.1 - y))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::{controls::InputDevice, settings::UserSettings};
    use std::cell::RefCell;

    #[derive(Default)]
    struct CursorProbe {
        supports: Option<CursorGrabMode>,
        grabs: RefCell<Vec<CursorGrabMode>>,
        visible: RefCell<Vec<bool>>,
    }

    impl CursorWindow for CursorProbe {
        fn grab(&self, mode: CursorGrabMode) -> bool {
            self.grabs.borrow_mut().push(mode);
            mode == CursorGrabMode::None || Some(mode) == self.supports
        }
        fn visible(&self, visible: bool) {
            self.visible.borrow_mut().push(visible);
        }
    }

    #[test]
    fn skiing_hides_the_system_pointer_until_pause() {
        use crate::{
            game::UiCommand,
            ui::{screens::draw_screen, theme::UiTheme},
        };
        use CursorGrabMode::{Locked, None as Free};
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        let ctx = egui::Context::default();
        let theme = UiTheme::load_embedded();
        let window = CursorProbe {
            supports: Some(Locked),
            ..Default::default()
        };
        let mut pointer = SkiCursor {
            inside: true,
            ..Default::default()
        };
        let mut cursor = |game: &mut GameSession, device| {
            pointer.sync(&window, pointer.wanted(game, true, false));
            let mut frame = ctx.run_pass(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1280., 720.),
                    )),
                    events: vec![egui::Event::PointerMoved(egui::pos2(640., 360.))],
                    ..Default::default()
                },
                |ctx| {
                    draw_screen(ctx, &theme, game, device, 1.);
                    pointer.apply_icon(ctx);
                },
            );
            frame.textures_delta.clear();
            frame.platform_output.cursor_icon
        };
        game.apply_command(UiCommand::DropTestHill);
        assert_eq!(game.screen, Screen::Skiing);
        for device in [InputDevice::Gamepad, InputDevice::KeyboardMouse] {
            assert_eq!(cursor(&mut game, device), egui::CursorIcon::None);
        }
        game.apply_command(UiCommand::Pause);
        assert_ne!(
            cursor(&mut game, InputDevice::KeyboardMouse),
            egui::CursorIcon::None
        );
        assert_eq!(*window.grabs.borrow(), [Locked, Free]);
        assert_eq!(*window.visible.borrow(), [false, true]);
    }

    #[test]
    fn cursor_follows_active_skiing_and_clickable_overlays() {
        use crate::game::{Confirm, UiCommand, hints::Cue, photo};
        use firn_sim::snapshot::SkierMode;
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        let cursor = SkiCursor::default();
        let skiing = |game: &GameSession| cursor.wanted(game, true, false);
        assert!(!skiing(&game));
        game.apply_command(UiCommand::DropTestHill);
        assert!(skiing(&game));
        assert!(!cursor.wanted(&game, false, false));
        assert!(!cursor.wanted(&game, true, true));
        game.status_banner = Some(("Helmet".into(), 1.));
        game.last_snapshot.mode = SkierMode::Airborne;
        game.hints.cue = Some(Cue::Air);
        assert!(skiing(&game));
        game.last_snapshot.mode = SkierMode::Crashed;
        assert!(!skiing(&game));
        game.last_snapshot.mode = SkierMode::Skiing;
        game.settings.ui.button_hints = true;
        game.hints.cue = Some(Cue::Lift(0));
        assert!(!skiing(&game));
        game.settings.ui.button_hints = false;
        assert!(skiing(&game));
        game.note_open = true;
        assert!(!skiing(&game));
        game.note_open = false;
        game.confirm = Some(Confirm::Leave);
        assert!(!skiing(&game));
        game.confirm = None;
        game.apply_command(UiCommand::EnterMountainMap);
        assert!(!skiing(&game));
        game.apply_command(UiCommand::Back);
        assert!(skiing(&game));
        game.controller_lost();
        assert!(!skiing(&game));
        game.apply_command(UiCommand::Photo(photo::Command::Open));
        assert!(game.photo.is_some() && !skiing(&game));
        game.apply_command(UiCommand::Back);
        game.apply_command(UiCommand::Resume);
        assert!(skiing(&game));
        game.camera.mode = crate::camera::Mode::Scout;
        assert!(!skiing(&game));
    }

    #[test]
    fn window_interruptions_release_the_mouse_without_a_redraw() {
        use CursorGrabMode::{Locked, None as Free};
        use winit::dpi::PhysicalSize;
        for event in [
            WindowEvent::Focused(false),
            WindowEvent::Occluded(true),
            WindowEvent::Resized(PhysicalSize::new(0, 720)),
            WindowEvent::Resized(PhysicalSize::new(1280, 0)),
        ] {
            let window = CursorProbe {
                supports: Some(Locked),
                ..Default::default()
            };
            let mut cursor = SkiCursor {
                inside: true,
                ..Default::default()
            };
            cursor.sync(&window, true);
            cursor.drag(true);
            cursor.on_window_event(&window, &WindowEvent::Resized(PhysicalSize::new(960, 540)));
            assert!(cursor.relative() && cursor.dragging);
            cursor.on_window_event(&window, &event);
            assert!(!cursor.hidden && !cursor.dragging);
            assert_eq!(*window.grabs.borrow(), [Locked, Free]);
            assert_eq!(*window.visible.borrow(), [false, true]);
        }
    }

    #[test]
    fn mouse_look_uses_one_source_and_releases_without_a_stale_drag() {
        use CursorGrabMode::{Confined, Locked, None as Free};
        for supports in [Some(Locked), Some(Confined), None] {
            let window = CursorProbe {
                supports,
                ..Default::default()
            };
            let mut cursor = SkiCursor::default();
            cursor.sync(&window, true);
            assert!(window.grabs.borrow().is_empty(), "outside the game");
            cursor.inside = true;
            cursor.sync(&window, true);
            cursor.sync(&window, true);
            assert_eq!(cursor.moved((1., 2.)), None);
            cursor.drag(true);
            assert_eq!(cursor.moved((1., 2.)), None);
            let raw = supports == Some(Locked) || cfg!(windows) && supports == Some(Confined);
            assert_eq!(cursor.relative(), raw);
            assert_eq!(cursor.moved((4., 1.)), (!raw).then_some((3., -1.)));
            cursor.sync(&window, false);
            cursor.sync(&window, false);
            assert!(!cursor.dragging && !cursor.relative());
            assert_eq!(
                *window.grabs.borrow(),
                match supports {
                    Some(Locked) => vec![Locked, Free],
                    Some(Confined) => vec![Locked, Confined, Free],
                    _ => vec![Locked, Confined],
                }
            );
            cursor.drag(true);
            assert_eq!(cursor.moved((450., 200.)), None);
            assert_eq!(cursor.moved((455., 201.)), Some((5., 1.)));
        }
    }
}
