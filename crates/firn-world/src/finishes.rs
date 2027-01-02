//! End-of-route ski-through finish goals derived from authored run paths,
//! stations and Expedition objectives.
//!
//! Each [`FinishGoal`] respects local snow height and travel direction,
//! groups converging runs into a single shared portal, stays clear of
//! scenery, and provides pure oriented plane-crossing
//! geometry shared by gameplay detection, rendering and validation tests.

use crate::{Mountain, World};
use firn_sim::math::hypot;
use firn_sim::terrain::Terrain;
use glam::{DVec2, DVec3};

/// A fall that carries the skier through a finish counts from this far above it, m.
pub const FALL_REACH: f64 = 60.0;
/// So long after it began, s. A body that slides on for ages has not finished.
pub const FALL_LASTS: f64 = 6.0;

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
            Some((&route, idx)),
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

/// A drop whose line ends at a station.
struct Arrival {
    drop: usize,
    station: usize,
    pos: DVec2,
    forward: DVec2,
    route: Vec<(f64, f64)>,
}

/// Builds the finish of every station that a line ends at. Lines that end at the
/// same station share one.
pub(crate) fn build(world: &World) -> Vec<FinishGoal> {
    let mountain = world.mountain();
    let side = mountain.size as f64;
    let height = |x: f64, z: f64| world.height(x, z);

    let mut groups: Vec<Vec<Arrival>> = Vec::new();
    for drop in 0..mountain.drops.len() {
        let Some(arrival) = arrival(world, drop) else {
            continue;
        };
        match (groups.iter_mut()).find(|g| g[0].station == arrival.station) {
            Some(group) => group.push(arrival),
            None => groups.push(vec![arrival]),
        }
    }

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
        let label = mountain.stations[group[0].station].name.clone();
        let drops: Vec<usize> = group.iter().map(|a| a.drop).collect();
        let mut pos = group.iter().map(|a| a.pos).sum::<DVec2>() / group.len() as f64;
        let forward: DVec2 = group.iter().map(|a| a.forward).sum();
        let forward = forward.normalize_or(group[0].forward);
        let mut hw = 15.0_f64;

        // Keep pylons clear of trees, rocks, buildings and map boundaries.
        let left = left_of(forward);
        let pylons_clear = |p: DVec2, half: f64| {
            let l = p + left * half;
            let r = p - left * half;
            is_clear(l.x, l.y, 1.5) && is_clear(r.x, r.y, 1.5)
        };
        if !pylons_clear(pos, hw) {
            let shifts = [0.0, -4.0, -8.0, -12.0, -16.0, 4.0];
            let widths = [15.0, 14.0, 16.0, 13.5];
            'search: for shift in shifts {
                let moved = pos + forward * shift;
                for width in widths {
                    if pylons_clear(moved, width) {
                        (pos, hw) = (moved, width);
                        break 'search;
                    }
                }
            }
        }

        let route = match &group[..] {
            [only] => Some((only.route.as_slice(), only.route.len() - 1)),
            _ => None,
        };
        let approach = build_approach(route, pos, forward, left, hw, side, &height, &is_clear);
        let kind = GoalKind::Station;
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

/// Where and in which direction the line of a drop gets to its station.
fn arrival(world: &World, drop: usize) -> Option<Arrival> {
    let mountain = world.mountain();
    let route = full_route(mountain, drop);
    let end = *route.last()?;
    let away = |at: (f64, f64)| hypot(at.0 - end.0, at.1 - end.1);
    let (station, at) = (mountain.stations.iter().map(|s| s.at).enumerate())
        .filter(|s| away(s.1) <= 45.0)
        .min_by(|a, b| away(a.1).total_cmp(&away(b.1)))?;

    // If the station apron lies slightly downhill of the end of the line, stand the
    // shared portal on the apron so every converging line finishes its turn before
    // entering the arch.
    let lower = world.height(at.0, at.1) <= world.height(end.0, end.1) + 0.5;
    let pos = DVec2::from(if lower { at } else { end });
    let on = pos - DVec2::from(end);
    let along = route_forward(&route, route.len() - 1);
    let forward = if on.length() > 4.0 {
        on.normalize_or(along)
    } else {
        along
    };
    Some(Arrival {
        drop,
        station,
        pos,
        forward,
        route,
    })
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
    route: Option<(&[(f64, f64)], usize)>,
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
        let (mid, ldir) = if let Some((pts, end)) = route
            && end > back as usize + 4
        {
            let k = end - back as usize;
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
        let owners: Vec<_> = finishes.iter().filter(|g| g.finishes_drop(drop)).collect();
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
            GoalKind::Station,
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
        // A finish that points diagonally to the north-west.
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
}
