//! Company on groomed runs. Solo practice partners ski their own 1 kHz
//! simulation. Timetabled skiers use the same physics after contact,
//! locally even on the shared mountain.

mod guide;
mod laps;
mod traffic;
mod worker;
pub(crate) use laps::{PARTIES as CABIN_PARTIES, aboard};
use std::sync::Arc;
use traffic::{Passer, Space};
use worker::Worker;

use super::{CAPACITY, GameSession, Mode, Partner, Screen, Shown, contact, spray::Spray};
use crate::{
    character::{draw::Fitting, look::presets},
    cuts::{Cut, Recorder, Strip},
    ride::{Hill, Ride},
};
use firn_sim::{
    sim::{Bump, Sim, Spawn},
    snapshot::{SimEvent, Snapshot},
    snow::Thrown,
};
use glam::{DVec2, Vec3Swizzles};
use guide::{Guide, Neighbour, Piste, Style, styles};
use serde::{Deserialize, Serialize};

/// Solo practice partners and the number of background skiers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LocalSkiers {
    #[default]
    Off,
    Learner,
    Cruiser,
    Racer,
    Mixed,
    Quiet,
    Busy,
}

impl LocalSkiers {
    /// The public mountain has one timetable, regardless of solo preferences.
    pub(crate) fn on_mountain(self, shared: bool) -> Self {
        if shared && self != Self::Off {
            Self::Mixed
        } else {
            self
        }
    }

    fn shows(self, index: usize) -> bool {
        match self {
            Self::Off => false,
            Self::Quiet => index < 2,
            Self::Mixed => index < 5,
            Self::Busy => true,
            Self::Learner => index == 5,
            Self::Cruiser => index == 6,
            Self::Racer => index == 7,
        }
    }

    pub(crate) fn has_traffic(self) -> bool {
        matches!(self, Self::Quiet | Self::Mixed | Self::Busy)
    }

    /// Browsers run every skier on the main thread.
    pub const fn at_first() -> Self {
        if cfg!(target_arch = "wasm32") {
            Self::Off
        } else {
            Self::Mixed
        }
    }
}

/// Match the 20 Hz guest track recorder, independently of rendering.
const CUT_INTERVAL: u64 = 50;

struct Skier {
    sim: Box<Sim>,
    meeting: contact::Crossing,
    bump: Option<Bump>,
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
            meeting: contact::Crossing::default(),
            bump: None,
            guide: Guide::new(style, at),
            cuts: Recorder::default(),
            last: None,
            start,
            events: Vec::new(),
            tracks: Vec::new(),
        }
    }

    fn ski(
        &mut self,
        through: u64,
        piste: &Piste,
        hill: &Hill,
        others: &[Neighbour],
        record: bool,
    ) {
        while self.start + self.sim.snapshot().tick < through {
            let input = self.guide.drive(&self.sim, hill, piste, others);
            self.sim.step_with_bump(&**hill, &input, self.bump.take());
            let s = self.sim.snapshot();
            self.events.extend_from_slice(&s.events);
            if !record || !s.tick.is_multiple_of(CUT_INTERVAL) {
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
    // A pilot that skied while the player advanced must still signal its
    // starting position to arrivals and the pilots making decisions now.
    before_glide: Option<Neighbour>,
    style: Style,
    skier: Option<Box<Skier>>,
    next: u64,
    visits: usize,
    departure: Option<f64>,
    partner: Partner,
    spray: Spray,
    tracks: Vec<Strip>,
}

impl SkierSlot {
    fn new(style: Style) -> Self {
        let mut partner = Partner::default();
        partner.wear(presets()[style.look].look);
        Self {
            before_glide: None,
            style,
            skier: None,
            next: style.delay,
            visits: 0,
            departure: None,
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
        let descent = if mixed && let Some(laps) = &piste.laps {
            let Some(d) = laps.passing(
                self.style.look,
                self.style.speed,
                ride.snapshot().time,
                at as f64 + if tick == 0 { 44. } else { guide::ARRIVAL + 40. },
            ) else {
                return;
            };
            if self.departure == Some(d.start) || d.along < 0. {
                return;
            }
            Some(d)
        } else {
            None
        };
        let Some((k, spawn, pilot)) = piste.start(
            &ride.hill,
            at,
            self.style,
            from_start && self.visits == 0 && tick <= self.style.delay + 500,
            ride.snapshot(),
            mixed,
            occupied,
            descent.map(|d| d.along as usize),
        ) else {
            return;
        };
        self.departure = descent.map(|d| d.start);
        let Some(player) = ride.sim() else {
            return;
        };
        self.partner = Partner::default();
        let looks = presets();
        let look = if self.departure.is_some() {
            let jacket =
                (piste.laps.as_ref()).map_or(self.style.look, |l| l.jacket(self.style.look));
            looks[jacket].look
        } else {
            looks[(self.style.look + 3 * self.visits) % looks.len()].look
        };
        self.partner.wear(look);
        self.visits += 1;
        self.spray = Spray::default();
        self.skier = Some(Box::new(Skier::new(
            &ride.hill, player, pilot, k, spawn, tick,
        )));
    }

    fn advance(&mut self, hill: &Hill, piste: &Piste, tick: u64, others: &[Neighbour]) {
        if let Some(skier) = &mut self.skier {
            skier.ski(tick, piste, hill, others, true);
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
        if passed || skier.guide.finished(s, piste) || gap > guide::DEPARTURE {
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
        // In parks keep practice pilots off the features. Passers check
        // both their current line and the approach for rails and lips.
        let pilots = if shared || piste.park {
            &[][..]
        } else {
            styles(mode)
        };
        let alderhorn = ride.place() == firn_world::HOME;
        // On Horseshoe there is no safe side lane through the jump fields.
        let horseshoe = ride.place() == "horseshoe" && !shared && !piste.park;
        let mut traffic = Vec::new();
        if (alderhorn || horseshoe) && !cfg!(target_arch = "wasm32") {
            traffic = Passer::group(mode, shared, piste.park, piste.traffic_laps());
            if horseshoe {
                for skier in &mut traffic {
                    skier.narrow_line();
                }
            }
        }
        Some(Self {
            workers: Worker::for_group(pilots.len(), &piste),
            terrace: alderhorn && drop == 0,
            traffic,
            from_start: selected && ride.snapshot().com.xz().distance(start) < 6.,
            piste,
            at,
            skiers: pilots.iter().copied().map(SkierSlot::new).collect(),
            clock: 0,
            last: ride.snapshot().tick,
        })
    }

    fn step(&mut self, ride: &mut Ride, jumped: bool) {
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
                    *place = Some(
                        slot.before_glide
                            .map_or_else(|| skier.sim.snapshot().com.xz(), |n| n.at),
                    );
                }
            }
        }
        // Every pilot sees the same instant. Nobody knows the input or
        // next position of whoever happens to ski first in this frame.
        let mut heads = [None; 3];
        for (place, slot) in heads.iter_mut().zip(&self.skiers) {
            *place = slot.before_glide.or_else(|| {
                slot.skier
                    .as_ref()
                    .map(|b| b.guide.signal(b.sim.snapshot()))
            });
        }
        let hill = &ride.hill;
        let piste = &self.piste;
        let clock = self.clock;
        let own = Neighbour::from(player);
        for (i, slot) in self.skiers.iter_mut().enumerate() {
            // A pause can put off this meeting until a later frame.
            // In that case there are more ticks left to ski.
            if slot.before_glide.take().is_some()
                && slot
                    .skier
                    .as_ref()
                    .is_some_and(|s| s.start + s.sim.snapshot().tick == clock)
            {
                continue;
            }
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
            if let Some(skier) = &mut slot.skier {
                // After all workers return, both trajectories cover the
                // same interval. A new pilot can first finish fading in.
                let s = skier.sim.snapshot();
                let body = (!jumped && s.tick >= 600).then(|| contact::Body::at(s, 0.));
                if let Some(hit) = skier.meeting.step(ride.snapshot(), ride.start().0, body)
                    && ride.bump(hit)
                {
                    skier.bump = Some(hit.opposite());
                }
            }
            // Only the existing solo pilots press the skier's snow and tape.
            ride.follow(slot.tracks.drain(..).map(|s| (s, true)));
        }
    }
}

/// Independent skiers belong to their slope. Practice partners belong
/// to a particular start. Both leave when the mountain or snow changes.
#[derive(Default)]
pub struct Locals {
    key: Option<(u64, u64, usize, LocalSkiers, bool)>,
    group: Option<Group>,
}

impl Locals {
    /// Both joins belong to the frame just drawn, as does its CPU time.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn take_wait(&mut self) -> f64 {
        let Some(group) = &mut self.group else {
            return 0.;
        };
        group
            .workers
            .iter_mut()
            .map(|w| std::mem::take(&mut w.waited).as_secs_f64())
            .sum()
    }

    /// Between two steering decisions a pilot already knows every input.
    /// Do just those intervals alongside the player, never predict an input
    /// or advance into the following frame. A decision still uses the new
    /// player position and all other pilots' old positions in Group::step.
    pub(crate) fn begin_glide(&mut self, ride: &Ride, dt: f64) {
        let Some(group) = &mut self.group else {
            return;
        };
        let Some((ground, age, _, mode, false)) = self.key else {
            return;
        };
        let current = if ride.hill.world().is_some() && mode.has_traffic() {
            ride.ground()
        } else {
            ride.start().0
        };
        if group.workers.is_empty()
            || ride.is_playing_back()
            || group.last != ride.snapshot().tick
            || ground != current
            || age != ride.snow_age()
        {
            return;
        }
        let ticks = ride.frame_ticks(dt) as u64;
        if ticks == 0 {
            return;
        }
        let through = group.clock + ticks;
        for (worker, slot) in group.workers.iter_mut().zip(&mut group.skiers) {
            let Some(skier) = &slot.skier else {
                continue;
            };
            if skier.start + skier.guide.next < through {
                continue;
            }
            let head = skier.guide.signal(skier.sim.snapshot());
            worker.begin(slot, &ride.hill, through, [Neighbour::default(); 3], 0);
            if slot.skier.is_none() {
                slot.before_glide = Some(head);
            }
        }
    }

    /// Return all hill references before the session can change the snow.
    pub(crate) fn end_glide(&mut self) {
        if let Some(group) = &mut self.group {
            for (worker, slot) in group.workers.iter_mut().zip(&mut group.skiers) {
                worker.finish(slot);
            }
        }
    }

    // A summit skier can reach Bell House or cut onto Copper Road without
    // selecting another drop. Use the sparse map paths for discovery. The
    // pilots still follow the metre-spaced line on the actual snow.
    fn piste(&self, game: &GameSession) -> Option<usize> {
        use crate::game::places::LineKind;
        let drop = game.settings.run.drop_index;
        if game.ride.place() != firn_world::HOME {
            return Some(drop);
        }
        let place = game.mapped_place();
        if *place.line_kinds.get(drop)? == LineKind::Race {
            return None;
        }
        let player = game.ride.snapshot().com.xz();
        // Several groomers cross the park or share its runout. Keep the
        // park's passing skiers while the rider stays in that lane.
        if place.line_kinds[drop] == LineKind::Park
            && place.lines[drop]
                .1
                .iter()
                .any(|p| p.distance_squared(player) < 42. * 42.)
        {
            return Some(drop);
        }
        let old = self.key.map(|(_, _, i, _, _)| i);
        // The station and bowl exits are uphill of the first map sample.
        if player.distance_squared(place.lines[0].1[0]) < 60. * 60. {
            return Some(0);
        }
        let mut nearest = None;
        let mut distance = 32. * 32.;
        let mut keep = None;
        for (i, kind) in place.line_kinds.iter().enumerate() {
            if !matches!(kind, LineKind::Groomed | LineKind::Park) {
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
        self.draw(game, fit, 0, game.ride.snapshot().time)
    }

    /// Network visitors retain their exact indices (including fading holes).
    /// Fit locals from the far end of the existing renderer budget so an
    /// arrival never moves a neighbour or takes their clothes.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn shared(
        &mut self,
        game: &mut GameSession,
        seat: Option<u8>,
        mountain_time: f64,
        visitors: &mut Vec<Shown>,
        fit: impl Fn(usize) -> Fitting,
    ) {
        if !game.lobby.shared
            || !seat.is_some_and(|n| (1..=CAPACITY).contains(&usize::from(n)))
            || seat != game.lobby.seat
            || game.ride.place() != firn_world::HOME
            || game.settings.run.weather_index != 0
            || game.ride.began_with_playback()
            || visitors.len() >= CAPACITY - 1
        {
            *self = Self::default();
            return;
        }
        let local = self.draw(game, |i| fit(CAPACITY - i), visitors.len(), mountain_time);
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
        mountain_time: f64,
    ) -> Vec<Shown> {
        let shared = game.lobby.shared;
        let mode = game.settings.local_skiers.on_mountain(shared);
        let live = game.screen == Screen::Skiing && !game.scout_from_overview;
        let paused = game.screen.pauses_run();
        let enabled = mode != LocalSkiers::Off
            && (live || paused)
            && game.ride.sim().is_some()
            && !game.ride.is_playing_back()
            && game.expedition.is_none()
            && game.race.on().is_none();
        let independent = game.ride.hill.world().is_some() && mode.has_traffic();
        let key = enabled.then(|| self.piste(game)).flatten().map(|drop| {
            (
                if independent {
                    game.ride.ground()
                } else {
                    game.ride.start().0
                },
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
        if self.key != key || (jumped && !independent) {
            if self.group.as_ref().is_some_and(|g| !g.skiers.is_empty()) {
                game.ride.part_seat(0);
            }
            self.key = key;
            self.group = key.and_then(|(_, _, drop, m, shared)| {
                Group::new(
                    &game.ride,
                    drop,
                    m,
                    game.settings.run.drop_index == drop,
                    shared,
                )
            });
        }
        let Some(group) = &mut self.group else {
            return Vec::new();
        };
        if live {
            group.step(&mut game.ride, jumped);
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
                        p.step(now, &*game.ride.hill, None);
                    }
                }
                // A stable slot keeps the next skier from borrowing this one's clothes.
                let mut drawn = p.shown(eye, own).unwrap_or_else(|| p.hidden());
                if let Some(skier) = &slot.skier
                    && (skier.start > 0 || !group.from_start)
                {
                    let s = skier.sim.snapshot();
                    if s.com.distance_squared(game.ride.snapshot().com) > 200. * 200. {
                        drawn.fade *= (s.tick as f32 / 1200.).min(1.);
                    } else if fade_arrivals {
                        drawn.fade *= (s.tick as f32 / 600.).min(1.);
                    }
                }
                drawn
            })
            .collect();
        if group.traffic.is_empty() {
            return shown;
        }

        // Keep the first few turns clear on a solo drop. Traffic
        // keeps moving on the mountain clock while out of view.
        let opening = group.from_start && !group.skiers.is_empty() && group.clock < 3500;
        let player = game.ride.snapshot().com;
        let mut occupied = Vec::with_capacity(shown.len() + group.traffic.len());
        let room = (CAPACITY - 1).saturating_sub(reserved);
        // A real skier takes priority, with extra room for a nearby one.
        let people = if shared {
            let locations = &game.lobby.locations;
            locations.len()
                + locations
                    .iter()
                    .filter(|p| p.distance_squared(player) < 155. * 155.)
                    .count()
        } else {
            0
        };
        let wanted = group.traffic.len().saturating_sub(people).min(room);
        occupied.extend(
            group.skiers.iter().zip(&shown).filter_map(|(s, body)| {
                s.partner.at().map(|p| Space(p.xz(), f64::from(body.fade)))
            }),
        );
        // New arrivals are barely visible. Share the cost of settling
        // their hair even when a whole party arrives in one frame.
        let mut budget = 24;
        for (i, skier) in group.traffic.iter_mut().enumerate() {
            // Filter the public roster only when presenting it. All
            // passers yield to the same neighbours regardless of this setting.
            skier.visible = !shared || game.settings.local_skiers.shows(i);
            if i >= room {
                skier.yield_slot();
                continue;
            }
            if live {
                *skier.settle_budget() = budget;
                skier.step(
                    game,
                    &group.piste,
                    group.terrace,
                    group.at,
                    group.clock,
                    mountain_time,
                    !opening && i < wanted,
                    &occupied,
                    fit(shown.len() + 1),
                );
                budget = *skier.settle_budget();
                skier.meet(&mut game.ride, &group.piste, group.clock, jumped);
            }
            let (fade, pose) = skier.snapshot();
            if fade > 0. {
                occupied.push(Space(pose.com.xz(), fade));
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
                .chain(g.traffic.iter().filter(|p| p.visible).map(Passer::snapshot))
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
