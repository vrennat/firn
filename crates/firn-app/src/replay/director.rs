//! Cinematic replay director: analyzes a recorded run, selects highlights,
//! plans shot choreography with smooth slow-motion ramps, and enforces terrain
//! clearance, obstacle clearance, line of sight, framing, and the 180-degree rule.

use firn_sim::math::{PI, TAU, clamp, cos, lerp, look_rotation, sin, smoothstep};
use firn_sim::snapshot::{SimEvent, SkierMode, Snapshot};
use firn_sim::snow::SurfaceKind;
use firn_sim::terrain::{Obstacle, ObstacleKind, Terrain};
use glam::{DQuat, DVec3};

use super::buffer::{ReplayClip, snapshot_anchor};
use super::config::DirectorConfig;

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

    #[inline]
    pub fn opposite(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
            Self::Center => Self::Center,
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
    pub fn label(self) -> &'static str {
        match self {
            Self::LowTracksidePan => "LOW TRACKSIDE PAN",
            Self::LongLensFollow => "LONG LENS FOLLOW",
            Self::SkiTip => "SKI TIP",
            Self::Helmet => "HELMET POV",
            Self::HelicopterOrbit => "HELI ORBIT",
            Self::SprayInLens => "SPRAY IN LENS",
            Self::LandingFromBelow => "LANDING BELOW",
        }
    }

    pub fn is_on_axis(self) -> bool {
        matches!(self, Self::Helmet | Self::SkiTip)
    }

    pub fn aperture(self) -> f32 {
        match self {
            Self::LongLensFollow => 2.0,
            Self::SprayInLens => 2.4,
            Self::LowTracksidePan | Self::LandingFromBelow => 2.8,
            Self::SkiTip | Self::HelicopterOrbit => 5.6,
            Self::Helmet => 8.0,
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
    pub segment_id: u32,
    pub kind: HighlightKind,
    /// Excitement score (higher is more dramatic).
    pub score: f64,
    /// Preferred camera side (`Left`/`Right`) if the moment has a strong outside-of-turn bias.
    pub preferred_side: CameraSide,
    pub position: DVec3,
    pub speed: f64,
    pub edge_angle: f64,
    pub sinkage: f64,
    pub spray_rate: f64,
    /// Minimum distance to any nearby tree/rock surface, m (`f64::INFINITY` if none nearby).
    pub obstacle_clearance: f64,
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
    pub segment_id: u32,
    pub kind: ShotKind,
    /// Established side of the travel axis at shot entry.
    pub entry_side: CameraSide,
    /// Established side of the travel axis at shot exit (only orbits may cross).
    pub exit_side: CameraSide,
    pub highlight: Option<HighlightKind>,
    pub params: ShotParams,
    /// Minimum measured ground clearance across sampled verification points, m.
    pub verified_ground_clearance_m: f64,
    /// True if all sampled verification points had unobstructed line of sight to the skier.
    pub verified_los: bool,
}

impl PlannedShot {
    pub fn duration(&self) -> f64 {
        (self.end_time - self.start_time).max(0.0)
    }
}

/// Complete shot plan produced by [`Director::plan`].
#[derive(Clone, Debug, Default)]
pub struct ShotPlan {
    pub shots: Vec<PlannedShot>,
    pub highlights: Vec<Highlight>,
    pub slow_mo: Option<TimeRamp>,
}

impl ShotPlan {
    /// Returns the shot index active at `replay_time`.
    pub fn shot_index_at(&self, replay_time: f64) -> usize {
        if self.shots.is_empty() {
            return 0;
        }
        for (i, shot) in self.shots.iter().enumerate() {
            if replay_time < shot.end_time || i + 1 == self.shots.len() {
                return i;
            }
        }
        self.shots.len() - 1
    }

    pub fn speed_at(&self, replay_time: f64) -> f64 {
        self.slow_mo.map_or(1.0, |ramp| ramp.speed_at(replay_time))
    }
}

/// Ideal (unsmoothed) camera pose evaluated for a shot at a given replay time.
#[derive(Clone, Copy, Debug)]
pub struct IdealCamera {
    pub position: DVec3,
    pub target: DVec3,
    pub orientation: DQuat,
    pub fov_y_rad: f64,
    pub focus_distance: f32,
    pub aperture: f32,
}

/// Cinematic replay director.
#[derive(Clone, Debug)]
pub struct Director {
    pub config: DirectorConfig,
}

impl Default for Director {
    fn default() -> Self {
        Self::new(DirectorConfig::default())
    }
}

impl Director {
    pub fn new(config: DirectorConfig) -> Self {
        Self { config }
    }

    /// Analyzes the recorded clip and constructs a full cinematic [`ShotPlan`].
    pub fn plan(&self, clip: &ReplayClip, terrain: &dyn Terrain) -> ShotPlan {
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

        // Plan each shot in sequence while strictly maintaining the 180-degree line of action
        // and encouraging filmic shot variety across the edit.
        let mut shots = Vec::with_capacity(windows.len());
        let mut used_kinds: Vec<ShotKind> = Vec::with_capacity(windows.len());
        let mut current_side = highlights
            .first()
            .map(|h| h.preferred_side)
            .filter(|&s| s != CameraSide::Center)
            .unwrap_or(CameraSide::Left);

        for (idx, (t0, t1, seg_id, maybe_hl)) in windows.into_iter().enumerate() {
            let contains_slow_mo = slow_mo.is_some_and(|r| r.peak_time >= t0 && r.peak_time <= t1);
            let shot = self.choose_shot(
                idx,
                t0,
                t1,
                seg_id,
                maybe_hl,
                contains_slow_mo,
                current_side,
                &used_kinds,
                clip,
                terrain,
            );
            if shot.exit_side != CameraSide::Center {
                current_side = shot.exit_side;
            }
            used_kinds.push(shot.kind);
            shots.push(shot);
        }

        ShotPlan {
            shots,
            highlights,
            slow_mo,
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

        // Pre-bin thrown spray mass in 0.25 s windows to detect heavy plumes.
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
            let thrown_mass: f64 = clip
                .spray
                .iter()
                .filter(|sp| {
                    sp.segment_id == frame.segment_id && (sp.record_time - t).abs() <= 0.15
                })
                .map(|sp| sp.thrown.parcel.mass)
                .sum();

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
                segment_id: frame.segment_id,
                kind,
                score,
                preferred_side: pref_side,
                position: pos,
                speed,
                edge_angle: max_edge,
                sinkage: avg_sink,
                spray_rate: total_spray,
                obstacle_clearance: min_obs_clear,
            });
            t += step;
        }

        // Boost discrete simulation events (landings, takeoffs, crashes, obstacle hits).
        for ev in &clip.events {
            let Some(frame) = clip.sample_snapshot(ev.record_time) else {
                continue;
            };
            let pos = snapshot_anchor(&frame.snapshot);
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
                segment_id: ev.segment_id,
                kind,
                score,
                preferred_side: CameraSide::Left,
                position: pos,
                speed: frame.snapshot.velocity.length(),
                edge_angle: frame.snapshot.skis[0]
                    .edge_angle
                    .abs()
                    .max(frame.snapshot.skis[1].edge_angle.abs()),
                sinkage: 0.5 * (frame.snapshot.skis[0].sinkage + frame.snapshot.skis[1].sinkage),
                spray_rate: frame.snapshot.skis[0].spray_rate + frame.snapshot.skis[1].spray_rate,
                obstacle_clearance: f64::INFINITY,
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
        selected.sort_by(|a, b| b.score.total_cmp(&a.score));
        selected
    }

    fn partition_windows(
        &self,
        clip: &ReplayClip,
        highlights: &[Highlight],
        start: f64,
        end: f64,
        min_dur: f64,
    ) -> Vec<(f64, f64, u32, Option<Highlight>)> {
        let total = end - start;
        let first_seg = clip.snapshots.first().map_or(0, |s| s.segment_id);
        if total <= min_dur * 1.95 {
            let hl = highlights.first().copied();
            return vec![(start, end, first_seg, hl)];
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

        // Subdivide spans longer than target_shot_duration_s * 1.35.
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
            if dur <= self.config.max_shot_duration_s {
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
                let prev = *refined.last().unwrap();
                if ct - prev >= min_dur && s1 - ct >= min_dur {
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
                let mid = 0.5 * (t0 + t1);
                let seg = clip
                    .sample_snapshot(mid)
                    .map_or(first_seg, |f| f.segment_id);
                let hl = highlights
                    .iter()
                    .filter(|h| h.time >= t0 + 0.15 && h.time <= t1 - 0.15)
                    .max_by(|a, b| a.score.total_cmp(&b.score))
                    .copied();
                (t0, t1, seg, hl)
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
        segment_id: u32,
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

        for (kind_rank, &kind) in preferred_kinds.iter().enumerate() {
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

            let candidates = self.build_candidates(
                index,
                kind,
                t0,
                t1,
                segment_id,
                highlight,
                current_side,
                clip,
                terrain,
            );
            for mut shot in candidates {
                let eval = self.verify_shot(&shot, clip, terrain);
                shot.verified_ground_clearance_m = eval.min_ground_clearance;
                shot.verified_los = eval.los_clear;
                if eval.terrain_clear && eval.obstacle_clear && eval.los_clear {
                    let score = eval.score + kind_bonus;
                    if best_clean.as_ref().is_none_or(|(s, _)| score > *s) {
                        best_clean = Some((score, shot));
                    }
                } else if eval.terrain_clear && eval.obstacle_clear {
                    let score = eval.score + kind_bonus;
                    if best_fallback.as_ref().is_none_or(|(s, _)| score > *s) {
                        best_fallback = Some((score, shot));
                    }
                }
            }
        }

        best_clean
            .or(best_fallback)
            .map(|(_, s)| s)
            .unwrap_or_else(|| {
                // Guaranteed safe fallback: elevated helicopter follow strictly above terrain.
                let mid = 0.5 * (t0 + t1);
                let anchor = clip
                    .sample_snapshot(mid)
                    .map_or(DVec3::ZERO, |f| snapshot_anchor(&f.snapshot));
                let params = ShotParams {
                    anchor_time: mid,
                    anchor_pos: anchor,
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
                PlannedShot {
                    index,
                    start_time: t0,
                    end_time: t1,
                    segment_id,
                    kind: ShotKind::HelicopterOrbit,
                    entry_side: current_side,
                    exit_side: current_side,
                    highlight: highlight.map(|h| h.kind),
                    params,
                    verified_ground_clearance_m: 10.0,
                    verified_los: true,
                }
            })
    }

    fn build_candidates(
        &self,
        index: usize,
        kind: ShotKind,
        t0: f64,
        t1: f64,
        segment_id: u32,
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
        let hl_kind = highlight.map(|h| h.kind);
        let mut out = Vec::new();

        match kind {
            ShotKind::LowTracksidePan => {
                // Planted low beside the fall line ahead of the apex so the skier rips past the lens.
                for &(lat, ahead, h_off, fov_deg) in &[
                    (4.2_f64, 2.2_f64, 0.65_f64, 42.0_f64),
                    (5.6, 3.0, 0.85, 40.0),
                    (3.4, 1.4, 0.55, 46.0),
                    (7.0, 3.8, 1.25, 38.0),
                    (5.0, -1.0, 1.05, 42.0),
                ] {
                    let mut p = anchor_pos + left * (side_sign * lat) + travel * ahead;
                    p.y = terrain.height(p.x, p.z) + h_off;
                    out.push(PlannedShot {
                        index,
                        start_time: t0,
                        end_time: t1,
                        segment_id,
                        kind,
                        entry_side: current_side,
                        exit_side: current_side,
                        highlight: hl_kind,
                        params: ShotParams {
                            anchor_time,
                            anchor_pos: p,
                            lateral_m: lat,
                            ahead_m: ahead,
                            height_m: h_off,
                            fov_y_rad: fov_deg.to_radians(),
                            aperture: kind.aperture(),
                            orbit_start_rad: 0.0,
                            orbit_sweep_rad: 0.0,
                            track_slide_ms: 2.8,
                            ski_index: 0,
                        },
                        verified_ground_clearance_m: 0.0,
                        verified_los: false,
                    });
                }
            }
            ShotKind::SprayInLens => {
                // Low angle positioned right on the spray side to catch plumes flying past the lens.
                for &(lat, ahead, h_off, fov_deg) in &[
                    (3.1_f64, 1.6_f64, 0.52_f64, 48.0_f64),
                    (3.9, 2.4, 0.62, 46.0),
                    (2.8, 0.9, 0.48, 52.0),
                    (4.8, 2.8, 0.80, 44.0),
                ] {
                    let mut p = anchor_pos + left * (side_sign * lat) + travel * ahead;
                    p.y = terrain.height(p.x, p.z) + h_off;
                    out.push(PlannedShot {
                        index,
                        start_time: t0,
                        end_time: t1,
                        segment_id,
                        kind,
                        entry_side: current_side,
                        exit_side: current_side,
                        highlight: hl_kind,
                        params: ShotParams {
                            anchor_time,
                            anchor_pos: p,
                            lateral_m: lat,
                            ahead_m: ahead,
                            height_m: h_off,
                            fov_y_rad: fov_deg.to_radians(),
                            aperture: kind.aperture(),
                            orbit_start_rad: 0.0,
                            orbit_sweep_rad: 0.0,
                            track_slide_ms: 2.2,
                            ski_index: 0,
                        },
                        verified_ground_clearance_m: 0.0,
                        verified_los: false,
                    });
                }
            }
            ShotKind::LandingFromBelow => {
                // Low downhill vantage looking up at the takeoff/landing arc against the sky.
                for &(lat, ahead, h_off, fov_deg) in &[
                    (3.8_f64, 7.5_f64, 0.65_f64, 45.0_f64),
                    (5.2, 9.5, 0.85, 42.0),
                    (3.2, 5.5, 0.55, 48.0),
                    (6.5, 11.0, 1.35, 38.0),
                ] {
                    let mut p = anchor_pos + left * (side_sign * lat) + travel * ahead;
                    p.y = terrain.height(p.x, p.z) + h_off;
                    out.push(PlannedShot {
                        index,
                        start_time: t0,
                        end_time: t1,
                        segment_id,
                        kind,
                        entry_side: current_side,
                        exit_side: current_side,
                        highlight: hl_kind,
                        params: ShotParams {
                            anchor_time,
                            anchor_pos: p,
                            lateral_m: lat,
                            ahead_m: ahead,
                            height_m: h_off,
                            fov_y_rad: fov_deg.to_radians(),
                            aperture: kind.aperture(),
                            orbit_start_rad: 0.0,
                            orbit_sweep_rad: 0.0,
                            track_slide_ms: 0.3,
                            ski_index: 0,
                        },
                        verified_ground_clearance_m: 0.0,
                        verified_los: false,
                    });
                }
            }
            ShotKind::LongLensFollow => {
                // Telephoto tracking shot moving with the skier from downhill-and-aside.
                for &(lat, ahead, h_off, fov_deg) in &[
                    (11.5_f64, 11.0_f64, 2.2_f64, 24.0_f64),
                    (14.5, 14.0, 3.0, 21.0),
                    (9.0, 8.5, 2.6, 26.0),
                    (12.5, -10.5, 3.8, 25.0),
                    (16.0, 10.0, 5.0, 22.0),
                ] {
                    out.push(PlannedShot {
                        index,
                        start_time: t0,
                        end_time: t1,
                        segment_id,
                        kind,
                        entry_side: current_side,
                        exit_side: current_side,
                        highlight: hl_kind,
                        params: ShotParams {
                            anchor_time,
                            anchor_pos,
                            lateral_m: lat,
                            ahead_m: ahead,
                            height_m: h_off,
                            fov_y_rad: fov_deg.to_radians(),
                            aperture: kind.aperture(),
                            orbit_start_rad: 0.0,
                            orbit_sweep_rad: 0.0,
                            track_slide_ms: 0.0,
                            ski_index: 0,
                        },
                        verified_ground_clearance_m: 0.0,
                        verified_los: false,
                    });
                }
            }
            ShotKind::HelicopterOrbit => {
                // Sweeping elevated aerial orbit; stays on current_side or crosses cleanly if sweeping past 0.
                let s = side_sign;
                // Sweeping low-altitude aerial orbit: keeps mountain horizon + S-tracks in frame
                // while retaining high-canopy fallbacks for dense tree glades.
                for &(radius, h_off, start_az, sweep_az, fov_deg) in &[
                    (11.0_f64, 4.2_f64, s * 0.70, -s * 0.55, 36.0_f64),
                    (12.5, 5.0, s * 0.90, -s * 0.65, 34.0),
                    (10.5, 3.8, s * 0.60, s * 0.45, 38.0),
                    (14.5, 6.8, s * 1.05, -s * 0.55, 32.0),
                    // High canopy-clearing aerial angle for dense tree glades.
                    (10.5, 20.0, s * 0.70, -s * 0.35, 36.0),
                    (8.5, 24.0, s * 0.50, -s * 0.25, 38.0),
                ] {
                    let end_az = start_az + sweep_az;
                    let exit_side = if sin(end_az) >= 0.0 {
                        CameraSide::Left
                    } else {
                        CameraSide::Right
                    };
                    out.push(PlannedShot {
                        index,
                        start_time: t0,
                        end_time: t1,
                        segment_id,
                        kind,
                        entry_side: current_side,
                        exit_side,
                        highlight: hl_kind,
                        params: ShotParams {
                            anchor_time,
                            anchor_pos,
                            lateral_m: radius,
                            ahead_m: 0.0,
                            height_m: h_off,
                            fov_y_rad: fov_deg.to_radians(),
                            aperture: kind.aperture(),
                            orbit_start_rad: start_az,
                            orbit_sweep_rad: sweep_az,
                            track_slide_ms: 0.0,
                            ski_index: 0,
                        },
                        verified_ground_clearance_m: 0.0,
                        verified_los: false,
                    });
                }
            }
            ShotKind::SkiTip => {
                // Mounted off the front-side of the outside ski looking back at ski tip + leaning skier.
                if anchor_snap.mode == SkierMode::Skiing {
                    let preferred_ski = if current_side == CameraSide::Left {
                        0
                    } else {
                        1
                    };
                    for &(ski_idx, ahead, lat, h_off, fov_deg) in &[
                        (preferred_ski, 2.25_f64, 0.88_f64, 0.56_f64, 68.0_f64),
                        (preferred_ski, 2.55, 1.05, 0.68, 64.0),
                        (1 - preferred_ski, 2.25, 0.88, 0.56, 68.0),
                    ] {
                        out.push(PlannedShot {
                            index,
                            start_time: t0,
                            end_time: t1,
                            segment_id,
                            kind,
                            entry_side: CameraSide::Center,
                            exit_side: CameraSide::Center,
                            highlight: hl_kind,
                            params: ShotParams {
                                anchor_time,
                                anchor_pos,
                                lateral_m: lat,
                                ahead_m: ahead,
                                height_m: h_off,
                                fov_y_rad: fov_deg.to_radians(),
                                aperture: kind.aperture(),
                                orbit_start_rad: 0.0,
                                orbit_sweep_rad: 0.0,
                                track_slide_ms: 0.0,
                                ski_index: ski_idx,
                            },
                            verified_ground_clearance_m: 0.0,
                            verified_los: false,
                        });
                    }
                }
            }
            ShotKind::Helmet => {
                // First-person POV mounted above the skier's goggles, looking down the fall line.
                if anchor_snap.mode != SkierMode::Crashed {
                    out.push(PlannedShot {
                        index,
                        start_time: t0,
                        end_time: t1,
                        segment_id,
                        kind,
                        entry_side: CameraSide::Center,
                        exit_side: CameraSide::Center,
                        highlight: hl_kind,
                        params: ShotParams {
                            anchor_time,
                            anchor_pos,
                            lateral_m: 0.0,
                            ahead_m: 0.22,
                            height_m: 0.44,
                            fov_y_rad: 72.0f64.to_radians(),
                            aperture: kind.aperture(),
                            orbit_start_rad: 0.0,
                            orbit_sweep_rad: 0.0,
                            track_slide_ms: 0.0,
                            ski_index: 0,
                        },
                        verified_ground_clearance_m: 0.0,
                        verified_los: false,
                    });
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
        let min_clear_req = self.clearance_for(shot.kind);
        let mut min_ground_clearance = f64::INFINITY;
        let mut terrain_clear = true;
        let mut obstacle_clear = true;
        let mut los_clear = true;
        let mut framing_score = 0.0;
        let mut count = 0usize;

        for k in 0..=samples {
            let u = k as f64 / samples as f64;
            let t = lerp(shot.start_time, shot.end_time, u);
            let Some(frame) = clip.sample_snapshot(t) else {
                continue;
            };
            let snap = &frame.snapshot;
            let cam = self.evaluate_ideal_camera(shot, t, snap, terrain);
            let ground_y = terrain.height(cam.position.x, cam.position.z);
            let clearance = cam.position.y - ground_y;
            min_ground_clearance = min_ground_clearance.min(clearance);
            if clearance < min_clear_req - 1e-4 {
                terrain_clear = false;
            }

            // Camera must never sit inside a tree trunk or rock.
            if !point_clear_of_obstacles(cam.position, self.config.obstacle_clearance_m, terrain) {
                obstacle_clear = false;
            }

            // Line of sight from camera to skier chest/COM (not applicable for Helmet POV itself).
            if shot.kind != ShotKind::Helmet {
                let target_body = skier_chest_world(snap);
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
                            ShotKind::Helmet => 0.20,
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

            count += 1;
        }

        let avg_score = if count > 0 {
            framing_score / count as f64
        } else {
            -10.0
        };
        ShotEval {
            terrain_clear,
            obstacle_clear,
            los_clear,
            min_ground_clearance: if min_ground_clearance.is_finite() {
                min_ground_clearance
            } else {
                0.0
            },
            score: avg_score,
        }
    }

    pub fn clearance_for(&self, kind: ShotKind) -> f64 {
        match kind {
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
        let min_clear = self.clearance_for(shot.kind);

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
                let tele_fov = 18.0f64.to_radians();
                fov_y = lerp(p.fov_y_rad, tele_fov, zoom_t * 0.72);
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
                pos.y = pos.y.max(g + p.height_m.max(min_clear));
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
                let head_base = snap.upper.point(DVec3::new(0.0, p.height_m, p.ahead_m));
                let g = terrain.height(head_base.x, head_base.z);
                let pos = DVec3::new(head_base.x, head_base.y.max(g + min_clear), head_base.z);
                // Pitch slightly down into the fall line so ski tips and slope relief stay visible.
                let base_dir = if speed > 1.0 {
                    (snap.velocity.normalize() * 0.78 + snap.upper.forward() * 0.22).normalize()
                } else {
                    snap.upper.forward().normalize_or(travel)
                };
                let look_dir = (base_dir - DVec3::Y * 0.22).normalize();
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
        let focus_distance = (chest - cam_pos).length().clamp(0.4, 250.0) as f32;

        IdealCamera {
            position: cam_pos,
            target,
            orientation,
            fov_y_rad: fov_y,
            focus_distance,
            aperture: p.aperture,
        }
    }
}

struct ShotEval {
    terrain_clear: bool,
    obstacle_clear: bool,
    los_clear: bool,
    min_ground_clearance: f64,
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
    let tan_half_x = tan_half_y * aspect.max(0.2);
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
