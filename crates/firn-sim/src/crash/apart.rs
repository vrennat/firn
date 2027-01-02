//! Keeps limbs, trunk and skis out of each other.
use super::*;
use crate::math::{closest, fmin};

/// Parts that can meet. Neighbours along a limb are kept apart by their joint.
const PAIRS: [(usize, usize); 73] = [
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
    // A hand folding across the chest can catch either side of the opposite elbow.
    (6, 7),
    (9, 4),
    (6, 8),
    (9, 5),
    (6, 10),
    (9, 12),
    (6, 12),
    (9, 10),
    (5, 10),
    (8, 12),
    (4, 0),
    (7, 0),
    (4, 1),
    (7, 1),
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
    (16, 1),
    (15, 4),
    (16, 7),
    (15, 8),
    (16, 5),
    (15, 6),
    (16, 9),
    (15, 9),
    (16, 6),
];

/// Overlaps from before open this fast, m/s.
const EASE: f64 = 0.8;

/// The axis of a part, a little shorter than the part. From left to right for
/// a mirrored fall, so that it comes out the same.
fn axis(b: &Body, i: usize, mirrored: bool, board: &board::Board) -> [DVec3; 2] {
    if i >= SKI {
        let at = |end: DVec3| b.pose.point(DVec3::new(0., 0.03, end.z * 0.96));
        return [at(board.edges[0]), at(board.edges[4])];
    }
    let (a, z) = snow::segment(i, board);
    let (a, z) = if mirrored && a.x != 0. {
        (z, a)
    } else {
        (a, z)
    };
    [b.pose.point(a), b.pose.point(z)]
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
            if !self.solid(a) || !self.solid(b) {
                continue;
            }
            let (one, two) = (&self.bodies[a], &self.bodies[b]);
            let size = |i: usize| {
                if i >= SKI {
                    self.board.edges[4].z.max(-self.board.edges[0].z)
                } else {
                    0.30
                }
            };
            let r = self.tune.width(a) + self.tune.width(b);
            let gap = one.pose.p.distance_squared(two.pose.p);
            let reach = size(a) + size(b) + 0.1;
            if gap > reach * reach {
                continue;
            }
            let (x, y) = (
                axis(one, a, mirrored, &self.board),
                axis(two, b, mirrored, &self.board),
            );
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
        let (x, y) = (
            axis(one, near.a, mirrored, &self.board),
            axis(two, near.b, mirrored, &self.board),
        );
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ski::{SkiPreset, SkiShape};
    use glam::DMat3;

    #[test]
    fn a_loose_ski_bounces_off_the_body_instead_of_flying_through() {
        for side in [0, 1] {
            for (part, speed) in [(0, 6.), (2, 6.), (2, 12.), (3, 6.)] {
                let ski = SKI + side;
                let mut rag = Ragdoll::equipped(
                    &trial::cases()[0].start,
                    &SkiShape::preset(SkiPreset::UltraCompact),
                );
                rag.attached[side] = false;
                for b in &mut rag.bodies {
                    (b.velocity, b.spin) = (DVec3::ZERO, DVec3::ZERO);
                }
                // Flat across the back, and on its way in.
                let at = rag.bodies[part].pose;
                let back = -at.forward();
                let ahead = at.q * DVec3::X;
                rag.bodies[ski].pose = Pose::new(
                    at.p + back * 0.4,
                    DQuat::from_mat3(&DMat3::from_cols(back.cross(ahead), back, ahead)),
                );
                rag.bodies[ski].velocity = -back * speed;
                let room = rag.tune.width(ski) + rag.tune.width(part);
                let mut least = f64::INFINITY;
                for _ in 0..150 {
                    rag.solve(0.001);
                    let [x, y] = [ski, part].map(|i| axis(&rag.bodies[i], i, false, &rag.board));
                    let (s, t) = closest(x, y);
                    least = least.min(x[0].lerp(x[1], s).distance(y[0].lerp(y[1], t)));
                }
                let name = (side, part, speed);
                assert!(least < room, "{name:?} never met it");
                assert!(least > 0.5 * room, "{name:?}: {least:.3} of {room:.3} m");
                let past = (rag.bodies[ski].pose.p - rag.bodies[part].pose.p).dot(back);
                assert!(past > 0., "{name:?} came out {past:.3} m on the other side");
            }
        }
    }
}
