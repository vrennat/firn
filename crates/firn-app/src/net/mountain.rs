//! A shared mountain has no host. Each player sends one live stream and
//! receives separately validated poses and tracks for each other seat.
use super::*;
use crate::{character::draw::Fitting, cuts::Recorder};
use firn_sim::snapshot::Snapshot;
use wire::Cuts;

#[derive(Default)]
pub(super) struct Mountain {
    // Keep a renderer slot for each arrival, even when the skier fades out.
    // A new arrival can reuse a departed skier's slot, never their state.
    visitors: Vec<Seat>,
    departed: u32,
    cursor: usize,
    snow: Broadcast,
}

struct Seat {
    number: u8,
    skier: Visitor,
    // The renderer keeps meshes while an avatar is hidden, including in a
    // paused scene. Do not inherit the last occupant’s clothes on arrival.
    new_outfit: bool,
}

/// gRPC is ordered. Share a rolling overlap instead of a separate ACK
/// history for each destination. A late join starts on a fresh strip.
#[derive(Default)]
struct Broadcast {
    cuts: Recorder,
    next: f64,
    sent: u32,
}

impl Broadcast {
    fn record(&mut self, ride: &Ride, jumped: bool, now: f64) -> Option<Cuts> {
        let log = self.cuts.log;
        self.cuts.look(ride, jumped);
        if log != self.cuts.log {
            self.sent = 0;
        }
        let end = self.cuts.end();
        if now < self.next || end == self.sent {
            return None;
        }
        self.next = now + RATE.recip();
        let first = self
            .sent
            .saturating_sub(3)
            .max(self.cuts.gone)
            .max(end.saturating_sub(Cuts::MOST as u32));
        self.sent = end;
        Some(Cuts {
            log: self.cuts.log,
            gone: first,
            first,
            skis: ride.sim()?.setup.ski,
            cuts: self
                .cuts
                .cuts
                .iter()
                .skip((first - self.cuts.gone) as usize)
                .copied()
                .collect(),
        })
    }
}

impl Mountain {
    fn count(&self) -> usize {
        self.visitors.iter().filter(|s| s.number != 0).count()
    }

    fn leave(&mut self, number: u8) {
        if let Some(slot) = self.visitors.iter_mut().find(|s| s.number == number) {
            self.departed |= 1 << number;
            slot.number = 0;
            slot.skier.partner.leave();
            slot.skier.tracks.part();
        }
    }

    fn clear(&mut self) {
        for seat in self.visitors.drain(..) {
            self.departed |= 1 << seat.number;
        }
        self.snow = Broadcast::default();
    }

    fn receive(&mut self, me: u8, bytes: &[u8], game: &GameSession, now: f64, world: u64) {
        let Some((&number, payload)) = bytes.split_first() else {
            return;
        };
        if !(1..=CAPACITY as u8).contains(&number) || number == me {
            return;
        }
        if payload.is_empty() {
            self.leave(number);
            return;
        }
        let Ok(message) = Message::read(payload) else {
            return;
        };
        let current = self.visitors.iter().position(|s| s.number == number);
        if let Message::Greeting(g) = &message {
            if g.world != world || g.weather != 0 || g.place != firn_world::HOME {
                self.leave(number);
                return;
            }
            if current.is_none() {
                let mut skier = Visitor::default();
                skier.tracks.observe(&game.ride);
                let visitor = Seat {
                    number,
                    skier,
                    new_outfit: true,
                };
                if let Some(empty) = self.visitors.iter_mut().find(|s| s.number == 0) {
                    *empty = visitor;
                } else if self.visitors.len() < CAPACITY - 1 {
                    self.visitors.push(visitor);
                } else {
                    return;
                }
            }
        }
        let Some(slot) = self.visitors.iter_mut().find(|s| s.number == number) else {
            return;
        };
        // Have belongs to a private pair. For strangers, retain the same
        // route, speed and cut validation with a smaller pending queue.
        match message {
            Message::Have(_) => {}
            Message::Cuts(cuts) => {
                if slot.skier.same_world(world) {
                    slot.skier.tracks.live(cuts, &*game.ride.hill, now);
                }
            }
            message => slot.skier.hear(message, game, now, world),
        }
    }

    fn positions(&self) -> impl Iterator<Item = DVec3> + '_ {
        self.visitors
            .iter()
            .filter(|s| s.number != 0)
            .filter_map(|s| s.skier.partner.at())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn meet(&mut self, ride: &mut Ride, world: Option<u64>, stamp: u32) {
        for seat in &mut self.visitors {
            seat.skier
                .meet(ride, world.filter(|_| seat.number != 0), stamp);
        }
    }

    pub(super) fn shown(&self, eye: DVec3, own: DVec3) -> Vec<Shown> {
        self.visitors
            .iter()
            .map(|slot| {
                let p = &slot.skier.partner;
                p.shown(eye, own).unwrap_or_else(|| p.hidden())
            })
            .collect()
    }

    pub(super) fn nearby(&self) -> impl Iterator<Item = (u8, (f64, &Snapshot))> {
        self.visitors
            .iter()
            .filter(|s| s.number != 0)
            .map(|s| (s.number, s.skier.partner.snapshot()))
    }

    pub(super) fn spray(&mut self, game: &GameSession, world: u64) -> Vec<(f64, Thrown)> {
        self.visitors
            .iter_mut()
            .filter(|s| s.number != 0)
            .flat_map(|s| s.skier.spray(game, world))
            .collect()
    }

    pub(super) fn follow(&mut self, ride: &mut Ride) {
        for number in 1..=CAPACITY as u8 {
            if self.departed & (1 << number) != 0 {
                ride.part_seat(number)
            }
        }
        self.departed = 0;
        // Ride already rejects live strips while a tape is running. Keep
        // them out of its final snow after Stop or the last recorded tick.
        #[cfg(not(target_arch = "wasm32"))]
        if ride.began_with_playback() {
            return;
        }
        let n = self.visitors.len();
        if n == 0 {
            return;
        }
        let budget = ride.room().div_ceil(self.count().max(1));
        for i in 0..n {
            let seat = &mut self.visitors[(self.cursor + i) % n];
            if seat.number != 0 {
                seat.skier.tracks.follow_seat(seat.number, ride, budget);
            }
        }
        self.cursor = (self.cursor + 1) % n;
    }
}

impl Net {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn refresh_outfits(&mut self, mut reset: impl FnMut(usize)) {
        if let Some(mountain) = &mut self.mountain {
            for (i, seat) in mountain.visitors.iter_mut().enumerate() {
                if seat.number != 0 && std::mem::take(&mut seat.new_outfit) {
                    reset(i + 1);
                }
            }
        }
    }

    pub(crate) fn mountain_positions(&self) -> impl Iterator<Item = DVec3> + '_ {
        self.mountain.iter().flat_map(Mountain::positions)
    }

    /// Seat zero is the single private partner. A fading or extrapolated
    /// pose can still be drawn, but must never be a travel destination.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn map_skiers(&self, ground: u64) -> impl Iterator<Item = (u8, DVec3)> + '_ {
        let world = self
            .grounds
            .as_ref()
            .filter(|(id, ..)| *id == ground && self.seen && self.open)
            .map(|(.., own)| own.world);
        let private = self.mountain.is_none().then_some((0, &self.friend));
        let shared = self
            .mountain
            .iter()
            .flat_map(|m| m.visitors.iter())
            .filter(|s| s.number != 0)
            .map(|s| (s.number, &s.skier));
        private
            .into_iter()
            .chain(shared)
            .filter_map(move |(seat, skier)| {
                if skier.peer.as_ref()?.away || !skier.same_world(world?) {
                    return None;
                }
                Some((seat, skier.partner.whole()?.com))
            })
    }

    /// Count occupied seats, including our own. A skier in the menus
    /// keeps their seat even when there is no live pose on the map.
    pub(crate) fn public_skiers(&self) -> Option<usize> {
        if !self.open || self.grounds.is_none() || self.trouble.is_some() {
            return None;
        }
        Some(self.mountain.as_ref()?.count() + 1)
    }

    pub(super) fn shared_frame(
        &mut self,
        game: &GameSession,
        now: f64,
        fit: impl Fn(usize) -> Fitting,
    ) -> Company {
        let mountain = self.mountain.as_mut().unwrap();
        let ground = game.ride.ground();
        // The TLS handshake can finish before the selected mountain loads.
        // Never advertise an earlier solo run, test hill or replay.
        // Playback can finish inside the simulation step. The final pose
        // and snow still belong to the tape until a live restart.
        #[cfg(not(target_arch = "wasm32"))]
        let playback = game.ride.began_with_playback();
        #[cfg(target_arch = "wasm32")]
        let playback = game.ride.is_playing_back();
        let ready = game.lobby.seat.is_some()
            && game.ride.place() == firn_world::HOME
            && game.settings.run.weather_index == 0
            && !playback;
        if ready
            && self.seen
            && self
                .grounds
                .as_ref()
                .is_none_or(|(last, t, _)| *last != ground || now - t >= AGAIN)
        {
            let own = game.grounds();
            if own.weather == 0 && own.place == firn_world::HOME {
                if self
                    .grounds
                    .as_ref()
                    .is_some_and(|(.., prev)| prev.world != own.world)
                {
                    mountain.clear();
                    self.link.hang_up();
                    self.open = false;
                    self.trouble = Some("Snow changed. Disconnect to join again.");
                }
                self.grounds = Some((ground, now, own));
            }
        }
        for seat in &mut mountain.visitors {
            if seat.number != 0 {
                seat.skier.tracks.observe(&game.ride);
            }
        }
        for _ in 0..BATCH * 2 {
            let Some(event) = self.link.next() else { break };
            match event {
                #[cfg(not(target_arch = "wasm32"))]
                Event::Rejoining => {
                    mountain.clear();
                    self.open = false;
                    self.greeted = None;
                    self.voice = Voice::default();
                    self.away_at = 0.;
                    self.alone = "Rejoining Alderhorn…".into();
                    // Let the ride discard the previous seat's pending strips
                    // even if a replacement is already waiting in this batch.
                    break;
                }
                Event::Opened => {
                    mountain.clear();
                    self.open = self.link.seat().is_some();
                    self.trouble = None;
                    self.greeted = None;
                }
                Event::Closed | Event::Failed(_) => {
                    self.trouble = Some(if let Event::Failed(reason) = event {
                        reason
                    } else {
                        "Left the mountain"
                    });
                    self.open = false;
                    mountain.clear();
                }
                Event::Message(data) if self.open => {
                    if let (Some(seat), Some((.., ground))) = (self.link.seat(), &self.grounds) {
                        mountain.receive(seat, &data, game, now, ground.world);
                    }
                }
                Event::Message(_) => {}
            }
        }
        if self.open
            && let Some((.., ground)) = &self.grounds
        {
            let greeting = Greeting {
                world: ground.world,
                place: ground.place.clone(),
                weather: ground.weather,
                skis: game.settings.ski,
                look: game.settings.look,
            };
            // Outfit previews can change every frame. Send the latest
            // choice up to four times a second, independent of display rate.
            if self.greeted.as_ref().is_none_or(|(at, last)| {
                now - at >= AGAIN || (now - at >= 0.25 && *last != greeting)
            }) {
                self.link
                    .send(Message::Greeting(Box::new(greeting.clone())).bytes());
                self.greeted = Some((now, greeting));
            }
            if ready
                && game.screen == Screen::Skiing
                && !game.scout_from_overview
                && !game.note_open
            {
                if let Some(moment) = self.voice.moment(game, now) {
                    self.link.send(Message::Skier(Box::new(moment)).bytes());
                }
                let jumped = game.last_snapshot.events.contains(&SimEvent::Restart);
                if let Some(cuts) = mountain.snow.record(&game.ride, jumped, now) {
                    self.link.send(Message::Cuts(cuts).bytes());
                }
                self.away_at = 0.;
            } else {
                self.voice.on = false;
                if now >= self.away_at {
                    self.away_at = now + AWAY_AGAIN;
                    self.link.send(Message::Away.bytes());
                }
            }
        }
        self.seen &= ready;
        for (i, seat) in mountain.visitors.iter_mut().enumerate() {
            if self.seen {
                let outfit = if seat.new_outfit {
                    Fitting::default()
                } else {
                    fit(i + 1)
                };
                seat.skier.step(game, now, outfit, self.voice.stamp())
            } else {
                seat.skier.partner.clear();
            }
        }
        // Drop trailing vacant slots only. No other skier changes renderer slot.
        while mountain
            .visitors
            .last()
            .is_some_and(|s| s.number == 0 && s.skier.partner.at().is_none())
        {
            mountain.visitors.pop();
        }
        let here = game.last_snapshot.com;
        let at = mountain.positions().min_by(|a, b| {
            a.distance_squared(here)
                .total_cmp(&b.distance_squared(here))
        });
        let line = match self.trouble {
            Some(reason) => reason.into(),
            None if self.open && playback => {
                "Private playback · Choose a run to share again".into()
            }
            None => match self.public_skiers() {
                None => self.alone.clone(),
                Some(1) => "Online  ·  Only you here".into(),
                Some(n) => format!("Online  ·  {n} skiers on Alderhorn"),
            },
        };
        Company { line, at }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
