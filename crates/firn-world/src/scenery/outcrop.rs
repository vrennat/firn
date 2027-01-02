//! One outline for the chair view, a ski, and a fallen body.
use super::{Mountain, Thing, granite, rocks};
use firn_sim::terrain::RockPlane;
use glam::{DVec2, DVec3};

pub(super) fn placed(t: &Thing, visit: &mut dyn FnMut(&[RockPlane])) {
    let shape = t.variant as usize % granite::shapes(t.model);
    granite::blocks(t.model, shape, &mut |block| {
        let mut planes = [block[0]; 12];
        for (out, local) in planes.iter_mut().zip(block) {
            let n = local.normal;
            let horizontal = t.turned(n.x, n.z);
            *out = RockPlane {
                point: t.point(local.point),
                normal: DVec3::new(horizontal.x, n.y, horizontal.y),
            };
        }
        visit(&planes[..block.len()]);
    });
}

fn nearest(a: DVec2, b: DVec2, p: DVec2) -> DVec2 {
    let d = b - a;
    let u = ((p - a).dot(d) / d.length_squared()).clamp(0., 1.);
    a + u * d
}

// Preserve the space skiers have along each run and connector. Comparing
// radius alone misses a fin that gets wider across its short axis.
pub(super) fn fit(t: &mut Thing, mountain: &Mountain) {
    let Some(balls) = rocks::balls(t.model, t.variant as usize) else {
        return;
    };
    let mut ring = Vec::new();
    let shape = t.variant as usize % granite::shapes(t.model);
    granite::blocks(t.model, shape, &mut |block| {
        // Each upright plane starts at a corner of the footprint. The
        // shoulder cuts can only take material out of this polygon.
        for p in block.iter().filter(|p| p.normal.y == 0.) {
            ring.push(t.turned(p.point.x, p.point.z));
        }
    });
    let old = balls
        .iter()
        .map(|&[x, _, z, r]| (t.turned(f64::from(x), f64::from(z)), f64::from(r)))
        .collect::<Vec<_>>();
    let reach = old.iter().map(|(p, r)| p.length() + r).fold(0., f64::max);
    let radius = ring.iter().map(|p| p.length()).fold(0., f64::max);
    let mut scale = (reach / radius).min(1.);
    let origin = DVec2::new(t.position.x, t.position.z);
    let local = |p| (DVec2::from(p) - origin) / t.size;
    let mut along = |start, path: &[(f64, f64)]| {
        let mut a = local(start);
        for &end in path {
            let b = local(end);
            let q = nearest(a, b, DVec2::ZERO);
            let d = q.length();
            if d > 0. && d * t.size <= super::FAR + reach * t.size {
                // The entire segment lies beyond its nearest point's
                // perpendicular. Keep every corner behind that line by
                // at least the clearance of the closest round contact.
                let towards = q / d;
                let extent = ring.iter().map(|p| p.dot(towards)).fold(0., f64::max);
                let gap = old
                    .iter()
                    .map(|&(p, r)| p.distance(nearest(a, b, p)) - r)
                    .fold(d, f64::min);
                // A line through the solid already has zero clearance.
                // Its penetration is not space to leave beside the run.
                if gap > 0. && extent * scale > d - gap {
                    scale = (d - gap) / extent;
                }
            }
            a = b;
        }
    };
    for drop in &mountain.drops {
        along(drop.at, &drop.line);
    }
    for path in mountain.connections() {
        along(path[0], &path[1..]);
    }
    t.size *= scale;
}
