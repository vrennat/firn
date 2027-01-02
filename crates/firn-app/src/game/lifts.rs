//! A gondola is a way back onto the same snow. Only the skier's position
//! can open a station. The map cursor can never move the boarding point.
use super::*;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Lift {
    rope: usize,
    pub bottom: DVec2,
    pub drop: usize,
    change: Option<Connection>,
}

#[derive(Clone, Copy, Debug)]
struct Connection {
    station: usize,
    destination: usize,
}

impl Lift {
    /// The final run, even if there are several changes ahead.
    pub fn destination(self) -> usize {
        self.change.map_or(self.drop, |leg| leg.destination)
    }

    pub fn change_at(self, game: &GameSession) -> Option<&str> {
        let change = self.change?;
        let m = game.ride.hill.world()?.mountain();
        Some(&m.stations.get(change.station)?.name)
    }
}

/// One possible unload. Several runs can share a cable, and only some
/// of their gates may be within reach of the next lift.
struct Leg {
    lift: Lift,
    exit: DVec3,
    approach: f64,
    walk: f64,
}

fn flat(p: DVec3) -> DVec2 {
    DVec2::new(p.x, p.z)
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Ascent {
    pub lift: Lift,
    elapsed: f64,
    previous_map: Option<Preview>,
}

#[derive(Clone, Copy, Debug)]
struct Preview {
    cursor: DVec2,
    centre: DVec2,
    zoom: f64,
    selected: usize,
}

impl Ascent {
    /// Sample the same sagging cable used by the moving cabins.
    pub fn position(self, game: &GameSession) -> (DVec3, f64) {
        // The game stays on one frozen mountain throughout the ride.
        let rope = &game.ride.hill.world().unwrap().ropes()[self.lift.rope];
        let length = rope.length();
        let distance = length * self.progress();
        (rope.point(distance), length - distance)
    }

    const SECONDS: f64 = 1.8;

    /// Start from the map the skier was looking at. Only the drawing
    /// zooms out. Cancel still restores the original selection and zoom.
    pub fn framing(self) -> (DVec2, f64) {
        const PULL_BACK: f64 = 0.36;
        if let Some(from) = self.previous_map
            && from.zoom > 1.
            && self.elapsed < PULL_BACK
        {
            let t = firn_sim::math::smoothstep(0., PULL_BACK, self.elapsed);
            let zoom = from.zoom.powf(1. - t);
            // Pull back before panning across a magnified mountain.
            return (from.centre.lerp(self.lift.bottom, t / zoom), zoom);
        }
        (self.lift.bottom, 1.)
    }

    /// Keep the departure under the fade until the map can replace it.
    pub fn boarding(self) -> bool {
        self.previous_map.is_none() && self.elapsed < 0.12
    }

    pub fn snow_transition(self) -> f32 {
        let smooth = firn_sim::math::smoothstep;
        if self.boarding() {
            return smooth(0., 0.12, self.elapsed) as f32;
        }
        if self.previous_map.is_none() && self.elapsed < 0.26 {
            return 1. - smooth(0.12, 0.26, self.elapsed) as f32;
        }
        if self.lift.change.is_none() {
            return smooth(Self::SECONDS - 0.16, Self::SECONDS, self.elapsed) as f32;
        }
        0.
    }

    pub fn progress(self) -> f64 {
        let zoomed = self.previous_map.is_some_and(|map| map.zoom > 1.);
        // Keep the grip on the loading platform during the pull-back.
        let wait = if zoomed { 0.36 } else { 0.26 };
        firn_sim::math::smoothstep(wait, Self::SECONDS - 0.26, self.elapsed)
    }

    /// The map joins the projected posts with straight segments. Follow
    /// that same line even where the ground drops away beneath a span.
    pub fn span(self, game: &GameSession) -> (DVec2, DVec2, f32) {
        let rope = &game.ride.hill.world().unwrap().ropes()[self.lift.rope];
        let mut d = rope.length() * self.progress();
        for [a, b] in rope.posts.array_windows() {
            let length = a.distance(*b);
            if d <= length {
                return (flat(*a), flat(*b), (d / length) as f32);
            }
            d -= length;
        }
        let top = flat(*rope.posts.last().unwrap());
        (top, top, 1.)
    }
}

impl GameSession {
    pub(crate) fn covers_run(&self) -> bool {
        matches!(self.screen, Screen::Loading { .. })
            || self.screen == Screen::MountainMap && !self.map.ascent.is_some_and(Ascent::boarding)
    }

    pub(crate) fn lift_fade(&self) -> f32 {
        if let Some(ride) = self.map.ascent {
            ride.snow_transition()
        } else if self.map.unloading {
            1. - firn_sim::math::smoothstep(0., 0.75, f64::from(self.transition_t)) as f32
        } else {
            0.
        }
    }

    /// Small park lifts have a smaller apron. Leave enough room on a
    /// mountain to brake beside the station without hitting its supports.
    fn lift_legs(&self, world: &World, here: DVec3) -> impl Iterator<Item = Leg> {
        const MAX_WALK: f64 = 105.;
        let reach = (world.size() * 0.063).clamp(42., 110.);
        world
            .ropes()
            .iter()
            .enumerate()
            .filter_map(move |(rope, r)| {
                let bottom = *r.posts.first()?;
                let top = *r.posts.last()?;
                let approach = flat(here).distance(flat(bottom));
                if approach > reach || top.y <= bottom.y {
                    return None;
                }
                // The posts are overhead. Measure both walks on snow.
                let bottom = bottom.with_y(world.height(bottom.x, bottom.z));
                let top = top.with_y(world.height(top.x, top.z));
                if (here.y - bottom.y).abs() > 32. || top.y <= bottom.y {
                    return None;
                }
                Some((rope, flat(bottom), top, approach))
            })
            .flat_map(move |(rope, bottom, top, approach)| {
                world
                    .drop_points()
                    .iter()
                    .enumerate()
                    .filter_map(move |(drop, point)| {
                        let walk = point.position.distance(top);
                        if walk > MAX_WALK {
                            return None;
                        }
                        // Rank shared starts together, but check the exact gate
                        // the skier will occupy before promising another lift.
                        let gate = self.departure(world, drop).ok()?;
                        let mut exit = point.position;
                        if (gate.x, gate.z) != (exit.x, exit.z) {
                            exit = DVec3::new(gate.x, world.height(gate.x, gate.z), gate.z);
                        }
                        (exit.distance(top) <= MAX_WALK).then_some(Leg {
                            lift: Lift {
                                rope,
                                bottom,
                                drop,
                                change: None,
                            },
                            exit,
                            approach,
                            walk,
                        })
                    })
            })
    }

    /// Breadth first for the fewest changes. Keep only the first ride and
    /// replan from the skier's actual position after every unload.
    fn connecting_lift(&self, world: &World, local: Vec<Leg>, destination: usize) -> Option<Lift> {
        // Different gates on one apron need not reach the same ropes.
        let mut seen = vec![false; world.drop_points().len()];
        let mut queue = VecDeque::new();
        for leg in local {
            if !seen[leg.lift.drop] {
                seen[leg.lift.drop] = true;
                queue.push_back((leg.lift, leg.exit));
            }
        }
        while let Some((first, exit)) = queue.pop_front() {
            for (station, stop) in world.mountain().stations.iter().enumerate() {
                if flat(exit).distance(stop.at.into()) > 42. {
                    continue;
                }
                let mut ride = first;
                ride.change.get_or_insert(Connection {
                    station,
                    destination,
                });
                for next in self.lift_legs(world, exit) {
                    let drop = next.lift.drop;
                    if seen[drop] || !stop.departures.contains(&drop) {
                        continue;
                    }
                    if drop == destination {
                        return Some(ride);
                    }
                    seen[drop] = true;
                    queue.push_back((ride, next.exit));
                }
            }
        }
        None
    }

    pub(crate) fn nearby_lift(&self) -> Option<Lift> {
        if (self.screen == Screen::MountainMap && self.map.from_title)
            || !matches!(self.screen, Screen::Skiing | Screen::MountainMap)
            || self.expedition.is_some()
            || self.camera.mode == CamMode::Scout
            || self.scout_from_overview
            || self.ride.is_playing_back()
            || self.confirm.is_some()
            || self.last_snapshot.mode != SkierMode::Skiing
            || self.last_snapshot.grind.on
        {
            return None;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if self.ride.is_recording() {
            return None;
        }
        let world = self.ride.hill.world()?;
        let planning = self.screen == Screen::MountainMap;
        let prefer = if planning {
            self.map.selected
        } else {
            self.settings.run.drop_index
        };
        // Off the map, board the closest rope and repeat the same line
        // where possible. On the map a direct ride wins across all ropes.
        let local = self.lift_legs(world, self.last_snapshot.com);
        let order = |a: &Leg, b: &Leg| {
            let chosen = |leg: &Leg| leg.lift.drop == prefer;
            (planning && chosen(b))
                .cmp(&(planning && chosen(a)))
                .then(a.approach.total_cmp(&b.approach))
                .then(a.lift.rope.cmp(&b.lift.rope))
                .then(chosen(b).cmp(&chosen(a)))
                .then(a.walk.total_cmp(&b.walk))
        };
        if !planning || world.mountain().stations.is_empty() {
            return local.min_by(order).map(|leg| leg.lift);
        }
        let mut local: Vec<_> = local.collect();
        local.sort_by(order);
        let nearest = local.first()?.lift;
        if nearest.drop == prefer {
            return Some(nearest);
        }
        self.connecting_lift(world, local, prefer).or(Some(nearest))
    }

    pub(super) fn board(&mut self) -> bool {
        let Some(lift) = self.nearby_lift() else {
            return false;
        };
        if self.settings.ui.reduced_motion {
            self.unload(lift);
            return true;
        }
        let previous_map = if self.screen == Screen::Skiing {
            self.enter_map();
            None
        } else {
            Some(Preview {
                cursor: self.map.cursor,
                centre: self.map.centre,
                zoom: self.map.zoom,
                selected: self.map.selected,
            })
        };
        self.map.selected = lift.drop;
        self.map.zoom = 1.;
        self.map.point(lift.bottom);
        self.map.ascent = Some(Ascent {
            lift,
            elapsed: 0.,
            previous_map,
        });
        true
    }

    pub(super) fn ride_up(&mut self, dt: f64, a: MenuActions, confirm: bool) {
        let Some(ascent) = self.map.ascent.as_mut() else {
            return;
        };
        ascent.elapsed += dt;
        if a.back || a.pause || a.mountain_map {
            self.cancel_lift();
        } else if a.lift || confirm || ascent.elapsed >= Ascent::SECONDS {
            self.finish_lift();
        }
    }

    pub(super) fn lift_command(&mut self, cmd: &UiCommand) {
        match cmd {
            UiCommand::Back => self.cancel_lift(),
            UiCommand::Gondola => self.finish_lift(),
            _ => {}
        }
    }

    pub(super) fn cancel_lift(&mut self) {
        if let Some(a) = self.map.ascent.take() {
            if let Some(m) = a.previous_map {
                self.map.cursor = m.cursor;
                self.map.centre = m.centre;
                self.map.zoom = m.zoom;
                self.map.selected = m.selected;
            } else {
                self.apply_command(UiCommand::Back);
            }
        }
    }

    pub(super) fn finish_lift(&mut self) {
        if let Some(a) = self.map.ascent.take() {
            self.unload(a.lift);
            self.map.unloading = self.screen == Screen::Skiing && a.elapsed >= Ascent::SECONDS;
        }
    }

    fn unload(&mut self, lift: Lift) {
        if !self.start_at_drop(lift.drop) {
            return;
        }
        if let Some(change) = lift.change {
            // We have physically arrived. The next ride still needs a
            // boarding action. Back leaves the player skiing at the lodge.
            self.enter_map();
            self.select_map_run(change.destination);
            return;
        }
        self.show_banner(self.mapped_place().lines[lift.drop].0.clone(), 2.0);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
