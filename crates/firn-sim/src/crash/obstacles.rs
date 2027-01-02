//! Continuous collision of a moving limb or ski with rocks, trees and rails.
use super::{blocks::Blocks, *};
use crate::grind::{Frame, Rail, Style};
use crate::math::{closest, closest_on_face, fmax, lerp, smoothstep};
use crate::terrain::{ObstacleKind, Terrain};

#[derive(Clone, Copy)]
enum Target<'a> {
    Axis([DVec3; 2]),
    Deck(&'a Rail),
    /// A wall of a rock. Its corners wind outwards.
    Face([DVec3; 3]),
    /// One block of a rock among those near.
    Block(&'a Blocks, usize),
}

// The steel lip reaches both edges. Match the top, skirt depth and
// cap stations in firn-app's rails::build. Use the full outer bounds
// through the 12 mm inset of the decorative stripe.
const BOX_DEPTH: f64 = 0.17;

// Represent the closest face, edge or corner by a tangent ball for the
// existing sweep. The radius cancels from the distance to the surface.
// Inside the deck use the nearest exit face, retaining a signed overlap.
fn deck_offset(rail: &Rail, f: Frame, s: f64, point: DVec3, radius: f64) -> DVec3 {
    let p = point - f.p;
    let x = p.dot(f.left);
    let y = p.dot(f.up);
    let z = p.dot(f.along) + s;
    let half = rail.half();
    let d = f.left * (x - x.clamp(-half, half))
        + f.up * (y - y.clamp(-BOX_DEPTH, 0.))
        + f.along * (z - z.clamp(0., rail.length()));
    if let Some(n) = d.try_normalize() {
        return d + n * radius;
    }
    let mut face = (y, f.up);
    for (dist, n) in [
        (-BOX_DEPTH - y, -f.up),
        (x - half, f.left),
        (-x - half, -f.left),
        (-z, -f.along),
        (z - rail.length(), f.along),
    ] {
        if dist > face.0 {
            face = (dist, n);
        }
    }
    face.1 * (radius + face.0)
}

fn straight_deck(rail: &Rail) -> bool {
    matches!(rail.plan.legs.as_slice(), [leg] if leg.to.is_none() && leg.turn == 0.)
}

/// A fallen ski can pivot into a box at either end while the middle
/// clears it. Choose one ball of the box under the incoming segment.
/// Using multiple balls would load the same binding more than once.
fn deck_point(rail: &Rail, [a, b]: [DVec3; 2], radius: f64, travel: [DVec3; 2]) -> DVec3 {
    let delta = b - a;
    let straight = straight_deck(rail);
    let s = rail.nearest(a.midpoint(b), None).clamp(0., rail.length());
    let f = rail.at(s);
    let offset = |at: DVec3, near: f64| {
        let frame = if near == s { f } else { rail.at(near) };
        deck_offset(rail, frame, near, at, radius)
    };
    let (mut least, mut closing, mut best) = (f64::INFINITY, f64::INFINITY, 0.5);
    // One tangent at the middle can miss a crown entirely. On a bend
    // use a frame at each sample and project onto that local patch.
    // Refine the station of the closest point on the rail below.
    let mut sample = |u: f64| {
        let at = a.lerp(b, u);
        let along = (s + (at - f.p).dot(f.along)).clamp(0., rail.length());
        let d = offset(at, if straight { s } else { along });
        let gap = d.length_squared();
        // If a ski starts flat, prefer the part moving into the
        // deck. Keep the middle for a balanced glide.
        let change = travel[0].lerp(travel[1], u).dot(d);
        if gap < least - 1e-13 || (gap - least).abs() <= 1e-13 && change < closing - 1e-6 {
            (least, closing, best) = (gap, change, u);
        }
        // Half the derivative of squared distance along the ski.
        // At a tie follow the closing end as far as the clipped edge.
        let slope = delta.dot(d);
        let rate = (travel[1] - travel[0]).dot(d);
        if slope.abs() >= 1e-12 {
            slope
        } else if rate.abs() > 1e-6 {
            rate.signum() * 1e-13
        } else {
            0.
        }
    };
    // A straight box has a single minimum. There can be one on
    // each side underneath a bend. Bracket them separately.
    let mid = sample(0.5);
    let count = if straight { 2 } else { 8 };
    let mut prev = sample(0.);
    for i in 1..=count {
        let mut lo = (i - 1) as f64 / count as f64;
        let mut hi = i as f64 / count as f64;
        let mut left = prev;
        let mut right = if hi == 0.5 { mid } else { sample(hi) };
        prev = right;
        if left > 0. || right < 0. || left == right {
            continue;
        }
        for _ in 0..10 {
            let u = (lo + hi) * 0.5;
            let slope = sample(u);
            if slope == 0. {
                break;
            }
            if slope < 0. {
                lo = u;
                left = slope;
            } else {
                hi = u;
                right = slope;
            }
        }
        // Interpolate within the last millimetre to keep the
        // normal square to a ski sliding along a loaded edge.
        sample(lo + (hi - lo) * (-left) / (right - left));
    }
    let at = a.lerp(b, best);
    at - offset(
        at,
        if straight {
            s
        } else {
            rail.nearest(at, Some(s)).clamp(0., rail.length())
        },
    )
}

// Clip a span of the ski to where the interpolated distance is nonnegative.
fn clip(span: &mut [f64; 2], a: f64, b: f64) -> bool {
    if a < 0. && b < 0. {
        return false;
    }
    if a < 0. {
        span[0] = span[0].max(a / (a - b));
    }
    if b < 0. {
        span[1] = span[1].min(a / (a - b));
    }
    span[0] <= span[1]
}

fn box_coords(f: Frame, s: f64, p: DVec3) -> DVec3 {
    let d = p - f.p;
    DVec3::new(d.dot(f.left), d.dot(f.up), s + d.dot(f.along))
}

fn box_bounds(rail: &Rail) -> [[f64; 2]; 3] {
    [
        [-rail.half(), rail.half()],
        [-BOX_DEPTH, 0.],
        [0., rail.length()],
    ]
}

// The last supported point on a face, for timing an incoming end.
fn face_span(rail: &Rail, axis: usize, [a, b]: [DVec3; 2]) -> Option<[f64; 2]> {
    let mut span = [0., 1.];
    for (i, [low, high]) in box_bounds(rail).into_iter().enumerate() {
        if i != axis
            && (!clip(&mut span, a[i] - low, b[i] - low)
                || !clip(&mut span, high - a[i], high - b[i]))
        {
            return None;
        }
    }
    Some(span)
}

// Approach of the whole segment to one fixed point on the steel.
fn steel_approach(start: [DVec3; 2], end: [DVec3; 2], point: DVec3) -> f64 {
    let distance = |seg: [DVec3; 2]| {
        let (u, _) = closest(seg, [point; 2]);
        seg[0].lerp(seg[1], u).distance(point)
    };
    distance(start) - distance(end)
}

// The same piece of the ski can move closer to the lip just by
// sliding along an overhang. Where the ski also reaches a flat face,
// bound the approach by how much closer that point of the steel
// gets to the whole ski. An exposed edge has no such limit.
fn lip_approach(
    rail: &Rail,
    f: Frame,
    s: f64,
    start: [DVec3; 2],
    end: [DVec3; 2],
    point: DVec3,
    normal: DVec3,
) -> f64 {
    let [a, b] = end.map(|p| box_coords(f, s, p));
    let axes = [f.left, f.up, f.along];
    let overhang = box_bounds(rail)
        .into_iter()
        .enumerate()
        .any(|(i, [lo, hi])| {
            let d = normal.dot(axes[i]);
            (d > 1e-8 && a[i].min(b[i]) < hi - 1e-9) || (d < -1e-8 && a[i].max(b[i]) > lo + 1e-9)
        });
    if overhang {
        steel_approach(start, end, point)
    } else {
        f64::INFINITY
    }
}

// Evaluate the change of clearance to the finite steel, including
// edges and corners where neither adjoining face contains the centre.
// Project the previous gap onto the same local normal. For a load,
// stop new overlap. For correction, clear up to settle of old overlap too.
fn deck_change(
    rail: &Rail,
    start: [DVec3; 2],
    end: [DVec3; 2],
    n: DVec3,
    r: f64,
    radius: f64,
    settle: f64,
) -> Option<(f64, f64, DVec3)> {
    let straight = straight_deck(rail);
    let s = if straight {
        0.
    } else {
        rail.nearest(end[0].midpoint(end[1]), None)
            .clamp(0., rail.length())
    };
    let f = rail.at(s);
    // Use one frame on a straight leg, leaving a full blend length
    // clear of either joint.
    let flat = straight || {
        let reach = start
            .into_iter()
            .chain(end)
            .map(|p| p.distance(f.p))
            .fold(0., f64::max)
            + rail.plan.round;
        let mut from = 0.;
        rail.plan.legs.iter().any(|leg| {
            let left = from;
            from += leg.long;
            leg.turn == 0.
                && leg.to.is_none()
                && (left == 0. || s - reach >= left)
                && (from >= rail.length() || s + reach <= from)
        })
    };
    let mut best = None;
    let mut score = f64::NEG_INFINITY;
    let mut sample = |u: f64| {
        let p = start[0].lerp(start[1], u);
        let q = end[0].lerp(end[1], u);
        let (g, t) = if flat {
            (f, s)
        } else {
            let t = rail.nearest(q, Some(s)).clamp(0., rail.length());
            (rail.at(t), t)
        };
        let d = deck_offset(rail, g, t, q, radius);
        let normal = d.normalize_or_zero();
        let gap = d.length() - (r + radius);
        let old = gap + (p - q).dot(normal) + settle;
        let need = old.min(0.) - gap;
        // Keep the one correction parallel to the impulse, without
        // amplifying motion along a grazing normal.
        let align = if settle == 0. { 1. } else { normal.dot(n) };
        let on_face = || {
            [g.left, g.up, g.along]
                .into_iter()
                .any(|a| a.cross(normal).length_squared() < 1e-16)
        };
        let need = if settle == 0. && need > score && !on_face() {
            let point = q - normal * (gap + r);
            need.min(lip_approach(rail, g, t, start, end, point, normal))
        } else {
            need
        };
        if align > 0.5 && need > score * align {
            score = need / align;
            best = Some((u, score, d));
        }
        (old, normal, best.map_or(u, |(at, _, _)| at))
    };
    // The maximum on a plane is at a clipped end or at the break
    // in the old overlap allowance. A secant finds this break exactly.
    let (a, left, _) = sample(0.);
    let (b, right, mut at) = sample(1.);
    if a * b < 0. {
        at = sample(a / (a - b)).2;
    }
    if flat && left.dot(right) > 1. - 1e-13 {
        return best;
    }

    // Include the extent of the support even for a tiny footprint.
    for line in [start, end] {
        let [p, q] = line.map(|p| box_coords(f, s, p));
        for (k, bounds) in box_bounds(rail).into_iter().enumerate() {
            for edge in bounds {
                let a = p[k] - edge;
                let b = q[k] - edge;
                if a * b < 0. {
                    at = sample(a / (a - b)).2;
                }
            }
        }
    }
    // Refine the worst interval for rounded and changing normals.
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..6 {
        let step = (hi - lo) / 8.;
        let (mut a, first, _) = sample(lo);
        let mut planar = flat;
        for i in 1..=8 {
            let x = lo + step * f64::from(i);
            let (b, normal, peak) = sample(x);
            planar &= first.dot(normal) > 1. - 1e-13;
            at = peak;
            if a * b < 0. {
                at = sample(x + step * b / (a - b)).2;
            }
            a = b;
        }
        if planar {
            break;
        }
        lo = (at - step).max(0.);
        hi = (at + step).min(1.);
    }
    best
}

// An outgoing support can hide a crossing elsewhere on the ski.
// Bisect for first contact on the incoming side only if it closes.
fn incoming_deck_contact(
    rail: &Rail,
    start: [DVec3; 2],
    travel: [DVec3; 2],
    r: f64,
    radius: f64,
    end: usize,
    normal: DVec3,
) -> Option<(f64, DVec3, DVec3)> {
    let (mut lo, mut hi, mut t) = (0., 1., 1.);
    let mut hit = None;
    for _ in 0..12 {
        let a = start[0] + travel[0] * t;
        let b = start[1] + travel[1] * t;
        let closing = |u: f64, core: DVec3| {
            let d = a.lerp(b, u) - core;
            let n = d.normalize_or_zero();
            (d.length() <= r + radius + 1e-10 && travel[0].lerp(travel[1], u).dot(n) < -1e-6)
                .then_some((u, core, n))
        };
        let core = deck_point(rail, [a, b], radius, travel);
        let (u, _) = closest([a, b], [core; 2]);
        let contact = closing(u, core).or_else(|| {
            // The deepest point may be separating. Find the last
            // supported point toward the incoming end.
            let p = [a, b][end];
            let s = rail.nearest(p, None).clamp(0., rail.length());
            let f = rail.at(s);
            let align = [f.left, f.up, f.along].map(|a| a.dot(normal).abs());
            let axis = if align[0] > align[1].max(align[2]) {
                0
            } else if align[1] > align[2] {
                1
            } else {
                2
            };
            if let Some(span) = face_span(rail, axis, [a, b].map(|p| box_coords(f, s, p)))
                && span[end] != end as f64
            {
                let u = span[end];
                let at = a.lerp(b, u);
                let near = rail.nearest(at, Some(s)).clamp(0., rail.length());
                let core = at - deck_offset(rail, rail.at(near), near, at, radius);
                if let Some(hit) = closing(u, core) {
                    return Some(hit);
                }
            }
            closing(end as f64, p - deck_offset(rail, f, s, p, radius))
        });
        if contact.is_some() {
            hit = contact;
            hi = t;
        } else if hit.is_none() {
            return None;
        } else {
            lo = t;
        }
        t = (lo + hi) * 0.5;
    }
    hit
}

/// How far inside a rock a limb still finds the way out through a face, m.
const SUNK: f64 = 0.15;

/// The gap between a limb and a face, where along the limb it is, the point of the face
/// and the way out. None from behind: there another face or the snow is in charge.
fn off_face(line: [DVec3; 2], face: [DVec3; 3], r: f64) -> Option<(f64, f64, DVec3, DVec3)> {
    let [a, b, c] = face;
    let out = (b - a).cross(c - a).try_normalize()?;
    let point = closest_on_face(line, face);
    let (u, _) = closest(line, [point; 2]);
    let d = line[0].lerp(line[1], u) - point;
    let side = d.dot(out);
    if side > 1e-9 {
        let gap = d.length();
        return Some((gap - r, u, point, d / gap));
    }
    let behind = side > -SUNK && (d - out * side).length() < 1e-6;
    behind.then_some((side - r, u, point, out))
}

/// The same as [`sweep`] for a wall, which has an inside and an outside.
fn sweep_face(
    start: [DVec3; 2],
    end: [DVec3; 2],
    face: [DVec3; 3],
    r: f64,
) -> Option<(f64, DVec3, DVec3)> {
    let bound = start[0].distance(end[0]).max(start[1].distance(end[1]));
    let mut t = 0.;
    for _ in 0..16 {
        let line = [0, 1].map(|i| start[i].lerp(end[i], t));
        let (gap, u, point, n) = off_face(line, face, r)?;
        if gap < 1e-6 {
            return Some((u, point, n));
        }
        if gap > bound * (1. - t) {
            break;
        }
        t += gap / bound;
    }
    None
}

/// Where along the limb it struck, the point on the obstacle axis and
/// the normal at first contact. A sphere has a zero-length axis.
fn sweep(
    start: [DVec3; 2],
    end: [DVec3; 2],
    target: Target,
    r: f64,
    radius: f64,
) -> Option<(f64, DVec3, DVec3)> {
    if let Target::Face(face) = target {
        return sweep_face(start, end, face, r);
    }
    if let Target::Block(rock, i) = target {
        return rock.sweep(i, start, end, r);
    }
    let delta = [end[0] - start[0], end[1] - start[1]];
    let bound = delta[0].length().max(delta[1].length());
    let mut t = 0.;
    // Distance to a moving segment cannot shrink faster than the faster
    // endpoint. Advance by that lower bound on time to contact.
    const STEPS: usize = 16;
    for step in 0..STEPS {
        let a = start[0] + delta[0] * t;
        let b = start[1] + delta[1] * t;
        let axis = match target {
            Target::Axis(axis) => axis,
            Target::Face(_) | Target::Block(..) => return None,
            Target::Deck(rail) => [deck_point(rail, [a, b], radius, delta); 2],
        };
        let (u, v) = closest([a, b], axis);
        let centre = axis[0].lerp(axis[1], v);
        let d = a.lerp(b, u) - centre;
        let gap = d.length() - (r + radius);
        if gap < 1e-6 {
            let n = d
                .try_normalize()
                .unwrap_or_else(|| (-delta[0].lerp(delta[1], u)).normalize_or(DVec3::X));
            // A still or unloading contact can obscure the opposite
            // end striking the deck, even before the first lifts clear.
            if let Target::Deck(rail) = target
                && step == 0
            {
                let support = delta[0].lerp(delta[1], u).dot(n);
                let incoming = usize::from(delta[1].dot(n) < delta[0].dot(n));
                let closing = delta[incoming].dot(n) < -1e-6;
                if support >= -1e-6 && bound > 1e-6 {
                    // A tilted ski sliding or turning over a lip can move
                    // a material point into the adjoining face while the
                    // whole ski draws away. Require approach to the same
                    // steel. Inside the solid keep the signed test.
                    let approaches = |core: DVec3, normal: DVec3| {
                        gap <= -r || steel_approach(start, end, core + normal * radius) > 1e-6
                    };
                    if closing
                        && let Some(hit) =
                            incoming_deck_contact(rail, start, delta, r, radius, incoming, n)
                        && approaches(hit.1, hit.2)
                    {
                        return Some(hit);
                    }
                    // Both ends can miss while an interior point sinks
                    // into the face next to the unloading support.
                    if let Some((u, growth, d)) = deck_change(rail, start, end, n, r, radius, 0.)
                        && growth > 1e-6
                    {
                        let core = end[0].lerp(end[1], u) - d;
                        let normal = d.normalize_or_zero();
                        if delta[0].lerp(delta[1], u).dot(normal) < -1e-6
                            && approaches(core, normal)
                        {
                            return Some((u, core, normal));
                        }
                    }
                    // Keep the resting correction if the swing misses.
                    if closing && gap + support > 1e-6 {
                        return None;
                    }
                }
            }
            return Some((u, centre, n));
        }
        if gap > bound * (1. - t) {
            break;
        }
        // On a box a rocking ski can close very slowly at the edge
        // even while its ends move quickly. Reserve the last sample for
        // the final pose, including if the closest face changes.
        let advance = if matches!(target, Target::Deck(_)) {
            let n = d.normalize();
            let closing = -delta[0].dot(n).min(delta[1].dot(n));
            if step + 2 == STEPS || gap > closing * (1. - t) {
                t = 1.;
                continue;
            }
            closing
        } else {
            bound
        };
        t += gap / advance;
    }
    None
}

impl Ragdoll {
    pub(super) fn obstacles(
        &mut self,
        terrain: &dyn Terrain,
        old: &[Body; N],
        contacts: &mut snow::Contacts,
        event: &mut impl FnMut(SimEvent),
        h: f64,
        time: f64,
    ) {
        let mut hardest: f64 = 0.;
        let mut shock: f64 = 0.;
        let mut trunk: f64 = 0.;
        let mut rock = Blocks::default();
        let mut held = false;
        for i in self.order {
            if !self.solid(i) {
                continue;
            }
            let linked = self.linked(i);
            let (a, z) = snow::segment(i, &self.board);
            let a = self.heel(i).unwrap_or(a);
            let r = self.tune.radii.get(i).copied().unwrap_or(self.board.radius);
            let prev = old[i].pose;
            let b = &mut self.bodies[i];
            let start = [prev.point(a), prev.point(z)];
            let reach = r + a.length().max(z.length()) + (b.pose.p - prev.p).length();
            let mut meet = |target: Target,
                            radius: f64,
                            friction: f64,
                            impact: &dyn Fn(DVec3, f64) -> SimEvent| {
                let end = [b.pose.point(a), b.pose.point(z)];
                let Some((u, centre, n)) = sweep(start, end, target, r, radius) else {
                    return 0.;
                };
                held |= matches!(target, Target::Block(..));
                let point = end[0].lerp(end[1], u) - n * r;
                let arm = point - b.com();
                let speed = -b.velocity_at(point).dot(n);
                let j = snow::impulse(b, arm, n, speed, f64::INFINITY);
                // A glancing blow can catch a shoulder or twist a tip.
                // Measure slip after the normal impulse has turned it.
                let mut reaction = n * j;
                if j > 0. {
                    let v = b.velocity_at(point);
                    let slip = n * n.dot(v) - v;
                    if let Some(dir) = slip.try_normalize() {
                        reaction += dir * snow::impulse(b, arm, dir, slip.length(), j * friction);
                    }
                }
                contacts.loads[i] += reaction;
                if i >= SKI {
                    contacts.torque[i - SKI] += (point - b.pose.point(ANKLE)).cross(reaction) / h;
                }
                // The incoming ski may already overlap a rounded box
                // edge. Stop all new penetration now, but clear the old
                // overlap at a finite rate. Snapping it out in one tick
                // pulls the boot away from the shin and kicks the knee.
                let before = start[0].lerp(start[1], u);
                let overlap = radius + r - (before - centre).dot(n);
                let settle = 2.5 * h;
                let remaining = (overlap - settle).max(0.);
                let depth = radius - (point - centre).dot(n);
                let mut lift = (depth - remaining).max(0.);
                if let Target::Deck(rail) = target {
                    // The ski can rock onto another part of the box within
                    // the tick. Recheck the lifted segment, keeping the
                    // only impulse and binding load at first contact.
                    let lifted = end.map(|p| p + n * lift);
                    let core = deck_point(rail, lifted, radius, [DVec3::ZERO; 2]);
                    let (v, _) = closest(lifted, [core; 2]);
                    let d = lifted[0].lerp(lifted[1], v) - core;
                    let normal = d.normalize_or_zero();
                    let prior = (start[0].lerp(start[1], v) - core).dot(normal);
                    let extra = (r + radius).min(prior + settle) - d.length();
                    let align = normal.dot(n);
                    // Do not amplify a correction along a grazing normal
                    // or chase a few microns of movement on a loaded glide.
                    if align > 0.5 && extra > 1e-5 {
                        lift += extra / align;
                    }
                    // A long lift can turn the nearest normal around a lip.
                    // Check the remaining gap from the corrected position.
                    if j > 0. && (end[0].lerp(end[1], u) - before).dot(n) < -1e-6 {
                        let corrected = end.map(|p| p + n * lift);
                        if let Some((_, needed, _)) =
                            deck_change(rail, start, corrected, n, r, radius, settle)
                        {
                            lift += needed.max(0.);
                        }
                    }
                }
                b.pose.p += n * lift;
                if speed > self.tune.impact_speed {
                    if self.blows[1].new_blow(speed) {
                        event(impact(point, speed));
                    }
                    if i < SKI && speed > self.tune.limp_speed {
                        hardest = hardest.max(speed);
                        shock = shock.max(reflex::shock(i, speed));
                    }
                }
                speed
            };
            terrain.obstacles(prev.p.x, prev.p.z, reach, &mut |o| {
                if o.has_blocks() {
                    return;
                }
                let speed = meet(
                    Target::Axis(o.axis()),
                    o.radius,
                    if i < SKI { 0.32 } else { 0.16 },
                    &|position, speed| SimEvent::ObstacleHit {
                        position,
                        speed,
                        rock: o.kind == ObstacleKind::Rock,
                    },
                );
                if linked && o.kind == ObstacleKind::Tree {
                    trunk = trunk.max(speed);
                }
            });
            terrain.rock_faces(prev.p, reach, &mut |face| {
                let friction = if i < SKI { 0.32 } else { 0.16 };
                meet(Target::Face(face), 0., friction, &|position, speed| {
                    SimEvent::ObstacleHit {
                        position,
                        speed,
                        rock: true,
                    }
                });
            });
            rock.near(terrain, prev.p, reach);
            for k in 0..rock.len() {
                let friction = if i < SKI { 0.32 } else { 0.16 };
                meet(Target::Block(&rock, k), 0., friction, &|position, speed| {
                    SimEvent::ObstacleHit {
                        position,
                        speed,
                        rock: true,
                    }
                });
            }
            terrain.contacts(prev.p.x, prev.p.z, reach, time, &mut |c| {
                if c.kind == crate::terrain::ContactKind::Barrier {
                    meet(Target::Axis(c.axis), c.radius, 0.2, &|position, speed| {
                        SimEvent::ObstacleHit {
                            position,
                            speed,
                            rock: false,
                        }
                    });
                }
            });
            for rail in &terrain.rails()[terrain.rails_near(prev.p)] {
                let (middle, far) = rail.ball();
                let distance = prev.p.distance_squared(middle);
                let metal = |_, speed| SimEvent::RailOn {
                    matter: rail.matter(),
                    speed,
                };
                let deck = i >= SKI && rail.plan.style == Style::Box;
                if deck {
                    // The rail ball bounds its centreline and supports.
                    // Include the steel corners and skirt for this sweep only.
                    let bound = far + reach + rail.half() + BOX_DEPTH;
                    if distance <= bound * bound {
                        // The ball is inset from a top corner both
                        // sideways and down. Allow for both offsets.
                        let (p, radius) = rail.near(prev.p);
                        let far = reach + 2. * radius.max(BOX_DEPTH);
                        if p.distance_squared(prev.p) <= far * far {
                            meet(Target::Deck(rail), radius, 0.1, &metal);
                        }
                    }
                }
                if distance > (far + reach) * (far + reach) {
                    continue;
                }
                if !deck && !rail.has_beam() {
                    let (p, radius) = rail.near(prev.point((a + z) * 0.5));
                    meet(Target::Axis([p; 2]), radius, 0.1, &metal);
                }
                for &(axis, radius) in &rail.bars {
                    let [a, b] = axis;
                    let near = prev.p.clamp(a.min(b), a.max(b));
                    if near.distance_squared(prev.p) <= (reach + radius) * (reach + radius) {
                        meet(Target::Axis(axis), radius, 0.1, &metal);
                    }
                }
            }
        }
        // A limb can lift off for a moment without the body leaving the rock.
        self.perched = if self.whole().velocity.length() > 0.8 {
            0.
        } else if held {
            self.perched + h
        } else {
            fmax(self.perched - 4. * h, 0.)
        };
        let [slow, hard] = self.tune.trunk_blow;
        let thrown = smoothstep(slow, hard, trunk);
        let limit = lerp(self.tune.roll_speed, self.tune.trunk_roll[0], thrown);
        self.trunk_roll = self.trunk_roll.max(limit);
        if hardest > 0. {
            self.hits += 1;
            self.worst = self.worst.max(hardest);
            if shock > self.tune.limp_speed {
                self.stun(shock);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grind::{Leg, Plan, Rail, Style};
    use crate::sim::TICK;
    use crate::ski::{SkiPreset, SkiShape};
    use crate::snow::{ContactProfile, SnowPreset, SurfaceDesc};
    use crate::terrain::{Bounds, Obstacle, SurfacePoint};
    use crate::test_hill::Plane;
    use glam::DQuat;

    struct Park(Plane, Rail);

    impl Terrain for Park {
        fn surface(&self, x: f64, z: f64) -> SurfacePoint {
            self.0.surface(x, z)
        }
        fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
            self.0.profile(x, z, out);
        }
        fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
            self.0.appearance(x, z)
        }
        fn obstacles(&self, _: f64, _: f64, _: f64, _: &mut dyn FnMut(&Obstacle)) {}
        fn rails(&self) -> &[Rail] {
            core::slice::from_ref(&self.1)
        }
        fn bounds(&self) -> Bounds {
            self.0.bounds()
        }
    }

    fn park() -> Park {
        let plan = Plan {
            name: "Box".into(),
            style: Style::Box,
            width: 1.15,
            height: 0.4,
            legs: alloc::vec![Leg {
                long: 12.,
                ..Leg::default()
            }],
            round: 0.9,
            lip: Default::default(),
        };
        let rail = Rail::build(&plan, &|_, _| 0., 100., 100., DVec3::Z);
        Park(Plane::preset(0., SnowPreset::FirmGroomed), rail)
    }

    // The boot is outside the box, with one end of a 90 cm ski bearing
    // on the flat. The other parts of the rig are clear of the fixture.
    fn crossing(
        park: &Park,
        rig: &Ragdoll,
        ski: usize,
        tip: bool,
        up: f64,
        gap: f64,
        closing: f64,
    ) -> (Body, DVec3, f64) {
        let mut rag = rig.clone();
        let side = if ski == 0 { 1. } else { -1. };
        let (tail, nose) = rag.board.ends();
        let (end, sign) = if tip { (nose, 1.) } else { (tail, -1.) };
        let q =
            DQuat::from_rotation_y(-side * sign * 1.1) * DQuat::from_rotation_x(up * sign * 0.28);
        let top = park.1.at(5.3).p + DVec3::X * (side * 0.64);
        let y = if up > 0. { top.y } else { top.y - 0.17 };
        let radius = rag.board.radius;
        let height = |p: Pose| up * (p.point(end).y - y) - radius;
        let i = SKI + ski;
        let mut old = rag.bodies;
        old[i].pose = Pose::new(
            top.with_y(y + up * (rag.board.radius + gap) - (q * end).y),
            q,
        );
        let b = &mut rag.bodies[i];
        b.velocity = DVec3::new(0., -closing * up, 13.);
        b.spin = DVec3::ZERO;
        b.pose = old[i].pose;
        b.pose.p += TICK * b.velocity;
        let before = *b;
        let mut contacts = snow::Contacts::default();
        rag.obstacles(park, &old, &mut contacts, &mut |_| {}, TICK, TICK);
        assert_eq!(contacts.torque[1 - ski], DVec3::ZERO);
        let after = rag.bodies[i];
        assert!(after.kinetic() <= before.kinetic());
        (after, contacts.loads[i], height(after.pose))
    }

    #[test]
    fn fallen_ski_catches_either_end_once_and_leaves_a_clear_pass_alone() {
        let park = park();
        let shape = SkiShape::preset(SkiPreset::UltraCompact);
        let mut rig = Ragdoll::equipped(&trial::cases()[0].start, &shape);
        for ski in 0..2 {
            for attached in [true, false] {
                rig.attached[ski] = attached;
                for tip in [true, false] {
                    for up in [1., -1.] {
                        let (_, push, gap) = crossing(&park, &rig, ski, tip, up, 0.003, 4.);
                        assert!(push.y * up > 0. && gap.abs() < 0.0001, "{push:?} {gap}");
                        let (_, push, gap) = crossing(&park, &rig, ski, tip, up, 0.006, 4.);
                        assert_eq!(push, DVec3::ZERO);
                        assert!((gap - 0.002).abs() < 1e-8);
                        // A loaded edge sheds the existing overlap at 2.5 m/s.
                        let (_, push, gap) = crossing(&park, &rig, ski, tip, up, -0.012, 0.);
                        assert!(push.length() < 1e-8, "{push:?}");
                        assert!((gap + 0.0095).abs() < 0.0001, "{gap}");
                    }
                }
            }
        }
    }

    fn rainbow() -> Rail {
        let mut plan = park().1.plan;
        plan.width = 0.45;
        plan.height = 0.45;
        plan.legs[0] = Leg {
            long: 11.,
            up: 11.,
            to: Some(-12.),
            ..Leg::default()
        };
        Rail::build(&plan, &|_, z| -0.1 * z, 0., 0., DVec3::Z)
    }

    #[test]
    fn an_arcing_box_catches_the_middle_with_both_ends_clear() {
        let rail = rainbow();
        let f = rail.at(5.5);
        let shape = SkiShape::preset(SkiPreset::TwinTip);
        let r = board::Board::new(&shape).radius;
        for pitch in [-0.002, 0.002] {
            let half = (f.along - f.up * pitch).normalize() * (shape.length * 0.5);
            let mid = f.p + f.up * (r + 0.001);
            let start = [mid - half, mid + half];
            let end = start.map(|p| p - f.up * 0.004);
            let (ball, radius) = rail.near(mid);
            for tip in end {
                assert!(tip.distance(rail.near(tip).0) > radius + r + 0.009);
            }
            assert!(sweep(start, end, Target::Axis([ball; 2]), r, radius).is_some());
            let (u, centre, n) = sweep(start, end, Target::Deck(&rail), r, radius).unwrap();
            assert!((0.45..0.55).contains(&u));
            let depth = radius + r - (end[0].lerp(end[1], u) - centre).dot(n);
            assert!((0.003..0.0032).contains(&depth), "{depth}");
            let skim = start.map(|p| p + f.up * 0.004);
            assert!(sweep(skim, start, Target::Deck(&rail), r, radius).is_none());
        }
    }

    #[test]
    fn a_ski_can_rock_into_the_lip_of_a_crown_with_both_tips_clear() {
        let rail = rainbow();
        let f = rail.at(5.5);
        let shape = SkiShape::preset(SkiPreset::TwinTip);
        let r = board::Board::new(&shape).radius;
        let gap = |p: DVec3| {
            let g = rail.at(rail.nearest(p, Some(5.5)));
            let v = p - g.p;
            (v.dot(g.left).abs() - rail.half()).hypot(v.dot(g.up)) - r
        };
        for hand in [-1., 1.] {
            for sign in [-1., 1.] {
                let mid = f.p + f.left * (hand * (rail.half() + 0.030)) + f.up * 0.034;
                let half = f.along * (shape.length * 0.5);
                let start = [mid - half, mid + half];
                let (_, radius) = rail.near(mid);
                for pitch in [0.008, 0.002] {
                    let tilt = DQuat::from_axis_angle(f.left, sign * pitch);
                    let next = mid + f.up * 0.0027;
                    let end = [next - tilt * half, next + tilt * half];
                    assert!(gap(mid) < gap(next) && gap(next) < 0.);
                    assert!(start.into_iter().chain(end).all(|p| gap(p) > 0.));
                    let (u, _, n) = sweep(start, end, Target::Deck(&rail), r, radius).unwrap();
                    let closing = (start[0].lerp(start[1], u) - end[0].lerp(end[1], u)).dot(n);
                    let at = 0.5 + sign * 0.68 / shape.length;
                    assert!(gap(start[0].lerp(start[1], at)) > 0.0002);
                    if pitch == 0.008 {
                        assert!(gap(end[0].lerp(end[1], at)) < -0.0019);
                        assert!((u - 0.5) * sign > 0.25 && closing > 0.001);
                    } else {
                        assert!(gap(end[0].lerp(end[1], at)) > 0.001);
                        assert!(closing <= 0.);
                    }
                }
            }
        }
    }

    #[test]
    fn a_flat_ski_pivoting_into_the_deck_is_supported_at_the_closing_end() {
        let rail = park().1;
        let f = rail.at(5.5);
        let shape = SkiShape::preset(SkiPreset::TwinTip);
        let r = board::Board::new(&shape).radius;
        let half = f.along * (shape.length * 0.5);
        let mid = f.p + f.up * r;
        let (_, radius) = rail.near(mid);
        let start = [mid - half, mid + half];
        for side in [-1., 1.] {
            let tilt = DQuat::from_axis_angle(f.left, side * 0.0045);
            let end = [mid - tilt * half, mid + tilt * half];
            let (u, centre, n) = sweep(start, end, Target::Deck(&rail), r, radius).unwrap();
            assert!((u - 0.5) * side > 0.49);
            let depth = radius + r - (end[0].lerp(end[1], u) - centre).dot(n);
            assert!((0.004..0.0041).contains(&depth), "{depth}");
        }
    }

    #[test]
    fn a_rocking_ski_loads_only_the_end_moving_into_the_deck() {
        let park = park();
        let f = park.1.at(5.5);
        let shape = SkiShape::preset(SkiPreset::TwinTip);
        let rig = Ragdoll::equipped(&trial::cases()[0].start, &shape);
        let (tail, tip) = rig.board.ends();
        let r = rig.board.radius;
        let mid = f.p + f.up * r;
        for (outgoing, incoming, sign) in [(tail, tip, 1.), (tip, tail, -1.)] {
            // One end starts touching and lifts off. The other either
            // crosses by 4 mm or swings down but still clears by 1 mm.
            for rise in [0., 0.005] {
                let mut rag = rig.clone();
                let mut old = rag.bodies;
                let q = DQuat::from_rotation_x(-sign * 0.001);
                old[SKI].pose = Pose::new(mid - q * outgoing, q);
                let q = DQuat::from_rotation_x(sign * 0.0045);
                let centre = mid + (incoming - outgoing) * 0.5 + f.up * rise;
                let b = &mut rag.bodies[SKI];
                b.pose = Pose::new(centre - q * tail.midpoint(tip), q);
                b.velocity = (b.com() - old[SKI].com()) / TICK;
                b.spin = f.left * (5.5 * sign);
                let free = *b;
                let mut contacts = snow::Contacts::default();
                rag.obstacles(&park, &old, &mut contacts, &mut |_| {}, TICK, TICK);
                let after = rag.bodies[SKI];
                let load = contacts.loads[SKI];
                if rise > 0. {
                    assert_eq!(after, free);
                    assert_eq!(load, DVec3::ZERO);
                    assert_eq!(contacts.torque[0], DVec3::ZERO);
                    continue;
                }
                let point = free.pose.point(incoming) - f.up * r;
                assert!(free.velocity_at(point).y < -5.7 && load.y > 0.);
                assert!(after.kinetic() < free.kinetic());
                assert!((after.pose.point(incoming).y - mid.y).abs() < 1e-6);
                let expected = (point - free.pose.point(ANKLE)).cross(load) / TICK;
                assert!(expected.distance(contacts.torque[0]) < 1e-6);
            }
        }
    }

    #[test]
    fn an_unloading_pivot_can_hide_a_strike_anywhere_on_the_supported_ski() {
        let park = park();
        let shape = SkiShape::preset(SkiPreset::TwinTip);
        let rig = Ragdoll::equipped(&trial::cases()[0].start, &shape);
        let (tail, tip) = rig.board.ends();
        for (pivot, end) in [(tail, tip), (tip, tail)] {
            // Signed gaps at the pivot and the swinging end, in mm.
            let pose = |f: crate::grind::Frame, [a, b]: [f64; 2]| {
                let pitch = crate::math::asin((a - b) * 0.001 / (end - pivot).z);
                let q = DQuat::from_rotation_x(pitch);
                let p = f.p + f.up * (rig.board.radius + a * 0.001);
                (Pose::new(p - q * pivot, q), pitch)
            };
            for attached in [true, false] {
                // The last column locates the single incoming load. In
                // the first row the tail separates, the tip overhangs
                // and even the last supported point is still clear.
                for (from, to, span, hit) in [
                    ([-8., 6.], [-6., 1.], 1.65, Some(8. / 14.)),
                    ([-8., 6.], [-6., -1.], 5.5, Some(1.)),
                    ([-8., 1.], [-6., -5.], 5.5, Some(1.)),
                    ([-3., 1.], [-1., -5.], 5.5, Some(1.)),
                    ([0., 1.], [0., -5.], 5.5, Some(1.)),
                    ([-3., 5.], [-1., 1.], 5.5, Some(3. / 8.)),
                    ([-3., 5.], [-1., 3.], 5.5, None),
                    ([-8., -5.], [-6., -4.], 5.5, None),
                ] {
                    let f = park.1.at(if end.z > pivot.z {
                        park.1.length() - span
                    } else {
                        span
                    });
                    let mut rag = rig.clone();
                    rag.attached[0] = attached;
                    let mut old = rag.bodies;
                    let (start, before) = pose(f, from);
                    let (finish, after) = pose(f, to);
                    old[SKI].pose = start;
                    let b = &mut rag.bodies[SKI];
                    b.pose = finish;
                    b.velocity = (b.com() - old[SKI].com()) / TICK;
                    b.spin = f.left * ((after - before) / TICK);
                    let free = *b;
                    let mut contacts = snow::Contacts::default();
                    rag.obstacles(&park, &old, &mut contacts, &mut |_| {}, TICK, TICK);
                    let result = rag.bodies[SKI];
                    let load = contacts.loads[SKI];
                    let lift = result.pose.p.y - free.pose.p.y;
                    let Some(u) = hit else {
                        assert_eq!(load, DVec3::ZERO);
                        assert_eq!(contacts.torque[0], DVec3::ZERO);
                        // The pivot has already lifted 2 of the usual 2.5 mm.
                        assert!((lift - 0.0005).abs() < 1e-8);
                        continue;
                    };
                    // Check the interior independently of the chosen
                    // impulse point, including 60% and 90% of the ski.
                    for i in 0..=100 {
                        let local = pivot.lerp(end, f64::from(i) / 100.);
                        let p = result.pose.point(local) - f.p;
                        if p.dot(f.along).abs() > span {
                            continue;
                        }
                        let prior = (start.point(local) - f.p).dot(f.up) - rig.board.radius;
                        let now = p.dot(f.up) - rig.board.radius;
                        assert!(
                            now >= prior.min(0.) - 1e-8,
                            "{from:?} -> {to:?}, {i}% {prior} -> {now}"
                        );
                    }
                    let point = finish.point(pivot.lerp(end, u)) - f.up * rig.board.radius;
                    assert!(load.y > 0. && free.kinetic() > result.kinetic());
                    if to[1] == -5. {
                        assert!(load.y > 2. && free.kinetic() - result.kinetic() > 5.);
                        // At -8 mm the limiting point is where the
                        // old overlap exactly equals the 2.5 mm budget.
                        let mm = if from[0] == -8. { 6. - 5.5 / 9. } else { 5. };
                        assert!((lift - mm * 0.001).abs() < 1e-8);
                    }
                    let torque = (point - finish.point(ANKLE)).cross(load) / TICK;
                    assert!(torque.distance(contacts.torque[0]) < 1e-6);
                }
            }
        }
    }

    #[test]
    fn a_rocking_overhang_loads_the_last_supported_point_once() {
        let park = park();
        let rail = &park.1;
        let shape = SkiShape::preset(SkiPreset::TwinTip);
        let rig = Ragdoll::equipped(&trial::cases()[0].start, &shape);
        let (tail, tip) = rig.board.ends();
        for (pivot, end, s, sign) in [(tail, tip, rail.length(), 1.), (tip, tail, 0., -1.)] {
            let f = rail.at(s);
            let across = f.left * (rail.half() * sign);
            let diagonal = (f.along * crate::math::sqrt(0.75) + f.left * 0.5).normalize();
            for (edge, dir) in [
                (f.p, f.along),
                (rail.at(5.5).p + across, diagonal),
                (f.p + across, diagonal),
            ] {
                // Sliding back onto the steel changes which point sits
                // over the lip, without driving the ski into the box.
                let end_glide = [edge - dir * sign * 1.65, edge + dir * sign * 0.13]
                    .map(|p| p + f.up * (rig.board.radius - 0.006));
                let start_glide = end_glide.map(|p| p + dir * sign * 0.013);
                let (_, _, n) = sweep(
                    start_glide,
                    end_glide,
                    Target::Deck(rail),
                    rig.board.radius,
                    rail.near(edge).1,
                )
                .unwrap();
                assert!(n.dot(f.up) > 1. - 1e-10);
                let yaw = DQuat::from_rotation_arc(DVec3::Z, dir);
                // At 1.65 m the last 13 cm hang free. With only 24 cm
                // on the box the entire closing portion is beyond it.
                for span in [1.65, 0.24] {
                    let at = edge - dir * (span * sign);
                    let pose = |a: f64, b: f64| {
                        let pitch = crate::math::asin((a - b) / (end - pivot).z);
                        let q = yaw * DQuat::from_rotation_x(pitch);
                        (
                            Pose::new(at + f.up * (rig.board.radius + a) - q * pivot, q),
                            pitch,
                        )
                    };
                    let mut rag = rig.clone();
                    let mut old = rag.bodies;
                    let (prev, before) = pose(-0.008, 0.001);
                    let (next, after) = pose(-0.006, -0.005);
                    old[SKI].pose = prev;
                    let b = &mut rag.bodies[SKI];
                    b.pose = next;
                    b.velocity = (b.com() - old[SKI].com()) / TICK;
                    b.spin = yaw * DVec3::X * ((after - before) / TICK);
                    let free = *b;
                    let mut contacts = snow::Contacts::default();
                    rag.obstacles(&park, &old, &mut contacts, &mut |_| {}, TICK, TICK);
                    let result = rag.bodies[SKI];
                    let load = contacts.loads[SKI];
                    if span < 1. {
                        assert_eq!(load, DVec3::ZERO);
                        assert_eq!(contacts.torque[0], DVec3::ZERO);
                        assert!((result.pose.p.y - next.p.y - 0.0005).abs() < 1e-8);
                        continue;
                    }
                    assert!(load.y > 2. && result.kinetic() < free.kinetic());
                    // At 90%, +0.1 mm becomes -5.1 mm without contact.
                    for u in [0.9, span / shape.length] {
                        let p = result.pose.point(pivot.lerp(end, u));
                        assert!((p - edge).dot(f.up) >= rig.board.radius - 1e-5);
                    }
                    let hit = pivot.lerp(end, span / shape.length);
                    let point = next.point(hit) - f.up * rig.board.radius;
                    let torque = (point - next.point(ANKLE)).cross(load) / TICK;
                    assert!(torque.distance(contacts.torque[0]) < 1.);
                }
            }
        }
    }

    #[test]
    fn a_tilted_ski_sliding_lengthwise_over_a_lip_does_not_strike_the_face() {
        let park = park();
        let shape = SkiShape::preset(SkiPreset::TwinTip);
        let rig = Ragdoll::equipped(&trial::cases()[0].start, &shape);
        let (tail, tip) = rig.board.ends();
        for sign in [-1., 1.] {
            let end = park.1.at(if sign > 0. { park.1.length() } else { 0. });
            let mid = park.1.at(5.5);
            let side = mid.p + mid.left * (sign * park.1.half());
            for (lip, out) in [(end.p, end.along * sign), (side, mid.left * sign)] {
                let d = (out - 0.08 * mid.up).normalize();
                let q = DQuat::from_rotation_arc((tip - tail).normalize(), d);
                let c = lip + mid.up * (rig.board.radius - 0.006);
                let start = Pose::new(c - d * 1.60 - q * tail, q);
                let gap = |pose: Pose| {
                    let a = pose.point(tail);
                    let b = pose.point(tip);
                    let (u, _) = closest([a, b], [lip; 2]);
                    a.lerp(b, u).distance(lip) - rig.board.radius
                };
                for rise in [0., 0.0005, -0.0001] {
                    let mut rag = rig.clone();
                    let mut old = rag.bodies;
                    old[SKI].pose = start;
                    let body = &mut rag.bodies[SKI];
                    body.velocity = (d * 0.013 + mid.up * rise) / TICK;
                    body.spin = DVec3::ZERO;
                    body.pose = Pose::new(start.p + body.velocity * TICK, q);
                    let before = *body;
                    let mut contacts = snow::Contacts::default();
                    rag.obstacles(&park, &old, &mut contacts, &mut |_| {}, TICK, TICK);
                    let after = rag.bodies[SKI];
                    if rise < 0. {
                        assert!(contacts.loads[SKI].dot(mid.up) > 0.);
                        assert!(after.kinetic() < before.kinetic());
                    } else {
                        assert!(gap(before.pose) >= gap(start) - 1e-12);
                        assert!(contacts.loads[SKI].length() < 1e-9);
                        assert!(contacts.torque[0].length() < 1e-6);
                        assert!((gap(after.pose) - gap(start) - 2.5 * TICK).abs() < 1e-8);
                    }
                }
            }
        }
    }

    #[test]
    fn a_ski_turning_as_it_slides_off_a_lip_strikes_only_if_the_steel_closes() {
        let park = park();
        let shape = SkiShape::preset(SkiPreset::TwinTip);
        let rig = Ragdoll::equipped(&trial::cases()[0].start, &shape);
        let (tail, tip) = rig.board.ends();
        let r = rig.board.radius;
        for sign in [-1., 1.] {
            let end = park.1.at(if sign > 0. { park.1.length() } else { 0. });
            let mid = park.1.at(5.5);
            let side = mid.p + mid.left * (sign * park.1.half());
            for (lip, out) in [(end.p, end.along * sign), (side, mid.left * sign)] {
                let up = mid.up;
                let c = lip + up * (r - 0.006);
                let pose = |tilt: f64, shift: DVec3, slide: f64| {
                    let d = (out - tilt * up).normalize();
                    let q = DQuat::from_rotation_arc((tip - tail).normalize(), d);
                    Pose::new(c + shift + d * (slide - 1.60) - q * tail, q)
                };
                // The last steel under the old line, where new overlap
                // from the flatter line is greatest.
                let k = 0.020_f64;
                let edge = lip + out * ((r - 0.006 - r * crate::math::sqrt(1. + k * k)) / k);
                let gap = |p: Pose| {
                    let ski = [p.point(tail), p.point(tip)];
                    let (u, _) = closest(ski, [edge; 2]);
                    ski[0].lerp(ski[1], u).distance(edge) - r
                };
                for slide in [-0.013, 0.013] {
                    for (rise, strikes) in [(0.0004, false), (0.000299, false), (-0.0004, true)] {
                        let mut rag = rig.clone();
                        let mut old = rag.bodies;
                        old[SKI].pose = pose(k, DVec3::ZERO, 0.);
                        let body = &mut rag.bodies[SKI];
                        body.pose = pose(0.019, up * rise, slide);
                        body.velocity = (body.com() - old[SKI].com()) / TICK;
                        let turn = crate::math::atan(k) - crate::math::atan(0.019);
                        body.spin = out.cross(up) * (turn / TICK);
                        let before = *body;
                        let closing = gap(old[SKI].pose).min(0.) - gap(before.pose);
                        assert_eq!(closing > 1e-6, strikes, "{closing}");
                        let mut contacts = snow::Contacts::default();
                        rag.obstacles(&park, &old, &mut contacts, &mut |_| {}, TICK, TICK);
                        let after = rag.bodies[SKI];
                        let load = contacts.loads[SKI];
                        let case = (sign, out, slide, rise, load);
                        if strikes {
                            assert!(load.dot(up) > 0., "{case:?}");
                            assert!(after.kinetic() < before.kinetic(), "{case:?}");
                        } else {
                            assert!(load.length() < 1e-9, "{case:?}");
                            assert!(contacts.torque[0].length() < 1e-6, "{case:?}");
                            assert!((after.pose.p - before.pose.p).dot(up) > 0.0015, "{case:?}");
                        }
                        assert!(gap(after.pose) >= gap(old[SKI].pose).min(0.) - 1e-6);
                    }
                }
            }
        }
    }

    #[test]
    fn a_rocking_ski_loads_the_interior_of_each_finite_box_face() {
        let shape = SkiShape::preset(SkiPreset::TwinTip);
        let rig = Ragdoll::equipped(&trial::cases()[0].start, &shape);
        let (tail, tip) = rig.board.ends();
        let r = rig.board.radius;
        let check = |hill: &Park, origin: DVec3, n: DVec3, along: DVec3| {
            let axis = n.cross(along);
            let basis = DQuat::from_mat3(&glam::DMat3::from_cols(axis, n, along));
            let pose = |a: f64, b: f64| {
                let angle = crate::math::asin((a - b) * 0.001 / shape.length);
                let q = basis * DQuat::from_rotation_x(angle);
                (Pose::new(origin + n * (r + a * 0.001) - q * tail, q), angle)
            };
            // At 60% along the ski a 0.4 mm clearance becomes
            // 1.8 or 3 mm of overlap even as the deeper tail lifts.
            let local = tail.lerp(tip, 0.6);
            let gap = |p: Pose| (p.point(local) - origin).dot(n) - r;
            for (a0, a1, last) in [(-8., -6., 1.), (-8., -6., -1.), (1., 0.1, 1.)] {
                let (start, a) = pose(a0, 6.);
                let (end, b) = pose(a1, last);
                assert!(gap(start) > 0.00039);
                assert!(if a1 > 0. {
                    gap(end) > 0.
                } else {
                    gap(end) < -0.00179
                });
                let mut rag = rig.clone();
                let mut old = rag.bodies;
                old[SKI].pose = start;
                let ski = &mut rag.bodies[SKI];
                ski.pose = end;
                ski.velocity = (ski.com() - old[SKI].com()) / TICK;
                ski.spin = axis * ((b - a) / TICK);
                let free = ski.kinetic();
                let mut contacts = snow::Contacts::default();
                rag.obstacles(hill, &old, &mut contacts, &mut |_| {}, TICK, TICK);
                let ski = rag.bodies[SKI];
                if a1 > 0. {
                    assert_eq!(contacts.loads[SKI], DVec3::ZERO);
                    assert_eq!(ski.pose, end);
                    continue;
                }
                assert!(contacts.loads[SKI].dot(n) > 0. && ski.kinetic() < free);
                assert!(
                    gap(ski.pose) >= -1e-6,
                    "{} {origin:?} {n:?} {last}",
                    hill.1.plan.name
                );
            }
        };
        let flat = park();
        let f = flat.1.at(5.5);
        for sign in [-1., 1.] {
            check(
                &flat,
                f.p + f.left * (sign * flat.1.half()) - f.up * 0.085,
                f.left * sign,
                f.along,
            );
            let cap = flat.1.at(if sign < 0. { 0. } else { flat.1.length() });
            check(
                &flat,
                cap.p - cap.up * 0.085 - cap.left * (1.65 - flat.1.half()),
                cap.along * sign,
                cap.left,
            );
            // The centres lie outside both adjacent faces. The ski
            // radius still reaches the finite steel lip between them.
            for up in [1., -1.] {
                let edge = f.up * (0.5 * BOX_DEPTH * (up - 1.));
                check(
                    &flat,
                    f.p + edge + f.left * (sign * flat.1.half()),
                    (f.left * sign + f.up * up).normalize(),
                    f.along,
                );
                check(
                    &flat,
                    cap.p + edge - cap.left * (flat.1.half() - 0.04),
                    (cap.along * sign + cap.up * up).normalize(),
                    cap.left,
                );
            }
            for hand in [1., -1.] {
                check(
                    &flat,
                    cap.p + cap.left * (hand * flat.1.half())
                        - cap.up * (0.6 * shape.length + BOX_DEPTH * 0.5),
                    (cap.along * sign + cap.left * hand).normalize(),
                    cap.up,
                );
            }
        }
        for (length, down) in [(5., -4.), (8., -3.)] {
            let mut plan = flat.1.plan.clone();
            plan.width = 0.5;
            plan.legs[0].long = length;
            plan.legs[0].up = 3.;
            plan.legs.push(Leg {
                long: 7.,
                up: down,
                ..Leg::default()
            });
            let hill = Park(
                Plane::preset(0., SnowPreset::FirmGroomed),
                Rail::build(&plan, &|_, _| 0., 100., 100., DVec3::Z),
            );
            let first = hill.1.at(1.);
            check(&hill, first.p, first.up, first.along);
            let bend = hill.1.at(length - plan.round * 0.5);
            check(
                &hill,
                bend.p - bend.along * (0.6 * shape.length),
                bend.up,
                bend.along,
            );
        }
    }

    fn flat_box() -> Park {
        let mut plan = park().1.plan;
        plan.width = 0.6;
        plan.height = 0.35;
        plan.legs[0].long = 10.;
        let rail = Rail::build(&plan, &|_, _| 0., 100., 100., DVec3::Z);
        Park(Plane::preset(0., SnowPreset::FirmGroomed), rail)
    }

    #[test]
    fn box_caps_stop_at_both_ends_and_the_skirt() {
        let rail = flat_box().1;
        let shape = SkiShape::preset(SkiPreset::UltraCompact);
        let r = board::Board::new(&shape).radius;
        for (s, sign) in [(0., -1.), (rail.length(), 1.)] {
            let f = rail.at(s);
            let along = f.along * sign;
            let ski = (f.left * 0.84_f64.sqrt() + along * 0.4) * shape.length;
            let approach = |past: f64, height: f64| {
                let a = f.p + f.up * height + along * past;
                let start = [a, a + ski];
                let end = start.map(|p| p - along * 0.006);
                sweep(start, end, Target::Deck(&rail), r, rail.near(a).1)
            };
            assert!(approach(0.260, -0.15).is_none());
            assert!(approach(r + 0.007, -0.15).is_none());
            assert!(approach(r + 0.003, -0.27).is_none());
            let (u, _, n) = approach(r + 0.003, -0.15).unwrap();
            assert!(u < 1e-6 && n.dot(along) > 0.99999);
        }
    }

    #[test]
    fn full_width_steel_lip_and_underside_support_a_ski() {
        let rail = flat_box().1;
        let shape = SkiShape::preset(SkiPreset::UltraCompact);
        let r = board::Board::new(&shape).radius;
        let f = rail.at(5.);
        for x in [-0.29, -0.2, 0.2, 0.29] {
            for (height, normal) in [(0., f.up), (-0.17, -f.up)] {
                let mid = f.p + f.left * x + f.up * height + normal * (r + 0.001);
                let start = [mid - f.along * 0.45, mid + f.along * 0.45];
                let end = start.map(|p| p - normal * 0.004);
                let (_, _, n) =
                    sweep(start, end, Target::Deck(&rail), r, rail.near(mid).1).unwrap();
                assert!(n.dot(normal) > 0.99999);
            }
        }
    }

    #[test]
    fn a_diagonal_approach_to_the_steel_corner_reaches_the_sweep() {
        let park = flat_box();
        for (s, sign) in [(0., -1.), (park.1.length(), 1.)] {
            let f = park.1.at(s);
            let corner = f.p + f.left * park.1.half();
            // On the shallow diagonal the ski clears the centreline's
            // bounding sphere as the tail crosses the steel corner.
            for (preset, dir) in [
                (SkiPreset::UltraCompact, f.left + f.up + f.along * sign),
                (
                    SkiPreset::TwinTip,
                    f.left * park.1.half() + f.along * (5. * sign),
                ),
            ] {
                let n = dir.normalize();
                let q = DQuat::from_rotation_arc(DVec3::Z, n);
                let shape = SkiShape::preset(preset);
                let mut rag = Ragdoll::equipped(&trial::cases()[0].start, &shape);
                let tail = rag.board.ends().0;
                let r = rag.board.radius;
                let mut old = rag.bodies;
                old[SKI].pose = Pose::new(corner + n * (r + 0.003) - q * tail, q);
                let b = &mut rag.bodies[SKI];
                b.pose = old[SKI].pose;
                b.pose.p -= n * 0.006;
                b.velocity = -n * 6.;
                b.spin = DVec3::ZERO;
                let mut contacts = snow::Contacts::default();
                rag.obstacles(&park, &old, &mut contacts, &mut |_| {}, TICK, TICK);
                assert!(contacts.loads[SKI].dot(n) > 0.);
                assert!((rag.bodies[SKI].pose.point(tail).distance(corner) - r).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn a_ski_rotating_across_the_width_cannot_outlast_the_sweep() {
        let rail = park().1;
        let f = rail.at(5.5);
        let shape = SkiShape::preset(SkiPreset::TwinTip);
        let r = board::Board::new(&shape).radius;
        let (_, radius) = rail.near(f.p);
        let segment = |pitch, gap| {
            let q = DQuat::from_rotation_y(1.15) * DQuat::from_rotation_x(pitch);
            let half = q * f.along * (shape.length * 0.5);
            let mid = f.p + f.up * (r + gap);
            [mid - half, mid + half]
        };
        let start = segment(-0.002, 0.0018);
        let end = segment(0.002, -0.0022).map(|p| p + f.along * 0.013);
        let deck = Target::Deck(&rail);
        assert!(sweep(start, end, deck, r, radius).is_some());
        assert!(
            sweep(
                start,
                end.map(|p| p + f.up * 0.004),
                Target::Deck(&rail),
                r,
                radius
            )
            .is_none()
        );
    }

    #[test]
    fn a_turning_ski_lands_on_the_deck_of_a_box() {
        let park = park();
        let shape = SkiShape::preset(SkiPreset::UltraCompact);
        let rig = Ragdoll::equipped(&trial::cases()[0].start, &shape);
        assert!(crossing(&park, &rig, 1, false, 1., 0.003, 4.).1.y > 0.);
    }
}
