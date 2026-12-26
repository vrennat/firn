//! Continuous collision of a swept capsule with a sphere or a vertical trunk.
use super::*;
use crate::grind::Matter;
use crate::terrain::{Obstacle, ObstacleKind, Terrain};

fn sweep(start: [DVec3; 2], end: [DVec3; 2], r: f64, o: &Obstacle) -> Option<(f64, DVec3)> {
    let tree = o.kind == ObstacleKind::Tree;
    let radius = r + o.radius;
    let delta = [end[0] - start[0], end[1] - start[1]];
    let bound = delta[0].length().max(delta[1].length());
    let mut t = 0.;
    // Distance to a moving segment cannot shrink faster than the faster
    // endpoint. Advance by that lower bound on time to contact.
    for _ in 0..16 {
        let a = start[0] + delta[0] * t - o.position;
        let b = start[1] + delta[1] * t - o.position;
        let metric = |mut v: DVec3| {
            if tree {
                v.y = 0.;
            }
            v
        };
        let d = metric(b - a);
        let u = (-metric(a).dot(d) / d.length_squared().max(1e-16)).clamp(0., 1.);
        let mut closest = a.lerp(b, u);
        if tree {
            closest.y -= closest.y.clamp(0., o.height);
        }
        let gap = closest.length() - radius;
        if gap < 1e-6 {
            return Some((u, closest.normalize_or((-delta[0]).normalize_or(DVec3::X))));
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
        event: &mut impl FnMut(SimEvent),
        h: f64,
        time: f64,
    ) -> [DVec3; 2] {
        let mut torque = [DVec3::ZERO; 2];
        let mut hardest: f64 = 0.;
        for i in self.order {
            let (a, z) = snow::segment(i);
            let r = self.tune.radii.get(i).copied().unwrap_or(0.055);
            let prev = old[i].pose;
            let b = &mut self.bodies[i];
            let start = [prev.point(a), prev.point(z)];
            let reach = r + a.length().max(z.length()) + (b.pose.p - prev.p).length();
            let mut meet = |o: &Obstacle, metal: Option<Matter>| {
                let end = [b.pose.point(a), b.pose.point(z)];
                let Some((u, n)) = sweep(start, end, r, o) else {
                    return;
                };
                let point = end[0].lerp(end[1], u) - n * r;
                let arm = point - b.pose.p;
                let speed = -b.velocity_at(point).dot(n);
                let j = snow::impulse(b, arm, n, speed, f64::INFINITY);
                if i >= SKI {
                    torque[i - SKI] += (arm - b.pose.q * ANKLE).cross(n * j) / h;
                }
                let rock = o.kind == ObstacleKind::Rock;
                let mut centre = o.position;
                if !rock {
                    centre.y += (point.y - centre.y).clamp(0., o.height);
                }
                b.pose.p += n * (o.radius - (point - centre).dot(n)).max(0.);
                if speed > self.tune.impact_speed {
                    if self.blows[1].new_blow(speed) {
                        event(match metal {
                            Some(matter) => SimEvent::RailOn { matter, speed },
                            None => SimEvent::ObstacleHit {
                                position: point,
                                speed,
                                rock,
                            },
                        });
                    }
                    if i < SKI && speed > self.tune.limp_speed {
                        hardest = hardest.max(speed);
                    }
                }
            };
            terrain.obstacles(prev.p.x, prev.p.z, reach, &mut |o| meet(o, None));
            terrain.contacts(prev.p.x, prev.p.z, reach, time, &mut |c| {
                if c.kind != crate::terrain::ContactKind::Barrier {
                    return;
                }
                // As for rails, sweep against the nearest part of the span.
                let (_, t) = crate::math::closest(start, c.axis);
                let ball = Obstacle {
                    kind: ObstacleKind::Rock,
                    position: c.axis[0].lerp(c.axis[1], t),
                    radius: c.radius,
                    height: 0.,
                    variant: Obstacle::PART,
                };
                meet(&ball, None);
            });
            for rail in terrain.rails() {
                let (middle, far) = rail.ball();
                if prev.p.distance(middle) < far + reach {
                    let (position, radius) = rail.near(prev.point((a + z) * 0.5));
                    let ball = Obstacle {
                        kind: ObstacleKind::Rock,
                        position,
                        radius,
                        height: 0.,
                        variant: 0,
                    };
                    meet(&ball, Some(rail.matter()));
                }
            }
        }
        if hardest > 0. {
            self.hits += 1;
            self.worst = self.worst.max(hardest);
            self.stun(hardest);
        }
        torque
    }
}
