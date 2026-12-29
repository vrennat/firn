//! Continuous collision of a moving limb or ski with rocks, trees and rails.
use super::*;
use crate::math::closest;
use crate::terrain::{ObstacleKind, Terrain};

/// Where along the limb it struck, the point on the obstacle axis and
/// the normal at first contact. A sphere has a zero-length axis.
fn sweep(
    start: [DVec3; 2],
    end: [DVec3; 2],
    axis: [DVec3; 2],
    radius: f64,
) -> Option<(f64, DVec3, DVec3)> {
    let delta = [end[0] - start[0], end[1] - start[1]];
    let bound = delta[0].length().max(delta[1].length());
    let mut t = 0.;
    // Distance to a moving segment cannot shrink faster than the faster
    // endpoint. Advance by that lower bound on time to contact.
    for _ in 0..16 {
        let a = start[0] + delta[0] * t;
        let b = start[1] + delta[1] * t;
        let (u, v) = closest([a, b], axis);
        let centre = axis[0].lerp(axis[1], v);
        let d = a.lerp(b, u) - centre;
        let gap = d.length() - radius;
        if gap < 1e-6 {
            let n = d
                .try_normalize()
                .unwrap_or_else(|| (-delta[0].lerp(delta[1], u)).normalize_or(DVec3::X));
            return Some((u, centre, n));
        }
        if gap > bound * (1. - t) {
            break;
        }
        t += gap / bound;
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
        for i in self.order {
            let (a, z) = snow::segment(i, &self.board);
            let a = self.heel(i).unwrap_or(a);
            let r = self.tune.radii.get(i).copied().unwrap_or(self.board.radius);
            let prev = old[i].pose;
            let b = &mut self.bodies[i];
            let start = [prev.point(a), prev.point(z)];
            let reach = r + a.length().max(z.length()) + (b.pose.p - prev.p).length();
            let mut meet = |axis: [DVec3; 2],
                            radius: f64,
                            friction: f64,
                            impact: &dyn Fn(DVec3, f64) -> SimEvent| {
                let end = [b.pose.point(a), b.pose.point(z)];
                let Some((u, centre, n)) = sweep(start, end, axis, r + radius) else {
                    return;
                };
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
                let remaining = (overlap - 2.5 * h).max(0.);
                let depth = radius - (point - centre).dot(n);
                b.pose.p += n * (depth - remaining).max(0.);
                if speed > self.tune.impact_speed {
                    if self.blows[1].new_blow(speed) {
                        event(impact(point, speed));
                    }
                    if i < SKI && speed > self.tune.limp_speed {
                        hardest = hardest.max(speed);
                        shock = shock.max(reflex::shock(i, speed));
                    }
                }
            };
            terrain.obstacles(prev.p.x, prev.p.z, reach, &mut |o| {
                meet(
                    o.axis(),
                    o.radius,
                    if i < SKI { 0.32 } else { 0.16 },
                    &|position, speed| SimEvent::ObstacleHit {
                        position,
                        speed,
                        rock: o.kind == ObstacleKind::Rock,
                    },
                );
            });
            terrain.contacts(prev.p.x, prev.p.z, reach, time, &mut |c| {
                if c.kind == crate::terrain::ContactKind::Barrier {
                    meet(c.axis, c.radius, 0.2, &|position, speed| {
                        SimEvent::ObstacleHit {
                            position,
                            speed,
                            rock: false,
                        }
                    });
                }
            });
            for rail in terrain.rails() {
                let (middle, far) = rail.ball();
                if prev.p.distance_squared(middle) > (far + reach) * (far + reach) {
                    continue;
                }
                let metal = |_, speed| SimEvent::RailOn {
                    matter: rail.matter(),
                    speed,
                };
                if !rail.has_beam() {
                    let (p, radius) =
                        rail.near_with_seats(prev.point((a + z) * 0.5), self.rail_seats);
                    meet([p; 2], radius, 0.1, &metal);
                }
                for &(axis, radius) in &rail.bars {
                    let [a, b] = axis;
                    let near = prev.p.clamp(a.min(b), a.max(b));
                    if near.distance_squared(prev.p) <= (reach + radius) * (reach + radius) {
                        meet(axis, radius, 0.1, &metal);
                    }
                }
            }
        }
        if hardest > 0. {
            self.hits += 1;
            self.worst = self.worst.max(hardest);
            if shock > self.tune.limp_speed {
                self.stun(shock);
            }
        }
    }
}
