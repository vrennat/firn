//! Company on groomed runs. Solo practice partners ski their own 1 kHz
//! simulation. Background traffic is visual only, including every local
//! on the shared mountain. Only the shell combines them with real players.

mod guide;
mod traffic;
mod worker;
use std::sync::Arc;
use traffic::Passer;
use worker::Worker;

use super::{CAPACITY, GameSession, Mode, Partner, Screen, Shown, spray::Spray};
use crate::{
    character::{draw::Fitting, look::presets},
    cuts::{Cut, Recorder, Strip},
    ride::{Hill, Ride},
    settings::LocalSkiers,
};
use firn_sim::{
    sim::{Sim, Spawn},
    snapshot::{SimEvent, Snapshot},
    snow::Thrown,
};
use glam::{DVec2, Vec3Swizzles};
use guide::{Guide, Neighbour, Piste, Style, styles};

/// Match the 20 Hz guest track recorder, independently of rendering.
const CUT_INTERVAL: u64 = 50;

struct Skier {
    sim: Box<Sim>,
    guide: Guide,
    cuts: Recorder,
    last: Option<Cut>,
    start: u64,
    events: Vec<SimEvent>,
    tracks: Vec<Strip>,
}

impl Skier {
    fn new(hill: &Hill, player: &Sim, style: Style, at: usize, spawn: Spawn, start: u64) -> Self {
        let mut setup = player.setup;
        setup.ski = style.skis;
        let mut sim = Box::new(Sim::with_tuning(
            &**hill,
            spawn,
            setup,
            player.skier.tune.clone(),
        ));
        sim.snow = player.snow.clone();
        Self {
            sim,
            guide: Guide::new(style, at),
            cuts: Recorder::default(),
            last: None,
            start,
            events: Vec::new(),
            tracks: Vec::new(),
        }
    }

    fn ski(&mut self, through: u64, piste: &Piste, hill: &Hill, others: &[Neighbour]) {
        while self.start + self.sim.snapshot().tick < through {
            let input = self.guide.drive(&self.sim, hill, piste, others);
            self.sim.step(&**hill, &input);
            let s = self.sim.snapshot();
            self.events.extend_from_slice(&s.events);
            if !s.tick.is_multiple_of(CUT_INTERVAL) {
                continue;
            }
            self.cuts.observe(&self.sim, &**hill, 0, 0, false);
            for mut cut in self.cuts.cuts.drain(..) {
                cut.hold(&**hill);
                self.tracks
                    .extend(cut.since(self.last, self.guide.style.skis));
                self.last = Some(cut);
            }
        }
        // Their own particles have already deposited in their simulation.
        // The guest's spray and trail are reconstructed on this machine.
        self.sim.spray.drain_new();
        self.sim.marks.drain();
    }
}

struct SkierSlot {
    style: Style,
    skier: Option<Box<Skier>>,
    next: u64,
    visits: usize,
    partner: Partner,
    spray: Spray,
    tracks: Vec<Strip>,
}

impl SkierSlot {
    fn new(style: Style) -> Self {
        let mut partner = Partner::default();
        partner.wear(presets()[style.look].look);
        Self {
            style,
            skier: None,
            next: style.delay,
            visits: 0,
            partner,
            spray: Spray::default(),
            tracks: Vec::new(),
        }
    }

    fn arrive(
        &mut self,
        ride: &Ride,
        piste: &Piste,
        at: usize,
        tick: u64,
        from_start: bool,
        mixed: bool,
        occupied: &[Option<DVec2>],
    ) {
        if self.skier.is_some() || tick < self.next || self.partner.at().is_some() {
            return;
        }
        self.next = tick + 1500;
        let Some((k, spawn, pilot)) = piste.start(
            &ride.hill,
            at,
            self.style,
            from_start && self.visits == 0 && tick <= self.style.delay + 500,
            ride.snapshot(),
            mixed,
            occupied,
        ) else {
            return;
        };
        let Some(player) = ride.sim() else {
            return;
        };
        self.partner = Partner::default();
        let looks = presets();
        let look = looks[(self.style.look + 3 * self.visits) % looks.len()].look;
        self.partner.wear(look);
        self.visits += 1;
        self.spray = Spray::default();
        self.skier = Some(Box::new(Skier::new(
            &ride.hill, player, pilot, k, spawn, tick,
        )));
    }

    fn advance(&mut self, hill: &Hill, piste: &Piste, tick: u64, others: &[Neighbour]) {
        if let Some(skier) = &mut self.skier {
            skier.ski(tick, piste, hill, others);
        }
    }

    fn receive(&mut self, piste: &Piste, tick: u64, player: &Snapshot, passed: bool) {
        let Some(skier) = &mut self.skier else {
            return;
        };
        std::mem::swap(&mut self.tracks, &mut skier.tracks);
        let s = skier.sim.snapshot();
        let gap = s.com.distance(player.com);
        // Finish the line, or make room for a new skier once this one
        // has skied out of range. Never join the two sets of tracks.
        if passed || skier.guide.finished(s, piste) || gap > 155. {
            self.partner.leave();
            self.skier = None;
            self.next = tick
                + if passed {
                    500
                } else if gap > 110. {
                    2300
                } else {
                    8500
                };
        }
    }
}

struct Group {
    piste: Arc<Piste>,
    workers: Vec<Worker>,
    skiers: Vec<SkierSlot>,
    traffic: Vec<Passer>,
    terrace: bool,
    at: usize,
    from_start: bool,
    clock: u64,
    last: u64,
}

impl Group {
    fn new(
        ride: &Ride,
        drop: usize,
        mode: LocalSkiers,
        selected: bool,
        shared: bool,
    ) -> Option<Self> {
        let piste = Arc::new(Piste::for_run(&ride.hill, drop)?);
        let at = piste.nearest(ride.snapshot().com.xz(), None);
        let spawn = ride.spawn();
        let start = glam::DVec2::new(spawn.x, spawn.z);
        let pilots = if shared { &[][..] } else { styles(mode) };
        let alderhorn = ride.place() == firn_world::HOME;
        Some(Self {
            workers: Worker::for_group(pilots.len(), &piste),
            terrace: alderhorn && drop == 0,
            traffic: if alderhorn && !cfg!(target_arch = "wasm32") {
                Passer::group(mode, shared)
            } else {
                Vec::new()
            },
            from_start: selected && ride.snapshot().com.xz().distance(start) < 6.,
            piste,
            at,
            skiers: pilots.iter().copied().map(SkierSlot::new).collect(),
            clock: 0,
            last: ride.snapshot().tick,
        })
    }

    fn step(&mut self, ride: &mut Ride) {
        let player = ride.snapshot();
        let elapsed = player.tick.saturating_sub(self.last);
        // Place the group before the first frame of a drop. Later
        // arrivals wait until time advances, including while paused.
        if elapsed == 0 && !(self.clock == 0 && player.tick <= 50) {
            return;
        }
        self.last = player.tick;
        let from = self.clock;
        self.clock += elapsed;
        self.at = self.piste.nearest(player.com.xz(), Some(self.at));
        if self.piste.distance(player.com.xz(), self.at) > 28. {
            self.at = self.piste.nearest(player.com.xz(), None);
        }
        if self.skiers.is_empty() {
            return;
        }
        let mixed = self.skiers.len() > 1;
        let distance = self.piste.distance(player.com.xz(), self.at);
        if distance < 16.
            || (mixed
                && distance < 28.
                && ride
                    .hill
                    .world()
                    .is_some_and(|w| w.groomed(player.com.x, player.com.z)))
        {
            // Reserve both fading skiers and those joining on this frame.
            let mut occupied = [None; 3];
            for (place, slot) in occupied.iter_mut().zip(&self.skiers) {
                *place = slot.partner.at().map(|at| at.xz());
            }
            for (i, slot) in self.skiers.iter_mut().enumerate() {
                slot.arrive(
                    ride,
                    &self.piste,
                    self.at,
                    from,
                    self.from_start,
                    mixed,
                    &occupied,
                );
                if let (Some(place), Some(skier)) = (occupied.get_mut(i), &slot.skier) {
                    *place = Some(skier.sim.snapshot().com.xz());
                }
            }
        }
        // Every pilot sees the same instant. Nobody knows the input or
        // next position of whoever happens to ski first in this frame.
        let mut heads = [None; 3];
        for (place, slot) in heads.iter_mut().zip(&self.skiers) {
            *place = slot
                .skier
                .as_ref()
                .map(|b| b.guide.signal(b.sim.snapshot()));
        }
        let hill = &ride.hill;
        let piste = &self.piste;
        let clock = self.clock;
        let own = Neighbour::from(player);
        for (i, slot) in self.skiers.iter_mut().enumerate() {
            let mut traffic = [own; 3];
            let mut count = 1;
            for (j, head) in heads.iter().enumerate() {
                if let Some(at) = head
                    && i != j
                {
                    traffic[count] = *at;
                    count += 1;
                }
            }
            if let Some(worker) = self.workers.get_mut(i) {
                worker.begin(slot, hill, clock, traffic, count);
            }
            // This also covers a worker that couldn't accept its skier.
            slot.advance(hill, piste, clock, &traffic[..count]);
        }
        for (worker, slot) in self.workers.iter_mut().zip(&mut self.skiers) {
            worker.finish(slot);
        }
        for slot in &mut self.skiers {
            let passed = mixed
                && slot
                    .skier
                    .as_ref()
                    .is_some_and(|skier| piste.passed(self.at, player, skier.sim.snapshot()));
            slot.receive(piste, clock, player, passed);
        }
        for slot in &mut self.skiers {
            // Only the existing solo pilots press the skier's snow and tape.
            ride.follow(slot.tracks.drain(..).map(|s| (s, true)));
        }
    }
}

/// The start, snow and nearby piste identify this group. A reset never
/// splices a guest pose from the last mountain into the new one.
#[derive(Default)]
pub struct Locals {
    key: Option<(u64, u64, usize, LocalSkiers, bool)>,
    group: Option<Group>,
}

impl Locals {
    // A summit skier can reach Bell House or cut onto Copper Road without
    // selecting another drop. Use the sparse map paths for discovery. The
    // pilots still follow the metre-spaced line on the actual snow.
    fn piste(&self, game: &GameSession) -> Option<usize> {
        use crate::game::places::LineKind;
        let drop = game.settings.drop_index;
        if game.ride.place() != firn_world::HOME {
            return Some(drop);
        }
        let place = game.mapped_place();
        if matches!(place.line_kinds.get(drop)?, LineKind::Race | LineKind::Park) {
            return None;
        }
        let player = game.ride.snapshot().com.xz();
        let old = self.key.map(|(_, _, i, _, _)| i);
        // The station and bowl exits are uphill of the first map sample.
        if player.distance_squared(place.lines[0].1[0]) < 60. * 60. {
            return Some(0);
        }
        let mut nearest = None;
        let mut distance = 32. * 32.;
        let mut keep = None;
        for (i, kind) in place.line_kinds.iter().enumerate() {
            if *kind != LineKind::Groomed {
                continue;
            }
            for &point in &place.lines[i].1 {
                let d = point.distance_squared(player);
                if d < distance {
                    distance = d;
                    nearest = Some(i);
                }
                // Crossing two piste centrelines should not replace the
                // group in front of the player at every crossing.
                if Some(i) == old && d < 16. * 16. {
                    return old;
                }
                // Let skiers leave the scene naturally on a shortcut.
                if Some(i) == old && d < 160. * 160. {
                    keep = Some(i);
                }
            }
        }
        nearest.or(keep)
    }

    pub fn frame(&mut self, game: &mut GameSession, fit: impl Fn(usize) -> Fitting) -> Vec<Shown> {
        if game.lobby.shared || game.company.is_some() {
            *self = Self::default();
            return Vec::new();
        }
        self.draw(game, fit, 0)
    }

    /// Network visitors retain their exact indices (including fading holes).
    /// Fit locals from the far end of the existing renderer budget so an
    /// arrival never moves a neighbour or takes their clothes.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn shared(
        &mut self,
        game: &mut GameSession,
        seat: Option<u8>,
        visitors: &mut Vec<Shown>,
        fit: impl Fn(usize) -> Fitting,
    ) {
        if !game.lobby.shared
            || !seat.is_some_and(|n| (1..=CAPACITY).contains(&usize::from(n)))
            || seat != game.lobby.seat
            || game.ride.place() != firn_world::HOME
            || game.settings.weather_index != 0
            || game.ride.began_with_playback()
            || visitors.len() >= CAPACITY - 1
        {
            *self = Self::default();
            return;
        }
        let local = self.draw(game, |i| fit(CAPACITY - i), visitors.len());
        if local.iter().any(|s| s.fade > 0.) {
            let mut empty = local[0].clone();
            empty.pose = Default::default();
            empty.fade = 0.;
            let before = CAPACITY - 1 - local.len();
            debug_assert!(visitors.len() <= before);
            visitors.resize(before, empty);
            visitors.extend(local.into_iter().rev());
        }
    }

    fn draw(
        &mut self,
        game: &mut GameSession,
        fit: impl Fn(usize) -> Fitting,
        reserved: usize,
    ) -> Vec<Shown> {
        let mode = game.settings.local_skiers;
        let shared = game.lobby.shared;
        let live = game.screen == Screen::Skiing && !game.scout_from_overview;
        let paused = game.screen.pauses_run();
        let enabled = mode != LocalSkiers::Off
            && (live || paused)
            && game.ride.sim().is_some()
            && !game.ride.is_playing_back()
            && game.expedition.is_none()
            && game.race.on().is_none();
        let key = enabled.then(|| self.piste(game)).flatten().map(|drop| {
            (
                game.ride.start().0,
                game.ride.snow_age(),
                drop,
                mode,
                shared,
            )
        });
        // Hold-to-return and a pin jump travel in the input stream.
        // They leave the recording and the public start id intact.
        let jumped = self
            .group
            .as_ref()
            .is_some_and(|g| g.last != game.ride.snapshot().tick)
            && game.last_snapshot.events.contains(&SimEvent::Restart);
        if self.key != key || jumped {
            if self.group.as_ref().is_some_and(|g| !g.skiers.is_empty()) {
                game.ride.part_seat(0);
            }
            self.key = key;
            self.group = key.and_then(|(_, _, drop, m, shared)| {
                Group::new(
                    &game.ride,
                    drop,
                    m,
                    game.settings.drop_index == drop,
                    shared,
                )
            });
        }
        let Some(group) = &mut self.group else {
            return Vec::new();
        };
        if live {
            group.step(&mut game.ride);
        }
        let eye = game.last_view.eye;
        let own = if game.camera.mode == Mode::Scout {
            eye
        } else {
            game.last_snapshot.com
        };
        let now = group.clock as f64 * 0.001;
        let fade_arrivals = !group.traffic.is_empty();
        let mut shown: Vec<_> = group
            .skiers
            .iter_mut()
            .enumerate()
            .map(|(i, slot)| {
                let p = &mut slot.partner;
                p.animator.fitting = fit(i + 1);
                p.wind(game.ride.air(), eye);
                if live {
                    if let Some(skier) = &mut slot.skier {
                        p.local(
                            skier.sim.snapshot(),
                            &mut skier.events,
                            now,
                            &*game.ride.hill,
                        );
                    } else {
                        p.step(now, &*game.ride.hill);
                    }
                }
                // Occupy a stable renderer slot even when fading behind
                // the camera. The next skier never borrows this one's clothes.
                let mut drawn = p.shown(eye, own).unwrap_or_else(|| p.hidden());
                if fade_arrivals
                    && let Some(skier) = &slot.skier
                    && (skier.start > 0 || !group.from_start)
                {
                    drawn.fade *= (skier.sim.snapshot().tick as f32 / 600.).min(1.);
                }
                drawn
            })
            .collect();
        if group.traffic.is_empty() {
            return shown;
        }

        let player = game.ride.snapshot().com;
        let mut occupied = Vec::with_capacity(CAPACITY + group.traffic.len());
        if shared {
            occupied.extend(
                game.lobby
                    .locations
                    .iter()
                    .filter(|p| p.distance_squared(player) < 155. * 155.)
                    .map(|p| p.xz()),
            );
        }
        let room = (CAPACITY - 1).saturating_sub(reserved);
        // A real skier takes priority, with extra room for a nearby one.
        let people = if shared {
            game.lobby.locations.len()
        } else {
            0
        };
        let wanted = group
            .traffic
            .len()
            .saturating_sub(people + occupied.len())
            .min(room);
        occupied.push(player.xz());
        occupied.extend(
            group
                .skiers
                .iter()
                .filter_map(|s| s.partner.at().map(|p| p.xz())),
        );
        for (i, skier) in group.traffic.iter_mut().enumerate() {
            if i >= room {
                skier.yield_slot();
                continue;
            }
            if live {
                skier.step(
                    game,
                    &group.piste,
                    group.terrace,
                    group.at,
                    group.clock,
                    i < wanted,
                    &occupied,
                    fit(shown.len() + 1),
                );
            }
            let (fade, pose) = skier.snapshot();
            if fade > 0. {
                occupied.push(pose.com.xz());
            }
            shown.push(skier.shown(eye, own));
        }
        shown
    }

    pub fn nearby(&self) -> impl Iterator<Item = (f64, &Snapshot)> {
        self.group.iter().flat_map(|g| {
            g.skiers
                .iter()
                .map(|s| s.partner.snapshot())
                .chain(g.traffic.iter().map(Passer::snapshot))
        })
    }

    pub fn spray(&mut self, game: &GameSession, out: &mut Vec<(f64, Thrown)>) {
        let Some(group) = &mut self.group else {
            return;
        };
        if game.screen != Screen::Skiing {
            return;
        }
        let Some(sim) = game.ride.sim() else {
            return;
        };
        for slot in &mut group.skiers {
            if let Some(s) = slot.partner.whole() {
                out.extend(slot.spray.throw(
                    s,
                    slot.style.skis,
                    (&*game.ride.hill, &sim.snow),
                    game.last_view.eye,
                    game.last_snapshot.time,
                ));
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
