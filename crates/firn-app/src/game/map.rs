//! In-run navigation. Work in metres east and south of the sheet's upper left.
//! The Test Hill starts west of zero. Convert at the simulation boundary only.

use super::*;
use places::{Place, places};

#[derive(Default)]
pub(crate) struct MountainMap {
    origin: DVec2,
    pub size: DVec2,
    pub cursor: DVec2,
    pub centre: DVec2,
    pub zoom: f64,
    /// Horizontal orbit about the mountain, zero when north is up.
    pub turn: f64,
    pub selected: usize,
    // A turn or tuck held while opening the map is not a navigation command.
    ignore_turn: bool,
    ignore_orbit: bool,
    ignore_zoom: bool,
    /// A visual bearing for this run only. Never a spawn or a saved pin.
    pub waypoint: Option<DVec2>,
    pub ascent: Option<lifts::Ascent>,
}

impl MountainMap {
    pub(super) fn release_first(&mut self, input: InputFrame, look: DVec2) {
        self.ignore_orbit = look.x.abs() > 0.12;
        self.ignore_turn = input.steer().abs().max(input.stance().abs()) > 0.12;
        self.ignore_zoom = input.go().max(input.slow()) > 0.12;
    }

    pub fn on_sheet(&self, x: f64, z: f64) -> DVec2 {
        DVec2::new(x, z) - self.origin
    }

    pub fn terrain(&self, point: DVec2) -> DVec2 {
        point + self.origin
    }

    pub fn point(&mut self, at: DVec2) {
        self.cursor = at.clamp(DVec2::ZERO, self.size);
        self.centre = self.cursor;
    }

    pub fn magnify(&mut self, steps: f64) {
        if steps != 0. {
            self.zoom = (self.zoom * steps.exp2()).clamp(1., 24.);
            self.centre = self.cursor;
        }
    }

    pub fn on_mark(&self) -> bool {
        self.waypoint.is_some_and(|p| p.distance(self.cursor) <= 2.)
    }

    /// Keep the preview on the planned run while the cabin heads to a
    /// connecting station. The simulation still unloads at the first stop.
    pub fn preview_run(&self) -> usize {
        self.ascent
            .map_or(self.selected, |ride| ride.lift.destination())
    }
}

impl GameSession {
    pub(crate) fn mapped_place(&self) -> &'static Place {
        let id = self.ride.place();
        // Pre-Alderhorn recordings rode seeded variants of Mount Firn.
        if id.starts_with("expedition-") {
            return &places()[0];
        }
        places()
            .iter()
            .find(|p| p.id == id)
            .expect("all skiable places have a map")
    }

    pub(super) fn open_map(&mut self) {
        let bounds = self.ride.hill.bounds();
        let place = self.mapped_place();
        let map = &mut self.map;
        map.origin = DVec2::new(bounds.min_x, bounds.min_z);
        map.size = place.size;
        let p = self.last_snapshot.com;
        let here = map.on_sheet(p.x, p.z);
        map.point(map.waypoint.unwrap_or(here));
        map.zoom = 1.;
        map.turn = 0.;
        map.release_first(InputFrame::default(), DVec2::ZERO);
        map.selected = if place.id == TEST_HILL {
            place
                .lines
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    (a.1[0].x - here.x)
                        .abs()
                        .total_cmp(&(b.1[0].x - here.x).abs())
                })
                .map_or(0, |(i, _)| i)
        } else {
            self.expedition
                .as_ref()
                .and_then(|e| place.lines.iter().position(|line| line.0 == e.line_name()))
                .unwrap_or(self.settings.drop_index)
                .min(place.lines.len().saturating_sub(1))
        };
    }

    pub(super) fn select_map_run(&mut self, index: usize) {
        if self.screen == Screen::MountainMap
            && let Some(start) = self
                .mapped_place()
                .lines
                .get(index)
                .and_then(|line| line.1.first())
        {
            self.map.selected = index;
            self.map.point(*start);
            self.map.zoom = 1.;
            self.play_ui(UiSound::Move);
        }
    }

    /// Only a named mountain drop can be a destination. A practice lane,
    /// a waypoint or a cursor on open ground never supplies a spawn.
    pub(crate) fn can_start_map_run(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if self.ride.is_recording() {
            return false;
        }
        self.screen == Screen::MountainMap
            && self.confirm.is_none()
            && self.map.ascent.is_none()
            && self.expedition.is_none()
            && !self.ride.is_playing_back()
            && self.mapped_place().lines.get(self.map.selected).is_some()
            && self
                .ride
                .hill
                .world()
                .is_some_and(|world| self.departure(world, self.map.selected).is_ok())
    }

    pub(super) fn start_map_run(&mut self) {
        let index = self.map.selected;
        if self.can_start_map_run()
            && let Some((name, _)) = self.mapped_place().lines.get(index)
            && self.start_at_drop(index)
        {
            self.show_banner(name.clone(), 2.);
        }
    }

    /// From the whole mountain go straight to the skier. From close up fit
    /// the whole mountain again. Either way, put the cursor on the skier.
    pub(super) fn centre_map(&mut self) {
        if self.screen != Screen::MountainMap {
            return;
        }
        let p = self.last_snapshot.com;
        self.map.point(self.map.on_sheet(p.x, p.z));
        self.map.zoom = if self.map.zoom <= 1. { 5. } else { 1. };
        self.map.turn = 0.;
        self.play_ui(UiSound::Move);
    }

    pub(super) fn mark_map(&mut self) {
        if self.screen != Screen::MountainMap {
            return;
        }
        self.map.waypoint = (!self.map.on_mark()).then_some(self.map.cursor);
        self.play_ui(UiSound::Select);
    }

    pub(super) fn step_map(
        &mut self,
        dt: f64,
        input: InputFrame,
        look: DVec2,
        a: MenuActions,
        confirm: bool,
    ) {
        if self.map.ascent.is_some() {
            self.ride_up(dt, a, confirm);
        } else if a.back || a.mountain_map {
            self.apply_command(UiCommand::Back);
        } else if a.map_start && self.can_start_map_run() {
            self.start_map_run();
        } else if a.pause {
            self.apply_command(UiCommand::Back);
        } else if a.lift {
            self.board();
        } else if a.camera_cycle && self.expedition.is_none() {
            self.apply_command(UiCommand::Ask(Confirm::ClearTracks));
        } else if a.action_x {
            self.enter_replay();
        } else if a.action_y {
            self.apply_command(UiCommand::CycleOverlay);
        } else if a.tab_prev {
            self.centre_map();
        } else if a.map_run != 0 {
            let n = self.mapped_place().lines.len() as isize;
            if n != 0 {
                let i = (self.map.selected as isize + isize::from(a.map_run)).rem_euclid(n);
                self.select_map_run(i as usize);
            }
        } else if confirm {
            self.mark_map();
        } else {
            let map = &mut self.map;
            let motion = DVec2::new(input.steer(), -input.stance()).clamp_length_max(1.);
            map.ignore_orbit &= look.x.abs() > 0.12;
            if !map.ignore_orbit {
                map.turn = firn_sim::math::wrap_angle(map.turn + look.x * dt * 1.35);
            }
            map.ignore_turn &= motion.abs().max_element() > 0.12;
            let motion = DVec2::from_angle(map.turn).rotate(motion);
            map.ignore_zoom &= input.go().max(input.slow()) > 0.12;
            if !map.ignore_turn && motion != DVec2::ZERO {
                map.point(map.cursor + motion * (dt * 0.56 * map.size.max_element() / map.zoom));
            }
            if !map.ignore_zoom {
                map.magnify((input.go() - input.slow()) * dt * 2.1);
            }
        }
    }
}
