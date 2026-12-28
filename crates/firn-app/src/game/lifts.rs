//! A gondola is a way back onto the same snow. Only the skier's position
//! can open a station. The map cursor can never move the boarding point.
use super::*;
use firn_world::scenery::LiftKind;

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
    /// The run the player asked for, including the leg after a change.
    pub fn destination(self) -> usize {
        self.change.map_or(self.drop, |leg| leg.destination)
    }

    pub fn change_at(self, game: &GameSession) -> Option<&str> {
        let change = self.change?;
        let m = game.ride.hill.world()?.mountain();
        Some(&m.stations.get(change.station)?.name)
    }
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

    pub fn progress(self) -> f64 {
        let t = (self.elapsed / Self::SECONDS).min(1.);
        t * t * (3. - 2. * t)
    }
}

impl GameSession {
    /// Small park lifts have a smaller apron. Leave enough room on a
    /// mountain to brake beside the station without hitting its supports.
    pub(crate) fn nearby_lift(&self) -> Option<Lift> {
        if !matches!(self.screen, Screen::Skiing | Screen::MountainMap)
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
        if world.mountain().courses.iter().any(|c| !c.plan.through) {
            return None;
        }
        let p = self.last_snapshot.com;
        let flat = |p: DVec3| DVec2::new(p.x, p.z);
        let reach = (world.size() * 0.063).clamp(42., 110.);
        let planning = self.screen == Screen::MountainMap;
        let prefer = if planning {
            self.map.selected
        } else {
            self.settings.drop_index
        };
        // Where a station serves a shared saddle, respect the selected line.
        // A remote peak is never a destination, even on a short lift.
        world
            .ropes()
            .iter()
            .enumerate()
            .filter(|(_, r)| r.kind == LiftKind::Gondola)
            .filter_map(|(index, rope)| {
                let bottom = *rope.posts.first()?;
                let top = *rope.posts.last()?;
                let distance = flat(p).distance(flat(bottom));
                if distance > reach || top.y <= bottom.y {
                    return None;
                }
                // The rope posts are overhead. Measure both walks on snow.
                let top = top.with_y(world.height(top.x, top.z));
                let bottom = bottom.with_y(world.height(bottom.x, bottom.z));
                if (p.y - bottom.y).abs() > 32. {
                    return None;
                }
                let (drop, exit) = world
                    .drop_points()
                    .iter()
                    .enumerate()
                    .filter(|(_, d)| d.position.distance(top) <= 105.)
                    .min_by(|(i, a), (j, b)| {
                        (*i != prefer).cmp(&(*j != prefer)).then_with(|| {
                            a.position
                                .distance_squared(top)
                                .total_cmp(&b.position.distance_squared(top))
                        })
                    })?;
                // An explicit map choice can include one change. Only a
                // lift that actually ends on the next apron can serve it.
                let change = if planning && drop != prefer {
                    world
                        .mountain()
                        .stations
                        .iter()
                        .position(|station| {
                            station.departures.contains(&prefer)
                                && flat(exit.position).distance(station.at.into()) <= 42.
                        })
                        .map(|station| Connection {
                            station,
                            destination: prefer,
                        })
                } else {
                    None
                };
                Some((
                    distance,
                    Lift {
                        rope: index,
                        bottom: flat(bottom),
                        drop,
                        change,
                    },
                ))
            })
            .min_by(|(a, x), (b, y)| {
                let order = |l: &Lift| (planning && l.drop == prefer, l.change.is_some());
                order(y).cmp(&order(x)).then_with(|| a.total_cmp(b))
            })
            .map(|(_, l)| l)
    }

    pub(super) fn board(&mut self) -> bool {
        let Some(lift) = self.nearby_lift() else {
            return false;
        };
        if self.settings.reduced_motion {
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
        }
    }

    fn unload(&mut self, lift: Lift) {
        let Some(spawn) = self
            .ride
            .hill
            .world()
            .and_then(|w| self.departure(w, lift.drop).ok())
        else {
            return;
        };
        self.play_ui(UiSound::Drop);
        self.settings.drop_index = lift.drop;
        self.settings_dirty = true;
        self.ride.restart_at_drop(spawn);
        self.restore_pin();
        self.finish_restart();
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
