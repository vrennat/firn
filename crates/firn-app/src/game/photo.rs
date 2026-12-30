//! A modal camera over Pause or Replay. Leaving the underlying screen alone
//! preserves its exact view, clip, snow, director, menu focus and play state.
use super::*;
use crate::camera::photo::{FOV, Lens};

mod focus;
pub(crate) use focus::{APERTURES, FAR, Plane};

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
    Peaking,
    Fov(f64),
    Roll(f64),
}

pub(crate) struct Photo {
    pub camera: Lens,
    pub focus: focus::Controls,
    pub grid: bool,
    pub fine: bool,
    pub hidden: bool,
    pub shutter: bool,
    // A stick or trigger already held while entering is still a menu or
    // transport gesture. Release axes independently, as on the map.
    held: [bool; 3],
}

impl GameSession {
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
            #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
            self.begin_ridge_capture();
            let pan = self
                .replay_player
                .as_ref()
                .and_then(ReplayPlayer::orbit_pan);
            self.photo = Some(Photo {
                camera: Lens::new(self.last_view, &self.last_snapshot, pan),
                focus: Default::default(),
                grid: false,
                fine: false,
                hidden: false,
                shutter: false,
                held: [false; 3],
            });
            self.camera_cut_needed = true;
            self.play_ui(UiSound::Select);
            return;
        }
        let Some(photo) = &mut self.photo else { return };
        match command {
            Orbit => photo.camera.toggle_orbit(&*self.ride.hill),
            Fine => photo.fine = !photo.fine,
            Grid => photo.grid = !photo.grid,
            Hide => photo.hidden = !photo.hidden,
            Reset => {
                photo.camera.reset();
                photo.focus = Default::default();
            }
            Save => photo.shutter = true,
            FocusTools => photo.focus.tools = !photo.focus.tools,
            Spot(uv) => photo.focus.spot(uv),
            Auto => photo.focus.set(Plane::Auto),
            Distance(m) => photo.focus.set(Plane::manual(m)),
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
        if focusing {
            if p.lens != 0 {
                // Equal time per doubling, including when starting from a spot.
                let metres = photo.distance() * (step * 2. * f64::from(p.lens)).exp();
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
            view.fov = (view.fov + step * 40. * f64::from(p.lens)).clamp(FOV[0], FOV[1]);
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
