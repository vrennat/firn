//! End-of-route ski-through finish goals derived from authored run paths,
//! stations, park lanes and Expedition objectives.
//!
//! Each [`FinishGoal`] respects local snow height and travel direction,
//! groups converging runs into a single shared portal, stays clear of
//! braking banks and scenery, and provides pure oriented plane-crossing
//! geometry shared by gameplay detection, rendering and validation tests.

use crate::{Mountain, World};
use firn_sim::math::{atan, hypot};
use firn_sim::terrain::Terrain;
use glam::{DVec2, DVec3};

/// Clear vertical headroom from the highest snow across the opening to the
/// underside of the overhead truss, m. Matches Firn's lift/scenery headroom rule.
pub const CLEARANCE: f64 = 7.0;
/// Lateral forgiveness outside the inner pylon face when crossing at speed, m.
pub const EDGE_FORGIVENESS: f64 = 1.6;
/// Outer pylon upper column radius used for both geometry and physical contact, m.
pub const PYLON_RADIUS: f64 = 0.36;
/// Dressed-stone pier base radius matched between finish geometry and physical contact, m.
pub const PYLON_PLINTH_RADIUS: f64 = 0.56;
/// Height of the stone pier base above snow before the timber A-frame rises, m.
pub const PYLON_PLINTH_HEIGHT: f64 = 1.18;
/// Distance inside the map edge that pylon centres stay clear of, m.
const EDGE_MARGIN: f64 = 10.0;
/// Uphill distances for flanking approach wayfinder pennants, m.
const APPROACH_OFFSETS: [(f64, f64); 2] = [(17.0, 1.8), (35.0, 3.8)];

/// Visual and semantic role of a ski-through finish portal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoalKind {
    /// Shared mountain arrival plaza or interchange (e.g. Bell House, Village Square).
    Station,
    /// Standalone mountain, canyon or lap run finish.
    Run,
    /// Terrain park lane finish placed on the flat runout before the braking bank.
    Park,
    /// Seeded Expedition leg finish portal.
    Expedition,
}

/// One ski-through finish portal in world space.
#[derive(Clone, Debug, PartialEq)]
pub struct FinishGoal {
    /// Index in [`World::finishes`] (0 for dynamic Expedition goals).
    pub id: usize,
    /// Destination or run name shown on completion.
    pub label: String,
    pub kind: GoalKind,
    /// Threshold centre on the snow surface.
    pub center: DVec3,
    /// Unit horizontal arrival direction (x, z).
    pub forward: DVec2,
    /// Unit horizontal vector pointing to the skier's left: `(forward.y, -forward.x)`.
    pub left: DVec2,
    /// Half-width of the clear ski-through opening between pylon centres, m.
    pub half_width: f64,
    /// Vertical headroom above the highest snow across the opening, m.
    pub clearance: f64,
    /// World elevation of the underside of the level overhead span, m.
    pub beam_y: f64,
    /// Left pylon foot on the snow surface.
    pub left_foot: DVec3,
    /// Right pylon foot on the snow surface.
    pub right_foot: DVec3,
    /// Drop indices in [`Mountain::drops`] that finish here.
    pub drops: Vec<usize>,
    /// Drop indices whose authored route passes through this portal mid-descent
    /// on the way to a farther finish (e.g. Top to Town through Bell House).
    pub through_drops: Vec<usize>,
    /// Flanking uphill approach pennant pairs `[left, right]` on the snow surface.
    pub approach: Vec<[DVec3; 2]>,
    /// Ground-hugging samples across the opening (`-0.88*hw .. +0.88*hw`) for
    /// rendering a terrain-conforming alpine snow-dye finish threshold line.
    pub threshold: Vec<DVec3>,
}

impl FinishGoal {
    /// Signed horizontal distance along the portal's arrival direction, m.
    /// Negative uphill (approaching), positive downhill (crossed).
    #[inline]
    pub fn signed_along(&self, pos: DVec3) -> f64 {
        let d = DVec2::new(pos.x - self.center.x, pos.z - self.center.z);
        d.dot(self.forward)
    }

    /// Signed horizontal offset to the skier's left of the portal centre, m.
    #[inline]
    pub fn lateral(&self, pos: DVec3) -> f64 {
        let d = DVec2::new(pos.x - self.center.x, pos.z - self.center.z);
        d.dot(self.left)
    }

    /// Returns `Some(lateral_m)` when moving from `prev` to `curr` crosses the finish
    /// threshold plane forward within `max_lateral` metres and the vertical envelope.
    pub fn crossed_plane(&self, prev: DVec3, curr: DVec3, max_lateral: f64) -> Option<f64> {
        let a0 = self.signed_along(prev);
        let a1 = self.signed_along(curr);
        if !(a0 < 0.0 && a1 >= 0.0) {
            return None;
        }
        let span = (a1 - a0).max(1e-9);
        let t = (-a0 / span).clamp(0.0, 1.0);
        let u0 = self.lateral(prev);
        let u1 = self.lateral(curr);
        let u = u0 + (u1 - u0) * t;
        if u.abs() > max_lateral {
            return None;
        }
        let y = prev.y + (curr.y - prev.y) * t;
        let side_extra = (u.abs() - self.half_width).max(0.0) * 0.55;
        let low = self.left_foot.y.min(self.right_foot.y).min(self.center.y) - 3.5 - side_extra;
        let high = self.beam_y + 4.5 + side_extra;
        (low..=high).contains(&y).then_some(u)
    }

    /// Returns `true` when moving from `prev` to `curr` crosses the finish
    /// threshold forward within the ski-through opening and vertical envelope.
    pub fn crossed(&self, prev: DVec3, curr: DVec3) -> bool {
        self.crossed_plane(prev, curr, self.half_width + EDGE_FORGIVENESS)
            .is_some()
    }

    /// Minimum horizontal distance from `pos` to either finish pylon support centre, m.
    #[inline]
    pub fn support_dist_xz(&self, pos: DVec3) -> f64 {
        let dl = hypot(pos.x - self.left_foot.x, pos.z - self.left_foot.z);
        let dr = hypot(pos.x - self.right_foot.x, pos.z - self.right_foot.z);
        dl.min(dr)
    }

    /// Returns `true` when an obstacle impact at `pos` is physically on one of this
    /// portal's two finish supports (stone plinth or upright pylon).
    pub fn is_support_hit(&self, pos: DVec3) -> bool {
        const HIT_MARGIN: f64 = 0.65;
        let reach = PYLON_PLINTH_RADIUS + HIT_MARGIN;
        for foot in [self.left_foot, self.right_foot] {
            let d = hypot(pos.x - foot.x, pos.z - foot.z);
            if d <= reach && (foot.y - 1.0..=self.beam_y + 1.8).contains(&pos.y) {
                return true;
            }
        }
        false
    }

    /// Whether `drop` terminates at this goal.
    pub fn finishes_drop(&self, drop: usize) -> bool {
        self.drops.contains(&drop)
    }

    /// Whether `drop` passes through this goal mid-route toward a farther finish.
    pub fn is_mid_route_for(&self, drop: usize) -> bool {
        self.through_drops.contains(&drop)
    }

    /// Builds a dynamic Expedition leg finish portal along an authored route at `end_z`.
    pub fn expedition(
        mountain: &Mountain,
        line: usize,
        end_z: f64,
        half_width: f64,
        label: impl Into<String>,
        height: impl Fn(f64, f64) -> f64,
        is_clear: impl Fn(f64, f64, f64) -> bool,
    ) -> Self {
        let route = full_route(mountain, line);
        let base_idx = route
            .partition_point(|&(_, z)| z < end_z)
            .min(route.len().saturating_sub(1));
        let side = mountain.size as f64;
        let hw = half_width.clamp(11.0, 16.0);
        let mut chosen = (route[base_idx], route_forward(&route, base_idx), base_idx);

        // Prefer the exact target point; if either pylon hits scenery/trees,
        // nudge slightly uphill/downhill along the authored route.
        for delta in [0isize, -4, 4, -8, 8, -12, 12] {
            let Some(k) = base_idx.checked_add_signed(delta) else {
                continue;
            };
            let Some(&(x, z)) = route.get(k) else {
                continue;
            };
            let fwd = route_forward(&route, k);
            let left = left_of(fwd);
            let lx = x + left.x * hw;
            let lz = z + left.y * hw;
            let rx = x - left.x * hw;
            let rz = z - left.y * hw;
            if inside_margin(lx, lz, side)
                && inside_margin(rx, rz, side)
                && is_clear(lx, lz, 1.4)
                && is_clear(rx, rz, 1.4)
            {
                chosen = ((x, z), fwd, k);
                break;
            }
        }

        let ((cx, cz), forward, idx) = chosen;
        let left = left_of(forward);
        let approach = build_approach(
            Some(&route),
            idx,
            DVec2::new(cx, cz),
            forward,
            left,
            hw,
            side,
            &height,
            &is_clear,
        );
        assemble(
            0,
            label.into(),
            GoalKind::Expedition,
            DVec2::new(cx, cz),
            forward,
            hw,
            vec![line],
            approach,
            &height,
        )
    }
}

#[derive(Clone, Debug)]
struct Candidate {
    drop: usize,
    label: String,
    station: Option<usize>,
    kind: GoalKind,
    pos: DVec2,
    forward: DVec2,
    half_width: f64,
    route: Option<Vec<(f64, f64)>>,
    route_idx: usize,
}

/// Builds all static ski-through finish goals for `world`.
///
/// Drops belonging to dedicated non-through race courses (`course.plan.through == false`)
/// already have their own timed race finish banner and corral and are intentionally
/// omitted here to prevent overlapping structures.
pub(crate) fn build(world: &World) -> Vec<FinishGoal> {
    let mountain = world.mountain();
    let side = mountain.size as f64;
    let height = |x: f64, z: f64| world.height(x, z);
    let mut candidates = Vec::new();

    for drop in 0..mountain.drops.len() {
        // Dedicated race courses (Clatter Hill's Short Fuse and Long Reach) own
        // their finish banner, corral and clock. Through-courses (Bobbin, Pendulum)
        // continue to Village Square and share its finish portal.
        if mountain
            .courses
            .iter()
            .any(|c| c.plan.drop == drop && !c.plan.through)
        {
            continue;
        }
        if let Some(park) = world.park()
            && let Some(track) = park.tracks().get(drop)
        {
            candidates.push(park_candidate(world, track, drop));
            continue;
        }
        candidates.push(mountain_candidate(world, drop));
    }

    // Group converging runs that share a named station or arrive at the same spot.
    let mut groups: Vec<Vec<Candidate>> = Vec::new();
    for cand in candidates {
        let target = groups.iter().position(|group| {
            let lead = &group[0];
            if let (Some(a), Some(b)) = (lead.station, cand.station) {
                return a == b;
            }
            if lead.station.is_some() || cand.station.is_some() {
                return false;
            }
            if lead.kind == GoalKind::Park || cand.kind == GoalKind::Park {
                return false;
            }
            lead.pos.distance(cand.pos) <= 18.0 && lead.forward.dot(cand.forward) > 0.45
        });
        if let Some(idx) = target {
            groups[idx].push(cand);
        } else {
            groups.push(vec![cand]);
        }
    }

    let mut centers: Vec<DVec2> = groups
        .iter()
        .map(|g| g.iter().map(|c| c.pos).sum::<DVec2>() / g.len() as f64)
        .collect();

    let is_clear = |x: f64, z: f64, r: f64| {
        if !inside_margin(x, z, side) {
            return false;
        }
        let mut blocked = false;
        world.obstacles(x, z, r, &mut |_| blocked = true);
        if blocked {
            return false;
        }
        world.things(x, z, r + 4.0, &mut |t| {
            if !t.model.solids().is_empty() {
                let foot = t.model.foot() * t.size;
                let reach = hypot(foot.x, foot.y) + r;
                if hypot(t.position.x - x, t.position.z - z) < reach {
                    blocked = true;
                }
            }
        });
        !blocked
    };

    let mut goals = Vec::with_capacity(groups.len());
    for (id, group) in groups.into_iter().enumerate() {
        let kind = group[0].kind;
        let label = group[0].label.clone();
        let drops: Vec<usize> = group.iter().map(|c| c.drop).collect();
        let mut pos = centers[id];
        let sum_fwd: DVec2 = group.iter().map(|c| c.forward).sum();
        let forward = sum_fwd.normalize_or(group[0].forward);
        let mut hw = group.iter().map(|c| c.half_width).fold(0.0_f64, f64::max);

        // Keep adjacent standalone portals cleanly separated (e.g. Halfmoon pipes).
        let nearest_other = centers
            .iter()
            .enumerate()
            .filter(|&(j, _)| j != id)
            .map(|(_, &other)| pos.distance(other))
            .fold(f64::INFINITY, f64::min);
        if nearest_other < hw * 2.0 + 3.0 {
            hw = ((nearest_other - 3.0) * 0.48).max(7.5).min(hw);
        }

        // Keep pylons clear of trees, rocks, buildings and map boundaries.
        let min_hw = match kind {
            GoalKind::Station => 13.5,
            GoalKind::Run if !mountain.laps => 13.0,
            GoalKind::Run => 7.5,
            GoalKind::Park => 8.5,
            GoalKind::Expedition => 11.0,
        };
        let max_hw = match kind {
            GoalKind::Station => 16.0,
            GoalKind::Park => hw + 1.0,
            _ => (hw + 2.0).min(16.5),
        };
        let left = left_of(forward);
        let pylons_clear = |p: DVec2, half: f64| {
            let l = p + left * half;
            let r = p - left * half;
            is_clear(l.x, l.y, 1.5) && is_clear(r.x, r.y, 1.5)
        };
        if !pylons_clear(pos, hw) {
            let shifts = [0.0, -4.0, -8.0, -12.0, -16.0, 4.0];
            let widths = [hw, hw - 1.0, hw + 1.0, hw - 2.0, hw + 2.0, min_hw];
            'search: for &shift in &shifts {
                let candidate_pos = pos + forward * shift;
                for &w in &widths {
                    let w = w.clamp(min_hw, max_hw);
                    if pylons_clear(candidate_pos, w) {
                        pos = candidate_pos;
                        hw = w;
                        break 'search;
                    }
                }
            }
        }
        centers[id] = pos;

        let rep_route = if group.len() == 1 {
            group[0].route.as_deref()
        } else {
            None
        };
        let approach = build_approach(
            rep_route,
            group[0].route_idx,
            pos,
            forward,
            left,
            hw,
            side,
            &height,
            &is_clear,
        );
        goals.push(assemble(
            id, label, kind, pos, forward, hw, drops, approach, &height,
        ));
    }

    // Mark routes that pass through an intermediate finish on their way to a farther one.
    for goal in &mut goals {
        for drop in 0..mountain.drops.len() {
            if goal.drops.contains(&drop) {
                continue;
            }
            let route = full_route(mountain, drop);
            let reach = goal.half_width + 5.0;
            let closest = route
                .iter()
                .enumerate()
                .map(|(i, &(x, z))| (i, hypot(x - goal.center.x, z - goal.center.z)))
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((idx, dist)) = closest
                && dist <= reach
                && route.len().saturating_sub(idx) > 120
            {
                goal.through_drops.push(drop);
            }
        }
    }

    goals
}

fn park_candidate(world: &World, track: &crate::park::Track, drop: usize) -> Candidate {
    let size = world.size();
    let start_z = track.start().z;
    let last_feat = track.features().last();
    let last_end = last_feat.map_or((size - 80.0).max(start_z + 60.0), |f| f.end);

    // Find the lowest point of the lane after the last feature (foot of the braking bank).
    let scan_from = last_end.clamp(start_z + 20.0, size - 24.0);
    let mut best_z = scan_from;
    let mut best_y = f64::INFINITY;
    let mut z = scan_from;
    while z <= size - 18.0 {
        let x = track.middle(z);
        let y = world.height(x, z);
        if y < best_y {
            best_y = y;
            best_z = z;
        }
        z += 2.0;
    }

    // Downhill pitch in degrees along the lane (+ downhill, - uphill).
    let pitch_deg = |zf: f64| -> f64 {
        let s = world.surface(track.middle(zf), zf);
        atan(-s.dhdz).to_degrees()
    };

    // Place the finish past the final landing compression once the slope has eased
    // onto traversable runout (`<= 8°` downhill), and never high up a steep uphill
    // braking bank (stay at or slightly past the bowl floor `best_z`, <= 1.5 m climb).
    let z_min = (last_end + 32.0)
        .min(best_z)
        .clamp(start_z + 40.0, size - 44.0);
    let mut z_max = best_z.clamp(z_min, size - 44.0);
    while z_max + 2.0 <= size - 44.0 {
        let next = z_max + 2.0;
        let climb = world.height(track.middle(next), next) - best_y;
        if climb > 1.5 || pitch_deg(next) < -6.0 || track.pace(next) < 11.0 {
            break;
        }
        z_max = next;
    }

    // Advance out of steep landing ramps (e.g. Redline's 40°->0° bowl) until the
    // snow levels into gentle runout, then give ~18 m of settled glide before the arch.
    let mut z_runout = z_min;
    while z_runout < best_z.min(z_max) && pitch_deg(z_runout) > 8.0 {
        z_runout += 2.0;
    }
    let mut z_finish = (z_runout + 18.0).min(best_z.min(z_max));

    // Verify the portal opening is clearly visible over any convex landing crest on
    // approach; if obscured, walk down the traversable runout (still capped at z_max).
    if let Some(feat) = last_feat {
        let z_eye = (last_end - 60.0).max(feat.at).max(start_z);
        let y_eye = world.height(track.middle(z_eye), z_eye) + 1.8;
        let visible_at = |zf: f64| {
            let yf = world.height(track.middle(zf), zf) + 2.5;
            let span = (zf - z_eye).max(1.0);
            let mut s = z_eye + 4.0;
            while s < zf - 4.0 {
                let t = (s - z_eye) / span;
                let ray_y = y_eye + (yf - y_eye) * t;
                if world.height(track.middle(s), s) > ray_y {
                    return false;
                }
                s += 3.0;
            }
            true
        };
        let mut s = z_finish;
        while s <= z_max {
            if visible_at(s) {
                z_finish = s;
                break;
            }
            s += 2.0;
        }
    }

    let x_finish = track.middle(z_finish);
    let x_prev = track.middle((z_finish - 14.0).max(start_z));
    let x_next = track.middle((z_finish + 6.0).min(size - 12.0));
    let forward = DVec2::new(x_next - x_prev, 20.0).normalize_or(DVec2::Y);

    Candidate {
        drop,
        label: track.plan.name.clone(),
        station: None,
        kind: GoalKind::Park,
        pos: DVec2::new(x_finish, z_finish),
        forward,
        half_width: (track.plan.half + 0.4).clamp(9.5, 16.5),
        route: None,
        route_idx: 0,
    }
}

fn mountain_candidate(world: &World, drop: usize) -> Candidate {
    let mountain = world.mountain();
    let side = mountain.size as f64;
    let route = full_route(mountain, drop);
    let last = *route.last().expect("every drop has a route");

    // Check if this drop ends at a named interchange/village station.
    let station = mountain
        .stations
        .iter()
        .enumerate()
        .filter(|(_, s)| hypot(s.at.0 - last.0, s.at.1 - last.1) <= 45.0)
        .min_by(|(_, a), (_, b)| {
            hypot(a.at.0 - last.0, a.at.1 - last.1)
                .total_cmp(&hypot(b.at.0 - last.0, b.at.1 - last.1))
        })
        .map(|(i, _)| i);

    let mut idx = route.len().saturating_sub(1);
    if station.is_none() {
        // If the end of the route climbs a braking bank (e.g. Halfmoon), place the
        // portal cleanly at the foot of the runout before the bank rises.
        let window = idx.min(140);
        let start = idx - window;
        let mut low_idx = idx;
        let mut low_y = f64::INFINITY;
        for (k, &(x, z)) in route[start..=idx].iter().enumerate() {
            let y = world.height(x, z);
            if y < low_y {
                low_y = y;
                low_idx = start + k;
            }
        }
        let end_y = world.height(last.0, last.1);
        if end_y - low_y > 1.5 {
            idx = low_idx.saturating_sub(4).max(route.len() / 3);
        } else {
            // Pull back slightly if the final sample sits right against the map edge.
            while idx > 20 && !inside_margin(route[idx].0, route[idx].1, side - 12.0) {
                idx -= 1;
            }
            // If the route ends on a dead-flat braking apron (e.g. Kiln's frozen sea),
            // pull the portal to the foot of the slope so skiers cross with speed and
            // have the flat apron beyond the portal for braking and free-ride.
            let min_idx = idx.saturating_sub(48).max(route.len() / 2);
            while idx > min_idx {
                let back = idx.saturating_sub(16);
                let drop_m = world.height(route[back].0, route[back].1)
                    - world.height(route[idx].0, route[idx].1);
                if drop_m >= 1.35 {
                    break;
                }
                idx -= 4;
            }
        }
    }

    let (cx, cz, forward, kind, label, half_width) = match station {
        Some(si) => {
            let st = &mountain.stations[si];
            let end_p = route[idx];
            // If the station apron lies slightly downhill of the route merge
            // (e.g. Bell House at (1664, 1546) below (1664, 1530)), stand the
            // shared portal at the station apron so every converging line
            // finishes its turn before entering the arch.
            let (px, pz) = if world.height(st.at.0, st.at.1) <= world.height(end_p.0, end_p.1) + 0.5
            {
                st.at
            } else {
                end_p
            };
            let fwd = if hypot(px - end_p.0, pz - end_p.1) > 4.0 {
                DVec2::new(px - end_p.0, pz - end_p.1).normalize_or(route_forward(&route, idx))
            } else {
                route_forward(&route, idx)
            };
            (px, pz, fwd, GoalKind::Station, st.name.clone(), 15.0)
        }
        None => {
            let (px, pz) = route[idx];
            let fwd = route_forward(&route, idx);
            let base = mountain.drops[drop]
                .run
                .map_or(14.0, |r| (r.width * 0.65).clamp(13.5, 16.0));
            let hw = if mountain.laps {
                base.min(12.5)
            } else {
                base.max(13.5)
            };
            (
                px,
                pz,
                fwd,
                GoalKind::Run,
                mountain.drops[drop].name.clone(),
                hw,
            )
        }
    };

    Candidate {
        drop,
        label,
        station,
        kind,
        pos: DVec2::new(cx, cz),
        forward,
        half_width,
        route: Some(route),
        route_idx: idx,
    }
}

fn full_route(mountain: &Mountain, drop: usize) -> Vec<(f64, f64)> {
    std::iter::once(mountain.drops[drop].at)
        .chain(mountain.route(drop))
        .collect()
}

fn route_forward(route: &[(f64, f64)], idx: usize) -> DVec2 {
    let from = idx.saturating_sub(24);
    let to = (idx + 6).min(route.len().saturating_sub(1));
    let (a, b) = (route[from], route[to]);
    DVec2::new(b.0 - a.0, b.1 - a.1).normalize_or(DVec2::Y)
}

#[inline]
fn left_of(forward: DVec2) -> DVec2 {
    DVec2::new(forward.y, -forward.x)
}

#[inline]
fn inside_margin(x: f64, z: f64, side: f64) -> bool {
    (EDGE_MARGIN..=side - EDGE_MARGIN).contains(&x)
        && (EDGE_MARGIN..=side - EDGE_MARGIN).contains(&z)
}

#[allow(clippy::too_many_arguments)]
fn build_approach(
    route: Option<&[(f64, f64)]>,
    route_idx: usize,
    center: DVec2,
    forward: DVec2,
    left: DVec2,
    half_width: f64,
    side: f64,
    height: &impl Fn(f64, f64) -> f64,
    is_clear: &impl Fn(f64, f64, f64) -> bool,
) -> Vec<[DVec3; 2]> {
    let mut out = Vec::new();
    for (back, widen) in APPROACH_OFFSETS {
        let (mid, ldir) = if let Some(pts) = route
            && route_idx > back as usize + 4
        {
            let k = route_idx - back as usize;
            let fwd = route_forward(pts, k);
            (DVec2::new(pts[k].0, pts[k].1), left_of(fwd))
        } else {
            (center - forward * back, left)
        };
        let hw = half_width + widen;
        let l = mid + ldir * hw;
        let r = mid - ldir * hw;
        if inside_margin(l.x, l.y, side)
            && inside_margin(r.x, r.y, side)
            && is_clear(l.x, l.y, 1.0)
            && is_clear(r.x, r.y, 1.0)
        {
            out.push([
                DVec3::new(l.x, height(l.x, l.y), l.y),
                DVec3::new(r.x, height(r.x, r.y), r.y),
            ]);
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn assemble(
    id: usize,
    label: String,
    kind: GoalKind,
    pos: DVec2,
    forward: DVec2,
    half_width: f64,
    drops: Vec<usize>,
    approach: Vec<[DVec3; 2]>,
    height: &impl Fn(f64, f64) -> f64,
) -> FinishGoal {
    let left = left_of(forward);
    let cy = height(pos.x, pos.y);
    let l = pos + left * half_width;
    let r = pos - left * half_width;
    let ly = height(l.x, l.y);
    let ry = height(r.x, r.y);
    let highest = cy.max(ly).max(ry);
    let beam_y = highest + CLEARANCE;
    const THRESHOLD_SAMPLES: usize = 9;
    let threshold = (0..THRESHOLD_SAMPLES)
        .map(|i| {
            let frac = -1.0 + 2.0 * (i as f64 / (THRESHOLD_SAMPLES - 1) as f64);
            let p = pos + left * (frac * half_width * 0.88);
            DVec3::new(p.x, height(p.x, p.y), p.y)
        })
        .collect();
    FinishGoal {
        id,
        label,
        kind,
        center: DVec3::new(pos.x, cy, pos.y),
        forward,
        left,
        half_width,
        clearance: CLEARANCE,
        beam_y,
        left_foot: DVec3::new(l.x, ly, l.y),
        right_foot: DVec3::new(r.x, ry, r.y),
        drops,
        through_drops: Vec::new(),
        approach,
        threshold,
    }
}

#[cfg(test)]
pub(crate) fn check_world_finishes(world: &World) {
    let m = world.mountain();
    let finishes = world.finishes();
    for drop in 0..m.drops.len() {
        let dedicated_race = m
            .courses
            .iter()
            .any(|c| c.plan.drop == drop && !c.plan.through);
        let owners: Vec<_> = finishes.iter().filter(|g| g.finishes_drop(drop)).collect();
        if dedicated_race {
            assert!(
                owners.is_empty(),
                "{}/{}: dedicated race should not duplicate finish portal",
                m.id,
                m.drops[drop].name
            );
        } else {
            assert_eq!(
                owners.len(),
                1,
                "{}/{}: expected 1 finish goal, found {}",
                m.id,
                m.drops[drop].name,
                owners.len()
            );
            let g = owners[0];
            assert!((g.forward.length() - 1.0).abs() < 1e-6);
            assert!(g.beam_y >= g.left_foot.y.max(g.right_foot.y) + CLEARANCE - 1e-6);
            let side = world.size();
            for foot in [g.left_foot, g.right_foot, g.center] {
                assert!(
                    (0.0..=side).contains(&foot.x) && (0.0..=side).contains(&foot.z),
                    "{}/{}: foot out of bounds {foot:?}",
                    m.id,
                    g.label
                );
            }
        }
    }
    for (i, a) in finishes.iter().enumerate() {
        for b in &finishes[i + 1..] {
            for pa in [a.left_foot, a.right_foot] {
                for pb in [b.left_foot, b.right_foot] {
                    let d = hypot(pa.x - pb.x, pa.z - pb.z);
                    assert!(
                        d >= 1.5,
                        "{}: overlapping pylons between {} and {} ({d:.2} m)",
                        m.id,
                        a.label,
                        b.label
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HOME, mountain};

    fn dummy_goal(center: DVec2, forward: DVec2, half_width: f64) -> FinishGoal {
        assemble(
            0,
            "Test".into(),
            GoalKind::Run,
            center,
            forward.normalize(),
            half_width,
            vec![0],
            vec![],
            &|_, _| 100.0,
        )
    }

    #[test]
    fn crossing_respects_direction_width_and_headroom() {
        // Diagonal NW-pointing finish (like Kiln's Long Flue).
        let fwd = DVec2::new(-1.0, -1.0).normalize();
        let goal = dummy_goal(DVec2::new(500.0, 500.0), fwd, 14.0);
        let at = |along: f64, side: f64, y: f64| {
            let p = DVec2::new(500.0, 500.0) + goal.forward * along + goal.left * side;
            DVec3::new(p.x, y, p.y)
        };
        // Forward crossing inside opening (on snow and airborne).
        assert!(goal.crossed(at(-2.0, 0.0, 100.0), at(2.0, 0.0, 100.0)));
        assert!(goal.crossed(at(-2.0, 14.5, 102.0), at(2.0, 14.5, 102.0)));
        // Backwards crossing never triggers.
        assert!(!goal.crossed(at(2.0, 0.0, 100.0), at(-2.0, 0.0, 100.0)));
        // Outside lateral forgiveness never triggers.
        assert!(!goal.crossed(at(-2.0, 17.0, 100.0), at(2.0, 17.0, 100.0)));
        // Teleporting far above the arch never triggers.
        assert!(!goal.crossed(at(-2.0, 0.0, 125.0), at(2.0, 0.0, 125.0)));
        // Support contact detects impacts on either pylon plinth/post, not open snow.
        assert!(goal.is_support_hit(at(-0.4, 14.0, 101.0)));
        assert!(goal.is_support_hit(at(0.2, -14.3, 104.5)));
        assert!(!goal.is_support_hit(at(0.0, 0.0, 101.0)));
        assert!(!goal.is_support_hit(at(-4.0, 14.0, 101.0)));
        assert!(!goal.is_support_hit(at(0.0, 14.0, 115.0)));
    }

    #[test]
    fn alderhorn_covers_all_routes_with_three_shared_station_finishes() {
        let world = World::build(mountain(HOME).unwrap()).unwrap();
        let finishes = world.finishes();
        assert_eq!(
            finishes.len(),
            3,
            "expected Bell House, North Star and Village Square, got {finishes:#?}"
        );
        let bell = finishes
            .iter()
            .find(|g| g.label == "Bell House")
            .expect("Bell House finish");
        let village = finishes
            .iter()
            .find(|g| g.label == "Village Square")
            .expect("Village Square finish");
        assert_eq!(bell.kind, GoalKind::Station);
        assert_eq!(village.kind, GoalKind::Station);
        for drop in 0..world.drop_points().len() {
            let owners: Vec<_> = finishes.iter().filter(|g| g.finishes_drop(drop)).collect();
            assert_eq!(owners.len(), 1, "drop {drop} owners: {owners:?}");
        }
        // Top to Town (drop 11) passes through Bell House on its way to Village Square.
        assert!(bell.is_mid_route_for(11));
        assert!(village.finishes_drop(11));
        let north = finishes
            .iter()
            .find(|g| g.label == "North Star")
            .expect("North Star finish");
        assert_eq!(north.kind, GoalKind::Station);
        assert!(north.finishes_drop(17) && north.finishes_drop(25));
        // Portals face down their respective valleys and leave headroom.
        for g in finishes {
            let downhill = if g.label == north.label { -1. } else { 1. };
            assert!(
                g.forward.y * downhill > 0.9,
                "{} forward {:?}",
                g.label,
                g.forward
            );
            assert!(g.half_width >= 13.5, "{} too narrow", g.label);
            assert!(g.beam_y - g.center.y >= CLEARANCE - 0.01);
        }
        check_world_finishes(&world);
    }

    #[test]
    fn sidetrack_redline_finish_stands_on_visible_traversable_runout_past_landing() {
        // Check every lane across all terrain parks sits on traversable runout
        // (never buried on a steep landing wall or high up a steep braking bank).
        for id in [
            "sidetrack",
            "park",
            "rollercoaster",
            "skyline",
            "supernova",
            "clatter",
        ] {
            let world = World::build(mountain(id).unwrap()).unwrap();
            let park = world.park().expect("park");
            for (drop, track) in park.tracks().iter().enumerate() {
                let Some(goal) = world.finishes().iter().find(|g| g.finishes_drop(drop)) else {
                    continue;
                };
                let last_end = track.features().last().map_or(0.0, |f| f.end);
                let mut best_z = last_end;
                let mut best_y = f64::INFINITY;
                let mut z = last_end;
                while z <= world.size() - 18.0 {
                    let y = world.height(track.middle(z), z);
                    if y < best_y {
                        best_y = y;
                        best_z = z;
                    }
                    z += 2.0;
                }
                let surf = world.surface(goal.center.x, goal.center.z);
                let pitch_deg = atan(-surf.dhdz).to_degrees();
                assert!(
                    pitch_deg >= -6.5,
                    "{id}/{}: finish z={:.1} sits on steep uphill bank ({pitch_deg:+.1}°)",
                    track.plan.name,
                    goal.center.z
                );
                if goal.center.z > best_z {
                    let climb = goal.center.y - best_y;
                    assert!(
                        climb <= 2.0,
                        "{id}/{}: finish climbs too high up braking bank ({climb:.1} m)",
                        track.plan.name
                    );
                }
                assert!(
                    track.pace(goal.center.z) >= 11.0,
                    "{id}/{}: finish z={:.1} pace too slow ({:.1} m/s)",
                    track.plan.name,
                    goal.center.z,
                    track.pace(goal.center.z)
                );
                assert!(
                    goal.center.z <= world.size() - 44.0,
                    "{id}/{}: finish too close to boundary",
                    track.plan.name
                );
            }
            check_world_finishes(&world);
        }

        // Specific regression check for Sidetrack / Redline: portal must sit
        // past Departure's steep 40° landing on gentle, visible, traversable runout.
        let world = World::build(mountain("sidetrack").unwrap()).unwrap();
        let park = world.park().expect("sidetrack is a park");
        let track = &park.tracks()[4];
        assert_eq!(track.plan.name, "Redline");
        let last_end = track.features().last().unwrap().end;
        let goal = world
            .finishes()
            .iter()
            .find(|g| g.finishes_drop(4))
            .expect("Redline finish");
        assert!(
            goal.center.z >= last_end + 80.0,
            "Redline finish z={:.1} too close to steep landing end {last_end:.1}",
            goal.center.z
        );
        let surf = world.surface(goal.center.x, goal.center.z);
        let pitch_deg = atan(-surf.dhdz).to_degrees();
        assert!(
            (-5.0..=8.0).contains(&pitch_deg),
            "Redline finish z={:.1} should sit on gentle runout, got pitch={pitch_deg:+.1}°",
            goal.center.z
        );
        // Line of sight from Departure's landing approach (z=306) must be unobstructed
        // all the way down to the portal opening (no blind crest hiding the finish).
        let z_eye = 306.0;
        let y_eye = world.height(track.middle(z_eye), z_eye) + 1.8;
        let y_open = goal.center.y + 2.0;
        let mut s = z_eye + 4.0;
        while s < goal.center.z - 2.0 {
            let t = (s - z_eye) / (goal.center.z - z_eye);
            let ray_y = y_eye + (y_open - y_eye) * t;
            let ground_y = world.height(track.middle(s), s);
            assert!(
                ground_y <= ray_y,
                "Redline finish z={:.1} obscured by crest at z={s:.1} ({ground_y:.2} > {ray_y:.2})",
                goal.center.z
            );
            s += 2.0;
        }
    }
}
