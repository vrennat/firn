//! A modal camera over Pause or Replay. Leaving the underlying screen alone
//! preserves its exact view, clip, snow, director, menu focus and play state.
use super::*;
use crate::camera::photo::{FOV, Lens};

mod focus;
mod lenses;
pub(crate) use focus::{APERTURES, FAR, Plane};
pub(crate) use lenses::LensChoice;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Command {
    Open,
    Orbit,
    Fine,
    Grid,
    Hide,
    Reset,
    Save,
    FocusTools,
    Spot([f32; 2]),
    Auto,
    Distance(f64),
    Aperture(usize),
    FitLens(LensChoice),
    Peaking,
    Fov(f64),
    Roll(f64),
}

pub(crate) struct Photo {
    pub camera: Lens,
    pub lens: LensChoice,
    pub focus: focus::Controls,
    pub grid: bool,
    pub fine: bool,
    pub hidden: bool,
    pub shutter: bool,
    // A stick or trigger already held while entering is still a menu or
    // transport gesture. Release axes independently, as on the map.
    held: [bool; 3],
    // Signed seconds on the focus or zoom control. Reversing starts a fine adjustment.
    lens_hold: f64,
}

impl GameSession {
    /// Photo mode is in front of everything else and answers only these two.
    pub(super) fn photo_command(&mut self, cmd: &UiCommand) {
        match cmd {
            UiCommand::Back => {
                self.photo = None;
                if self.screen == Screen::Pause {
                    self.end_ridge_capture();
                }
                if self.screen == Screen::Replay {
                    self.replay.playback.wake();
                }
                self.camera_cut_needed = true;
                self.play_ui(UiSound::Back);
            }
            UiCommand::Photo(action) => self.frame_photo(*action),
            _ => {}
        }
    }

    pub(super) fn frame_photo(&mut self, command: Command) {
        use Command::*;
        if command == Open {
            if self.photo.is_some()
                || !matches!(self.screen, Screen::Pause | Screen::Replay)
                || self.confirm.is_some()
                || self.note_open
            {
                return;
            }
            self.begin_ridge_capture();
            let pan = self
                .replay
                .player
                .as_ref()
                .and_then(ReplayPlayer::orbit_pan);
            let (view, subject) = self.shot_subject();
            self.photo = Some(Photo {
                camera: Lens::new(view, subject, pan),
                focus: Default::default(),
                lens: LensChoice::Original,
                grid: false,
                fine: false,
                hidden: false,
                shutter: false,
                held: [false; 3],
                lens_hold: 0.,
            });
            self.camera_cut_needed = true;
            self.play_ui(UiSound::Select);
            return;
        }
        let Some(photo) = &mut self.photo else { return };
        if matches!(
            command,
            Reset | FocusTools | Auto | Spot(_) | Distance(_) | Fov(_)
        ) {
            photo.lens_hold = 0.;
        }
        match command {
            Orbit => photo.camera.toggle_orbit(&*self.ride.hill),
            Fine => photo.fine = !photo.fine,
            Grid => photo.grid = !photo.grid,
            Hide => photo.hidden = !photo.hidden,
            Reset => {
                photo.camera.reset();
                photo.lens = LensChoice::Original;
                photo.focus = Default::default();
            }
            Save => photo.shutter = true,
            FocusTools => photo.focus.tools = !photo.focus.tools,
            Spot(uv) => photo.focus.spot(uv),
            Auto => photo.focus.set(Plane::Auto),
            Distance(m) => photo.focus.set(Plane::manual(m)),
            FitLens(choice) => photo.fit_lens(choice),
            Aperture(index) => photo.focus.stop = index.min(APERTURES.len() - 1),
            Peaking => photo.focus.peaking = !photo.focus.peaking,
            Fov(fov) => photo.camera.view.fov = fov.clamp(FOV[0], FOV[1]),
            Roll(roll) => photo.camera.view.roll = roll,
            Open => unreachable!(),
        }
    }

    pub(super) fn step_photo(&mut self, dt: f64, input: InputFrame, look: DVec2, a: MenuActions) {
        use Command::*;
        if a.back || (a.photo.open && self.screen == Screen::Replay) {
            self.apply_command(UiCommand::Back);
            return;
        }
        let p = a.photo;
        if p.focus_tools {
            self.frame_photo(FocusTools);
        }
        if p.spot {
            self.frame_photo(Spot([0.5; 2]));
        }
        let focusing = self.photo.as_ref().unwrap().focus.tools;
        for (pressed, cmd) in [
            (a.free_orbit, if focusing { Auto } else { Orbit }),
            (p.fine, Fine),
            (p.grid, if focusing { Peaking } else { Grid }),
            (p.hide, Hide),
            (p.save, Save),
        ] {
            if pressed {
                self.frame_photo(cmd);
            }
        }
        if p.reset {
            self.frame_photo(Reset);
            return;
        }
        let photo = self.photo.as_mut().unwrap();
        if p.next_lens && !focusing {
            photo.fit_lens(photo.lens.next());
        }
        let step = dt * if photo.fine { 0.14 } else { 1. };
        let [mut walk, mut aim, mut lift] = axes(input, look);
        for (value, held) in [&mut walk, &mut aim, &mut lift]
            .into_iter()
            .zip(&mut photo.held)
        {
            if *held {
                *held = value.length() > 0.1;
                *value = DVec2::ZERO;
            }
        }
        let motion = DVec3::new(walk.x, lift.x - lift.y, walk.y);
        photo.camera.travel(step, motion, aim, &*self.ride.hill);
        let direction = f64::from(p.lens);
        let held = (photo.lens_hold * direction).max(0.);
        photo.lens_hold = direction * (held + dt).min(0.64);
        // Start slowly for taps, then reach full speed over a half-second hold.
        let ramp = ((held + dt * 0.5 - 0.16) / 0.48).clamp(0., 1.);
        let turn = direction * step * (0.04 + 0.96 * ramp);
        if focusing {
            if p.lens != 0 {
                // Equal time per doubling, including when starting from a spot.
                let metres = photo.distance() * (turn * 2.).exp();
                photo.focus.set(Plane::manual(metres));
            }
            let change = isize::from(a.tab_next) - isize::from(a.tab_prev);
            photo.focus.stop = photo
                .focus
                .stop
                .saturating_add_signed(change)
                .min(APERTURES.len() - 1);
            return;
        }
        let view = &mut photo.camera.view;
        if p.lens != 0 {
            view.fov = (view.fov + turn * 40.).clamp(FOV[0], FOV[1]);
        }
        if p.roll != 0 {
            view.roll = firn_sim::math::wrap_angle(view.roll + step * 1.3 * f64::from(p.roll));
        }
    }
}

fn axes(mut input: InputFrame, look: DVec2) -> [DVec2; 3] {
    // Enter / south is also a pole push. Pressing the shutter must not lift
    // the camera away from the chosen plane. Keep the actual trigger axis.
    input.buttons.0 &= !Buttons::POLE_PUSH.0;
    [
        DVec2::new(input.steer(), input.stance()),
        look,
        DVec2::new(input.go(), input.slow()),
    ]
}

impl Photo {
    pub(super) fn release_first(&mut self, input: InputFrame, look: DVec2) {
        self.held = axes(input, look).map(|v| v.length() > 0.1);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
