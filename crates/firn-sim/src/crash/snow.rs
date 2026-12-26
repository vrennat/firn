//! Rounded limb contacts and two rails per ski. Read the previous track
//! throughout a substep, and only then write the swept prints.
use super::*;
use crate::math::{ceil, lerp, smoothstep};
use crate::snow::{CELL, Parcel, SnowTiles, Spray, SurfaceKind, Thrown};
use crate::terrain::Terrain;

/// A body that comes down faster than this throws up a burst of snow, m/s.
const BURST: f64 = 2.5;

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
    /// Speed into the snow, m/s.
    closing: f64,
    slip: DVec3,
    rho: f64,
    broken: bool,
    firm: bool,
    mu: f64,
    ice: f64,
    powder: f64,
}

#[derive(Default)]
pub(super) struct Contacts {
    prints: [Print; 32],
    skis: [Print; 20],
    counts: [usize; 2],
    // Strongest loaded contact under the trunk or a thigh. A hand,
    // pole or trailing ski on its own cannot lift the entire skier.
    support: Option<(f64, usize)>,
    // Normal impulse during a strike, and first moment of the drag
    // carried by attached skis. Neither includes loose equipment.
    strike: f64,
    drag: f64,
    moment: DVec3,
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

/// The same rounded ends and base edges carry the skier during a fall and a rise.
pub(super) fn pads(
    i: usize,
    tune: &CrashTuning,
    mirror: bool,
) -> impl Iterator<Item = (usize, DVec3, f64)> {
    let (a, z) = segment(i);
    let (r, count) = if i < SKI {
        (tune.radii[i], if a == z { 1 } else { 2 })
    } else {
        (0.01, 10)
    };
    (0..count).map(move |k| {
        let local = if i < SKI {
            if (k == 0) ^ (a.x != 0. && mirror) {
                a
            } else {
                z
            }
        } else {
            let s = (k / 2) as f64 * 0.44 - 0.88;
            DVec3::new(
                if (k + i).is_multiple_of(2) {
                    0.05
                } else {
                    -0.05
                },
                r + rocker(s),
                s,
            )
        };
        (k, local, r)
    })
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
            for (k, local, r) in pads(i, &self.tune, self.order[4] != 4) {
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
        if !free {
            self.strike += j * smoothstep(0.6, 3.5, closing);
            if ski {
                let drag = (reaction - n * j).length();
                self.drag += drag;
                self.moment += from * drag;
            }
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
            ice: f64::from(p.surface.weight(SurfaceKind::Ice)),
            powder: f64::from(p.surface.weight(SurfaceKind::Powder)),
            local,
            from,
            n,
            depth: d,
            radius: r,
            speed: closing + speed * if ski { 0.12 } else { 0.2 },
            closing,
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
            if (i <= 2 || matches!(i, 10 | 12))
                && print.firm
                && closing > t.impact_speed
                && j > 0.
                && self.support.is_none_or(|(best, _)| j > best)
            {
                self.support = Some((j, k));
            }
            self.prints[k] = print;
        }
        self.counts[index] += 1;
    }

    /// Slows the slide of the whole body, how it rolls and how its limbs fly
    /// about, each in its own way, so that none of them changes the others.
    pub fn damp(&self, rag: &mut Ragdoll, terrain: &dyn Terrain, old: &[Body; N], h: f64) {
        let t = rag.tune.clone();
        let skis = &self.skis[..self.counts[1]];
        let contact = self.prints[..self.counts[0]]
            .first()
            .or_else(|| skis.iter().find(|p| rag.linked(p.body)));
        let w = rag.whole();
        let mut before = DVec3::ZERO;
        for i in rag.order {
            if rag.linked(i) {
                before += old[i].velocity * old[i].mass;
            }
        }
        before /= w.mass;
        let touch = f64::from(u8::from(contact.is_some()));
        rag.grip += (touch - rag.grip) * (h / 0.12).min(1.);
        let mut slide = w.velocity;
        let mut spin = w.spin;
        if let Some(p) = contact {
            let late = (rag.elapsed - t.patience[0]).max(0.) * t.patience[1]
                + if rag.asked {
                    t.rise.dig * before.length()
                } else {
                    0.
                };
            // Nobody stays on a wall. They go on to where one can stand.
            let [wall, slope] = t.walls;
            let hold = if rag.elapsed < t.timeout {
                crate::math::smoothstep(wall, slope, p.n.y)
            } else {
                1.
            };
            let loss = (p.loss(&t.slides, before.length()) + late) * rag.grip * hold;
            slide = p.brake(slide, before, loss * h, rag.elapsed < rag.separating_until);
            if let Some((_, index)) = self.support {
                let hit = &self.prints[index];
                if let Some((velocity, duration)) = hit.rebound(slide, before, t.impact_speed) {
                    slide = velocity;
                    rag.separating_until = rag.elapsed + duration;
                }
            }
            // The snow holds on below the middle of the body: over it goes.
            let high = (w.com.y - terrain.height(w.com.x, w.com.z)) * p.n.y;
            let trip = -p.n * (high.clamp(0., 1.) * t.trip);
            let caught = slide - w.velocity;
            // Apply the existing slide brake where the rails are
            // dragging. One trailing ski can swing the hips around.
            let arm = (self.moment - w.com * self.drag) / (self.drag + w.mass * crate::math::G * h);
            let rolling = smoothstep(3., 6., w.spin.length());
            let trip = trip + arm.reject_from(p.n).clamp_length_max(0.55) * rolling;
            let turn = trip.cross((caught - p.n * caught.dot(p.n)) * w.mass);
            // Its own weight keeps a body that lies flat from rolling.
            let weight = w.mass * crate::math::G * p.n.y * t.lying * h;
            let left = (turn.length() - weight).max(0.);
            spin += w.inertia.inverse() * (turn.normalize_or_zero() * left);
            // Absorb angular speed in proportion to the impulse of
            // each impact. A skip in the air costs no contact energy.
            spin /= 1. + self.strike * rolling * (0.12 + 0.10 * p.powder) / w.mass;
            // Damp the last of the sinking motion once the body is down.
            if p.body < SKI && slide.length_squared() < 1. {
                slide /= 1. + 80. * h;
            }
            rag.last_contact = Some(rag.elapsed);
        } else if rag
            .last_contact
            .is_some_and(|time| rag.elapsed - time < 0.35)
        {
            // Brief skips between impacts shouldn't accelerate the slide. The
            // body still falls, or it would hang in the air.
            let flat = slide
                .with_y(0.)
                .clamp_length_max(before.with_y(0.).length());
            slide = flat.with_y(slide.y);
        }
        let k = usize::from(contact.is_none());
        let mut limbs = 1. / (1. + h * t.limb_damping[k]);
        let still = contact.is_some() && slide.length_squared() < 1.;
        let roll = 1. / (1. + h * (t.roll_damping[k] + if still { 4. } else { 0. }));
        for i in rag.order {
            if rag.linked(i) {
                let b = &rag.bodies[i];
                let own = b.velocity - w.velocity - w.spin.cross(b.pose.p - w.com);
                limbs = limbs.min(t.limb_speed / own.length().max(1e-9));
            }
        }
        let spin = spin.clamp_length_max(t.roll_speed) * roll;
        for i in rag.order {
            let linked = rag.linked(i);
            let b = &mut rag.bodies[i];
            if linked {
                let r = b.pose.p - w.com;
                let own = b.velocity - w.velocity - w.spin.cross(r);
                b.velocity = slide + spin.cross(r) + own * limbs;
                b.spin = spin + (b.spin - w.spin).clamp_length_max(14.) * limbs;
            } else {
                // Brake arms dig in even when the rails carry very little load.
                if let Some(p) = skis.iter().find(|p| p.body == i) {
                    b.velocity = p.brake(
                        b.velocity,
                        old[i].velocity,
                        (6. + 0.045 * b.velocity.length_squared()) * h,
                        false,
                    );
                    b.spin /= 1. + 3. * h;
                }
                b.velocity = b.velocity.clamp_length_max(24.);
                b.velocity /= 1. + h * 0.12 * (b.velocity.length() - 8.).max(0.);
                b.spin = b.spin.clamp_length_max(9.) / (1. + 0.4 * h);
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
        let hardest =
            (self.prints[..self.counts[0]].iter()).max_by(|a, b| a.closing.total_cmp(&b.closing));
        if let Some(print) = hardest.filter(|p| p.closing > BURST)
            && rag.blows[2].new_blow(print.closing)
        {
            let end = rag.bodies[print.body].pose.point(print.local);
            rag.displaced += print.burst(end, tiles, spray, &mut rag.rng);
        }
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
                if let Some(mark) = rag.trace.touch(terrain, part, end, d, print.radius, speed) {
                    rag.trace.marks.push(mark);
                }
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
    /// Snow bursts up all round where the body comes down hard. Returns its mass, kg.
    fn burst(&self, end: DVec3, tiles: &mut SnowTiles, spray: &mut Spray, rng: &mut Pcg32) -> f64 {
        const PARCELS: usize = 24;
        // Whole steps of the ledger, as for the marks.
        let mass = (0.012 * (self.closing - BURST)).min(0.12);
        let share = crate::math::floor(mass / (CELL * CELL) * 4096.) / 4096.;
        let across = self.n.cross(DVec3::Z).normalize_or(DVec3::X);
        let along = across.cross(self.n);
        for i in 0..PARCELS {
            let turn = crate::math::TAU * (i as f64 + rng.unit()) / PARCELS as f64;
            let out = across * crate::math::cos(turn) + along * crate::math::sin(turn);
            let foot = end - self.n * self.radius + out * (self.radius + 0.1);
            tiles.edit(foot.x, foot.z, |cell| cell.mass -= share as f32);
            let up = self.n * (0.3 + 0.7 * rng.unit()) + out * 0.5;
            let span = across * 0.1;
            spray.throw(Thrown {
                edge: [foot - span, foot + span],
                previous_edge: [foot - span, foot + span],
                span: 0.03,
                parcel: Parcel {
                    position: foot + self.n * 0.05,
                    velocity: self.slip * 0.6 + up * self.closing.min(9.),
                    mass: share * CELL * CELL,
                    density: self.rho.min(200.),
                    age: 0.,
                },
            });
        }
        share * CELL * CELL * PARCELS as f64
    }

    /// How much speed this snow takes from a body on it, m/s².
    fn loss(&self, [firm, powder, ice]: &[Slide; 3], speed: f64) -> f64 {
        let steep = crate::math::smoothstep(0.92, 0.72, self.n.y);
        let of = |s: &Slide| (s.least + s.rise * speed - s.steep * steep).max(0.);
        lerp(lerp(of(firm), of(powder), self.powder), of(ice), self.ice)
    }

    // Limit bounce and ensure a minimum deceleration along the snow.
    // Keep any stronger braking already supplied by the contact solve.
    /// Resolve one normal impulse for the connected mass. Use the slower
    /// of the body and the contact point, so neither sliding fast along a
    /// slope nor swinging a single leg can launch the whole skier.
    fn rebound(&self, v: DVec3, old: DVec3, threshold: f64) -> Option<(DVec3, f64)> {
        let into = (-old.dot(self.n)).min(self.closing);
        if into <= threshold {
            return None;
        }
        let firmness = smoothstep(250., 500., self.rho);
        let restitution = lerp(0.11, 0.205, firmness) + 0.04 * self.ice;
        let out = (restitution * (into - threshold)).min(2.65);
        let normal = v.dot(self.n);
        // Ease in above a glancing hit. The extra impulse has a friction
        // cost too, limited to the speed still available across the snow.
        let away = lerp(
            normal,
            out.max(normal),
            smoothstep(threshold, threshold + 1.75, into),
        );
        let tangent = v - self.n * normal;
        let friction = self.mu * (away - normal);
        let slide = tangent.clamp_length_max((tangent.length() - friction).max(0.));
        let duration = (out / (G * self.n.y.max(0.4))).min(0.35);
        Some((slide + self.n * away, duration))
    }

    fn brake(&self, v: DVec3, old: DVec3, loss: f64, separating: bool) -> DVec3 {
        let along = |v: DVec3| v - self.n * v.dot(self.n);
        let limit = (along(old).length() - loss).max(0.);
        // Keep the separating speed from an impact while other pads
        // brush the surface. Still cap any kick from constraint drift.
        let away = v.dot(self.n).min(if separating {
            old.dot(self.n).max(0.25)
        } else {
            0.25
        });
        along(v).clamp_length_max(limit) + self.n * away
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
                    cell.churned |= fresh > 0.;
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

#[test]
fn a_strike_takes_more_spin_than_the_same_time_skimming_the_snow() {
    let case = &trial::cases()[0];
    let hill = case.ground();
    let roll = |strike: f64| {
        let mut rag = Ragdoll::from_skier(&case.start);
        let centre = rag.whole().com;
        for b in &mut rag.bodies {
            b.spin = DVec3::X * 6.;
            b.velocity = DVec3::Z * 10. + b.spin.cross(b.pose.p - centre);
        }
        // Set the input to six rad/s as measured by the linked
        // body's inertia tensor, not an individual limb's spin.
        let scale = 6. / rag.whole().spin.length();
        for b in &mut rag.bodies {
            b.spin *= scale;
            b.velocity = DVec3::Z * 10. + b.spin.cross(b.pose.p - centre);
        }
        let old = rag.bodies;
        let mut contacts = Contacts {
            strike,
            counts: [1, 0],
            ..Default::default()
        };
        contacts.prints[0].n = DVec3::Y;
        contacts.damp(&mut rag, &hill, &old, 0.001);
        rag.whole().spin.length()
    };
    let (skim, struck) = (roll(0.), roll(180.));
    assert!(skim > 5.9 && struck < 5., "{skim} {struck}");
}
