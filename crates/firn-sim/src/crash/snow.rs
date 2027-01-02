//! Rounded limb contacts and two rails per ski. Read the previous track
//! throughout a substep, and only then write the swept prints.
use super::*;
use crate::math::{ceil, lerp, smoothstep};
use crate::snow::{CELL, Parcel, SnowTiles, Spray, SurfaceKind, Thrown};
use crate::terrain::{ObstacleKind, Terrain};

/// A body that comes down faster than this throws up a burst of snow, m/s.
const BURST: f64 = 2.5;
/// Deepest soft-snow bowl from a single heavy impact, m.
const BOWL_DEPTH: f64 = 0.26;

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
    yielding: f64,
}

#[derive(Default)]
pub(super) struct Contacts {
    /// Both skis are off.
    released: bool,
    /// Mass of fresh snow swept by loaded limb faces this step, kg.
    swept: f64,
    prints: [Print; 32],
    skis: [Print; 20],
    counts: [usize; 2],
    // Strongest loaded contact under the trunk or a thigh. A hand,
    // pole or trailing ski on its own cannot lift the entire skier.
    support: Option<(f64, usize)>,
    pub peak: f64,
    pub shock: f64,
    pub point: DVec3,
    pub torque: [DVec3; 2],
    /// Sum of actual contact impulses received by each body this step.
    pub loads: [DVec3; N],
}

pub(super) fn impulse(b: &mut Body, r: DVec3, axis: DVec3, speed: f64, bound: f64) -> f64 {
    let arm = r.cross(axis);
    let inv = b.mass.recip() + arm.length_squared() / b.inertia.x;
    let j = (speed.max(0.) / inv).min(bound);
    b.velocity += axis * (j / b.mass);
    b.spin += arm * (j / b.inertia.x);
    j
}

pub(super) fn segment(i: usize, board: &board::Board) -> (DVec3, DVec3) {
    let y = DVec3::Y;
    match i {
        4 | 7 => (-y * 0.11, y * 0.11),
        5 | 8 => (-y * 0.09, y * 0.09),
        10 | 12 => (-y * 0.145, y * 0.145),
        11 | 13 => (-y * 0.215, y * 0.14),
        0 | 2 => (-DVec3::X * 0.063, DVec3::X * 0.063),
        15 | 16 => board.ends(),
        _ => (DVec3::ZERO, DVec3::ZERO),
    }
}

/// The same rounded ends and base edges carry the skier during a fall and a rise.
pub(super) fn pads(
    i: usize,
    tune: &CrashTuning,
    board: &board::Board,
    mirror: bool,
    time: f64,
) -> impl Iterator<Item = (usize, DVec3, f64)> {
    let (a, z) = segment(i, board);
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
            let mut edge = board.edge(i - SKI, k / 2, !(k + i).is_multiple_of(2), time);
            edge.y += r;
            edge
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
        let mut c = Contacts {
            released: self.attached == [false; 2],
            ..Contacts::default()
        };
        for i in self.order {
            if !self.solid(i) {
                continue;
            }
            let free = !self.linked(i);
            let heel = self.heel(i);
            let b = &mut self.bodies[i];
            for (k, local, r) in pads(i, &self.tune, &self.board, self.order[4] != 4, self.elapsed)
            {
                let local = if k == 0 { heel.unwrap_or(local) } else { local };
                c.sample(
                    terrain,
                    tiles,
                    &mut self.profile,
                    &self.tune,
                    self.board.area,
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

/// Snow this far above a limb may belong to an overhang, m.
const OVERHEAD: f64 = 0.45;

impl Contacts {
    fn sample(
        &mut self,
        terrain: &dyn Terrain,
        tiles: &SnowTiles,
        p: &mut ContactProfile,
        t: &CrashTuning,
        ski_area: f64,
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
        let (mut n, mut height) = (ground.normal(), ground.height);
        if height - end.y > OVERHEAD {
            // Under a cornice the snow on top of it is not what the body lies in.
            let (at, normal) = terrain.touch(end);
            if at.x == end.x && at.z == end.z {
                (n, height) = (normal, at.y);
            }
        }
        let d = (height - end.y) * n.y + r;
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
        let arm = from - b.com() - n * r;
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
        // The arms beside the boot reach the snow only from a ski that lies on it.
        let reach = 1. - smoothstep(0.1, 0.3, b.pose.forward().dot(n).abs());
        let area = if ski { ski_area / 10. } else { 2.4 * r * r };
        let pressure = static_p + loose_p + dynamic;
        let j = impulse(b, arm, n, closing, pressure * area * h);
        let mut reaction = n * j;
        let point_v = b.velocity + b.spin.cross(arm);
        let slip = point_v - n * point_v.dot(n);
        let speed = slip.length();
        let firm = p.loading(0.).slope > t.firm_stiffness || (crust && !broken);
        let mut mu = 0.;
        if speed > 1e-10 {
            let dir = slip / speed;
            let ice = f64::from(p.surface.weight(SurfaceKind::Ice));
            mu = if ski {
                let left = b.pose.left();
                let edge = left.dot(n).abs() * left.dot(dir).abs();
                p.mu + t.edge_grip * edge + if free { t.brake * reach } else { 0. }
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
            if self.released && !ski && !firm && plough > 0. {
                // Friction acts at the bed. At speed the oncoming snow
                // pushes into the rounded face of a limb. Giving that force
                // a full radius of leverage can pitch a sliding skier over.
                reaction -= dir * impulse(b, arm, -dir, speed, mu * j);
                let centre = from - b.com();
                let flow = b.velocity + b.spin.cross(centre);
                let tangent = flow.reject_from(n);
                // A shallow cut meets the lower half of the face. Once
                // submerged the push is parallel to the slope.
                let lift = 0.5 * (1. - (fresh / (2. * r)).clamp(0., 1.));
                let face = (n * lift - tangent.normalize_or_zero()).normalize_or_zero();
                let share = smoothstep(3., 11., tangent.length());
                let push = impulse(b, centre, face, -flow.dot(face), plough * h * share);
                if push > 0. {
                    let area = width * fresh.min(2. * r);
                    self.swept += load.rho * area * tangent.length() * h * share;
                }
                reaction += face * push;
                if share < 1. {
                    // Friction may already have brought this contact to rest.
                    let left = (b.velocity + b.spin.cross(arm)).dot(dir);
                    reaction -= dir * impulse(b, arm, -dir, left, plough * h * (1. - share));
                }
            } else {
                reaction -= dir * impulse(b, arm, -dir, speed, mu * j + plough * h);
            }
            // An attached board sliding backwards can plant its tail
            // just as the shovel can dig in going forwards. Near the
            // upright, the leading end cuts even on an already packed
            // bed. Charge each of its two corners half the end width.
            if ski && !free && !(2..8).contains(&point) && d > 0. {
                let end = b.pose.forward() * local.z.signum();
                let into = end.reject_from(n).normalize_or_zero();
                let along = b.velocity_at(from - n * r).dot(into);
                let angle = smoothstep(0.18, 0.62, -end.dot(n));
                let width = local.x.abs();
                // On hard ice the normal load can hold a sharp corner
                // in place with almost no penetration. Softer snow
                // resists the width swept through the compressed track.
                let cut = t.plough * load.rho * width * (2. * r) * speed * speed;
                let support = (j / h) * 2. + cut * smoothstep(0., t.firm_sink, d);
                let bite = cut.min(support) * angle * smoothstep(3., 11., along);
                reaction -= into * impulse(b, arm, -into, along, bite * h);
            }
        }
        if free {
            // A pair of brake arms resists rolling about the ski axis too.
            let spin = b.spin.length();
            if spin > 0. {
                b.spin *= (1. - t.brake_arm * reach * j / (b.inertia.x * spin)).max(0.);
            }
        }
        self.loads[i] += reaction;
        if ski {
            self.torque[i - SKI] += (arm - b.pose.q * (ANKLE - b.centre)).cross(reaction) / h;
        } else if j > 0. {
            self.shock = self.shock.max(reflex::shock(i, closing));
            if closing > self.peak {
                self.peak = closing;
                self.point = from - n * r;
            }
        }
        let print = Print {
            body: i,
            point,
            mu,
            ice: f64::from(p.surface.weight(SurfaceKind::Ice)),
            powder: f64::from(p.surface.weight(SurfaceKind::Powder)),
            yielding: f64::from(
                p.surface.weight(SurfaceKind::Powder)
                    + 0.8 * p.surface.weight(SurfaceKind::WindPack),
            )
            .min(p.depth / BOWL_DEPTH),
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
            firm,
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
        let tumble = contact.map_or(0., |p| {
            let [slow, fast] = t.tumble.speeds;
            p.yielding * smoothstep(slow, fast, before.length())
        });
        let [wall, slope] = t.walls;
        let under = contact.map_or_else(|| terrain.surface(w.com.x, w.com.z).normal(), |p| p.n);
        if under.y < wall {
            rag.walled += h;
        }
        if let Some(p) = contact {
            let waiting = (rag.elapsed - rag.walled - t.patience[0]).max(0.) * t.patience[1];
            let late = waiting
                + if rag.asked {
                    t.rise.dig * before.length()
                } else {
                    0.
                };
            // Nobody stays on a wall, however long it is. They go on to where
            // one can stand.
            let purchase = smoothstep(wall, slope, p.n.y);
            let drag = p.loss(&t.slides, before.length());
            let loss = (drag + late) * rag.grip * purchase;
            let carry = if rag.elapsed < rag.separating_until {
                1.
            } else {
                p.leaving(before)
            };
            // Gravity still pulls a slide down the slope. It speeds up where the
            // snow drags less than that. The way off the snow stays free.
            let pulled = before - DVec3::Y.reject_from_normalized(p.n) * (G * h);
            slide = p.brake(slide, pulled, loss * h, carry);
            // Deliberate braking to stand is spread across the body. After
            // both releases there is no ski for that extra drag to trip
            // over. On two skis ease it out as the slide settles. Keep
            // the snow forces, any remaining edge and real impacts.
            let braced = match rag.attached {
                [false, false] => 1.,
                [true, true] => smoothstep(0.06, 0.30, rag.rested),
                _ => 0.,
            };
            let deliberate = if rag.asked && braced > 0. {
                let passive = (drag + waiting) * rag.grip * purchase;
                let extra = slide - p.brake(w.velocity, pulled, passive * h, carry);
                extra * braced
            } else {
                DVec3::ZERO
            };
            if let Some((_, index)) = self.support {
                let hit = &self.prints[index];
                if let Some((velocity, duration)) = hit.rebound(slide, before, t.impact_speed) {
                    slide = velocity;
                    rag.separating_until = rag.elapsed + duration;
                }
            }
            // Only a slope that can hold the skier can trip them. A wall is no
            // foothold. Real impacts already turned the limbs.
            let high = (w.com.y - terrain.height(w.com.x, w.com.z)) * p.n.y;
            let trip = -p.n * (high.clamp(0., 1.) * lerp(t.trip, t.tumble.trip, tumble));
            let caught = (slide - w.velocity - deliberate) * purchase;
            let turn = trip.cross((caught - p.n * caught.dot(p.n)) * w.mass);
            // Its own weight keeps a body that lies flat from rolling.
            let lying = lerp(t.lying, t.tumble.lying, tumble);
            let weight = w.mass * G * p.n.y * lying * h;
            let left = (turn.length() - weight).max(0.);
            spin += w.inertia.inverse() * (turn.normalize_or_zero() * left);
            // Approximate the drag on a rotating body as the limbs sweep
            // fresh snow. With quadratic drag, a small change in speed
            // gives twice the fractional change in resistance. A tumbling
            // body is thrown out of that snow as fast as it digs in.
            if self.swept > 0. {
                spin /= 1. + 2. * (1. - tumble) * self.swept / w.mass;
            }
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
        let [fast, more] = t.tumble.fast_roll;
        let tumbling = t.tumble.roll_damping + more * (spin.length() - fast).max(0.);
        let settling = if still {
            // The snow that stops the slide stops the turning with it. A body
            // still propped up has to tip over first, and one with its legs in
            // the air has to bring them down. Against a trunk it goes on
            // turning out of the way, which makes room to get up.
            let high = (w.com.y - terrain.height(w.com.x, w.com.z)) * contact.map_or(1., |p| p.n.y);
            let mut trunk = false;
            terrain.obstacles(w.com.x, w.com.z, 1.2, &mut |o| {
                trunk |= o.kind == ObstacleKind::Tree;
            });
            let lying = smoothstep(0.55, 0.35, high) * (1. - rag.mind.raised);
            lerp(4., 24., if trunk { 0. } else { lying })
        } else {
            0.
        };
        let damping = lerp(t.roll_damping[k], tumbling, tumble) + settling;
        let roll = 1. / (1. + h * damping);
        for i in rag.order {
            if rag.linked(i) {
                let b = &rag.bodies[i];
                let own = b.velocity - w.velocity - w.spin.cross(b.com() - w.com);
                limbs = limbs.min(t.limb_speed / own.length().max(1e-9));
            }
        }
        let limit = rag.trunk_roll.max(t.roll_speed);
        let spin = spin.clamp_length_max(limit) * roll;
        rag.trunk_roll = limit - t.trunk_roll[1] * h;
        for i in rag.order {
            let linked = rag.linked(i);
            let b = &mut rag.bodies[i];
            if linked {
                let r = b.com() - w.com;
                let own = b.velocity - w.velocity - w.spin.cross(r);
                b.velocity = slide + spin.cross(r) + own * limbs;
                b.spin = spin + (b.spin - w.spin).clamp_length_max(LIMB_SPIN) * limbs;
            } else {
                // Brake arms dig in even when the rails carry very little load.
                if let Some(p) = skis.iter().find(|p| p.body == i) {
                    b.velocity = p.brake(
                        b.velocity,
                        b.velocity,
                        (6. + 0.045 * b.velocity.length_squared()) * h,
                        0.,
                    );
                    b.spin /= 1. + 3. * h;
                    b.velocity /= 1. + h * 0.12 * (b.velocity.length() - 8.).max(0.);
                } else {
                    // A released ski keeps its speed off the snow. In addition
                    // to ordinary air drag, a tumbling base catches the air
                    // broadside. Apply the pressure only along its normal.
                    let n = b.pose.up();
                    let across = b.velocity.dot(n);
                    let drag = 0.6 * rag.board.area * across.abs() * h / b.mass;
                    b.velocity -= n * (across * drag / (1. + drag));
                }
                b.spin = b.spin.clamp_length_max(9.) / (1. + 0.4 * h);
            }
        }
    }

    pub fn commit(
        &mut self,
        rag: &mut Ragdoll,
        terrain: &dyn Terrain,
        tiles: &mut SnowTiles,
        spray: &mut Spray,
        h: f64,
    ) {
        rag.trace.lift(h);
        // The bed of a lake holds a body up, but takes no prints and throws no snow.
        let wet = rag.wet.is_some();
        let hardest =
            (self.prints[..self.counts[0]].iter()).max_by(|a, b| a.closing.total_cmp(&b.closing));
        if let Some(print) = hardest.filter(|p| p.closing > BURST && !wet)
            && rag.blows[2].new_blow(print.closing)
        {
            let end = rag.bodies[print.body].pose.point(print.local);
            rag.displaced += print.burst(end, tiles, spray, &mut rag.rng, h);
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
                let arm = end - b.com() - print.n * print.radius;
                let closing = -(b.velocity + b.spin.cross(arm)).dot(print.n);
                let j = impulse(b, arm, print.n, closing, f64::INFINITY);
                let v = b.velocity + b.spin.cross(arm);
                let slip = v - print.n * v.dot(print.n);
                let drag = impulse(
                    b,
                    arm,
                    -slip.normalize_or_zero(),
                    slip.length(),
                    j * print.mu,
                );
                self.loads[print.body] += print.n * j - slip.normalize_or_zero() * drag;
                // A loaded shovel may start under the hard surface.
                // Measure from the same pad before the solve so that ten
                // pads cannot each lift the ski by a full correction.
                let mut lift = depth - max_d;
                if print.body >= SKI && lift > rag.tune.limb_speed * h {
                    let p = print.from;
                    let before =
                        (terrain.height(p.x, p.z) - p.y) * print.n.y + print.radius - max_d;
                    // A deeply buried edge clears faster as it unloads.
                    // Decay over 24 ms, finishing at the limb speed.
                    let speed = (before / 0.024).max(rag.tune.limb_speed);
                    lift -= (before - speed * h).max(0.);
                }
                b.pose.p.y += lift.max(0.) / print.n.y;
            }
            let d = depth.max(print.depth.min(max_d)).min(max_d);
            if d > 0. && !wet {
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
    // A hard body strike collapses the snow around the contact as
    // well as under it. Project the footprint onto the slope. Packing
    // changes volume only, the spray below accounts for ejected mass.
    fn crater(&self, centre: DVec3, power: f64, tiles: &mut SnowTiles) {
        let radius = self.radius + 0.62 * power;
        let extent = ceil(radius / CELL) as i32;
        for i in -extent..=extent {
            for j in -extent..=extent {
                let x = f64::from(i) * CELL;
                let z = f64::from(j) * CELL;
                let y = -(self.n.x * x + self.n.z * z) / self.n.y.max(0.1);
                let falloff = 1. - (x * x + y * y + z * z) / (radius * radius);
                if falloff <= 0. {
                    continue;
                }
                let depth = (BOWL_DEPTH * power * falloff * falloff) as f32;
                tiles.edit(centre.x + x, centre.z + z, |cell| {
                    let fresh = (depth - cell.packed).max(0.);
                    cell.churned |= fresh > 0.;
                    cell.packed = cell.packed.max(depth);
                    cell.loose = (cell.loose - fresh).max(0.);
                });
            }
        }
    }

    /// Snow bursts up all round where the body comes down hard. Returns its mass, kg.
    fn burst(
        &self,
        end: DVec3,
        tiles: &mut SnowTiles,
        spray: &mut Spray,
        rng: &mut Pcg32,
        h: f64,
    ) -> f64 {
        const PARCELS: usize = 24;
        // Speed into the surface matters, not speed down the hill.
        let power = if self.firm {
            0.
        } else {
            self.yielding * smoothstep(13., 27., self.closing)
        };
        // Loose snow flies up in a cloud long before a hit is hard enough to
        // leave a bowl. A short span marks it as a body's.
        let span = if self.firm || self.yielding == 0. {
            0.03
        } else {
            h
        };
        let centre = end - self.n * self.radius;
        if power > 0. {
            self.crater(centre, power, tiles);
        }
        // Whole steps of the ledger, as for the marks.
        let mass = (0.012 * (self.closing - BURST)).min(0.12 + 0.15 * power);
        let share = crate::math::floor(mass / (CELL * CELL) * 4096.) / 4096.;
        let across = self.n.cross(DVec3::Z).normalize_or(DVec3::X);
        let along = across.cross(self.n);
        for i in 0..PARCELS {
            let turn = crate::math::TAU * (i as f64 + rng.unit()) / PARCELS as f64;
            let out = across * crate::math::cos(turn) + along * crate::math::sin(turn);
            let foot = centre + out * (self.radius + 0.1 + 0.27 * power);
            tiles.edit(foot.x, foot.z, |cell| cell.mass -= share as f32);
            let up = self.n * (0.3 + 0.7 * rng.unit()) + out * 0.5;
            let side = across * 0.1;
            spray.throw(Thrown {
                edge: [foot - side, foot + side],
                previous_edge: [foot - side, foot + side],
                span,
                parcel: Parcel {
                    position: foot + self.n * 0.05,
                    velocity: self.slip * (0.6 - 0.28 * power)
                        + up * self.closing.min(9. + 6. * power),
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
        let of = |s: &Slide| s.least + s.rise * speed;
        lerp(lerp(of(firm), of(powder), self.powder), of(ice), self.ice)
    }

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
        // The pads carry a heavy landing over several steps. While the
        // trunk is still arriving, a single pad cannot reverse every limb
        // at once. Let the extra impulse grow with the load already taken.
        let loaded = (normal - old.dot(self.n)).max(0.);
        let away = away.min(normal + loaded.max(2. * threshold));
        let tangent = v - self.n * normal;
        let friction = self.mu * (away - normal);
        let slide = tangent.clamp_length_max((tangent.length() - friction).max(0.));
        let duration = (out.min(away.max(0.)) / (G * self.n.y.max(0.4))).min(0.35);
        Some((slide + self.n * away, duration))
    }

    /// How much a body moving at `v` keeps of its speed away from the snow, 0 to 1.
    /// Where the slope drops away under a fast one, no snow can hold it down,
    /// however soft and even with a ski still trailing in it.
    fn leaving(&self, v: DVec3) -> f64 {
        smoothstep(0.5, 1.5, v.dot(self.n))
    }

    fn brake(&self, v: DVec3, old: DVec3, loss: f64, carry: f64) -> DVec3 {
        let along = |v: DVec3| v - self.n * v.dot(self.n);
        let limit = (along(old).length() - loss).max(0.);
        // A trailing limb can still brush the back of a bump as the
        // slope falls away. Firm snow can't pull the skier down. Keep
        // the existing outward velocity but cap any kick from drift.
        let carry = if self.firm && self.body < SKI {
            1.
        } else {
            carry
        };
        let cap = lerp(0.25, old.dot(self.n).max(0.25), carry);
        let away = v.dot(self.n).min(cap);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{snow::SnowPreset, test_hill::Plane};

    #[test]
    fn a_hand_stopped_by_friction_does_not_plough_backwards() {
        let ground = Plane::preset(0., SnowPreset::ColdPowder);
        let mut rag = Ragdoll::from_skier(&trial::cases()[0].start);
        let mut hand = rag.bodies[6];
        let radius = rag.tune.radii[6];
        hand.centre = DVec3::ZERO;
        hand.pose.p = DVec3::NEG_Y * 0.04;
        hand.velocity = DVec3::new(0., -12., 0.2);
        hand.spin = DVec3::ZERO;
        let mut contacts = Contacts {
            released: true,
            ..Contacts::default()
        };
        contacts.sample(
            &ground,
            &SnowTiles::default(),
            &mut rag.profile,
            &rag.tune,
            rag.board.area,
            0.001,
            6,
            &mut hand,
            (0, DVec3::ZERO),
            radius,
            false,
        );
        let slip = hand.velocity_at(hand.com() - DVec3::Y * radius).z;
        assert!(slip.abs() < 1e-10, "hand slipped at {slip} m/s");
    }

    fn brush(slope: f64, elapsed: f64, rested: f64, get_up: bool) -> (f64, f64) {
        let hill = Plane::preset(slope, SnowPreset::WindPacked);
        let n = hill.surface(0., 0.).normal();
        let mut rag = Ragdoll::from_skier(&trial::cases()[0].start);
        let delta = n * 0.46 - rag.whole().com;
        let slide = DVec3::Z.reject_from(n).normalize() * 18.;
        for b in &mut rag.bodies {
            b.pose.p += delta;
            b.velocity = slide;
            b.spin = DVec3::ZERO;
        }
        rag.grip = 1.;
        rag.elapsed = elapsed;
        rag.rested = rested;
        if get_up {
            rag.ask();
        }
        let old = rag.bodies;
        for b in &mut rag.bodies {
            b.velocity.y -= G * 0.001;
        }
        // A brush without an impact. It can only slow the slide that
        // gravity speeds up, even on a wall.
        let mut contact = Contacts::default();
        contact.counts[0] = 1;
        contact.prints[0] = Print {
            body: 6,
            n,
            ..Default::default()
        };
        contact.damp(&mut rag, &hill, &old, 0.001);
        let pull = -DVec3::Y.dot(slide) * G * 0.001;
        assert!(rag.whole().velocity.dot(slide) <= slide.length_squared() + pull + 1e-9);
        (rag.whole().velocity.dot(slide.normalize()), rag.roll_rate())
    }

    #[test]
    fn digging_in_on_both_skis_slows_the_slide_without_an_extra_trip() {
        let (speed, roll) = brush(22., 1., 0.4, false);
        let (braked, pressing) = brush(22., 1., 0.4, true);
        assert!(braked < speed - 0.01);
        assert!(roll > 0.001);
        assert!((pressing - roll).abs() < 1e-9, "{pressing} vs {roll}");
        // A press on first impact still leaves the full trip.
        assert!(brush(22., 1., 0., true).1 > pressing * 2.);
    }

    #[test]
    fn a_speed_limit_on_a_steep_slide_is_not_a_tripping_force() {
        let roll = |slope, elapsed| brush(slope, elapsed, 0., false).1;
        assert!(roll(22., 0.7) > 0.001);
        for elapsed in [0.7, 17.] {
            let spin = roll(63., elapsed);
            assert!(
                spin < 1e-8,
                "speed cap started a roll at {elapsed} s, {spin} rad/s"
            );
        }
    }

    #[test]
    fn brushing_the_back_of_a_mogul_cannot_pull_the_skier_down() {
        let pad = Print {
            body: 6,
            n: DVec3::new(0., 0.8, 0.6),
            firm: true,
            ..Default::default()
        };
        // The hill rolls away under a sliding skier. A trailing hand
        // brushes it while the centre of mass is already leaving.
        let before = DVec3::new(0., -12., 22.);
        let free = before - DVec3::Y * (G * 0.001);
        let slide = pad.brake(free, before, 0.01, 0.);
        assert!(
            (slide.dot(pad.n) - free.dot(pad.n)).abs() < 1e-9,
            "{slide:?}"
        );
        assert!(slide.length() < before.length());
        let kick = pad.brake(free + pad.n * 4., before, 0.01, 0.);
        assert!(kick.dot(pad.n) <= before.dot(pad.n) + 1e-9);
        let ski = Print { body: SKI, ..pad };
        assert!((ski.brake(free, before, 0.01, 0.).dot(pad.n) - 0.25).abs() < 1e-9);
    }

    #[test]
    fn a_single_pad_does_not_launch_the_trunk_before_it_arrives() {
        let threshold = CrashTuning::default().impact_speed;
        let hit = Print {
            n: DVec3::Y,
            closing: 18.,
            mu: 0.36,
            rho: 430.,
            ..Default::default()
        };
        let incoming = DVec3::new(9., -16., 0.);
        let first = DVec3::new(8., -15., 0.);
        let (still_falling, duration) = hit.rebound(first, incoming, threshold).unwrap();
        assert!(
            still_falling.y < -8. && duration == 0.,
            "{still_falling:?} {duration}"
        );
        assert!(still_falling.x > 0. && still_falling.x < first.x);

        // Once the snow takes the weight, it can kick the skier clear.
        let (away, duration) = hit.rebound(DVec3::ZERO, incoming, threshold).unwrap();
        assert!(away.y > 0. && duration > 0.);
    }

    #[test]
    fn an_attached_ski_catches_only_when_its_lower_end_leads() {
        let plane = Plane::preset(0., SnowPreset::Ice);
        let tune = CrashTuning::default();
        let mut tiles = SnowTiles::default();
        // Gliding contact on an already compressed bed. There's no
        // fresh powder to plough and no vertical impact impulse.
        for z in [-0.03, 0.03] {
            tiles.edit(0., z, |c| c.packed = 0.01);
        }
        for (point, sign) in [(0, -1.), (8, 1.)] {
            let force = |velocity: f64, free| {
                let mut contacts = Contacts::default();
                let q = DQuat::from_rotation_x(sign * 0.75);
                let local = DVec3::new(0.05, 0.055, 0.8 * sign);
                let mut ski = Body {
                    pose: Pose::new(DVec3::Y * 0.002 - q * local, q),
                    velocity: DVec3::Z * velocity,
                    spin: DVec3::ZERO,
                    mass: 3.,
                    inertia: DVec3::splat(0.55),
                    centre: DVec3::ZERO,
                };
                let before = ski.kinetic();
                contacts.sample(
                    &plane,
                    &tiles,
                    &mut Default::default(),
                    &tune,
                    0.18,
                    0.001,
                    SKI,
                    &mut ski,
                    (point, local),
                    0.01,
                    free,
                );
                assert!(ski.kinetic() <= before);
                -contacts.loads[SKI].z * velocity.signum() / 0.001
            };
            let leading = force(sign * 26., false);
            let trailing = force(-sign * 26., false);
            assert!(leading > trailing + 100., "{point} {leading} {trailing}");
            assert!(force(sign * 2., false) < 1.);
            assert!(force(sign * 26., true) < 1.);
        }
    }
}
