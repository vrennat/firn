//! The independent pose, snow and clothing state of one remote skier.
use super::*;

#[derive(Default)]
pub(super) struct Visitor {
    /// When clothes and skis were last made, and which.
    pub(super) dressed: Option<(f64, SkiPreset, Look)>,
    /// Those are the ones of whoever is there now. Nobody is seen in another's.
    pub(super) own_clothes: bool,
    pub(super) peer: Option<Peer>,
    pub(super) partner: Partner,
    #[cfg(not(target_arch = "wasm32"))]
    meeting: contact::Crossing,
    pub(super) tracks: Tracks,
    spray: spray::Spray,
}

impl Visitor {
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn meet(&mut self, ride: &mut Ride, world: Option<u64>, stamp: u32) {
        let other = if world.is_some_and(|id| self.same_world(id))
            && self.peer.as_ref().is_some_and(|p| !p.away)
            && self.partner.tracking()
        {
            // A late update cannot cause a hit. Wait for a fresh sample.
            // Crossing checks the whole gap for time and continuity.
            let Some(body) = self.partner.body(stamp) else {
                return;
            };
            Some(body)
        } else {
            None
        };
        if let Some(hit) = self.meeting.step(ride.snapshot(), ride.start().0, other)
            && self.partner.snapshot().0 >= 0.75
        {
            use firn_sim::snapshot::SkierMode;
            if ride.snapshot().mode == SkierMode::Skiing
                && self.partner.mode() == SkierMode::Skiing
                && (ride.snapshot().velocity - self.partner.velocity()).length_squared() < 25.
            {
                self.partner.brushed();
            }
            ride.bump(hit);
        }
    }

    pub(super) fn same_world(&self, world: u64) -> bool {
        self.peer
            .as_ref()
            .is_some_and(|p| p.greeting.world == world)
    }

    pub(super) fn step(
        &mut self,
        game: &GameSession,
        now: f64,
        fit: crate::character::draw::Fitting,
        stamp: u32,
    ) {
        self.partner.transit = self.tracks.transit(now);
        self.partner.animator.fitting = fit;
        self.partner.wind(game.ride.air(), game.last_view.eye);
        self.partner.step(
            now,
            &*game.ride.hill,
            Some((game.ride.snapshot().com, stamp)),
        );
    }

    pub(super) fn hear(&mut self, message: Message, game: &GameSession, now: f64, world: u64) {
        match (message, &mut self.peer) {
            (Message::Greeting(greeting), peer) => {
                let new = (greeting.skis, greeting.look);
                let made = |(_, skis, look): (f64, SkiPreset, Look)| (skis, look) == new;
                let same = self.dressed.is_some_and(made);
                let may = self.dressed.is_none_or(|(at, ..)| now - at >= CHANGE);
                if !same && may {
                    self.dressed = Some((now, new.0, new.1));
                }
                if (same || may) && !(same && self.own_clothes) {
                    // Otherwise it will be said again.
                    self.own_clothes = true;
                    self.partner.wear(greeting.look);
                }
                if (peer.as_ref()).is_some_and(|p| p.greeting.world != greeting.world) {
                    self.tracks.part();
                }
                let away = peer.as_ref().is_none_or(|p| p.away);
                let lobby_at = peer
                    .as_ref()
                    .filter(|p| p.greeting.world == greeting.world)
                    .and_then(|p| p.lobby_at);
                *peer = Some(Peer {
                    greeting: *greeting,
                    away,
                    lobby_at,
                });
            }
            // The greeting was dropped while this game did not look. It comes again.
            (_, None) => {}
            (Message::Away, Some(peer)) => {
                peer.away = true;
                peer.lobby_at = None;
                self.partner.leave();
            }
            (Message::Have(have), Some(_)) => {
                if self.same_world(world) {
                    self.tracks.told(have, now);
                }
            }
            (Message::Cuts(cuts), Some(_)) => {
                if self.same_world(world) {
                    self.tracks.hear(cuts, &*game.ride.hill, now);
                }
            }
            (Message::Skier(moment), Some(peer)) => {
                peer.away = false;
                let skis = (self.dressed.filter(|_| self.own_clothes)).map(|(_, skis, _)| skis);
                if let Some(skis) = skis.filter(|_| self.same_world(world)) {
                    let place = Trace::new(&moment, now);
                    if self.partner.hear(*moment, skis, now) {
                        self.tracks.seen(place);
                    }
                }
            }
        }
    }

    /// Snow that the other skier has thrown since the last picture.
    pub(super) fn spray(&mut self, game: &GameSession, world: u64) -> Vec<(f64, Thrown)> {
        let Some((peer, s)) = self.peer.as_ref().zip(self.partner.whole()) else {
            return vec![];
        };
        if !self.same_world(world) {
            return vec![];
        }
        let Some(sim) = game.ride.sim() else {
            return vec![];
        };
        let (snow, eye) = ((&*game.ride.hill, &sim.snow), game.last_view.eye);
        let time = game.last_snapshot.time;
        self.spray.throw(s, peer.greeting.skis, snow, eye, time)
    }
}
