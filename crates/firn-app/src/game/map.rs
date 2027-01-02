//! In-run navigation. Work in metres east and south of the sheet's upper left.
//! The Test Hill starts west of zero. Convert at the simulation boundary only.

use super::*;
use places::{Place, places};

pub(super) mod nearby;
mod travel;
pub(crate) use travel::Travel;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Target {
    #[default]
    Run,
    Rider(u8),
    /// Don't rebind a departed seat or let Start fall through to a run.
    Lost,
    Closest,
}

impl Target {
    /// The relay can reorder visitors when a seat is vacated. Cycle in
    /// seat order, whether using the controller or clicking a cluster.
    pub fn next(self, seats: impl Iterator<Item = u8>) -> Option<u8> {
        seats.min_by_key(|&id| (matches!(self, Self::Rider(last) if id <= last), id))
    }
}

pub(crate) struct RiderMark {
    pub delta: DVec2,
    pub jacket: [u8; 3],
    pub online: bool,
}

#[derive(Default)]
pub(crate) struct MountainMap {
    pub from_title: bool,
    origin: DVec2,
    pub size: DVec2,
    pub cursor: DVec2,
    pub centre: DVec2,
    pub zoom: f64,
    /// Horizontal orbit about the mountain, zero when north is up.
    pub turn: f64,
    pub selected: usize,
    pub target: Target,
    // A turn or tuck held while opening the map is not a navigation command.
    ignore_turn: bool,
    ignore_orbit: bool,
    ignore_zoom: bool,
    /// A visual bearing for this run only. Never a spawn or a saved pin.
    pub waypoint: Option<DVec2>,
    pub skiers: Vec<RiderMark>,
    pub ascent: Option<lifts::Ascent>,
    pub unloading: bool,
}

impl MountainMap {
    pub(super) fn release_first(&mut self, input: InputFrame, look: DVec2) {
        self.ignore_orbit = look.x.abs() > 0.12;
        self.ignore_turn = input.steer().abs().max(input.stance().abs()) > 0.12;
        self.ignore_zoom = input.go().max(input.slow()) > 0.12;
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn check_rider(&mut self, riders: &[(u8, DVec3)]) {
        if let Target::Rider(seat) = self.target
            && !riders.iter().any(|&(id, _)| id == seat)
        {
            self.target = Target::Lost;
        }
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
    /// Network visitors occupy the first slots in the scene. Shared local
    /// traffic can follow after a gap of unused slots.
    pub(crate) fn mark_skiers(&mut self, shown: &[crate::character::draw::Shown], visitors: usize) {
        use crate::character::look::Part;
        let marks = &mut self.map.skiers;
        marks.clear();
        if !self.settings.ui.minimap || self.screen != Screen::Skiing {
            return;
        }
        for (i, skier) in shown.iter().enumerate() {
            let offset = skier.pose.origin - self.last_snapshot.com;
            let delta = DVec2::new(offset.x, offset.z);
            let online = i < visitors;
            if skier.fade > 0.
                && delta.is_finite()
                && (online || delta.length_squared() <= 150. * 150.)
            {
                marks.push(RiderMark {
                    delta,
                    jacket: skier.look.part(Part::Jacket).dyes[0].srgb(),
                    online,
                });
            }
        }
        // Paint locals first, nearest first for the three compass slots.
        marks.sort_unstable_by(|a, b| {
            a.online.cmp(&b.online).then_with(|| {
                a.delta
                    .length_squared()
                    .total_cmp(&b.delta.length_squared())
            })
        });
    }

    pub(crate) fn mapped_place(&self) -> &'static Place {
        let id = self.ride.place();
        places()
            .iter()
            .find(|p| p.id == id)
            .expect("all skiable places have a map")
    }

    pub(super) fn open_map(&mut self) {
        let bounds = self.ride.hill.bounds();
        let place = self.mapped_place();
        // A quick return after a drop or lift can leave the previous run's
        // name over the summit while the player chooses a different line.
        if let Some((message, _)) = &self.status_banner
            && place.lines.iter().any(|(name, _)| name == message)
        {
            self.status_banner = None;
        }
        let map = &mut self.map;
        map.target = Target::Run;
        map.origin = DVec2::new(bounds.min_x, bounds.min_z);
        map.size = place.size;
        let p = self.last_snapshot.com;
        let here = map.on_sheet(p.x, p.z);
        map.point(if map.from_title {
            map.size * 0.5
        } else {
            map.waypoint.unwrap_or(here)
        });
        map.zoom = 1.;
        if map.from_title && place.id == "horseshoe" {
            let (lo, hi) = place
                .lines
                .iter()
                .flat_map(|(_, line)| line)
                .fold((place.size, DVec2::ZERO), |(lo, hi), &p| {
                    (lo.min(p), hi.max(p))
                });
            map.point((lo + hi) * 0.5);
            map.zoom = ((place.size / (hi - lo)).min_element() * 0.64).clamp(1., 2.);
        }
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
                .unwrap_or(self.settings.run.drop_index)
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
            self.map.target = Target::Run;
            self.map.selected = index;
            self.map.point(*start);
            self.map.zoom = 1.;
            self.play_ui(UiSound::Move);
        }
    }

    pub(crate) fn can_set_up_run(&self) -> bool {
        self.screen == Screen::MountainMap
            && self.map.ascent.is_none()
            && self.expedition.is_none()
            && !self.ride.is_playing_back()
            && !self.note_open
            && self.confirm.is_none()
    }

    pub(crate) fn choosing_run(&self) -> bool {
        (self.map.from_title || self.playback_from_pause) && self.can_set_up_run()
    }

    fn can_travel(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        if self.ride.is_recording() {
            return false;
        }
        !self.map.from_title && self.can_set_up_run() && self.ride.hill.world().is_some()
    }

    /// Only a named drop supplies a run start. A suggested alternative
    /// also needs a free gate when accepted, even if it was clear before.
    pub(crate) fn can_start_map_run(&self) -> bool {
        if self.map.from_title {
            return self.can_set_up_run()
                && (self.settings.mountain().is_none()
                    || self.map.selected < self.drop_infos.len());
        }
        self.can_travel()
            && matches!(self.map.target, Target::Run | Target::Closest)
            && self.mapped_place().lines.get(self.map.selected).is_some()
            && self
                .ride
                .hill
                .world()
                .and_then(|world| self.departure(world, self.map.selected).ok())
                .is_some_and(|start| self.map.target != Target::Closest || self.gate_free(start))
    }

    pub(super) fn start_map_run(&mut self) {
        let index = self.map.selected;
        if self.map.from_title && self.can_start_map_run() {
            self.settings.run.drop_index = index.min(self.drop_infos.len().saturating_sub(1));
            self.settings_dirty = true;
            self.begin_drop_in();
        } else if self.can_start_map_run()
            && let Some((name, _)) = self.mapped_place().lines.get(index)
            && self.start_at_drop(index)
        {
            self.show_banner(name.clone(), 2.);
        }
    }

    /// Only the live pose on this particular mountain can supply a search
    /// centre. The cursor and the position at selection time are irrelevant.
    pub(crate) fn map_riders(&self) -> impl Iterator<Item = (u8, DVec3)> + '_ {
        let enabled = self.can_travel()
            && self.ride.sim().is_some()
            && self.company.as_ref().and_then(|c| c.at).is_some();
        #[cfg(not(target_arch = "wasm32"))]
        let enabled = enabled && !self.ride.began_with_playback();
        self.lobby.riders.iter().copied().filter(move |&(id, at)| {
            let present = if self.lobby.shared {
                id != 0
                    && self.lobby.seat.is_some_and(|me| me != id)
                    && self.lobby.locations.contains(&at)
            } else {
                id == 0 && self.company.as_ref().and_then(|c| c.at) == Some(at)
            };
            enabled && present && nearby::valid_target(&*self.ride.hill, at)
        })
    }

    pub(crate) fn next_skier(&self) -> Option<u8> {
        self.map.target.next(self.map_riders().map(|(id, _)| id))
    }

    pub(super) fn select_skier(&mut self, seat: u8) {
        let selected = self.map_riders().find(|&(id, _)| id == seat);
        if let Some((_, at)) = selected {
            self.map.target = Target::Rider(seat);
            self.map.point(self.map.on_sheet(at.x, at.z));
            self.map.zoom = self.map.zoom.max(6.);
            self.play_ui(UiSound::Move);
        }
    }

    fn gate_free(&self, gate: firn_sim::sim::Spawn) -> bool {
        self.ride.hill.bounds().contains(gate.x, gate.z)
            && self
                .other_skiers()
                .all(|at| (gate.x - at.x).hypot(gate.z - at.z) >= 3.)
    }

    /// Include fading silhouettes for collision clearance. In shared play
    /// Company is just the nearest of these same skiers.
    pub(crate) fn other_skiers(&self) -> impl Iterator<Item = DVec3> + '_ {
        let shared = self
            .lobby
            .locations
            .iter()
            .copied()
            .filter(|_| self.lobby.shared);
        let partner = self
            .company
            .as_ref()
            .and_then(|c| c.at)
            .filter(|_| !self.lobby.shared);
        shared.chain(partner).filter(|at| at.is_finite())
    }

    pub(super) fn ride_nearby(&mut self, seat: u8) {
        if self.map.target != Target::Rider(seat) || !self.can_travel() {
            return;
        }
        let selected = self.map_riders().find(|&(id, _)| id == seat);
        let Some((_, at)) = selected else {
            self.map.target = Target::Lost;
            return;
        };
        let Some(world) = self.ride.hill.world() else {
            return;
        };
        let others: Vec<_> = self.other_skiers().collect();
        if let Some(spawn) = nearby::search(world, at, &others, self.last_snapshot.time) {
            // A one-off restart preserves the player's drop, pin and waypoint.
            self.play_ui(UiSound::Drop);
            self.ride.restart(Some(spawn));
            self.finish_restart();
            self.show_banner(
                if seat == 0 {
                    "Near your partner".into()
                } else {
                    format!("Near skier {seat}")
                },
                2.,
            );
            return;
        }
        // Preview, never silently redirect to a different part of the hill.
        let closest = (0..self.mapped_place().lines.len())
            .filter_map(|i| self.departure(world, i).ok().map(|gate| (i, gate)))
            .filter(|(_, gate)| self.gate_free(*gate))
            .map(|(i, gate)| (i, (gate.x - at.x).hypot(gate.z - at.z)))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((index, _)) = closest {
            self.select_map_run(index);
            self.map.target = Target::Closest;
        } else {
            self.show_banner("No clear snow or open starts nearby", 3.);
        }
    }

    /// From the whole mountain go straight to the skier. From close up fit
    /// the whole mountain again. Either way, put the cursor on the skier.
    pub(super) fn centre_map(&mut self) {
        if self.screen != Screen::MountainMap {
            return;
        }
        let p = self.last_snapshot.com;
        self.map.target = Target::Run;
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
        } else if a.back || a.mountain_map || a.pause {
            self.apply_command(UiCommand::Back);
        } else if a.lift && !self.map.from_title {
            self.board();
        } else if a.camera_cycle && !self.map.from_title && self.expedition.is_none() {
            self.apply_command(UiCommand::Ask(Confirm::ClearTracks));
        } else if a.action_x && self.can_set_up_run() {
            self.apply_command(UiCommand::GoOverview);
        } else if a.action_x && !self.map.from_title {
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
        } else if a.map_skier {
            if let Some(seat) = self.next_skier() {
                self.select_skier(seat);
            }
        } else if a.map_start || (self.choosing_run() && (a.confirm || confirm)) {
            if let Target::Rider(seat) = self.map.target {
                self.ride_nearby(seat);
            } else {
                self.start_map_run();
            }
        } else if confirm || (a.map_mark && !self.choosing_run()) {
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
