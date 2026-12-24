//! Keeps limbs, trunk and skis out of each other.
use super::*;
use crate::math::{fmax, fmin};

/// Parts that can meet. Neighbours along a limb are kept apart by their joint.
const PAIRS: [(usize, usize); 58] = [
    // Legs.
    (10, 12),
    (11, 13),
    (10, 13),
    (12, 11),
    // Knees and shins against the trunk and the head.
    (10, 2),
    (12, 2),
    (11, 2),
    (13, 2),
    (11, 0),
    (13, 0),
    (11, 3),
    (13, 3),
    (10, 3),
    (12, 3),
    // Forearms and hands against the rest.
    (5, 0),
    (8, 0),
    (5, 1),
    (8, 1),
    (5, 2),
    (8, 2),
    (6, 0),
    (9, 0),
    (6, 1),
    (9, 1),
    (6, 2),
    (9, 2),
    (6, 3),
    (9, 3),
    (5, 3),
    (8, 3),
    (5, 8),
    (6, 9),
    (6, 10),
    (9, 12),
    (6, 12),
    (9, 10),
    (5, 10),
    (8, 12),
    (4, 0),
    (7, 0),
    // Skis against each other and everything but their own leg.
    (15, 16),
    (15, 13),
    (16, 11),
    (15, 12),
    (16, 10),
    (15, 10),
    (16, 12),
    (15, 0),
    (16, 0),
    (15, 2),
    (16, 2),
    (15, 3),
    (16, 3),
    (15, 14),
    (16, 14),
    (15, 5),
    (16, 8),
    (15, 1),
];

/// Overlaps from before open this fast, m/s.
const EASE: f64 = 0.8;

/// The axis of a part, a little shorter than the part. From left to right for
/// a mirrored fall, so that it comes out the same.
fn axis(b: &Body, i: usize, mirrored: bool) -> [DVec3; 2] {
    if i >= SKI {
        let at = |z| b.pose.point(DVec3::new(0., 0.03, z));
        return [at(-0.84), at(0.80)];
    }
    let (a, z) = snow::segment(i);
    let (a, z) = if mirrored && a.x != 0. {
        (z, a)
    } else {
        (a, z)
    };
    [b.pose.point(a), b.pose.point(z)]
}

/// How far along each of two segments they come closest.
fn closest(a: [DVec3; 2], b: [DVec3; 2]) -> (f64, f64) {
    let (d, e, r) = (a[1] - a[0], b[1] - b[0], a[0] - b[0]);
    let (dd, ee, de) = (
        fmax(d.length_squared(), 1e-9),
        fmax(e.length_squared(), 1e-9),
        d.dot(e),
    );
    let (dr, er) = (d.dot(r), e.dot(r));
    let det = dd * ee - de * de;
    let s = if det > 1e-6 * dd * ee {
        ((de * er - ee * dr) / det).clamp(0., 1.)
    } else {
        0.5
    };
    let t = ((de * s + er) / ee).clamp(0., 1.);
    (((de * t - dr) / dd).clamp(0., 1.), t)
}

/// A pair close enough to look at in this step, and the room it must keep.
#[derive(Clone, Copy, Default)]
pub(super) struct Near {
    a: usize,
    b: usize,
    room: f64,
    way: DVec3,
}

impl Ragdoll {
    /// Finds the pairs that could touch during the next step.
    pub(super) fn near(&self, h: f64) -> ([Near; PAIRS.len()], usize) {
        let mut list = [Near::default(); PAIRS.len()];
        let mut count = 0;
        let mirrored = self.order[4] != 4;
        for (a, b) in PAIRS {
            let (a, b) = (self.order[a], self.order[b]);
            if a >= SKI && b >= SKI && !(self.attached[0] || self.attached[1]) {
                continue;
            }
            let (one, two) = (&self.bodies[a], &self.bodies[b]);
            let size = |i: usize| if i >= SKI { 0.88 } else { 0.30 };
            let r = self.tune.width(a) + self.tune.width(b);
            let gap = one.pose.p.distance_squared(two.pose.p);
            let reach = size(a) + size(b) + 0.1;
            if gap > reach * reach {
                continue;
            }
            let (x, y) = (axis(one, a, mirrored), axis(two, b, mirrored));
            let (s, t) = closest(x, y);
            let d = y[0].lerp(y[1], t) - x[0].lerp(x[1], s);
            let gap = d.length();
            if gap > r + 0.06 {
                continue;
            }
            list[count] = Near {
                a,
                b,
                room: fmin(r, gap + EASE * h),
                way: d,
            };
            count += 1;
        }
        (list, count)
    }

    /// Pushes a pair apart that has come too close, position by position.
    pub(super) fn part(&mut self, near: &Near) {
        let mirrored = self.order[4] != 4;
        let [one, two] = self.bodies.get_disjoint_mut([near.a, near.b]).unwrap();
        let (x, y) = (axis(one, near.a, mirrored), axis(two, near.b, mirrored));
        let (s, t) = closest(x, y);
        let (p, q) = (x[0].lerp(x[1], s), y[0].lerp(y[1], t));
        let d = q - p;
        // Limbs that have crossed go back the way they came.
        let gap = if d.dot(near.way) < 0. {
            -d.length()
        } else {
            d.length()
        };
        if gap >= near.room {
            return;
        }
        let n = if gap < 0. { -d } else { d }.normalize_or(near.way.normalize_or(DVec3::Y));
        let (ra, rb) = ((p - one.pose.p).cross(n), (q - two.pose.p).cross(n));
        let (ia, ib) = (one.inertia.x.recip(), two.inertia.x.recip());
        let weight = one.mass.recip()
            + two.mass.recip()
            + ra.length_squared() * ia
            + rb.length_squared() * ib;
        let push = fmin(near.room - gap, 0.02) / weight;
        one.pose.p -= n * (push / one.mass);
        two.pose.p += n * (push / two.mass);
        one.pose.q = joints::rotate(one.pose.q, ra * (-push * ia));
        two.pose.q = joints::rotate(two.pose.q, rb * (push * ib));
    }
}
