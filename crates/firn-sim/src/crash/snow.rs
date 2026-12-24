//! Rounded limb contacts and two rails per ski. Read the previous track
//! throughout a substep, and only then write the swept prints.
use super::*;
use crate::math::{ceil, lerp};
use crate::snow::{CELL, Parcel, SnowTiles, Spray, SurfaceKind, Thrown};
use crate::terrain::Terrain;

#[derive(Clone, Copy, Default)]
struct Print {
    body: usize,
    /// Which of the points of the body this is.
    point: usize,
    local: DVec3,
    from: DVec3,
    n: DVec3,
    depth: f64,
    radius: f64,
    speed: f64,
    slip: DVec3,
    rho: f64,
    broken: bool,
    firm: bool,
    mu: f64,
    drag: f64,
}

#[derive(Default)]
pub(super) struct Contacts {
    prints: [Print; 32],
    skis: [Print; 20],
    counts: [usize; 2],
    pub peak: f64,
    pub point: DVec3,
    pub torque: [DVec3; 2],
}

pub(super) fn impulse(b: &mut Body, r: DVec3, axis: DVec3, speed: f64, bound: f64) -> f64 {
    let arm = r.cross(axis);
    let inv = b.mass.recip() + arm.length_squared() / b.inertia.x;
    let j = (speed.max(0.) / inv).min(bound);
    b.velocity += axis * (j / b.mass);
    b.spin += arm * (j / b.inertia.x);
    j
}

pub(super) fn segment(i: usize) -> (DVec3, DVec3) {
    let y = DVec3::Y;
    match i {
        4 | 7 => (-y * 0.11, y * 0.11),
        5 | 8 => (-y * 0.09, y * 0.09),
        10 | 12 => (-y * 0.145, y * 0.145),
        11 | 13 => (-y * 0.215, y * 0.14),
        0 | 2 => (-DVec3::X * 0.063, DVec3::X * 0.063),
        15 | 16 => (-DVec3::Z * 0.88, DVec3::Z * 0.88),
        _ => (DVec3::ZERO, DVec3::ZERO),
    }
}

impl Ragdoll {
    pub(super) fn contacts(
        &mut self,
        terrain: &dyn Terrain,
        tiles: &SnowTiles,
        h: f64,
    ) -> Contacts {
        let mut c = Contacts::default();
        for i in self.order {
            let free = !self.linked(i);
            let b = &mut self.bodies[i];
            let (a, z) = segment(i);
            let (r, count) = if i < SKI {
                (self.tune.radii[i], if a == z { 1 } else { 2 })
            } else {
                (0.01, 10)
            };
            for k in 0..count {
                let local = if i < SKI {
                    if (k == 0) ^ (a.x != 0. && self.order[4] != 4) {
                        a
                    } else {
                        z
                    }
                } else {
                    let s = (k / 2) as f64 * 0.44 - 0.88;
                    DVec3::new(
                        if (k + i) % 2 == 0 { 0.05 } else { -0.05 },
                        r + rocker(s),
                        s,
                    )
                };
                c.sample(
                    terrain,
                    tiles,
                    &mut self.profile,
                    &self.tune,
                    h,
                    i,
                    b,
                    (k, local),
                    r,
                    free,
                );
            }
        }
        c
    }
}

impl Contacts {
    fn sample(
        &mut self,
        terrain: &dyn Terrain,
        tiles: &SnowTiles,
        p: &mut ContactProfile,
        t: &CrashTuning,
        h: f64,
        i: usize,
        b: &mut Body,
        (point, local): (usize, DVec3),
        r: f64,
        free: bool,
    ) {
        let from = b.pose.point(local);
        let end = from + b.velocity_at(from) * h;
        let ground = terrain.surface(end.x, end.z);
        let n = ground.normal();
        let d = (ground.height - end.y) * n.y + r;
        if d < -0.12 {
            return;
        }
        let cell = tiles.cell(end.x, end.z);
        let pack = f64::from(cell.packed);
        let debris = f64::from(cell.loose);
        if d + debris < 0. {
            return;
        }
        terrain.profile(end.x, end.z, p);
        let arm = from - b.pose.p - n * r;
        let v = b.velocity + b.spin.cross(arm);
        let closing = (-n.dot(v)).max(0.);
        let load = p.loading(d.max(pack));
        let crust = p.crust_break > 0. && !cell.broken;
        let broken = crust && p.crust_k * d > p.crust_break;
        let static_p = if crust && !broken {
            p.crust_k * d
        } else {
            (load.p - load.slope * t.unloading * (pack - d).max(0.)).max(0.)
        };
        let loose_p = (t.debris_k * (d - pack + debris).clamp(0., debris)).min(2e4);
        let fresh = (d - pack + debris).max(0.);
        let dynamic = if fresh > 0. {
            load.rho * closing * (t.rate + t.inertia * closing)
        } else {
            0.
        };
        let ski = i >= SKI;
        let area = if ski { 0.018 } else { 2.4 * r * r };
        let pressure = static_p + loose_p + dynamic;
        let j = impulse(b, arm, n, closing, pressure * area * h);
        let mut reaction = n * j;
        let point_v = b.velocity + b.spin.cross(arm);
        let slip = point_v - n * point_v.dot(n);
        let speed = slip.length();
        let mut mu = 0.;
        if speed > 1e-10 {
            let dir = slip / speed;
            let ice = f64::from(p.surface.weight(SurfaceKind::Ice));
            mu = if ski {
                let left = b.pose.left();
                let edge = left.dot(n).abs() * left.dot(dir).abs();
                p.mu + t.edge_grip * edge + if free { t.brake } else { 0. }
            } else {
                lerp(t.friction, t.ice_friction, ice)
                    * (1. + t.static_gain * (1. - speed / t.grip_speed).max(0.))
            };
            // Frontal area immersed in undisturbed snow. A ski presents
            // much less area moving lengthwise than when broadside.
            let width = if ski {
                0.02 + 0.16 * b.pose.left().dot(dir).abs()
            } else {
                2. * r
            };
            let plough = t.plough
                * if free { 0.2 } else { 1. }
                * width
                * fresh.min(2. * r)
                * load.rho
                * speed
                * speed;
            reaction -= dir * impulse(b, arm, -dir, speed, mu * j + plough * h);
        }
        if free {
            // A pair of brake arms resists rolling about the ski axis too.
            let spin = b.spin.length();
            if spin > 0. {
                b.spin *= (1. - t.brake_arm * j / (b.inertia.x * spin)).max(0.);
            }
        }
        if ski {
            self.torque[i - SKI] += (arm - b.pose.q * ANKLE).cross(reaction) / h;
        } else if j > 0. && closing > self.peak {
            self.peak = closing;
            self.point = from - n * r;
        }
        let print = Print {
            body: i,
            point,
            mu,
            drag: 8. + 3. * f64::from(p.surface.weight(SurfaceKind::Powder))
                - (1.75 + 5.25 * crate::math::smoothstep(0.8, 0.7, n.y))
                    * f64::from(p.surface.weight(SurfaceKind::Ice)),
            local,
            from,
            n,
            depth: d,
            radius: r,
            speed: closing + speed * if ski { 0.12 } else { 0.2 },
            slip,
            rho: load.rho,
            broken,
            firm: p.loading(0.).slope > t.firm_stiffness || (crust && !broken),
        };
        let index = usize::from(ski);
        let k = self.counts[index];
        if ski {
            self.skis[k] = print;
        } else {
            self.prints[k] = print;
        }
        self.counts[index] += 1;
    }

    // Dampen the connected rig about its centre of mass. A shared scale
    // keeps internal motion from changing the slide speed or direction.
    pub fn damp(&self, rag: &mut Ragdoll, old: &[Body; N], h: f64) {
        let skis = &self.skis[..self.counts[1]];
        let contact = self.prints[..self.counts[0]]
            .first()
            .or_else(|| skis.iter().find(|p| rag.linked(p.body)));
        let mut mass = 0.;
        let mut before = DVec3::ZERO;
        let mut centre = DVec3::ZERO;
        for i in rag.order {
            if rag.linked(i) {
                let b = rag.bodies[i];
                mass += b.mass;
                before += old[i].velocity * b.mass;
                centre += b.velocity * b.mass;
            }
        }
        centre /= mass;
        let mut slide = centre;
        if let Some(p) = contact {
            slide = p.brake(centre, before / mass, p.drag * h);
            // Damp the last of the sinking motion once the body is down.
            if p.body < SKI && slide.length_squared() < 1. {
                slide /= 1. + 80. * h;
            }
            rag.last_contact = Some(rag.elapsed);
        } else if rag
            .last_contact
            .is_some_and(|time| rag.elapsed - time < 0.35)
        {
            // Brief skips between impacts shouldn't accelerate the slide.
            slide = centre.clamp_length_max(before.length() / mass);
        }
        let mut scale = 1. / (1. + h * if contact.is_some() { 2.5 } else { 0.8 });
        for i in rag.order {
            if rag.linked(i) {
                let speed = (rag.bodies[i].velocity - centre).length();
                if speed * scale > 4. {
                    scale = 4. / speed;
                }
            }
        }
        for i in rag.order {
            let linked = rag.linked(i);
            let b = &mut rag.bodies[i];
            if linked {
                b.velocity = slide + (b.velocity - centre) * scale;
                b.spin = b.spin.clamp_length_max(8.) * scale;
            } else {
                // Brake arms dig in even when the rails carry very little load.
                if let Some(p) = skis.iter().find(|p| p.body == i) {
                    b.velocity = p.brake(
                        b.velocity,
                        old[i].velocity,
                        (6. + 0.045 * b.velocity.length_squared()) * h,
                    );
                }
                b.velocity = b.velocity.clamp_length_max(16.);
                b.velocity /= 1. + h * 0.12 * (b.velocity.length() - 8.).max(0.);
                b.spin = b.spin.clamp_length_max(5.) / (1. + 2. * h);
            }
        }
    }

    pub fn commit(
        &self,
        rag: &mut Ragdoll,
        terrain: &dyn Terrain,
        tiles: &mut SnowTiles,
        spray: &mut Spray,
        h: f64,
    ) {
        rag.trace.lift(h);
        for print in self.prints[..self.counts[0]]
            .iter()
            .chain(&self.skis[..self.counts[1]])
        {
            let b = &mut rag.bodies[print.body];
            let end = b.pose.point(print.local);
            let depth = (terrain.height(end.x, end.z) - end.y) * print.n.y + print.radius;
            // Split position correction: penetration left after the joints
            // transmitted the impact must not become a restitution impulse.
            // The solved point can cross a powder/firm seam after prediction.
            let hard = print.firm
                || (depth > 0.04 && {
                    terrain.profile(end.x, end.z, &mut rag.profile);
                    rag.profile.loading(0.).slope > rag.tune.firm_stiffness
                });
            let max_d = if hard {
                rag.tune.firm_sink
            } else {
                rag.tune.soft_sink
            };
            if depth > max_d {
                // An anchor may have pulled a resting contact back into the
                // floor. Cancel its inward speed at the corrected surface.
                let arm = end - b.pose.p - print.n * print.radius;
                let closing = -(b.velocity + b.spin.cross(arm)).dot(print.n);
                let j = impulse(b, arm, print.n, closing, f64::INFINITY);
                let v = b.velocity + b.spin.cross(arm);
                let slip = v - print.n * v.dot(print.n);
                impulse(
                    b,
                    arm,
                    -slip.normalize_or_zero(),
                    slip.length(),
                    j * print.mu,
                );
                b.pose.p.y += (depth - max_d) / print.n.y;
            }
            let d = depth.max(print.depth.min(max_d)).min(max_d);
            if d > 0. {
                let part = (print.body, print.point, &rag.bodies[print.body]);
                let speed = print.slip.length();
                (rag.trace).touch(terrain, part, end, d, print.radius, speed);
                rag.displaced += print.mark(
                    end,
                    d,
                    rag.order[4] != 4,
                    tiles,
                    spray,
                    &mut rag.rng,
                    &rag.tune,
                    h,
                );
            }
        }
    }
}

impl Print {
    // Limit bounce and ensure a minimum deceleration along the snow.
    // Keep any stronger braking already supplied by the contact solve.
    fn brake(&self, v: DVec3, old: DVec3, loss: f64) -> DVec3 {
        let along = |v: DVec3| v - self.n * v.dot(self.n);
        let limit = (along(old).length() - loss).max(0.);
        along(v).clamp_length_max(limit) + self.n * v.dot(self.n).min(0.25)
    }

    fn mark(
        &self,
        end: DVec3,
        d: f64,
        mirrored: bool,
        tiles: &mut SnowTiles,
        spray: &mut Spray,
        rng: &mut Pcg32,
        t: &CrashTuning,
        h: f64,
    ) -> f64 {
        let travel = end - self.from;
        let side = self.n.cross(self.slip).normalize_or(DVec3::X) * if mirrored { -1. } else { 1. };
        let span = side * self.radius.max(CELL);
        let steps = (ceil(travel.length() / CELL) as usize).max(1);
        let width = marks::reach(self.radius);
        // A sliding body scuffs the surface even on very stiff snow.
        let d = if self.firm && self.body < SKI {
            d.max(t.firm_sink * (self.speed / 4.).min(1.))
        } else {
            d
        };
        let mut moved = 0.;
        for k in 1..=steps {
            let p = self.from + travel * (k as f64 / steps as f64);
            for offset in -width..=width {
                let q = p + side * (CELL * f64::from(offset));
                let depth = if offset == 0 { d } else { 0.8 * d };
                if tiles.cell(q.x, q.z).packed >= depth as f32 && !self.broken {
                    continue;
                }
                tiles.edit(q.x, q.z, |cell| {
                    let fresh = (depth - f64::from(cell.packed)).max(0.);
                    let share = lerp(t.displace_min, t.displace_max, (self.speed / 8.).min(1.));
                    // Fixed-point transfers keep repeated sub-gram edits
                    // representable in the f32 tile ledger.
                    let mass = crate::math::floor(fresh * self.rho * share * 4096.) / 4096.;
                    cell.broken |= self.broken;
                    cell.packed = cell.packed.max(depth as f32);
                    cell.loose = (cell.loose - fresh as f32).max(0.);
                    cell.scraped = cell.scraped.max(share as f32);
                    cell.mass -= mass as f32;
                    moved += mass * CELL * CELL;
                });
            }
        }
        if moved <= 0. {
            return 0.;
        }
        let airborne = if moved > t.spray_min {
            crate::math::floor(moved / (CELL * CELL) * 4096. * (0.08 * self.speed).min(0.8)) / 4096.
                * CELL
                * CELL
        } else {
            0.
        };
        let per_area = (moved - airborne) * 0.5 / (CELL * CELL);
        for p in [end - span, end + span] {
            tiles.edit(p.x, p.z, |cell| {
                cell.loose += (per_area / t.debris_density) as f32;
                cell.mass += per_area as f32;
            });
        }
        if airborne > 0. {
            // Use slip, not swept distance: split corrections aren't motion.
            let carry = (self.slip * t.spray_carry).clamp_length_max(t.spray_max_speed);
            let kick = (t.spray_lift * self.speed).min(t.spray_max_speed);
            spray.throw(Thrown {
                edge: [end - span, end + span],
                previous_edge: [self.from - span, self.from + span],
                span: h,
                parcel: Parcel {
                    position: end + self.n * (d - self.radius + 0.03),
                    velocity: carry + kick * (self.n + side * rng.range(-1., 1.)),
                    mass: airborne,
                    density: self.rho,
                    age: 0.,
                },
            });
        }
        moved
    }
}
