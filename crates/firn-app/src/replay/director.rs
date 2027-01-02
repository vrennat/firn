//! Cinematic replay director: analyzes a recorded run, selects highlights,
//! plans shot choreography with smooth slow-motion ramps, and enforces terrain
//! clearance, obstacle clearance, line of sight, framing, and the 180-degree rule.

use firn_sim::air::Air;
use firn_sim::math::{PI, TAU, clamp, cos, lerp, look_rotation, sin, smoothstep};
use firn_sim::snapshot::{RagdollBone, SKI_NODES, SimEvent, SkierMode, Snapshot};
use firn_sim::snow::SurfaceKind;
use firn_sim::terrain::{Obstacle, ObstacleKind, Terrain};
use glam::{DQuat, DVec2, DVec3};

use super::buffer::{ReplayClip, TimedThrown, snapshot_anchor};
use super::config::DirectorConfig;

/// Vertical limit shared by the shot planner and the replay projection.
pub(crate) const TELEPHOTO_DEG: f64 = 12.;

/// Side of the skier's travel axis (`+Y x forward` is Left in Firn's `+X` left frame).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraSide {
    Left,
    Right,
    /// On-axis / mounted shots (`Helmet`, `SkiTip`) that do not break the 180-degree line.
    Center,
}

impl CameraSide {
    #[inline]
    pub fn sign(self) -> f64 {
        match self {
            Self::Left => 1.0,
            Self::Right => -1.0,
            Self::Center => 0.0,
        }
    }
}

/// Distinct cinematic camera setups available to the director.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShotKind {
    /// Low tripod off the side of the line; skier blasts past the lens with a smooth pan.
    LowTracksidePan,
    /// Telephoto compression tracking along the slope from further downhill/aside.
    LongLensFollow,
    /// Mounted ahead-and-outside the lead ski shovel looking back at the flexed ski and skier.
    SkiTip,
    /// Horizon-stabilised helmet POV down the fall line.
    Helmet,
    /// Elevated aerial arc sweeping around the line to show mountain scale and tracks.
    HelicopterOrbit,
    /// Low outside-of-turn angle positioned in the spray arc so powder/rooster erupts across frame.
    SprayInLens,
    /// Low uphill angle beneath a lip or landing zone looking up as the skier stomps in.
    LandingFromBelow,
}

impl ShotKind {
    pub fn aperture(self) -> f32 {
        match self {
            Self::LongLensFollow => 2.0,
            Self::SprayInLens => 2.4,
            Self::LowTracksidePan | Self::LandingFromBelow => 2.8,
            Self::SkiTip | Self::HelicopterOrbit => 5.6,
            // Deep focus. The usual focal target is the wearer's own chest.
            Self::Helmet => 0.0,
        }
    }
}

/// Type of skiing moment discovered during run analysis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HighlightKind {
    CarveApex,
    DeepPowder,
    HeavySpray,
    AirAndLanding,
    Crash,
    ClosePass,
    HighSpeed,
}

/// A notable moment discovered in the recorded clip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Highlight {
    pub time: f64,
    pub kind: HighlightKind,
    /// Excitement score (higher is more dramatic).
    pub score: f64,
    /// Preferred camera side (`Left`/`Right`) if the moment has a strong outside-of-turn bias.
    pub preferred_side: CameraSide,
}

/// Smooth S-curve slow-motion ramp centered around a peak moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimeRamp {
    pub peak_time: f64,
    pub ramp_in_start: f64,
    pub hold_start: f64,
    pub hold_end: f64,
    pub ramp_out_end: f64,
    pub min_scale: f64,
}

impl TimeRamp {
    /// Evaluates playback speed multiplier in `[min_scale, 1.0]` at `replay_time`.
    pub fn speed_at(&self, replay_time: f64) -> f64 {
        if replay_time <= self.ramp_in_start || replay_time >= self.ramp_out_end {
            return 1.0;
        }
        if replay_time < self.hold_start {
            let s = smoothstep(self.ramp_in_start, self.hold_start, replay_time);
            lerp(1.0, self.min_scale, s)
        } else if replay_time <= self.hold_end {
            self.min_scale
        } else {
            let s = smoothstep(self.hold_end, self.ramp_out_end, replay_time);
            lerp(self.min_scale, 1.0, s)
        }
    }
}

/// Camera placement parameters for one planned shot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShotParams {
    /// Fixed anchor time inside `[start_time, end_time]` for tripod/planted shots.
    pub anchor_time: f64,
    /// World-space base position for planted shots (or initial anchor).
    pub anchor_pos: DVec3,
    /// Lateral offset distance, m (magnitude; sign comes from `side`).
    pub lateral_m: f64,
    /// Fore-aft offset along travel direction, m (+ ahead of skier, - behind).
    pub ahead_m: f64,
    /// Height above local snow surface (or above skier for elevated shots), m.
    pub height_m: f64,
    /// Vertical field of view, radians.
    pub fov_y_rad: f64,
    /// Lens aperture (f-stop).
    pub aperture: f32,
    /// Orbit starting azimuth relative to travel direction, rad (used by `HelicopterOrbit`).
    pub orbit_start_rad: f64,
    /// Orbit angular sweep over the shot, rad (used by `HelicopterOrbit`).
    pub orbit_sweep_rad: f64,
    /// Subtle tripod slide speed along travel direction for dynamic trackside parallax, m/s.
    pub track_slide_ms: f64,
    /// Ski index for `SkiTip` (`0` left, `1` right).
    pub ski_index: usize,
}

/// One planned cinematic shot covering `[start_time, end_time]`.
#[derive(Clone, Debug, PartialEq)]
pub struct PlannedShot {
    pub index: usize,
    pub start_time: f64,
    pub end_time: f64,
    pub kind: ShotKind,
    /// Established side of the travel axis at shot entry.
    pub entry_side: CameraSide,
    /// Established side of the travel axis at shot exit (only orbits may cross).
    pub exit_side: CameraSide,
    pub params: ShotParams,
    /// True if all sampled verification points had unobstructed line of sight to the skier.
    pub verified_los: bool,
}

impl PlannedShot {
    pub fn duration(&self) -> f64 {
        (self.end_time - self.start_time).max(0.0)
    }
}

/// Cut times and slow motion are known before every camera has been placed.
#[derive(Clone, Debug, Default)]
pub struct ShotPlan {
    pub shots: Vec<PlannedShot>,
    pub(super) cuts: Vec<(f64, f64, Option<Highlight>)>,
    used: Vec<ShotKind>,
    side: Option<CameraSide>,
    pub slow_mo: Option<TimeRamp>,
}

impl ShotPlan {
    /// Returns the shot index active at `replay_time`.
    pub fn shot_index_at(&self, replay_time: f64) -> usize {
        self.cuts
            .iter()
            .position(|&(_, end, _)| replay_time < end)
            .unwrap_or_else(|| self.cuts.len().saturating_sub(1))
    }

    pub fn speed_at(&self, replay_time: f64) -> f64 {
        self.slow_mo.map_or(1.0, |ramp| ramp.speed_at(replay_time))
    }
}

/// Ideal (unsmoothed) camera pose evaluated for a shot at a given replay time.
#[derive(Clone, Copy, Debug)]
pub struct IdealCamera {
    pub position: DVec3,
    /// World aim point, including lead room, for tracking from the moving lens.
    pub target: DVec3,
    pub orientation: DQuat,
    pub fov_y_rad: f64,
    pub aperture: f32,
}

/// Cinematic replay director.
#[derive(Clone, Debug)]
pub struct Director {
    pub config: DirectorConfig,
    pub(super) air: Air,
}

impl Default for Director {
    fn default() -> Self {
        Self::new(DirectorConfig::default())
    }
}

// A native tape is ordered by recording time. Browser batches and hand-built
// clips may arrive out of order. Keep the same inclusive time test and sum
// in recording order so a nearly tied highlight picks the same shot.
fn plume_mass(spray: &[TimedThrown], ordered: bool, t: f64, segment: u32) -> f64 {
    let window = if ordered {
        let lo = spray.partition_point(|s| s.record_time - t < -0.15);
        let hi = spray.partition_point(|s| s.record_time - t <= 0.15);
        &spray[lo..hi]
    } else {
        spray
    };
    window
        .iter()
        .filter(|s| s.segment_id == segment && (s.record_time - t).abs() <= 0.15)
        .map(|s| s.thrown.parcel.mass)
        .sum()
}

#[test]
fn plume_window_keeps_both_edges_and_respects_cuts_and_late_batches() {
    let parcel = |record_time, segment_id, mass| {
        let mut s = TimedThrown {
            record_time,
            segment_id,
            ..Default::default()
        };
        s.thrown.parcel.mass = mass;
        s
    };
    let mut spray = [
        parcel(-0.150001, 2, 1.),
        parcel(-0.15, 2, 2.),
        parcel(0., 1, 4.),
        parcel(0.15, 2, 8.),
        parcel(0.15, 2, 16.),
        parcel(0.150001, 2, 32.),
    ];
    assert_eq!(plume_mass(&spray, true, 0., 2), 26.);
    for i in 0..100 {
        let t = f64::from(i) * 0.08;
        assert_eq!(
            plume_mass(&spray, true, t, 2),
            plume_mass(&spray, false, t, 2)
        );
    }
    spray.swap(1, 5);
    assert_eq!(plume_mass(&spray, false, 0., 2), 26.);
}

impl Director {
    pub fn new(config: DirectorConfig) -> Self {
        Self {
            config,
            air: Air::default(),
        }
    }

    /// Analyzes the recorded clip and constructs a full cinematic [`ShotPlan`].
    pub fn plan(&self, clip: &ReplayClip, terrain: &dyn Terrain) -> ShotPlan {
        let mut plan = self.outline(clip, terrain);
        let end = plan.cuts.len();
        self.place_through(&mut plan, end, clip, terrain, &[]);
        plan
    }

    pub(super) fn outline(&self, clip: &ReplayClip, terrain: &dyn Terrain) -> ShotPlan {
        if clip.is_empty() {
            return ShotPlan::default();
        }
        let highlights = self.analyze_highlights(clip, terrain);
        let start = clip.start_time();
        let end = clip.end_time();
        let total_dur = end - start;
        let min_dur = self.config.min_shot_duration_s.max(1.2);

        // Build shot time windows with natural rhythm anchored on top highlights.
        let windows = self.partition_windows(clip, &highlights, start, end, min_dur);

        // Select the single best slow-motion peak moment.
        let slow_mo = self.plan_slow_mo(&highlights, start, end, total_dur);

        ShotPlan {
            shots: Vec::with_capacity(windows.len()),
            used: Vec::with_capacity(windows.len()),
            cuts: windows,
            side: highlights.first().map(|h| h.preferred_side),
            slow_mo,
        }
    }

    // Even a direct seek must choose the preceding rigs in order. The side
    // and variety of a cut depend on those already in the edit.
    pub(super) fn place_through(
        &self,
        plan: &mut ShotPlan,
        index: usize,
        clip: &ReplayClip,
        terrain: &dyn Terrain,
        flags: &[DVec3],
    ) {
        while plan.shots.len() <= index {
            let idx = plan.shots.len();
            let Some(&(t0, t1, highlight)) = plan.cuts.get(idx) else {
                break;
            };
            let slow = plan
                .slow_mo
                .is_some_and(|r| r.peak_time >= t0 && r.peak_time <= t1);
            let mut shot = self.choose_shot(
                idx,
                t0,
                t1,
                highlight,
                slow,
                plan.side.unwrap_or(CameraSide::Left),
                &plan.used,
                clip,
                terrain,
            );
            self.clear_drift(&mut shot, clip, terrain);
            if shot.exit_side != CameraSide::Center {
                plan.side = Some(shot.exit_side);
            }
            plan.used.push(shot.kind);
            self.clear_lip_flags(&mut shot, clip, terrain, flags);
            plan.shots.push(shot);
        }
    }

    // A long, low sightline can clear the terrain but pass through a sheet
    // of blowing snow. Raise the selected tripod once for the whole pan,
    // leaving the edit, close passes and the wind itself alone.
    fn clear_drift(&self, shot: &mut PlannedShot, clip: &ReplayClip, terrain: &dyn Terrain) {
        if !matches!(
            shot.kind,
            ShotKind::LowTracksidePan | ShotKind::SprayInLens | ShotKind::LandingFromBelow
        ) {
            return;
        }
        let Some(first) = clip.sample_snapshot(shot.start_time) else {
            return;
        };
        let s = &first.snapshot;
        let drift = smoothstep(9., 14., self.air.over(terrain, s.com, s.time).length());
        if drift == 0. {
            return;
        }
        let eye = self
            .evaluate_ideal_camera(shot, shot.start_time, s, terrain)
            .position;
        let lift = 3.2 * drift * smoothstep(16., 32., eye.distance(s.com));
        let floor = terrain.height(eye.x, eye.z) + self.config.low_shot_clearance_m + lift;
        if floor > eye.y {
            let mut raised = shot.clone();
            raised.params.height_m += floor - raised.params.anchor_pos.y;
            raised.params.anchor_pos.y = floor;
            let check = self.verify_shot(&raised, clip, terrain);
            if check.terrain_clear && check.obstacle_clear && check.los_clear {
                raised.verified_los = true;
                *shot = raised;
            }
        }
    }

    /// A pennant can cross the skier between the wider terrain checks.
    /// Keep the long lens at one height through the entire pass, including
    /// when the viewer scrubs straight to the approach or saves a clip.
    pub(super) fn clear_lip_flags(
        &self,
        shot: &mut PlannedShot,
        clip: &ReplayClip,
        terrain: &dyn Terrain,
        flags: &[DVec3],
    ) {
        if shot.kind != ShotKind::LongLensFollow || flags.is_empty() {
            return;
        }
        let first = clip
            .snapshots
            .partition_point(|s| s.record_time < shot.start_time);
        let reach = shot.params.ahead_m.hypot(shot.params.lateral_m) + 2.;
        let mut lift: f64 = 0.;
        for frame in &clip.snapshots[first..] {
            if frame.record_time > shot.end_time {
                break;
            }
            let snap = &frame.snapshot;
            let body = snapshot_anchor(snap);
            let mut nearby = flags
                .iter()
                .filter(|p| (**p - body).with_y(0.).length_squared() < reach * reach)
                .peekable();
            if nearby.peek().is_none() {
                continue;
            }
            let eye = self
                .evaluate_ideal_camera(shot, frame.record_time, snap, terrain)
                .position;
            let ray = (eye - body).with_y(0.);
            for &foot in nearby {
                let u = (foot - body).dot(ray) / ray.length_squared();
                // Close beside the boots a higher camera cannot see past
                // the post. Keep the side and the angle the editor chose.
                if !(0.2..1.).contains(&u) {
                    continue;
                }
                let line = body.lerp(eye, u);
                // The cloth reaches 0.98 m from the pole. Give the skier
                // shoulder room and clear the 2.26 m hoist down to the skis.
                if (line - foot).with_y(0.).length_squared() > 1.25 * 1.25 {
                    continue;
                }
                let base = snap
                    .boots
                    .iter()
                    .map(|b| b.p)
                    .filter(|p| p.distance_squared(body) < 4.)
                    .fold(body.y, |low, p| low.min(p.y));
                let low = line.y - (body.y - base) * (1. - u);
                lift = lift.max((foot.y + 2.45 - low) / u);
            }
        }
        if lift <= 0. || lift > 3.2 {
            return;
        }
        let mut higher = shot.clone();
        higher.params.height_m += lift;
        let check = self.verify_shot(&higher, clip, terrain);
        if check.terrain_clear && check.obstacle_clear && check.los_clear {
            higher.verified_los = true;
            *shot = higher;
        }
    }

    /// Scans the clip for notable moments: big carves, deep powder, heavy spray,
    /// air/landings, crashes, and close passes near trees or rocks.
    pub fn analyze_highlights(&self, clip: &ReplayClip, terrain: &dyn Terrain) -> Vec<Highlight> {
        if clip.is_empty() {
            return Vec::new();
        }
        let start = clip.start_time();
        let end = clip.end_time();
        let step = 0.08;
        let mut raw = Vec::new();

        let ordered = clip
            .spray
            .is_sorted_by(|a, b| a.record_time <= b.record_time);
        // Scan thrown spray mass in ±0.15 s windows around each sample to detect heavy plumes.
        let mut t = start;
        while t <= end + 1e-6 {
            let Some(frame) = clip.sample_snapshot(t) else {
                t += step;
                continue;
            };
            let s = &frame.snapshot;
            let pos = snapshot_anchor(s);
            let speed = s.velocity.length();
            let max_edge = s.skis[0].edge_angle.abs().max(s.skis[1].edge_angle.abs());
            let max_side = s.skis[0].side_force.abs().max(s.skis[1].side_force.abs());
            let max_load = s.skis[0].load.max(s.skis[1].load);
            let avg_sink = 0.5 * (s.skis[0].sinkage + s.skis[1].sinkage);
            let total_spray = s.skis[0].spray_rate + s.skis[1].spray_rate;
            let thrown_mass = plume_mass(&clip.spray, ordered, t, frame.segment_id);

            // Check closest tree or rock for thrilling close-pass detection.
            let mut min_obs_clear = f64::INFINITY;
            let mut obs_side = CameraSide::Left;
            let travel = horizontal_travel(s);
            let travel_left = DVec3::Y.cross(travel).normalize_or(DVec3::X);
            terrain.obstacles(pos.x, pos.z, self.config.close_pass_radius_m, &mut |o| {
                let d = obstacle_surface_distance(pos, o);
                if d < min_obs_clear {
                    min_obs_clear = d;
                    // Put camera on the open side away from the close obstacle.
                    let to_obs = o.position - pos;
                    obs_side = if to_obs.dot(travel_left) >= 0.0 {
                        CameraSide::Right
                    } else {
                        CameraSide::Left
                    };
                }
            });

            // Outside of turn: positive edge_angle turns right (-X), so left (+X) is outside.
            let signed_edge = 0.5 * (s.skis[0].edge_angle + s.skis[1].edge_angle);
            let outside_side = if signed_edge >= 0.0 {
                CameraSide::Left
            } else {
                CameraSide::Right
            };

            let powder_surface = s.skis[0].surface == SurfaceKind::Powder
                || s.skis[1].surface == SurfaceKind::Powder;

            let carve_score =
                (max_edge / 0.85) * 1.9 + (max_side / 550.0) * 1.8 + (max_load / 1100.0) * 0.6;
            let powder_score = if powder_surface || avg_sink > 0.06 {
                (avg_sink / 0.22) * 3.0 + (total_spray / 12.0) * 0.9
            } else {
                0.0
            };
            let spray_score = (total_spray / 12.0) * 2.2 + (thrown_mass * 1.1).min(2.2);
            let close_pass_score = if min_obs_clear < self.config.close_pass_radius_m {
                let closeness =
                    1.0 - (min_obs_clear / self.config.close_pass_radius_m).clamp(0.0, 1.0);
                // Passing within ~2.5 m of a trunk/boulder at speed is a hero highlight.
                closeness.powf(1.4) * 7.2 * (speed / 12.0).clamp(0.5, 2.0)
            } else {
                0.0
            };
            let air_score = if s.mode == SkierMode::Airborne {
                let above = (pos.y - terrain.height(pos.x, pos.z)).max(0.0);
                3.6 + above * 1.4
            } else {
                0.0
            };
            let crash_score = if s.mode == SkierMode::Crashed {
                5.4
            } else {
                0.0
            };
            let speed_score = (speed / 18.0) * 1.6;

            let (kind, score, pref_side) = [
                (HighlightKind::Crash, crash_score, outside_side),
                (HighlightKind::AirAndLanding, air_score, outside_side),
                (HighlightKind::ClosePass, close_pass_score, obs_side),
                (HighlightKind::HeavySpray, spray_score, outside_side),
                (HighlightKind::DeepPowder, powder_score, outside_side),
                (HighlightKind::CarveApex, carve_score, outside_side),
                (HighlightKind::HighSpeed, speed_score, outside_side),
            ]
            .into_iter()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();

            raw.push(Highlight {
                time: t,
                kind,
                score,
                preferred_side: pref_side,
            });
            t += step;
        }

        // Boost discrete simulation events (landings, takeoffs, crashes, obstacle hits).
        for ev in &clip.events {
            let (kind, score) = match ev.event {
                SimEvent::Landing { speed } => {
                    (HighlightKind::AirAndLanding, 4.8 + (speed / 4.0).min(4.0))
                }
                SimEvent::Takeoff => (HighlightKind::AirAndLanding, 4.2),
                SimEvent::Crash { energy } => {
                    (HighlightKind::Crash, 6.2 + (energy / 3000.0).min(3.0))
                }
                SimEvent::ObstacleHit { speed, .. } => {
                    (HighlightKind::Crash, 6.5 + (speed / 8.0).min(3.0))
                }
                SimEvent::BindingRelease { .. } => (HighlightKind::Crash, 5.8),
                SimEvent::CrustBreak { .. } => (HighlightKind::DeepPowder, 3.6),
                _ => continue,
            };
            raw.push(Highlight {
                time: ev.record_time,
                kind,
                score,
                preferred_side: CameraSide::Left,
            });
        }

        // Non-maximum suppression: keep the strongest peaks separated by >= 1.8 s.
        raw.sort_by(|a, b| b.score.total_cmp(&a.score));
        let mut selected: Vec<Highlight> = Vec::new();
        for cand in raw {
            if selected.iter().all(|h| (h.time - cand.time).abs() >= 1.8) {
                selected.push(cand);
            }
        }
        selected
    }

    fn partition_windows(
        &self,
        clip: &ReplayClip,
        highlights: &[Highlight],
        start: f64,
        end: f64,
        min_dur: f64,
    ) -> Vec<(f64, f64, Option<Highlight>)> {
        let total = end - start;
        if total <= min_dur * 1.95 {
            let hl = highlights.first().copied();
            return vec![(start, end, hl)];
        }

        // Build cut points starting from segment boundaries, then subdividing long spans
        // so hero highlights land comfortably inside their shots.
        let mut cuts = vec![start];
        for pair in clip.snapshots.windows(2) {
            if pair[0].segment_id != pair[1].segment_id {
                let ct = pair[1].record_time;
                if ct - *cuts.last().unwrap() >= min_dur && end - ct >= min_dur {
                    cuts.push(ct);
                }
            }
        }
        cuts.push(end);

        // An apex is only one instant in a trick. Protect sustained flights, including
        // the lip and first compression, without joining across a replay discontinuity.
        let flights: Vec<_> = clip
            .snapshots
            .chunk_by(|a, b| a.segment_id == b.segment_id && a.snapshot.mode == b.snapshot.mode)
            .filter(|span| span[0].snapshot.mode == SkierMode::Airborne)
            .filter_map(|span| {
                let launch = span[0].record_time;
                let last_air = span.last()?.record_time;
                (last_air - launch >= 0.5).then_some((launch - 0.35, last_air + 0.4))
            })
            .collect();

        let target = self
            .config
            .target_shot_duration_s
            .clamp(min_dur + 0.4, self.config.max_shot_duration_s);
        let mut refined = Vec::new();
        for span in cuts.windows(2) {
            let (s0, s1) = (span[0], span[1]);
            let dur = s1 - s0;
            if refined.is_empty() {
                refined.push(s0);
            }
            // Impact and recovery already change the view. If the slide runs
            // less than one minimum shot past the normal limit, hold it to
            // recovery instead of reframing the same body halfway down.
            let first = clip.snapshots.partition_point(|s| s.record_time < s0);
            let end = clip.snapshots.partition_point(|s| s.record_time < s1);
            let short_slide = dur < self.config.max_shot_duration_s + min_dur
                && clip.snapshots[first..end]
                    .iter()
                    .all(|s| s.snapshot.mode == SkierMode::Crashed);
            if dur <= self.config.max_shot_duration_s || short_slide {
                refined.push(s1);
                continue;
            }
            let n_shots = ((dur / target).round() as usize).max(2);
            let n_shots = n_shots.min((dur / min_dur).floor() as usize).max(1);
            let step = dur / n_shots as f64;
            for k in 1..n_shots {
                let mut ct = s0 + step * k as f64;
                // Nudge cut away from sitting directly on top of a highlight apex.
                for hl in highlights.iter().take(6) {
                    if (hl.time - ct).abs() < 0.55 {
                        // Prefer cutting slightly before the apex so the highlight has anticipation.
                        let shifted = hl.time - 0.85;
                        let prev = *refined.last().unwrap();
                        if shifted - prev >= min_dur && s1 - shifted >= min_dur {
                            ct = shifted;
                        }
                    }
                }
                // Move only editorial cuts to the nearer shoulder of the jump.
                // Omit a cut if the adjacent landing and takeoff pads overlap.
                for &(a, b) in &flights {
                    if a < ct && ct < b {
                        ct = if ct - a < b - ct { a } else { b };
                        break;
                    }
                }
                let prev = *refined.last().unwrap();
                if ct - prev >= min_dur
                    && s1 - ct >= min_dur
                    && !flights.iter().any(|&(a, b)| a < ct && ct < b)
                {
                    refined.push(ct);
                }
            }
            refined.push(s1);
        }

        // Enforce strict minimum duration invariant on every adjacent pair.
        let mut clean = vec![refined[0]];
        for &ct in &refined[1..refined.len() - 1] {
            if ct - *clean.last().unwrap() >= min_dur && end - ct >= min_dur {
                clean.push(ct);
            }
        }
        clean.push(end);

        clean
            .windows(2)
            .map(|w| {
                let (t0, t1) = (w[0], w[1]);
                let hl = highlights
                    .iter()
                    .filter(|h| h.time >= t0 + 0.15 && h.time <= t1 - 0.15)
                    .max_by(|a, b| a.score.total_cmp(&b.score))
                    .copied();
                (t0, t1, hl)
            })
            .collect()
    }

    fn plan_slow_mo(
        &self,
        highlights: &[Highlight],
        start: f64,
        end: f64,
        total_dur: f64,
    ) -> Option<TimeRamp> {
        if total_dur < 1.8 {
            return None;
        }
        let peak = highlights.first()?;
        let hold_half = 0.5 * self.config.slow_mo_hold_s.min(total_dur * 0.25);
        let ramp_in = self.config.slow_mo_ramp_in_s.max(0.15);
        let ramp_out = self.config.slow_mo_ramp_out_s.max(0.15);
        let peak_t = clamp(
            peak.time,
            start + ramp_in + hold_half,
            end - ramp_out - hold_half,
        );
        if peak_t <= start || peak_t >= end {
            return None;
        }
        Some(TimeRamp {
            peak_time: peak_t,
            ramp_in_start: (peak_t - hold_half - ramp_in).max(start),
            hold_start: (peak_t - hold_half).max(start),
            hold_end: (peak_t + hold_half).min(end),
            ramp_out_end: (peak_t + hold_half + ramp_out).min(end),
            min_scale: clamp(self.config.slow_mo_scale, 0.15, 0.85),
        })
    }

    fn choose_shot(
        &self,
        index: usize,
        t0: f64,
        t1: f64,
        highlight: Option<Highlight>,
        contains_slow_mo: bool,
        current_side: CameraSide,
        used_kinds: &[ShotKind],
        clip: &ReplayClip,
        terrain: &dyn Terrain,
    ) -> PlannedShot {
        let mut preferred_kinds = match highlight.map(|h| h.kind) {
            Some(HighlightKind::AirAndLanding) => vec![
                ShotKind::LandingFromBelow,
                ShotKind::LowTracksidePan,
                ShotKind::LongLensFollow,
                ShotKind::HelicopterOrbit,
            ],
            Some(HighlightKind::HeavySpray | HighlightKind::DeepPowder) => vec![
                ShotKind::SprayInLens,
                ShotKind::LowTracksidePan,
                ShotKind::SkiTip,
                ShotKind::HelicopterOrbit,
                ShotKind::LongLensFollow,
            ],
            Some(HighlightKind::ClosePass) => vec![
                ShotKind::Helmet,
                ShotKind::LowTracksidePan,
                ShotKind::SkiTip,
                ShotKind::HelicopterOrbit,
            ],
            Some(HighlightKind::Crash) => vec![
                ShotKind::LowTracksidePan,
                ShotKind::LongLensFollow,
                ShotKind::HelicopterOrbit,
            ],
            Some(HighlightKind::CarveApex) => vec![
                ShotKind::LowTracksidePan,
                ShotKind::SkiTip,
                ShotKind::LongLensFollow,
                ShotKind::HelicopterOrbit,
                ShotKind::SprayInLens,
            ],
            _ => vec![
                ShotKind::LongLensFollow,
                ShotKind::HelicopterOrbit,
                ShotKind::LowTracksidePan,
                ShotKind::SkiTip,
                ShotKind::Helmet,
            ],
        };

        // Never waste the hero slow-motion peak on Helmet POV; showcase the skier and spray.
        if contains_slow_mo {
            preferred_kinds.retain(|&k| k != ShotKind::Helmet);
            preferred_kinds.insert(0, ShotKind::SprayInLens);
            preferred_kinds.insert(1, ShotKind::LowTracksidePan);
            preferred_kinds.insert(2, ShotKind::SkiTip);
        }

        // Opening shot establishes mountain scale or telephoto action; ensure rich palette coverage.
        if index == 0 && !matches!(highlight.map(|h| h.kind), Some(HighlightKind::Crash)) {
            preferred_kinds.insert(0, ShotKind::LongLensFollow);
            preferred_kinds.insert(1, ShotKind::HelicopterOrbit);
        }
        // Always consider the full cinematic palette so variety scoring can select fresh angles.
        for fallback in [
            ShotKind::HelicopterOrbit,
            ShotKind::SkiTip,
            ShotKind::LowTracksidePan,
            ShotKind::SprayInLens,
            ShotKind::LongLensFollow,
            ShotKind::Helmet,
        ] {
            if contains_slow_mo && fallback == ShotKind::Helmet {
                continue;
            }
            if !preferred_kinds.contains(&fallback) {
                preferred_kinds.push(fallback);
            }
        }

        let last_kind = used_kinds.last().copied();
        let mut best_clean: Option<(f64, PlannedShot)> = None;
        let mut best_fallback: Option<(f64, PlannedShot)> = None;
        let mut seen_kinds: Vec<ShotKind> = Vec::with_capacity(preferred_kinds.len());

        for (kind_rank, &kind) in preferred_kinds.iter().enumerate() {
            if seen_kinds.contains(&kind) {
                continue;
            }
            seen_kinds.push(kind);
            let times_used = used_kinds.iter().filter(|&&k| k == kind).count() as f64;
            let repeat_penalty = if last_kind == Some(kind) { 8.0 } else { 0.0 };
            let variety_bonus = if times_used == 0.0 {
                3.2
            } else {
                -3.6 * times_used
            };
            // Gentle editorial rhythm: favour a wide/aerial breather around mid-clip.
            let breather_bonus =
                if index >= 2 && kind == ShotKind::HelicopterOrbit && times_used == 0.0 {
                    2.4
                } else {
                    0.0
                };
            // Hero slow-mo bonus for dramatic close-action exterior angles.
            let slow_mo_bonus = if contains_slow_mo
                && matches!(
                    kind,
                    ShotKind::SprayInLens | ShotKind::LowTracksidePan | ShotKind::LandingFromBelow
                ) {
                3.0
            } else {
                0.0
            };
            let kind_bonus =
                5.0 - kind_rank as f64 * 0.75 + variety_bonus + breather_bonus + slow_mo_bonus
                    - repeat_penalty;

            let candidates =
                self.build_candidates(index, kind, t0, t1, highlight, current_side, clip, terrain);
            for mut shot in candidates {
                let eval = self.verify_shot(&shot, clip, terrain);
                shot.verified_los = eval.los_clear;
                if !eval.terrain_clear || !eval.obstacle_clear {
                    continue;
                }
                // A clear view down the hill from a helmet is still a POV.
                // Prefer a clear view of the skier whenever one is available.
                let best = if eval.los_clear && kind != ShotKind::Helmet {
                    &mut best_clean
                } else {
                    &mut best_fallback
                };
                let score = eval.score + kind_bonus;
                if best.as_ref().is_none_or(|(s, _)| score > *s) {
                    *best = Some((score, shot));
                }
            }
        }

        best_clean
            .or(best_fallback)
            .map(|(_, s)| s)
            .unwrap_or_else(|| {
                // Guaranteed safe fallback: elevated helicopter follow strictly above terrain.
                let params = ShotParams {
                    anchor_time: t0,
                    anchor_pos: DVec3::ZERO,
                    lateral_m: 14.0,
                    ahead_m: 6.0,
                    height_m: 14.0,
                    fov_y_rad: 44.0f64.to_radians(),
                    aperture: ShotKind::HelicopterOrbit.aperture(),
                    orbit_start_rad: current_side.sign() * 0.9,
                    orbit_sweep_rad: 0.35 * current_side.sign(),
                    track_slide_ms: 0.0,
                    ski_index: 0,
                };
                let mut shot = PlannedShot {
                    index,
                    start_time: t0,
                    end_time: t1,
                    kind: ShotKind::HelicopterOrbit,
                    entry_side: current_side,
                    exit_side: current_side,
                    params,
                    verified_los: false,
                };
                shot.verified_los = self.verify_shot(&shot, clip, terrain).los_clear;
                shot
            })
    }

    fn build_candidates(
        &self,
        index: usize,
        kind: ShotKind,
        t0: f64,
        t1: f64,
        highlight: Option<Highlight>,
        current_side: CameraSide,
        clip: &ReplayClip,
        terrain: &dyn Terrain,
    ) -> Vec<PlannedShot> {
        let anchor_time = highlight
            .map(|h| clamp(h.time, t0 + 0.25 * (t1 - t0), t0 + 0.78 * (t1 - t0)))
            .unwrap_or_else(|| lerp(t0, t1, 0.58));
        let Some(anchor_frame) = clip.sample_snapshot(anchor_time) else {
            return Vec::new();
        };
        let anchor_snap = &anchor_frame.snapshot;
        let anchor_pos = snapshot_anchor(anchor_snap);
        let travel = horizontal_travel(anchor_snap);
        let left = DVec3::Y.cross(travel).normalize_or(DVec3::X);
        let side_sign = current_side.sign();
        let mut out = Vec::new();
        let mut push = |entry_side, exit_side, params| {
            out.push(PlannedShot {
                index,
                start_time: t0,
                end_time: t1,
                kind,
                entry_side,
                exit_side,
                params,
                verified_los: false,
            });
        };
        let make =
            |anchor_pos, lateral_m, ahead_m, height_m, fov_deg: f64, track_slide_ms| ShotParams {
                anchor_time,
                anchor_pos,
                lateral_m,
                ahead_m,
                height_m,
                fov_y_rad: fov_deg.to_radians(),
                aperture: kind.aperture(),
                orbit_start_rad: 0.0,
                orbit_sweep_rad: 0.0,
                track_slide_ms,
                ski_index: 0,
            };
        let planted = |lat: f64, ahead: f64, h_off: f64| {
            let mut p = anchor_pos + left * (side_sign * lat) + travel * ahead;
            p.y = terrain.height(p.x, p.z) + h_off;
            p
        };

        match kind {
            ShotKind::LowTracksidePan | ShotKind::SprayInLens | ShotKind::LandingFromBelow => {
                let (specs, slide): (&[(f64, f64, f64, f64)], f64) = match kind {
                    ShotKind::LowTracksidePan => (
                        &[
                            (4.2, 2.2, 0.65, 42.0),
                            (5.6, 3.0, 0.85, 40.0),
                            (3.4, 1.4, 0.55, 46.0),
                            (7.0, 3.8, 1.25, 38.0),
                            (5.0, -1.0, 1.05, 42.0),
                        ],
                        2.8,
                    ),
                    ShotKind::SprayInLens => (
                        &[
                            (3.1, 1.6, 0.52, 48.0),
                            (3.9, 2.4, 0.62, 46.0),
                            (2.8, 0.9, 0.48, 52.0),
                            (4.8, 2.8, 0.80, 44.0),
                        ],
                        2.2,
                    ),
                    _ => (
                        &[
                            (3.8, 7.5, 0.65, 45.0),
                            (5.2, 9.5, 0.85, 42.0),
                            (3.2, 5.5, 0.55, 48.0),
                            (6.5, 11.0, 1.35, 38.0),
                        ],
                        0.3,
                    ),
                };
                for &(lat, ahead, h_off, fov_deg) in specs {
                    push(
                        current_side,
                        current_side,
                        make(
                            planted(lat, ahead, h_off),
                            lat,
                            ahead,
                            h_off,
                            fov_deg,
                            slide,
                        ),
                    );
                }
            }
            ShotKind::LongLensFollow => {
                for &(lat, ahead, h_off, fov_deg) in &[
                    (11.5, 11.0, 2.2, 24.0),
                    (14.5, 14.0, 3.0, 21.0),
                    (9.0, 8.5, 2.6, 26.0),
                    (12.5, -10.5, 3.8, 25.0),
                    (16.0, 10.0, 5.0, 22.0),
                ] {
                    push(
                        current_side,
                        current_side,
                        make(anchor_pos, lat, ahead, h_off, fov_deg, 0.0),
                    );
                }
            }
            ShotKind::HelicopterOrbit => {
                let s = side_sign;
                for &(radius, h_off, start_az, sweep_az, fov_deg) in &[
                    (11.0, 4.2, s * 0.70, -s * 0.55, 36.0),
                    (12.5, 5.0, s * 0.90, -s * 0.65, 34.0),
                    (10.5, 3.8, s * 0.60, s * 0.45, 38.0),
                    (14.5, 6.8, s * 1.05, -s * 0.55, 32.0),
                    (10.5, 20.0, s * 0.70, -s * 0.35, 36.0),
                    (8.5, 24.0, s * 0.50, -s * 0.25, 38.0),
                ] {
                    let exit_side = if sin(start_az + sweep_az) >= 0.0 {
                        CameraSide::Left
                    } else {
                        CameraSide::Right
                    };
                    let mut p = make(anchor_pos, radius, 0.0, h_off, fov_deg, 0.0);
                    p.orbit_start_rad = start_az;
                    p.orbit_sweep_rad = sweep_az;
                    push(current_side, exit_side, p);
                }
            }
            ShotKind::SkiTip => {
                if anchor_snap.mode == SkierMode::Skiing {
                    let pref = usize::from(current_side != CameraSide::Left);
                    for &(ski_idx, ahead, lat, h_off, fov_deg) in &[
                        (pref, 2.25, 0.88, 0.56, 68.0),
                        (pref, 2.55, 1.05, 0.68, 64.0),
                        (1 - pref, 2.25, 0.88, 0.56, 68.0),
                    ] {
                        let mut p = make(anchor_pos, lat, ahead, h_off, fov_deg, 0.0);
                        p.ski_index = ski_idx;
                        push(CameraSide::Center, CameraSide::Center, p);
                    }
                }
            }
            ShotKind::Helmet => {
                if anchor_snap.mode != SkierMode::Crashed {
                    push(
                        CameraSide::Center,
                        CameraSide::Center,
                        make(anchor_pos, 0.0, 0.22, 0.44, 72.0, 0.0),
                    );
                }
            }
        }
        out
    }

    fn verify_shot(
        &self,
        shot: &PlannedShot,
        clip: &ReplayClip,
        terrain: &dyn Terrain,
    ) -> ShotEval {
        let dur = shot.duration();
        let samples = ((dur / 0.14).ceil() as usize).clamp(7, 28);
        let min_clear_req = self.clearance_for(shot);
        let mut terrain_clear = true;
        let mut obstacle_clear = true;
        let mut los_clear = true;
        let mut framing_score = 0.0;
        let mut peak_widening = 0_f64;

        for k in 0..=samples {
            let u = k as f64 / samples as f64;
            let t = lerp(shot.start_time, shot.end_time, u);
            let frame = clip
                .sample_snapshot(t)
                .expect("verify_shot requires a nonempty clip");
            let snap = &frame.snapshot;
            let cam = self.evaluate_ideal_camera(shot, t, snap, terrain);
            let ground_y = terrain.height(cam.position.x, cam.position.z);
            let clearance = cam.position.y - ground_y;
            if clearance < min_clear_req - 1e-4 {
                terrain_clear = false;
            }

            // Camera must never sit inside a tree trunk or rock.
            if !point_clear_of_obstacles(cam.position, self.config.obstacle_clearance_m, terrain) {
                obstacle_clear = false;
            }

            // A ridge can hide the turn while the skier's chest is still
            // visible. Test lower on the body without requiring a clear view
            // all the way to the skis, which can be buried in powder.
            if shot.kind != ShotKind::Helmet {
                let chest = skier_chest_world(snap);
                let body = snapshot_anchor(snap);
                let boots = (snap.boots[0].p + snap.boots[1].p) * 0.5;
                let knees = body.lerp(boots, 0.5);
                let target_body = if snap.mode != SkierMode::Crashed
                    && boots.distance_squared(body) < 4.
                    && knees.y < chest.y
                {
                    knees
                } else {
                    chest
                };
                if !has_clear_los(
                    cam.position,
                    target_body,
                    self.config.los_terrain_margin_m,
                    self.config.los_step_m,
                    terrain,
                ) {
                    los_clear = false;
                }
            }

            // Verify skier sits inside the safe frame with comfortable scale and lead room.
            if shot.kind != ShotKind::Helmet {
                // Prefer a rig that can hold the planned lens through the
                // closest pass. Averaging hides a brief, abrupt zoom out.
                let (_, _, fitted) = self.frame_skier(
                    snap,
                    cam.position,
                    cam.orientation,
                    cam.fov_y_rad,
                    min_clear_req,
                    terrain,
                );
                peak_widening = peak_widening.max(fitted / cam.fov_y_rad - 1.);
                let body = snapshot_anchor(snap);
                if let Some((nx, ny, dist)) = project_point(
                    body,
                    cam.position,
                    cam.orientation,
                    cam.fov_y_rad,
                    self.config.default_aspect,
                ) {
                    if nx.abs() <= self.config.safe_frame_x && ny.abs() <= self.config.safe_frame_y
                    {
                        // Reward balanced framing and comfortable subject size (~1.7 m tall skier).
                        let screen_h = 1.7 / (2.0 * dist * (cam.fov_y_rad * 0.5).tan()).max(1e-3);
                        let ideal_h = match shot.kind {
                            ShotKind::SkiTip => 0.58,
                            ShotKind::SprayInLens => 0.42,
                            ShotKind::LowTracksidePan | ShotKind::LandingFromBelow => 0.34,
                            ShotKind::LongLensFollow => 0.28,
                            ShotKind::HelicopterOrbit => 0.24,
                            ShotKind::Helmet => unreachable!(),
                        };
                        let size_fit =
                            1.0 - ((screen_h - ideal_h).abs() / ideal_h.max(0.15)).min(1.0);
                        let center_fit = 1.0 - 0.5 * (nx * nx + ny * ny).sqrt();
                        framing_score += 2.0 + 2.5 * size_fit + 1.5 * center_fit;
                    } else if nx.abs() <= 0.92 && ny.abs() <= 0.92 {
                        framing_score += 0.3;
                    } else {
                        framing_score -= 4.0;
                    }
                } else {
                    framing_score -= 6.0;
                }
            } else {
                // Helmet POV: reward clear forward sightline down the slope.
                let ahead = cam.position + (cam.orientation * DVec3::Z) * 8.0;
                if has_clear_los(
                    cam.position,
                    ahead,
                    self.config.los_terrain_margin_m,
                    self.config.los_step_m,
                    terrain,
                ) {
                    framing_score += 3.5;
                } else {
                    los_clear = false;
                }
            }
        }

        ShotEval {
            terrain_clear,
            obstacle_clear,
            los_clear,
            score: framing_score / (samples + 1) as f64 - 4. * peak_widening,
        }
    }

    /// Preserve lead room until the skier reaches a safe edge. Work in
    /// camera space so a resize can also reframe a paused shot without a cut.
    pub(super) fn frame_skier(
        &self,
        snap: &Snapshot,
        eye: DVec3,
        rotation: DQuat,
        fov: f64,
        min_clear: f64,
        terrain: &dyn Terrain,
    ) -> (DVec3, DQuat, f64) {
        let cfg = &self.config;
        let safe = DVec2::new(
            cfg.safe_frame_x * cfg.default_aspect.max(0.1),
            cfg.safe_frame_y,
        );
        let half = (fov * 0.5).tan();
        let mut lo = DVec2::splat(f64::INFINITY);
        let mut hi = -lo;
        let mut nearest = f64::INFINITY;
        for point in skier_landmarks(snap) {
            let local = rotation.conjugate() * (point - eye);
            nearest = nearest.min(local.z);
            let projected = local.truncate() / local.z.max(0.08);
            lo = lo.min(projected);
            hi = hi.max(projected);
        }
        let limit = safe * half;
        if nearest > 0.08 && lo.cmpge(-limit).all() && hi.cmple(limit).all() {
            return (eye, rotation, fov);
        }

        // Pan only the overflow. If both edges cannot fit, centre that
        // axis first, then open the lens just enough at the new depths.
        let middle = (lo + hi) * 0.5;
        let room = (limit - (hi - lo) * 0.5).max(DVec2::ZERO);
        let shift = middle - middle.clamp(-room, room);
        // Keep the existing roll instead of banking into a horizontal pan.
        let roll = safe_look_rotation(rotation * DVec3::Z, DVec3::Y).conjugate() * rotation;
        let rotation = safe_look_rotation(rotation * shift.extend(1.), DVec3::Y) * roll;
        let widest = 55_f64.to_radians().tan(); // View::from_replay caps vertical FOV at 110°.
        let mut needed = half;
        let mut back = 0_f64;
        for point in skier_landmarks(snap) {
            let local = rotation.conjugate() * (point - eye);
            let span = (local.truncate().abs() / safe).max_element();
            needed = needed.max(span / local.z.max(0.08));
            back = back.max((span / widest).max(0.1) - local.z);
        }
        // An exceptionally close pass can exceed even the widest lens.
        let mut eye = eye;
        if back > 0. {
            let candidate = eye - (rotation * DVec3::Z) * back;
            if candidate.y >= terrain.height(candidate.x, candidate.z) + min_clear
                && point_clear_of_obstacles(candidate, cfg.obstacle_clearance_m, terrain)
            {
                eye = candidate;
            }
        }
        (eye, rotation, 2. * needed.min(widest).atan())
    }

    pub fn clearance_for(&self, shot: &PlannedShot) -> f64 {
        match shot.kind {
            // The moving eye can be over a different part of the ridge from
            // the ideal shot. Keep the tracking lens at its planned height.
            ShotKind::LongLensFollow => {
                shot.params.height_m.max(self.config.min_ground_clearance_m)
            }
            ShotKind::SkiTip => self.config.ski_tip_clearance_m,
            ShotKind::LowTracksidePan | ShotKind::SprayInLens | ShotKind::LandingFromBelow => {
                self.config.low_shot_clearance_m
            }
            _ => self.config.min_ground_clearance_m,
        }
    }

    /// Evaluates the ideal (unsmoothed) camera pose for `shot` at `replay_time`.
    pub fn evaluate_ideal_camera(
        &self,
        shot: &PlannedShot,
        replay_time: f64,
        snap: &Snapshot,
        terrain: &dyn Terrain,
    ) -> IdealCamera {
        let p = &shot.params;
        let dur = shot.duration().max(1e-4);
        let u = clamp((replay_time - shot.start_time) / dur, 0.0, 1.0);
        let skier_pos = snapshot_anchor(snap);
        let chest = skier_chest_world(snap);
        let travel = horizontal_travel(snap);
        let left = DVec3::Y.cross(travel).normalize_or(DVec3::X);
        let min_clear = self.clearance_for(shot);

        // Lead room: aim ahead horizontally along velocity while damping vertical drop
        // so steep downhill faces never shove the skier into the top edge of the frame.
        let speed = snap.velocity.length();
        let lead_mag = (speed * self.config.lead_time_s).min(self.config.max_lead_m);
        let raw_lead = if speed > 0.5 {
            snap.velocity / speed
        } else {
            travel
        };
        let lead_vec = DVec3::new(raw_lead.x, raw_lead.y * 0.18, raw_lead.z);
        let mut fov_y = p.fov_y_rad;

        let (cam_pos, target) = match shot.kind {
            ShotKind::LowTracksidePan | ShotKind::SprayInLens | ShotKind::LandingFromBelow => {
                // Planted tripod with gentle dolly slide along travel for parallax.
                let dt_anchor = replay_time - p.anchor_time;
                let slide = travel * (p.track_slide_ms * dt_anchor);
                let mut pos = p.anchor_pos + slide;
                let g = terrain.height(pos.x, pos.z);
                pos.y = pos.y.max(g + min_clear);
                // Smooth optical zoom keeps the skier hero-sized on approach & exit,
                // opening wide as they rip past the lens.
                let dist = (skier_pos - pos).length();
                let zoom_t = clamp((dist - 4.5) / 16.0, 0.0, 1.0);
                let pass = lerp(p.fov_y_rad, 18.0f64.to_radians(), zoom_t * 0.72);
                // A fast exit can put the skier 60+ metres from the tripod.
                // Keep about ten metres of vertical scene until the lens
                // reaches its limit, while retaining the wide close pass.
                let distant = 2. * 5.0_f64.atan2(dist);
                fov_y = pass.min(distant).max(TELEPHOTO_DEG.to_radians());
                let close_lead = clamp((dist - 2.5) / 10.0, 0.10, 0.45);
                let target = chest + lead_vec * (lead_mag * close_lead);
                (pos, target)
            }
            ShotKind::LongLensFollow => {
                // Smoothly moves alongside/ahead of the skier on the established side.
                let s = shot.entry_side.sign();
                let mut pos = skier_pos
                    + left * (s * p.lateral_m)
                    + travel * p.ahead_m
                    + DVec3::Y * p.height_m;
                let g = terrain.height(pos.x, pos.z);
                pos.y = pos.y.max(g + min_clear);
                // Keep vertical aim centered on skier chest on steep faces.
                let target = chest + lead_vec * (lead_mag * 0.28);
                (pos, target)
            }
            ShotKind::HelicopterOrbit => {
                // Smooth sweeping aerial arc around the skier.
                let az = p.orbit_start_rad + p.orbit_sweep_rad * smoothstep(0.0, 1.0, u);
                let offset = travel * cos(az) * p.lateral_m + left * sin(az) * p.lateral_m;
                let mut pos = skier_pos + offset + DVec3::Y * p.height_m;
                let g = terrain.height(pos.x, pos.z);
                pos.y = pos.y.max(g + (p.height_m * 0.65).max(min_clear));
                let target = skier_pos + lead_vec * (lead_mag * 0.40) + DVec3::Y * 0.25;
                (pos, target)
            }
            ShotKind::SkiTip => {
                let ski = &snap.skis[p.ski_index.min(1)];
                let side_sign = if p.ski_index == 0 { 1.0 } else { -1.0 };
                let ski_fwd = ski.pose.forward().normalize_or(travel);
                let ski_left = ski.pose.left().normalize_or(left);
                let mut pos = ski.pose.p
                    + ski_fwd * p.ahead_m
                    + ski_left * (side_sign * p.lateral_m)
                    + DVec3::Y * p.height_m;
                let g = terrain.height(pos.x, pos.z);
                pos.y = pos.y.max(g + min_clear);
                // Frame both the flexing ski shovels and the skier's full torso + helmet cleanly.
                let target = ski.pose.p.lerp(chest, 0.56) + DVec3::Y * 0.08;
                (pos, target)
            }
            ShotKind::Helmet => {
                // Pitch slightly down into the fall line so ski tips and slope relief stay visible.
                let base_dir = if speed > 1.0 {
                    (snap.velocity.normalize() * 0.78 + snap.upper.forward() * 0.22).normalize()
                } else {
                    snap.upper.forward().normalize_or(travel)
                };
                let look_dir = (base_dir - DVec3::Y * 0.22).normalize();
                let mount = snap.upper.point(DVec3::new(0.0, p.height_m, p.ahead_m));
                let mut pos = crate::camera::helmet_eye(snap, mount, look_dir, DVec3::Y);
                pos.y = pos.y.max(terrain.height(pos.x, pos.z) + min_clear);
                let target = pos + look_dir * 12.0;
                (pos, target)
            }
        };

        // Ensure the look direction is valid and gently widen FOV if a fast pass gets very close.
        let to_target = target - cam_pos;
        let dist = to_target.length().max(0.25);
        if shot.kind != ShotKind::Helmet && shot.kind != ShotKind::SkiTip && dist < 3.5 {
            let widen = clamp((3.5 - dist) / 3.5, 0.0, 1.0) * 14.0f64.to_radians();
            fov_y = (fov_y + widen).min(68.0f64.to_radians());
        }
        let fwd = to_target / dist;

        // Subtle Dutch/horizon stability: keep world up mostly vertical (tiny roll on Helmet only).
        let up = if shot.kind == ShotKind::Helmet {
            let body_up = snap.upper.up().normalize_or(DVec3::Y);
            DVec3::Y.lerp(body_up, 0.18).normalize()
        } else {
            DVec3::Y
        };
        let orientation = safe_look_rotation(fwd, up);

        IdealCamera {
            position: cam_pos,
            target,
            orientation,
            fov_y_rad: fov_y,
            aperture: p.aperture,
        }
    }
}

struct ShotEval {
    terrain_clear: bool,
    obstacle_clear: bool,
    los_clear: bool,
    score: f64,
}

/// Computes a safe unit horizontal travel direction from velocity or pelvis facing.
pub fn horizontal_travel(snap: &Snapshot) -> DVec3 {
    let flat_v = DVec3::new(snap.velocity.x, 0.0, snap.velocity.z);
    if flat_v.length_squared() > 0.25 {
        return flat_v.normalize();
    }
    let f = snap.pelvis.forward();
    let flat_f = DVec3::new(f.x, 0.0, f.z);
    if flat_f.length_squared() > 1e-4 {
        flat_f.normalize()
    } else {
        DVec3::Z
    }
}

/// World-space chest / upper torso target for framing and LOS checks.
#[inline]
pub fn skier_chest_world(snap: &Snapshot) -> DVec3 {
    if snap.mode == SkierMode::Crashed && snap.ragdoll[2].p.length_squared() > 1e-6 {
        snap.ragdoll[2].p
    } else if snap.upper.p.length_squared() > 1e-6 {
        snap.upper.p
    } else {
        snapshot_anchor(snap) + DVec3::Y * 0.35
    }
}

/// Include the helmet, shoulders, boots and flexed ski ends. A released
/// ski can slide well away from a fallen skier and must not pull the shot.
fn skier_landmarks(snap: &Snapshot) -> impl Iterator<Item = DVec3> + '_ {
    let chest = skier_chest_world(snap);
    let body = snapshot_anchor(snap);
    let head = snap.ragdoll[RagdollBone::Head as usize];
    let top = if snap.mode == SkierMode::Crashed && head.p.distance_squared(chest) < 1. {
        head.p + head.up() * 0.18
    } else {
        chest + snap.upper.up() * 0.52
    };
    let shoulder = snap.upper.left() * 0.3;
    let boots = snap
        .boots
        .iter()
        .map(|b| b.p)
        .filter(move |p| p.distance_squared(body) < 4.);
    let ends = snap.skis.iter().filter(|ski| ski.attached).flat_map(|ski| {
        [ski.nodes[0], ski.nodes[SKI_NODES - 1]]
            .map(|node| ski.pose.point(DVec3::new(0., node.height, node.s)))
    });
    [body, chest, top, chest + shoulder, chest - shoulder]
        .into_iter()
        .chain(boots)
        .chain(ends)
}

/// Safe `look_rotation` that guards against near-parallel forward and up vectors.
pub fn safe_look_rotation(forward: DVec3, up: DVec3) -> DQuat {
    let z = forward.normalize_or(DVec3::Z);
    let u = if z.dot(up).abs() > 0.98 { DVec3::X } else { up };
    look_rotation(z, u)
}

/// Surface distance from `p` to an obstacle (negative if inside).
pub fn obstacle_surface_distance(p: DVec3, obs: &Obstacle) -> f64 {
    match obs.kind {
        ObstacleKind::Tree => {
            let horiz = (p.x - obs.position.x).hypot(p.z - obs.position.z) - obs.radius;
            let vert = if p.y < obs.position.y {
                obs.position.y - p.y
            } else if p.y > obs.position.y + obs.height {
                p.y - (obs.position.y + obs.height)
            } else {
                0.0
            };
            if horiz > 0.0 && vert > 0.0 {
                horiz.hypot(vert)
            } else {
                horiz.max(vert)
            }
        }
        ObstacleKind::Rock => (p - obs.position).length() - obs.radius,
    }
}

/// Returns `true` if `p` is at least `margin` metres outside all trees and rocks.
pub fn point_clear_of_obstacles(p: DVec3, margin: f64, terrain: &dyn Terrain) -> bool {
    let mut clear = true;
    terrain.obstacles(p.x, p.z, margin + 3.0, &mut |o| {
        if obstacle_surface_distance(p, o) < margin {
            clear = false;
        }
    });
    clear
}

/// Checks unobstructed line of sight between `from` and `to` against terrain height and obstacles.
pub fn has_clear_los(
    from: DVec3,
    to: DVec3,
    terrain_margin: f64,
    step_m: f64,
    terrain: &dyn Terrain,
) -> bool {
    let delta = to - from;
    let dist = delta.length();
    if dist < 0.4 {
        return true;
    }

    // 1. Raymarch against terrain heightfield.
    let step = step_m.max(0.25);
    let n_steps = (dist / step).ceil() as usize;
    for i in 1..n_steps {
        let s = i as f64 / n_steps as f64;
        // Skip the very end close to the skier's boots/snow contact.
        if s * dist > dist - 0.35 {
            break;
        }
        let pt = from + delta * s;
        if pt.y < terrain.height(pt.x, pt.z) + terrain_margin {
            return false;
        }
    }

    // 2. Segment intersection against trees (vertical cylinders) and rocks (spheres).
    let mid = 0.5 * (from + to);
    let query_r = 0.5 * dist + 2.5;
    let mut clear = true;
    terrain.obstacles(mid.x, mid.z, query_r, &mut |o| {
        if !clear {
            return;
        }
        if segment_hits_obstacle(from, to, o, 0.14) {
            clear = false;
        }
    });
    clear
}

fn segment_hits_obstacle(a: DVec3, b: DVec3, obs: &Obstacle, pad: f64) -> bool {
    let r = obs.radius + pad;
    let ab = b - a;
    let len_sq = ab.length_squared();
    if len_sq < 1e-8 {
        return obstacle_surface_distance(a, obs) < pad;
    }
    match obs.kind {
        ObstacleKind::Rock => {
            let t = clamp((obs.position - a).dot(ab) / len_sq, 0.0, 1.0);
            let closest = a + ab * t;
            (closest - obs.position).length_squared() < r * r
        }
        ObstacleKind::Tree => {
            let ab2_x = ab.x;
            let ab2_z = ab.z;
            let len2_sq = ab2_x * ab2_x + ab2_z * ab2_z;
            let t = if len2_sq > 1e-8 {
                clamp(
                    ((obs.position.x - a.x) * ab2_x + (obs.position.z - a.z) * ab2_z) / len2_sq,
                    0.0,
                    1.0,
                )
            } else {
                0.0
            };
            let closest = a + ab * t;
            let dx = closest.x - obs.position.x;
            let dz = closest.z - obs.position.z;
            if dx * dx + dz * dz >= r * r {
                return false;
            }
            closest.y >= obs.position.y - 0.1 && closest.y <= obs.position.y + obs.height + 0.1
        }
    }
}

/// Projects a world point into camera NDC `([-1, 1], [-1, 1])` plus forward depth.
/// Camera convention matches Firn body/pose axes: `+Z` forward, `+Y` up, `+X` left.
pub fn project_point(
    world_pt: DVec3,
    cam_pos: DVec3,
    cam_rot: DQuat,
    fov_y_rad: f64,
    aspect: f64,
) -> Option<(f64, f64, f64)> {
    let local = cam_rot.conjugate() * (world_pt - cam_pos);
    let depth = local.z;
    if depth <= 0.05 {
        return None;
    }
    let tan_half_y = (fov_y_rad * 0.5).tan().max(1e-4);
    let tan_half_x = tan_half_y * aspect.max(0.1);
    // +X is left in camera frame, so screen-right NDC X is `-local.x`.
    let nx = -local.x / (depth * tan_half_x);
    let ny = local.y / (depth * tan_half_y);
    Some((nx, ny, depth))
}

/// Evaluates subtle handheld camera sway (zero when `reduced_motion` is true).
pub fn handheld_offset(
    t: f64,
    pos_amp: f64,
    rot_amp: f64,
    base_freq_hz: f64,
    reduced_motion: bool,
) -> (DVec3, DQuat) {
    if reduced_motion || (pos_amp <= 0.0 && rot_amp <= 0.0) {
        return (DVec3::ZERO, DQuat::IDENTITY);
    }
    let w = TAU * base_freq_hz;
    // Incommensurate low-frequency sum gives organic handheld breathing without jitter.
    let px = pos_amp * (0.60 * sin(w * t * 0.73) + 0.40 * cos(w * t * 1.19 + 1.1));
    let py = pos_amp * (0.65 * sin(w * t * 0.91 + 0.4) + 0.35 * sin(w * t * 1.63 + 2.3));
    let pz = pos_amp * 0.45 * cos(w * t * 0.57 + 0.8);

    let pitch = rot_amp * (0.60 * sin(w * t * 0.83 + 0.2) + 0.40 * sin(w * t * 1.47 + 1.9));
    let yaw = rot_amp * (0.65 * cos(w * t * 0.67 + 1.3) + 0.35 * sin(w * t * 1.31 + 0.5));
    let roll = rot_amp * 0.55 * sin(w * t * 0.53 + PI * 0.3);

    let rot = DQuat::from_euler(glam::EulerRot::YXZ, yaw, pitch, roll);
    (DVec3::new(px, py, pz), rot)
}
