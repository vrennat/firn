//! Per-run finish goal crossing detection and non-blocking arrival feedback.
//!
//! Mirrors [`crate::game::race::RaceDay`]: caches the hill's [`FinishGoal`]s once
//! per ground change so simulation ticks can observe crossings without borrowing
//! `Ride`, cleanly handling shared finishes, mid-route pass-throughs, retries,
//! pins, restarts, lifts and races without forcing the skier to stop.

use crate::{game::stats::RunStats, ride::Ride};
use firn_sim::snapshot::{SimEvent, SkierMode, Snapshot};
use firn_world::{FinishGoal, GoalKind};
use glam::DVec3;

/// How long the non-blocking arrival card stays visible after crossing, s.
pub const ARRIVAL_SECS: f32 = 4.5;
/// Distance uphill required before an already-crossed finish can re-arm without a restart, m.
const REARM_UPHILL_M: f64 = 40.0;
/// Distance uphill required to clear a crashed/missed finish notice so the rider can retry clean, m.
const REARM_FAULT_M: f64 = 6.0;
/// Implied speed above which a move over >8 m is treated as a teleport/rewind discontinuity, m/s.
const TELEPORT_SPEED_MPS: f64 = 120.0;
/// Max time after last upright tick that a direct finish-support collision counts as finishing, s.
const SUPPORT_CRASH_WINDOW_S: f64 = 0.25;
/// Max horizontal distance from a support at the last upright tick to treat a support hit as
/// approaching from the run (rejects earlier unrelated falls tumbling into a pylon), m.
const SUPPORT_APPROACH_MAX_M: f64 = 4.5;

/// Outcome of crossing a finish portal or its finish plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArrivalOutcome {
    /// Clean upright (or airborne) crossing through the finish portal.
    Complete,
    /// Crossed the finish while crashed/down (feedback shown; does not count as a win).
    Crashed,
    /// Passed the active run's finish plane wide of the portal opening (does not count as a win).
    Missed,
}

/// Snapshot of a finish crossing or fault for non-blocking HUD presentation.
#[derive(Clone, Debug, PartialEq)]
pub struct Arrival {
    pub goal_id: usize,
    pub destination: String,
    pub run_name: String,
    pub kind: GoalKind,
    pub is_target: bool,
    pub outcome: ArrivalOutcome,
    pub time: f64,
    pub vertical: f64,
    pub top_speed: f64,
    pub remaining: f32,
}

/// Tracks finish portal crossings during a live run.
#[derive(Clone, Debug, Default)]
pub struct FinishTracker {
    ground: u64,
    goals: Vec<FinishGoal>,
    drop_names: Vec<String>,
    last: Option<(DVec3, f64)>,
    /// Most recent upright (non-crashed) position and timestamp in the current run.
    last_upright: Option<(DVec3, f64)>,
    /// Goal IDs cleanly completed in the current run (drive celebratory portal glow).
    crossed: Vec<usize>,
    /// Goal IDs crossed while crashed or bypassed wide (prevents repeat spam, never grants a win).
    faulted: Vec<usize>,
    arrival: Option<Arrival>,
}

impl FinishTracker {
    /// Clears per-run state for a fresh drop-in, restart, pin respawn or lift unload.
    pub fn reset(&mut self) {
        self.last = None;
        self.last_upright = None;
        self.crossed.clear();
        self.faulted.clear();
        self.arrival = None;
    }

    /// Loads finish goals for the active hill whenever the ground changes.
    pub fn place(&mut self, ride: &Ride) {
        if self.ground == ride.ground() {
            return;
        }
        self.ground = ride.ground();
        self.goals.clear();
        self.drop_names.clear();
        self.reset();
        if let Some(world) = ride.hill.world() {
            self.goals = world.finishes().to_vec();
            self.drop_names = world
                .mountain()
                .drops
                .iter()
                .map(|d| d.name.clone())
                .collect();
        }
    }

    /// Advances the non-blocking arrival banner fade timer.
    pub fn tick_ui(&mut self, dt: f32) {
        if let Some(arrival) = &mut self.arrival {
            arrival.remaining -= dt;
            if arrival.remaining <= 0.0 {
                self.arrival = None;
            }
        }
    }

    /// Currently active non-blocking arrival readout, if any.
    pub fn arrival(&self) -> Option<&Arrival> {
        self.arrival.as_ref()
    }

    /// Static finish goal IDs crossed in the current run (for portal glow).
    pub fn crossed_ids(&self) -> &[usize] {
        &self.crossed
    }

    /// Observes one simulation tick for run `active_drop`.
    /// Returns `true` ONLY on a clean [`ArrivalOutcome::Complete`] crossing (triggers
    /// the arrival chime). Crashed and missed crossings populate `arrival()` with clear
    /// non-blocking feedback while returning `false` and never granting a false win.
    pub fn observe(
        &mut self,
        active_drop: usize,
        snap: &Snapshot,
        stats: &RunStats,
        race_active: bool,
    ) -> bool {
        if self.goals.is_empty() {
            return false;
        }
        let again = snap.events.iter().any(|e| matches!(e, SimEvent::Restart))
            || self.last.is_some_and(|(_, t)| snap.time < t);
        if again {
            self.reset();
        }
        let crashed = snap.mode == SkierMode::Crashed
            || snap
                .events
                .iter()
                .any(|e| matches!(e, SimEvent::Crash { .. }));
        let approach = self.last_upright;
        if !crashed {
            self.last_upright = Some((snap.com, snap.time));
        }
        let Some((prev, prev_t)) = self.last.replace((snap.com, snap.time)) else {
            return false;
        };
        // Ignore single-tick teleports (pin respawns, park rewind, lift unloads).
        let dt = (snap.time - prev_t).max(1e-3);
        let moved = prev.distance(snap.com);
        if moved > 8.0 && moved / dt > TELEPORT_SPEED_MPS {
            self.last_upright = (!crashed).then_some((snap.com, snap.time));
            return false;
        }

        // Re-arm a previously crossed or faulted portal if the skier climbs back uphill.
        let goals = &self.goals;
        self.crossed.retain(|&id| {
            goals
                .get(id)
                .is_some_and(|g| g.signed_along(snap.com) > -REARM_UPHILL_M)
        });
        self.faulted.retain(|&id| {
            goals
                .get(id)
                .is_some_and(|g| g.signed_along(snap.com) > -REARM_FAULT_M)
        });

        if race_active {
            return false;
        }

        let run_name = self
            .drop_names
            .get(active_drop)
            .map_or("Run", String::as_str);

        // 0. Direct physical contact with a finish support while approaching cleanly from
        // the run counts as completing the finish (even if the impact topples the skier),
        // without granting wins to unrelated earlier crashes that tumble into a pylon.
        let support_hit_goal = snap
            .events
            .iter()
            .filter_map(|e| match *e {
                SimEvent::ObstacleHit { position, .. } => Some(position),
                _ => None,
            })
            .find_map(|hit_pos| {
                self.goals.iter().find(|goal| {
                    let Some((up_pos, up_t)) = approach else {
                        return false;
                    };
                    let along = goal.signed_along(up_pos);
                    // A skier can edge back into a post from below at walking
                    // speed. Check direction at the contact, not just proximity.
                    !self.crossed.contains(&goal.id)
                        && !self.faulted.contains(&goal.id)
                        && !goal.is_mid_route_for(active_drop)
                        && (-6.0..0.0).contains(&along)
                        && goal.signed_along(snap.com) > along
                        && (0.0..=SUPPORT_CRASH_WINDOW_S).contains(&(snap.time - up_t))
                        && goal.support_dist_xz(up_pos) <= SUPPORT_APPROACH_MAX_M
                        && goal.is_support_hit(hit_pos)
                })
            });
        if let Some(goal) = support_hit_goal {
            let goal_id = goal.id;
            let destination = goal.label.clone();
            let kind = goal.kind;
            let is_target = goal.finishes_drop(active_drop);
            self.crossed.push(goal_id);
            self.arrival = Some(Arrival {
                goal_id,
                destination,
                run_name: run_name.to_owned(),
                kind,
                is_target,
                outcome: ArrivalOutcome::Complete,
                time: stats.time,
                vertical: stats.vertical,
                top_speed: stats.top_speed,
                remaining: ARRIVAL_SECS,
            });
            return true;
        }

        if crashed {
            // Sliding across a finish while down gives clear feedback without granting a win.
            for goal in &self.goals {
                if self.crossed.contains(&goal.id)
                    || self.faulted.contains(&goal.id)
                    || goal.is_mid_route_for(active_drop)
                {
                    continue;
                }
                let is_target = goal.finishes_drop(active_drop);
                let extra = if is_target {
                    match goal.kind {
                        GoalKind::Park => 14.0,
                        _ => 24.0,
                    }
                } else {
                    firn_world::finishes::EDGE_FORGIVENESS
                };
                if goal
                    .crossed_plane(prev, snap.com, goal.half_width + extra)
                    .is_some()
                {
                    self.faulted.push(goal.id);
                    self.arrival = Some(Arrival {
                        goal_id: goal.id,
                        destination: goal.label.clone(),
                        run_name: run_name.to_owned(),
                        kind: goal.kind,
                        is_target,
                        outcome: ArrivalOutcome::Crashed,
                        time: stats.time,
                        vertical: stats.vertical,
                        top_speed: stats.top_speed,
                        remaining: ARRIVAL_SECS,
                    });
                    return false;
                }
            }
            return false;
        }

        // 1. Clean upright / airborne crossing through any eligible finish portal.
        for goal in &self.goals {
            if self.crossed.contains(&goal.id) || goal.is_mid_route_for(active_drop) {
                continue;
            }
            if goal.crossed(prev, snap.com) {
                self.crossed.push(goal.id);
                self.faulted.retain(|&id| id != goal.id);
                self.arrival = Some(Arrival {
                    goal_id: goal.id,
                    destination: goal.label.clone(),
                    run_name: run_name.to_owned(),
                    kind: goal.kind,
                    is_target: goal.finishes_drop(active_drop),
                    outcome: ArrivalOutcome::Complete,
                    time: stats.time,
                    vertical: stats.vertical,
                    top_speed: stats.top_speed,
                    remaining: ARRIVAL_SECS,
                });
                return true;
            }
        }

        // 2. Upright bypass wide of the active target portal: explain clearly without a win.
        for goal in &self.goals {
            if !goal.finishes_drop(active_drop)
                || self.crossed.contains(&goal.id)
                || self.faulted.contains(&goal.id)
            {
                continue;
            }
            let bypass_reach = match goal.kind {
                GoalKind::Park => goal.half_width + 18.0,
                _ => goal.half_width + 32.0,
            };
            if let Some(lat) = goal.crossed_plane(prev, snap.com, bypass_reach)
                && lat.abs() > goal.half_width + firn_world::finishes::EDGE_FORGIVENESS
            {
                self.faulted.push(goal.id);
                self.arrival = Some(Arrival {
                    goal_id: goal.id,
                    destination: goal.label.clone(),
                    run_name: run_name.to_owned(),
                    kind: goal.kind,
                    is_target: true,
                    outcome: ArrivalOutcome::Missed,
                    time: stats.time,
                    vertical: stats.vertical,
                    top_speed: stats.top_speed,
                    remaining: ARRIVAL_SECS,
                });
                return false;
            }
        }
        false
    }

    /// Returns the active drop's uncrossed finish goal and distance to it when the skier
    /// is uphill and approaching within `max_dist` metres.
    pub fn approaching(
        &self,
        active_drop: usize,
        com: DVec3,
        max_dist: f64,
    ) -> Option<(&FinishGoal, f64)> {
        let goal = self
            .goals
            .iter()
            .find(|g| g.finishes_drop(active_drop) && !self.crossed.contains(&g.id))?;
        if goal.signed_along(com) >= 0.0 {
            return None;
        }
        let dist = com.distance(goal.center);
        (dist <= max_dist).then_some((goal, dist))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ride::drop_spawn;
    use firn_sim::{sim::Setup, skier::SkierTuning, terrain::Terrain};
    use firn_world::{HOME, World, mountain};

    #[test]
    fn shared_finish_mid_route_and_restart_behave_cleanly() {
        let world = World::build(mountain(HOME).unwrap()).unwrap();
        let spawn = drop_spawn(&world, 1).unwrap();
        let ride = Ride::real_mountain(
            world,
            spawn,
            Setup::default(),
            SkierTuning::default(),
            Default::default(),
        );
        let mut tracker = FinishTracker::default();
        tracker.place(&ride);

        let bell = tracker
            .goals
            .iter()
            .find(|g| g.label == "Bell House")
            .unwrap()
            .clone();
        let village = tracker
            .goals
            .iter()
            .find(|g| g.label == "Village Square")
            .unwrap()
            .clone();

        let step =
            |tracker: &mut FinishTracker, drop: usize, pos: DVec3, time: f64, restart: bool| {
                let mut snap = Snapshot {
                    time,
                    com: pos,
                    mode: SkierMode::Skiing,
                    ..Snapshot::default()
                };
                if restart {
                    snap.events.push(SimEvent::Restart);
                }
                let mut stats = RunStats::default();
                stats.time = time;
                stats.distance = 1000.0;
                stats.vertical = 500.0;
                stats.top_speed = 22.0;
                tracker.observe(drop, &snap, &stats, false)
            };

        let before = |g: &FinishGoal| {
            let p = g.center - DVec3::new(g.forward.x, 0.0, g.forward.y) * 5.0;
            DVec3::new(p.x, g.center.y, p.z)
        };
        let after = |g: &FinishGoal| {
            let p = g.center + DVec3::new(g.forward.x, 0.0, g.forward.y) * 5.0;
            DVec3::new(p.x, g.center.y, p.z)
        };

        // Top to Town (drop 11) passes through Bell House without finishing early,
        // then completes at Village Square.
        assert!(!step(&mut tracker, 11, before(&bell), 1.0, false));
        assert!(!step(&mut tracker, 11, after(&bell), 2.0, false));
        assert!(tracker.arrival().is_none());
        assert!(!step(&mut tracker, 11, before(&village), 10.0, false));
        assert!(step(&mut tracker, 11, after(&village), 11.0, false));
        assert_eq!(tracker.arrival().unwrap().destination, "Village Square");
        assert!(tracker.arrival().unwrap().is_target);

        // North Bowl (drop 1) finishes at Bell House, then free-riding down to
        // Village Square also registers Village Square without forcing a stop.
        assert!(!step(&mut tracker, 1, before(&bell), 0.1, true));
        assert!(tracker.arrival().is_none());
        assert!(step(&mut tracker, 1, after(&bell), 1.0, false));
        assert_eq!(tracker.arrival().unwrap().destination, "Bell House");
        assert!(tracker.arrival().unwrap().is_target);
        assert!(!step(&mut tracker, 1, before(&village), 15.0, false));
        assert!(step(&mut tracker, 1, after(&village), 16.0, false));
        assert_eq!(tracker.arrival().unwrap().destination, "Village Square");
        assert!(!tracker.arrival().unwrap().is_target);

        // Restarting to a pin just uphill re-arms and completes again cleanly.
        assert!(!step(&mut tracker, 1, before(&bell), 0.1, true));
        assert!(step(&mut tracker, 1, after(&bell), 0.6, false));
        assert_eq!(tracker.arrival().unwrap().destination, "Bell House");
    }

    /// Drives a real simulated skier along the final approach of `drop` and
    /// verifies that it reaches and cleanly crosses the finish portal at speed
    /// without crashing and can continue riding out past the threshold.
    fn ski_approach_and_verify(
        world: &World,
        drop: usize,
        expect_destination: Option<&str>,
    ) -> Arrival {
        use firn_sim::{
            pilot::{Pilot, Plan},
            sim::{Sim, Spawn},
        };
        let mountain = world.mountain();
        let goal = world
            .finishes()
            .iter()
            .find(|g| g.finishes_drop(drop))
            .unwrap_or_else(|| {
                panic!(
                    "{}/{}: expected a finish goal",
                    mountain.id, mountain.drops[drop].name
                )
            })
            .clone();
        if let Some(expected) = expect_destination {
            assert_eq!(
                goal.label, expected,
                "{}/{}",
                mountain.id, mountain.drops[drop].name
            );
        }
        let route: Vec<(f64, f64)> = std::iter::once(mountain.drops[drop].at)
            .chain(mountain.route(drop))
            .collect();
        let goal_idx = route
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                let da = (a.0 - goal.center.x).hypot(a.1 - goal.center.z);
                let db = (b.0 - goal.center.x).hypot(b.1 - goal.center.z);
                da.total_cmp(&db)
            })
            .map_or(route.len().saturating_sub(1), |(i, _)| i);
        let back = if goal.kind == GoalKind::Park {
            16usize
        } else {
            48usize
        }
        .min(goal_idx.saturating_sub(4));
        let start_idx = goal_idx - back;
        let (sx, sz) = route[start_idx];
        let (nx, nz) = route[(start_idx + 12).min(goal_idx)];
        let heading = DVec3::new(nx - sx, 0.0, nz - sz).normalize_or(DVec3::new(
            goal.forward.x,
            0.0,
            goal.forward.y,
        ));
        let spawn = Spawn {
            x: sx,
            z: sz,
            heading,
            speed: 12.0,
        };
        let setup = Setup::in_weather(
            firn_sim::ski::SkiPreset::AllMountain,
            &firn_sim::weather::presets()[0],
        );
        let mut sim = Sim::new(world, spawn, setup);
        let mut tracker = FinishTracker {
            ground: 1,
            goals: world.finishes().to_vec(),
            drop_names: mountain.drops.iter().map(|d| d.name.clone()).collect(),
            ..Default::default()
        };
        let mut stats = RunStats::default();
        let mut pilot = Pilot::new(Plan::Glide, drop as u64 + 9);
        let mut crossed = None;
        let mut post_ticks = 0usize;
        for tick in 0..18_000 {
            if tick % 20 == 0 {
                let pos = sim.snapshot().com;
                let along = goal.signed_along(pos);
                let aim = if crossed.is_some() || along > -26.0 {
                    glam::DVec2::new(goal.center.x, goal.center.z)
                        + goal.forward * if crossed.is_some() { 55.0 } else { 22.0 }
                } else {
                    // Follow the authored route waypoints smoothly into the portal.
                    let near = route[start_idx..=goal_idx]
                        .iter()
                        .enumerate()
                        .min_by(|(_, a), (_, b)| {
                            let da = (a.0 - pos.x).hypot(a.1 - pos.z);
                            let db = (b.0 - pos.x).hypot(b.1 - pos.z);
                            da.total_cmp(&db)
                        })
                        .map_or(start_idx, |(i, _)| start_idx + i);
                    let look = (near + 26).min(goal_idx);
                    glam::DVec2::new(route[look].0, route[look].1)
                };
                let surf = world.surface(pos.x, pos.z);
                let pitch_deg = surf.dhdx.hypot(surf.dhdz).atan().to_degrees();
                let want = if pitch_deg > 22.0 { 13.0 } else { 15.5 };
                pilot.plan = Plan::Reach {
                    x: aim.x,
                    z: aim.y,
                    speed: want,
                };
            }
            let mut input = pilot.drive(&sim, world);
            // Carry gentle glide speed across flat valley/sea runouts without stalling.
            if sim.snapshot().velocity.length() < 9.0 {
                input = firn_sim::input::InputFrame::from_axes(
                    input.steer(),
                    input.stance(),
                    0.8,
                    0.0,
                    firn_sim::input::Buttons::default(),
                );
            }
            sim.step(world, &input);
            let snap = sim.snapshot();
            assert_ne!(
                snap.mode,
                SkierMode::Crashed,
                "{}/{}: crashed approaching finish at {:.1?}",
                mountain.id,
                mountain.drops[drop].name,
                snap.com
            );
            stats.record(snap);
            if tracker.observe(drop, snap, &stats, false) {
                crossed = tracker.arrival().cloned();
            }
            if crossed.is_some() {
                post_ticks += 1;
                // Confirm the skier keeps free-riding smoothly past the portal without forced stop.
                if post_ticks >= 900 {
                    assert!(
                        snap.velocity.length() > 1.0 && goal.signed_along(snap.com) > 1.5,
                        "{}/{}: failed to ride out past finish (v={:.2}, along={:.2})",
                        mountain.id,
                        mountain.drops[drop].name,
                        snap.velocity.length(),
                        goal.signed_along(snap.com)
                    );
                    break;
                }
            }
        }
        if crossed.is_some() {
            assert_eq!(post_ticks, 900, "incomplete runout for {}", goal.label);
        }
        crossed.unwrap_or_else(|| {
            let p = sim.snapshot().com;
            panic!(
                "{}/{}: skier never crossed finish portal {} (at {:.1?}, along={:.1}, lat={:.1}, v={:.1})",
                mountain.id,
                mountain.drops[drop].name,
                goal.label,
                p,
                goal.signed_along(p),
                goal.lateral(p),
                sim.snapshot().velocity.length(),
            )
        })
    }

    #[test]
    fn all_alderhorn_routes_reach_and_cross_their_finish_portals() {
        let mut world = World::build(mountain(HOME).unwrap()).unwrap();
        world.apply_conditions(&firn_sim::weather::presets()[0], &Default::default());
        for drop in 0..world.drop_points().len() {
            let expected = match drop {
                1 | 2 | 4 | 14 | 15 | 23 => "Bell House",
                17..=20 | 24 | 25 => "North Star",
                0 | 3 | 5..=13 | 16 | 21 | 22 => "Village Square",
                _ => panic!("missing finish expectation for drop {drop}"),
            };
            let arrival = ski_approach_and_verify(&world, drop, Some(expected));
            assert!(arrival.is_target);
            assert_eq!(arrival.destination, expected);
        }
    }

    #[test]
    fn legacy_radial_park_and_shared_routes_complete_cleanly() {
        let weather = &firn_sim::weather::presets()[0];
        let build = |id: &str| {
            let mut w = World::build(mountain(id).unwrap()).unwrap();
            w.apply_conditions(weather, &Default::default());
            w
        };
        // Kiln tests all 360-degree radial directions (NNW, S, NW, WSW, N, SE).
        let kiln = build("kiln");
        for drop in 0..kiln.mountain().drops.len() {
            let arrival = ski_approach_and_verify(&kiln, drop, None);
            assert!(arrival.is_target);
        }
        // Halfmoon tests braking-bank placement and shared Superpipe/Drop In finish.
        let halfmoon = build("halfmoon");
        for drop in [0, 1, 3, 4] {
            let arrival = ski_approach_and_verify(&halfmoon, drop, None);
            assert!(arrival.is_target);
        }
        // Clatter Hill: Ski Cross (drop 2) finishes cleanly while Short Fuse (0) &
        // Long Reach (1) remain dedicated timed race courses with no duplicate portal.
        let clatter = build("clatter");
        assert_eq!(clatter.finishes().len(), 1);
        assert!(clatter.finishes()[0].finishes_drop(2));
        let arrival = ski_approach_and_verify(&clatter, 2, Some("Ski Cross"));
        assert!(arrival.is_target);
        // Nightjar: shared street finishes (Lamplighter+Chapel Cut, Quiet Fields+West Shoulder).
        let nightjar = build("nightjar");
        assert_eq!(nightjar.finishes().len(), 4);
        for drop in 0..nightjar.mountain().drops.len() {
            let arrival = ski_approach_and_verify(&nightjar, drop, None);
            assert!(arrival.is_target);
        }
        // Terrain Park: multi-lane park finishes before uphill braking banks.
        let park = build("park");
        assert_eq!(park.finishes().len(), park.mountain().drops.len());
        for drop in [0, 3, 5, 10] {
            let arrival = ski_approach_and_verify(&park, drop, None);
            assert!(arrival.is_target);
        }
        // Mount Firn: original legacy mountain runs.
        let firn = build("firn");
        assert_eq!(firn.finishes().len(), firn.mountain().drops.len());
        for drop in [0, 3, 5] {
            let arrival = ski_approach_and_verify(&firn, drop, None);
            assert!(arrival.is_target);
        }
    }

    #[test]
    fn every_remaining_archived_place_has_reachable_finish_portals() {
        let archived = [
            "stormglass",
            "paperwood",
            "whalebone",
            "plumbline",
            "sawtooth",
            "splitstone",
            "timberyard",
            "cinderbank",
            "rollercoaster",
            "skyline",
            "sidetrack",
            "supernova",
        ];
        let weather = &firn_sim::weather::presets()[0];
        for id in archived {
            let mut world = World::build(mountain(id).unwrap()).unwrap();
            world.apply_conditions(weather, &Default::default());
            assert!(!world.finishes().is_empty(), "{id}: no finish goals");
            // Verify first and last drop on each archived mountain/park physically reach and cross.
            let last = world.mountain().drops.len() - 1;
            for drop in [0, last] {
                let arrival = ski_approach_and_verify(&world, drop, None);
                assert!(
                    arrival.is_target,
                    "{id}/drop-{drop}: expected target arrival"
                );
            }
        }
    }

    #[test]
    fn finish_arrival_chime_renders_clean_decaying_stereo_audio() {
        use crate::audio::{AudioConfig, SoundEvent, SoundState, Synth};
        let mut synth = Synth::new(48_000.0, AudioConfig::default());
        let mut state = SoundState::default();
        state.volumes.snow = 0.0;
        state.volumes.wind = 0.0;
        state.volumes.ambience = 0.0;
        state.volumes.ui = 1.0;
        synth.set_state(state);
        assert!(synth.push_event(SoundEvent::Finish));
        let mut buf = vec![0.0_f32; 48_000 * 2 * 3];
        synth.render(&mut buf);
        let peak = buf.iter().fold(0.0_f32, |m, &s| m.max(s.abs()));
        assert!(buf.iter().all(|s| s.is_finite()), "non-finite chime sample");
        assert!(peak > 0.01 && peak < 0.9, "unexpected chime peak {peak}");
        let tail_peak = buf[48_000 * 5..]
            .iter()
            .fold(0.0_f32, |m, &s| m.max(s.abs()));
        assert!(
            tail_peak < peak * 0.05,
            "chime failed to decay: peak={peak} tail={tail_peak}"
        );
    }

    #[test]
    fn crashed_and_missed_finish_crossings_give_clear_feedback_without_false_wins() {
        let mut world = World::build(mountain("sidetrack").unwrap()).unwrap();
        world.apply_conditions(&firn_sim::weather::presets()[0], &Default::default());
        let spawn = drop_spawn(&world, 4).unwrap();
        let ride = Ride::real_mountain(
            world,
            spawn,
            Setup::default(),
            SkierTuning::default(),
            Default::default(),
        );
        let mut tracker = FinishTracker::default();
        tracker.place(&ride);
        let redline = tracker
            .goals
            .iter()
            .find(|g| g.finishes_drop(4))
            .expect("Redline goal")
            .clone();
        let at = |along: f64, side: f64| {
            let p = glam::DVec2::new(redline.center.x, redline.center.z)
                + redline.forward * along
                + redline.left * side;
            DVec3::new(p.x, redline.center.y, p.y)
        };
        let mut stats = RunStats::default();
        stats.time = 12.0;

        // 1. Sliding across the Redline finish while crashed reports Crashed without granting a win.
        let s0 = Snapshot {
            time: 10.0,
            com: at(-2.0, 0.0),
            mode: SkierMode::Crashed,
            ..Snapshot::default()
        };
        let s1 = Snapshot {
            time: 10.1,
            com: at(1.5, 0.0),
            mode: SkierMode::Crashed,
            ..Snapshot::default()
        };
        assert!(!tracker.observe(4, &s0, &stats, false));
        assert!(!tracker.observe(4, &s1, &stats, false));
        assert!(
            tracker.crossed_ids().is_empty(),
            "crashed crossing must not mark goal as cleanly crossed"
        );
        let arr = tracker
            .arrival()
            .expect("crashed crossing should surface feedback");
        assert_eq!(arr.outcome, ArrivalOutcome::Crashed);
        assert_eq!(arr.destination, "Redline");

        // 2. Restarting clears fault state; bypassing wide of the portal reports Missed without a win.
        let s_restart = Snapshot {
            time: 0.1,
            com: at(-3.0, redline.half_width + 6.0),
            mode: SkierMode::Skiing,
            events: vec![SimEvent::Restart],
            ..Snapshot::default()
        };
        let s_miss = Snapshot {
            time: 0.2,
            com: at(1.0, redline.half_width + 6.0),
            mode: SkierMode::Skiing,
            ..Snapshot::default()
        };
        assert!(!tracker.observe(4, &s_restart, &stats, false));
        assert!(!tracker.observe(4, &s_miss, &stats, false));
        assert!(tracker.crossed_ids().is_empty());
        let miss = tracker
            .arrival()
            .expect("missed crossing should surface feedback");
        assert_eq!(miss.outcome, ArrivalOutcome::Missed);

        // 3. Climbing back uphill re-arms the portal and a clean upright crossing grants Complete.
        for (t, pos) in [
            (0.3, at(-2.0, 0.0)),
            (0.4, at(-5.0, 0.0)),
            (0.5, at(-7.5, 0.0)),
            (0.6, at(-3.5, 0.0)),
            (0.7, at(1.0, 0.0)),
        ] {
            let snap = Snapshot {
                time: t,
                com: pos,
                mode: SkierMode::Skiing,
                ..Snapshot::default()
            };
            let won = tracker.observe(4, &snap, &stats, false);
            if t > 0.65 {
                assert!(won, "clean upright crossing after re-arm must count");
            }
        }
        assert_eq!(tracker.crossed_ids(), &[redline.id]);
        assert_eq!(tracker.arrival().unwrap().outcome, ArrivalOutcome::Complete);

        // 4. Single-tick teleport across the finish plane must not trigger a false finish.
        tracker.reset();
        let tp0 = Snapshot {
            time: 1.0,
            com: at(-20.0, 0.0),
            mode: SkierMode::Skiing,
            ..Snapshot::default()
        };
        let tp1 = Snapshot {
            time: 1.01,
            com: at(20.0, 0.0),
            mode: SkierMode::Skiing,
            ..Snapshot::default()
        };
        assert!(!tracker.observe(4, &tp0, &stats, false));
        assert!(!tracker.observe(4, &tp1, &stats, false));
        assert!(tracker.arrival().is_none());
    }

    #[test]
    fn all_five_sidetrack_lanes_reach_and_complete_their_runout_finishes() {
        let mut world = World::build(mountain("sidetrack").unwrap()).unwrap();
        world.apply_conditions(&firn_sim::weather::presets()[0], &Default::default());
        assert_eq!(world.finishes().len(), 5);
        for drop in 0..5 {
            let arrival = ski_approach_and_verify(&world, drop, None);
            assert_eq!(arrival.outcome, ArrivalOutcome::Complete);
            assert!(arrival.is_target);
        }
    }

    #[test]
    fn finish_support_counts_only_a_fresh_downhill_approach() {
        let world = World::build(mountain(HOME).unwrap()).unwrap();
        let gate = world
            .finishes()
            .iter()
            .find(|g| g.label == "Village Square")
            .unwrap();
        let forward = DVec3::new(gate.forward.x, 0., gate.forward.y);
        let at = |along| gate.left_foot + forward * along + DVec3::Y * 0.8;
        let stats = RunStats::default();
        let mut tracker = FinishTracker {
            goals: world.finishes().to_vec(),
            ..Default::default()
        };
        for (from, to, mode, time, counts) in [
            (0.84, 0.80, SkierMode::Skiing, 0.01, false),
            (0.84, 0.80, SkierMode::Crashed, 0.01, false),
            (-0.74, -0.78, SkierMode::Skiing, 0.01, false),
            (-0.84, -0.80, SkierMode::Crashed, 0.01, true),
            (-0.84, -0.80, SkierMode::Crashed, 0.26, false),
            (-0.84, -0.80, SkierMode::Skiing, 0.01, true),
        ] {
            tracker.reset();
            let first = Snapshot {
                time: 1.,
                com: at(from),
                mode: SkierMode::Skiing,
                ..Snapshot::default()
            };
            let hit = Snapshot {
                time: 1. + time,
                com: at(to),
                mode,
                events: vec![SimEvent::ObstacleHit {
                    position: at(to),
                    speed: 4.,
                    rock: false,
                }],
                ..Snapshot::default()
            };
            assert!(!tracker.observe(7, &first, &stats, false));
            assert_eq!(
                tracker.observe(7, &hit, &stats, false),
                counts,
                "{from} to {to}, {mode:?} after {time}s"
            );
            assert_eq!(tracker.crossed_ids().contains(&gate.id), counts);
        }
    }

    #[test]
    fn colliding_with_finish_support_from_run_counts_while_unrelated_crashes_do_not() {
        use firn_sim::sim::{Sim, Spawn};

        let mut world = World::build(mountain(HOME).unwrap()).unwrap();
        world.apply_conditions(&firn_sim::weather::presets()[3], &Default::default());
        let village = world
            .finishes()
            .iter()
            .find(|g| g.label == "Village Square")
            .expect("Village Square finish")
            .clone();

        // 1. Real-physics run: upright skier approaches Village Square on Freight Yard
        // (drop 7) straight into the left pylon support -> impact must count as Complete.
        let fwd3 = DVec3::new(village.forward.x, 0.0, village.forward.y);
        let start_pos = village.left_foot - fwd3 * 22.0;
        let spawn = Spawn {
            x: start_pos.x,
            z: start_pos.z,
            heading: fwd3,
            speed: 19.0,
        };
        let setup = Setup::in_weather(
            firn_sim::ski::SkiPreset::AllMountain,
            &firn_sim::weather::presets()[3],
        );
        let mut sim = Sim::new(&world, spawn, setup);
        let mut tracker = FinishTracker {
            ground: 1,
            goals: world.finishes().to_vec(),
            drop_names: world
                .mountain()
                .drops
                .iter()
                .map(|d| d.name.clone())
                .collect(),
            ..Default::default()
        };
        let mut stats = RunStats::default();
        let mut saw_crash = false;
        let mut completed = false;
        for _ in 0..3500 {
            sim.step(&world, &firn_sim::input::InputFrame::default());
            let snap = sim.snapshot();
            stats.record(snap);
            if snap.mode == SkierMode::Crashed {
                saw_crash = true;
            }
            if tracker.observe(7, snap, &stats, false) {
                completed = true;
                break;
            }
        }
        assert!(
            saw_crash,
            "expected skier to actually collide with the finish support"
        );
        assert!(
            completed,
            "colliding with finish support from the run must count as Complete, arrival={:?}",
            tracker.arrival()
        );
        assert_eq!(tracker.crossed_ids(), &[village.id]);
        assert_eq!(tracker.arrival().unwrap().outcome, ArrivalOutcome::Complete);
        assert_eq!(tracker.arrival().unwrap().destination, "Village Square");

        // 2. Unrelated fall 12 m uphill that tumbles into the support later must NOT count.
        tracker.reset();
        let uphill_far = village.left_foot - fwd3 * 12.0;
        let at_support = village.left_foot - fwd3 * 0.4 + DVec3::Y * 0.8;
        let s_up = Snapshot {
            time: 10.0,
            com: uphill_far,
            mode: SkierMode::Skiing,
            ..Snapshot::default()
        };
        let s_fall = Snapshot {
            time: 10.05,
            com: uphill_far + fwd3 * 0.6,
            mode: SkierMode::Crashed,
            events: vec![SimEvent::Crash { energy: 120.0 }],
            ..Snapshot::default()
        };
        let s_slide_hit = Snapshot {
            time: 10.9,
            com: at_support,
            mode: SkierMode::Crashed,
            events: vec![SimEvent::ObstacleHit {
                position: at_support,
                speed: 9.0,
                rock: false,
            }],
            ..Snapshot::default()
        };
        let s_slide_past = Snapshot {
            time: 11.0,
            com: village.left_foot + fwd3 * 1.0,
            mode: SkierMode::Crashed,
            ..Snapshot::default()
        };
        assert!(!tracker.observe(7, &s_up, &stats, false));
        assert!(!tracker.observe(7, &s_fall, &stats, false));
        assert!(!tracker.observe(7, &s_slide_hit, &stats, false));
        assert!(!tracker.observe(7, &s_slide_past, &stats, false));
        assert!(tracker.crossed_ids().is_empty());
        assert_eq!(tracker.arrival().unwrap().outcome, ArrivalOutcome::Crashed);

        // 3. Approaching backwards from downhill into the back of a support must NOT count.
        tracker.reset();
        let back0 = Snapshot {
            time: 20.0,
            com: village.left_foot + fwd3 * 3.0,
            mode: SkierMode::Skiing,
            ..Snapshot::default()
        };
        let back1 = Snapshot {
            time: 20.1,
            com: village.left_foot + fwd3 * 0.5,
            mode: SkierMode::Skiing,
            events: vec![SimEvent::ObstacleHit {
                position: village.left_foot + fwd3 * 0.4 + DVec3::Y * 0.8,
                speed: 4.0,
                rock: false,
            }],
            ..Snapshot::default()
        };
        assert!(!tracker.observe(7, &back0, &stats, false));
        assert!(!tracker.observe(7, &back1, &stats, false));
        assert!(tracker.crossed_ids().is_empty());

        // 4. Mid-route support hit on Bell House during Top to Town (drop 11) must NOT finish early.
        let bell = world
            .finishes()
            .iter()
            .find(|g| g.label == "Bell House")
            .unwrap()
            .clone();
        let bell_fwd = DVec3::new(bell.forward.x, 0.0, bell.forward.y);
        tracker.reset();
        let b0 = Snapshot {
            time: 30.0,
            com: bell.left_foot - bell_fwd * 1.5,
            mode: SkierMode::Skiing,
            ..Snapshot::default()
        };
        let b1 = Snapshot {
            time: 30.05,
            com: bell.left_foot - bell_fwd * 0.4,
            mode: SkierMode::Crashed,
            events: vec![
                SimEvent::Crash { energy: 140.0 },
                SimEvent::ObstacleHit {
                    position: bell.left_foot + DVec3::Y * 0.8,
                    speed: 14.0,
                    rock: false,
                },
            ],
            ..Snapshot::default()
        };
        assert!(!tracker.observe(11, &b0, &stats, false));
        assert!(!tracker.observe(11, &b1, &stats, false));
        assert!(tracker.crossed_ids().is_empty());
    }
}
