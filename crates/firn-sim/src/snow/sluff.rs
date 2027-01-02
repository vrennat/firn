//! A cut through new snow on a steep face can peel off a few metres of
//! the surface. Three fingers share the release. They can't start another.
use super::{CELL, Marks, SkiMark, SnowTiles, SurfaceDesc, SurfaceKind};
use crate::{
    math::{G, PI, clamp, cos, fabs, floor, fmax, fmin, sin, smoothstep, sqrt},
    sim::TICK,
    skier::Skier,
    snapshot::{SimEvent, SkierMode, Snapshot},
    terrain::Terrain,
};
use glam::DVec3;
use serde::{Deserialize, Serialize};

/// Mark numbers above the limbs. Positive depths are a runnel, negative
/// ones are the lobes of the fan. The same footprints travel on the replay.
pub const SLUFF: u8 = 64;
pub const FINGERS: usize = 3;
const STEP: u64 = 10;
const DT: f64 = STEP as f64 * TICK;
const DEBRIS: f64 = 160.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Finger {
    pub position: DVec3,
    pub velocity: DVec3,
    pub mass: f64,
    // Remaining strength of the release, initially set by the skier's cut.
    strength: f64,
    since_cut: f64,
    age: f64,
    spilled: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sluff {
    pub fingers: [Finger; FINGERS],
    next: u64,
}

/// Neighbouring patches of new snow break free together. Sample on a
/// skewed grid about 30 cm across, anchored in the bed so a second
/// finger never rolls a fresh depth for a cell already swept.
fn fracture(x: f64, z: f64) -> f32 {
    let point = |i: u32, j: u32| {
        let mut k = i.wrapping_mul(0x9e3779b9) ^ j.wrapping_mul(0x85ebca6b) ^ 0x71c5;
        k = (k ^ (k >> 16)).wrapping_mul(0x7feb352d);
        (k >> 16) as f32 * (1. / 65536.)
    };
    let u = 2.93 * x + 1.29 * z;
    let v = 2.93 * z - 1.29 * x;
    let (a, b) = (floor(u), floor(v));
    let (i, j) = (a as i32 as u32, b as i32 as u32);
    let (s, t) = ((u - a) as f32, (v - b) as f32);
    let row = |j| point(i, j) * (1. - s) + point(i.wrapping_add(1), j) * s;
    let patch = row(j) * (1. - t) + row(j.wrapping_add(1)) * t;
    (patch * 1.83 - 0.13).clamp(0.12, 1.)
}

fn loose(s: SurfaceDesc) -> f64 {
    smoothstep(0.62, 0.90, s.weight(SurfaceKind::Powder).into())
        * smoothstep(0.06, 0.10, s.depth.into())
        * (1. - smoothstep(155., 190., s.density.into()))
        * (1. - smoothstep(0.008, f64::from(0.02_f32), s.wetness.into()))
}

/// Ease off on rock faces as well as on ground too flat to slide.
fn pitch(up: f64) -> f64 {
    let grade = |degrees: f64| cos(degrees.to_radians());
    smoothstep(grade(51.) + f64::EPSILON, grade(49.5), up)
        * (1. - smoothstep(grade(38.), grade(35.) - f64::EPSILON, up))
}

fn trigger(s: &Snapshot) -> Option<(DVec3, f64)> {
    if s.mode == SkierMode::Crashed {
        // Wait for contact with the bed, even if the bindings have opened.
        return s.events.iter().find_map(|event| match *event {
            SimEvent::BodyImpact { position, speed } if speed > 4. => {
                Some((position, smoothstep(4., 6.5, speed)))
            }
            _ => None,
        });
    }
    for event in &s.events {
        if let SimEvent::Landing { speed } = *event
            && speed > 1.6
        {
            return Some((s.skis[0].pose.p, clamp(speed / 3., 0., 1.)));
        }
    }
    if s.tick.is_multiple_of(32) && s.mode == SkierMode::Skiing && s.velocity.length_squared() > 9.
    {
        // On a straight pop the feet can slide apart without sweeping
        // across the face. The landing can still set the snow going.
        if fabs(s.control.stick) < 0.1 && s.skis[0].slip_speed * s.skis[1].slip_speed < -0.7 {
            return None;
        }
        for ski in &s.skis {
            if ski.load > 300.
                && (fabs(ski.slip_speed) > 1.7
                    || (fabs(ski.edge_angle) > 0.49 && fabs(ski.side_force) > 220.))
            {
                let shear = fmax(fabs(ski.slip_speed) / 5., fabs(ski.side_force) / 800.);
                let bite = shear * fmin(ski.load / 550., 1.) + 0.4 * fabs(s.control.stick);
                return Some((ski.pose.p, clamp(bite, 0.15, 1.)));
            }
        }
    }
    None
}

impl Sluff {
    pub fn mass(&self) -> f64 {
        self.fingers.iter().map(|f| f.mass).sum()
    }

    /// Overlapping noses run together. Keep their loads separate so
    /// each part can still leave its share when the slope eases.
    fn join(&mut self) {
        // At light loads the grains fall into the same track. Once the
        // heads fill up, pressure in the overlap spreads the flow again.
        // Pairwise exchange leaves the total linear momentum unchanged.
        for i in 1..FINGERS {
            let (earlier, later) = self.fingers.split_at_mut(i);
            let b = &mut later[0];
            for a in earlier {
                if a.mass <= 0. || b.mass <= 0. || a.spilled + b.spilled > 0 {
                    continue;
                }
                let delta = b.position - a.position;
                let distance = delta.length();
                let width = fmin(1.04, 0.107 * (sqrt(a.mass) + sqrt(b.mass)));
                let overlap = 1. - smoothstep(width, width + 0.34, distance);
                if overlap <= 0. {
                    continue;
                }
                let axis = delta.normalize_or(DVec3::Y.cross(a.velocity).normalize_or(DVec3::X));
                let target = axis * (distance - width) * 4.;
                let pull = (b.velocity - a.velocity + target) * (0.12 * overlap);
                let share = a.mass / (a.mass + b.mass);
                a.velocity += pull * (1. - share);
                b.velocity -= pull * share;
            }
        }
    }

    /// A moving front parts at a fallen skier. Let the nearest limb
    /// absorb some momentum, without towing a limb moving away from it.
    pub(crate) fn brush(&mut self, bodies: &mut [crate::ski::Body], dt: f64, braced: bool) {
        for f in &mut self.fingers {
            if f.mass <= 0. || f.age < 0.15 || f.spilled > 0 {
                continue;
            }
            let mut nearest = None;
            let mut range = 0.70 * 0.70;
            for b in bodies.iter_mut() {
                let offset = b.com() - f.position;
                if offset.length_squared() < range {
                    range = offset.length_squared();
                    nearest = Some((b, offset));
                }
            }
            let Some((body, offset)) = nearest else {
                continue;
            };
            // Resolve across the surface. The snow can flow around the
            // skier but cannot lift them off the bed.
            let along = f.velocity.normalize_or_zero();
            let side = DVec3::Y.cross(along).normalize_or_zero();
            let axis = (along * along.dot(offset) + side * side.dot(offset)).normalize_or_zero();
            let closing = fmin(
                along.dot(axis) * f.velocity.length(),
                (f.velocity - body.velocity).dot(axis),
            );
            if closing <= 0. {
                continue;
            }
            let share = 1. - range / (0.70 * 0.70);
            let speed = closing * fmin(1., 12. * dt * share);
            if braced {
                f.velocity -= axis * speed;
                continue;
            }
            let change = axis * fmin(4. * dt, speed * f.mass / (f.mass + body.mass));
            body.velocity += change;
            f.velocity -= change * (body.mass / f.mass);
        }
    }

    /// A limited pull towards the speed of the snow, on loaded feet only.
    /// A fast skier feels drag, a stationary one a nudge down the fall line.
    pub(crate) fn drag(&self, skier: &mut Skier) {
        if self.next == 0 {
            return;
        }
        for (foot, ski) in skier.feet.iter_mut().zip(&skier.skis) {
            if ski.report.load < 20. {
                continue;
            }
            let mut change = DVec3::ZERO;
            for f in &self.fingers {
                let d2 = f.position.distance_squared(foot.pose.p);
                if f.mass > 0. && d2 < 1.44 {
                    let share = fmin(1., f.mass / 8.) * (1. - d2 / 1.44);
                    change += (f.velocity - foot.velocity) * share;
                }
            }
            // Limit acceleration even when two heavy noses meet under
            // one boot. At both feet together this is at most 72.5 N.
            foot.velocity += change.clamp_length_max(2.5) * TICK;
        }
    }
}

impl SnowTiles {
    pub(crate) fn advance_sluff(&mut self, hill: &dyn Terrain, s: &Snapshot, marks: &mut Marks) {
        if self.sluff.next == 0 {
            if s.events.is_empty() && !s.tick.is_multiple_of(32) {
                return;
            }
            let Some((at, strength)) = trigger(s) else {
                return;
            };
            let bed = hill.surface(at.x, at.z);
            let n = bed.normal();
            // A collision with another skier also reports BodyImpact,
            // but the contact may still be well above the snow.
            if s.mode == SkierMode::Crashed && (at.y - bed.height) * n.y > 0.12 {
                return;
            }
            let slope = pitch(n.y);
            if slope <= 0. {
                return;
            }
            let cover = slope * loose(hill.appearance(at.x, at.z));
            if cover <= 0. {
                return;
            }
            let along = (-DVec3::Y).reject_from(n).normalize();
            let side = DVec3::Y.cross(along).normalize();
            for i in 0..FINGERS {
                let spread = i as f64 - 1.;
                let p = at + spread * side * 0.58;
                let snow = hill.appearance(p.x, p.z);
                let strength = strength * fmin(cover, loose(snow));
                if strength <= 0. {
                    continue;
                }
                // An impact throws snow out to both sides. The middle
                // starts behind the shoulders, in the lee of the body.
                let fallen = s.mode == SkierMode::Crashed;
                let kick = 1.8 + 1.5 * strength + clamp(s.velocity.dot(along) * 0.46, 0., 3.9);
                let out = if fallen {
                    1.55 * spread
                } else {
                    [-1.05, 0.38, 0.14][i]
                };
                let mut f = Finger {
                    strength,
                    position: p.with_y(hill.height(p.x, p.z)),
                    velocity: along
                        * (kick + 0.55 * spread - if fallen && i == 1 { 1.6 } else { 0. })
                        + side * (out + clamp(s.velocity.dot(side) * 0.25, -2., 2.)),
                    ..Default::default()
                };
                f.cut(
                    self,
                    marks,
                    i,
                    snow,
                    0.39 + 0.18 * strength,
                    0.07 * sqrt(strength),
                );
                self.sluff.fingers[i] = f;
            }
        } else {
            if s.tick < self.sluff.next {
                return;
            }
            self.sluff.join();
            for i in 0..FINGERS {
                let mut f = self.sluff.fingers[i];
                if f.mass > 0. {
                    f.advance(self, hill, marks, i);
                }
                self.sluff.fingers[i] = f;
            }
        }
        self.sluff.next = if self.sluff.mass() > 0. {
            s.tick + STEP
        } else {
            0
        };
    }

    /// Reconstruct the moving head as well as the runnel when scrubbing.
    pub fn replay_sluff(&mut self, m: &SkiMark) {
        let Some(index) = m.ski.checked_sub(SLUFF) else {
            return;
        };
        let i = usize::from(index);
        if i >= FINGERS {
            return;
        }
        let mut f = self.sluff.fingers[i];
        f.position = m.position;
        f.velocity = m.along * f64::from(m.slip);
        if m.depth[0] > 0. {
            f.spilled = 0;
            f.mass += self.scour(m);
        } else {
            let mass = -f64::from(m.depth[0])
                * DEBRIS
                * PI
                * f64::from(m.half_width)
                * f64::from(m.half_width);
            self.fan(m, mass);
            f.spilled = (f.spilled + 1).min(6);
            f.mass = if m.slip == 0. {
                0.
            } else {
                fmax(0., f.mass - mass)
            };
        }
        self.sluff.fingers[i] = f;
    }

    /// Most of a spill spreads out, but some snow stays in small heaps.
    /// The offsets use only the footprint, including in a replay.
    fn fan(&mut self, m: &SkiMark, mass: f64) {
        let r = f64::from(m.half_width);
        let p = m.position;
        self.deposit(p.x, p.z, mass * 0.64, r, DEBRIS);
        let phase = r * 71. + f64::from(m.ski);
        for j in [-1., 0., 1.] {
            let q = p
                + m.across * r * (0.83 * j + 0.23 * sin(phase))
                + m.along * r * (0.57 * sin(phase + j * 2.));
            // The last loose clumps roll into a nearby trench instead
            // of bridging it. Leave the moving front and its trigger alone.
            let bed = |p: DVec3| self.height_change(p.x, p.z);
            let mut low = q;
            let mut height = bed(q) - 0.025;
            for side in [-1., 1.] {
                let near = q + m.across * (0.12 * side);
                let level = bed(near);
                if level < height {
                    height = level;
                    low = near;
                }
            }
            self.deposit(low.x, low.z, mass * 0.12, r * 0.34, DEBRIS);
        }
    }

    /// Only take the unbroken skin. Overlapping footprints cannot keep
    /// mining the same cells, or cut through an existing ski trench.
    fn scour(&mut self, mark: &SkiMark) -> f64 {
        let r = f64::from(mark.half_width);
        let n = (r / CELL) as i32;
        // Even a strong patch gives under the initial impact. The
        // shallower wake leaves more of the intact crust between cuts.
        let core = (0.72 * mark.depth[0] - 0.016).max(0.);
        let mut mass = 0.;
        for j in -n..=n {
            for i in -n..=n {
                let x = i as f64 * CELL;
                let z = j as f64 * CELL;
                let w = 1. - (x * x + z * z) / (r * r);
                if w <= 0. {
                    continue;
                }
                let (px, pz) = (mark.position.x + x, mark.position.z + z);
                let patch = fracture(
                    (floor(px / CELL) + 0.5) * CELL,
                    (floor(pz / CELL) + 0.5) * CELL,
                );
                let depth = (core + (mark.depth[0] - core) * patch) * (w * w) as f32;
                self.edit(px, pz, |c| {
                    if c.packed >= depth || c.loose > 0.002 {
                        return;
                    }
                    let removed = (depth - c.packed) * mark.pressure / (G as f32 * mark.depth[0]);
                    c.packed = depth;
                    c.mass -= removed;
                    mass += f64::from(removed) * CELL * CELL;
                });
            }
        }
        if mass <= 0. {
            return 0.;
        }
        // Some of the freshly lifted grains tumble out along either
        // margin. Breaks in the rim and the side that is shedding follow
        // position rather than elapsed frames, also when seeking a replay.
        let p = mark.position;
        let phase = f64::from(mark.ski - SLUFF) * 2.47;
        let cross = sin(3.6 * p.x + 2.4 * p.z + phase);
        let ripple = sin(7.3 * p.z - 5.1 * p.x + phase * 2.1);
        let tumble = smoothstep(-0.62, 0.87, ripple + 0.67 * cross);
        let shed = mass * (0.04 + 0.47 * tumble);
        let sign = if cross + 0.22 * ripple < 0. { -1. } else { 1. };
        let q = p - mark.along * (0.36 + 0.2 * tumble)
            + mark.across * (sign * r * (0.46 + 0.48 * fabs(cross) + 0.13 * ripple));
        // Limit the pile height even on the first deep footprint.
        let radius = fmax(
            0.062 + 0.021 * (1. + ripple),
            sqrt(shed / (PI * DEBRIS * 0.034)),
        );
        self.deposit(q.x, q.z, shed, radius, DEBRIS);
        mass - shed
    }
}

impl Finger {
    /// Fraction of the head laid down in the runout fan.
    pub fn settled(&self) -> f32 {
        f32::from(self.spilled) / 6.
    }

    fn footprint(&self, i: usize, radius: f64, depth: f64, density: f64) -> SkiMark {
        let along = self.velocity.normalize_or(DVec3::Z);
        SkiMark {
            position: self.position,
            along,
            across: DVec3::Y.cross(along).normalize_or(DVec3::X),
            half_width: radius as f32,
            length: 0.16,
            depth: [depth as f32; 2],
            slip: self.velocity.length() as f32,
            pressure: (G * density * fabs(depth)) as f32,
            ski: SLUFF + i as u8,
            ..Default::default()
        }
    }

    fn cut(
        &mut self,
        tiles: &mut SnowTiles,
        marks: &mut Marks,
        i: usize,
        snow: SurfaceDesc,
        radius: f64,
        depth: f64,
    ) {
        let depth = fmin(depth, 0.65 * f64::from(snow.depth));
        let mut mark = self.footprint(i, radius, depth, snow.density.into());
        let picked = tiles.scour(&mark);
        // Picking up fresh snow slows the crest. The disturbed skin is
        // already sliding behind the leading edge, so only a fraction
        // of the incoming grains enter at rest. Record the resulting
        // speed on this same replay stamp.
        if self.age > 0. && picked > 0. {
            self.velocity *= 1. - 0.46 * picked / (3. + self.mass + picked);
            mark.slip = self.velocity.length() as f32;
        }
        self.mass += picked;
        if self.mass > 0. {
            // Keep the position for replay even across an existing track.
            if picked < 0.003 {
                mark.length = 0.;
            }
            marks.push(mark);
        }
    }

    fn advance(&mut self, tiles: &mut SnowTiles, hill: &dyn Terrain, marks: &mut Marks, i: usize) {
        self.age += DT;
        let p = self.position;
        let n = hill.surface(p.x, p.z).normal();
        let speed = self.velocity.length();
        // Gravity along the face, sliding friction and drag. The new
        // tangent steers the flow round shoulders and into hollows.
        let down = (-DVec3::Y).reject_from(n);
        let mut v = self.velocity.reject_from(n) + down * G * DT;
        // Across the flow the packed surface matters too. Snow spills
        // into a ski trough or around a soft bank. A lobe rolls from
        // side to side as one edge of its nose overtakes the other.
        let side = DVec3::Y.cross(v).normalize_or(DVec3::X);
        let bed = |q: DVec3| tiles.height_change(q.x, q.z);
        let tilt = (bed(p - side * 0.22) - bed(p + side * 0.22)) / 0.44;
        let roll = sin(self.age * (3.3 + i as f64 * 0.5) + 2.3 * i as f64);
        v += side
            * (G * clamp(tilt, -0.45, 0.45)
                + roll * 1.85
                + sin(self.age * 1.95 + p.z * 0.34 + i as f64) * 1.16)
            * DT;
        // Patches that resist breaking also catch at the rolling front.
        let crust = 1. - f64::from(fracture(p.x, p.z));
        let shear = G * (0.425 + 0.085 * roll + 0.14 * crust) * n.y;
        let friction = shear + 0.052 * speed * speed;
        v *= fmax(0., 1. - DT * friction / fmax(0.01, v.length()));
        hill.obstacles(p.x, p.z, 1.1, &mut |o| {
            let away = (p - o.position).with_y(0.);
            let d = away.length();
            let out = away.normalize_or(DVec3::X);
            let into = -v.dot(out);
            if into > 0. && d < o.radius + 0.85 {
                let side = DVec3::Y.cross(out);
                let sign = if v.dot(side) < 0. { -1. } else { 1. };
                let turn = clamp((o.radius + 0.85 - d) / 0.62, 0., 1.);
                v += (out + side * sign * 0.8) * turn * into;
            }
        });
        self.velocity = v.clamp_length_max(8.);
        let to = p + self.velocity * DT;
        self.position = to.with_y(hill.height(to.x, to.z));
        let distance = self.position.distance(p);
        self.since_cut += distance;
        let snow = hill.appearance(to.x, to.z);
        // Work against the bed breaks up the moving skin. A light skid
        // runs out quickly. A deeper release can carry on, especially on
        // a steep face with few strong patches. Bound very slow slides.
        let work = shear * distance;
        self.strength = fmax(0., self.strength - work * (0.004 + 0.02 * self.strength));
        // Give each shoulder time to settle its six deposits before four seconds.
        let runout = 3.05 + 0.10 * i as f64;
        let end = self.strength <= 0.
            || self.age >= runout
            || speed < 0.65
            || n.y > 0.94
            || loose(snow) <= 0.
            || !hill.bounds().contains(to.x, to.z);
        if self.spilled > 0 || end {
            // Leave a widening fan as the head slows. Split the load so
            // even the last few kilos don't become a single hard bump.
            self.velocity *= 0.95;
            if self.since_cut >= 0.31
                || speed < 0.75
                || self.spilled == 0
                || self.age >= runout + 0.10 * f64::from(self.spilled)
            {
                self.since_cut = 0.;
                let mass = self.mass / f64::from(6 - self.spilled);
                // A heavier lobe needs more ground to settle on. Add
                // area proportional to its load to keep overlapping
                // deposits from piling up in a single abrupt step.
                let apron = 0.60 + f64::from(self.spilled) * 0.099;
                let radius = sqrt(apron * apron + mass / (PI * DEBRIS * 0.012));
                self.mass -= mass;
                self.spilled += 1;
                if self.mass <= 0. {
                    self.velocity = DVec3::ZERO;
                }
                let depth = -mass / (PI * radius * radius * DEBRIS);
                let mark = self.footprint(i, radius, depth, DEBRIS);
                tiles.fan(&mark, mass);
                marks.push(mark);
            }
        } else if self.since_cut >= 0.12 {
            self.since_cut = 0.;
            // A loaded head spreads out over the bed. Each shoulder
            // can gain and lose width independently as the skin breaks.
            let spread = fmin(1., sqrt(self.mass / 15.));
            let surge = sin(p.x * 1.8 + p.z * 2.1 + i as f64 * 2.4 + roll);
            let thrust = fmin(1., sqrt(self.strength) + 0.32 * spread);
            let radius = 0.42 + 0.26 * thrust + 0.47 * spread + 0.22 * surge + 0.13 * roll;
            let depth = (0.010 + 0.05 * thrust + (0.009 * roll + 0.007 * surge) * thrust)
                / (1. + self.mass * 0.045);
            let depth = depth * loose(snow) * smoothstep(0., 0.08, self.strength);
            self.cut(tiles, marks, i, snow, radius, depth);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        sim::{Setup, Sim, Spawn},
        snow::{ContactProfile, SnowPreset::*},
        terrain::{Bounds, Obstacle, ObstacleKind, SurfacePoint},
        test_hill::Plane,
    };

    fn landing() -> Snapshot {
        let mut s = Snapshot {
            velocity: DVec3::Z * 9.,
            ..Default::default()
        };
        s.events.push(SimEvent::Landing { speed: 3. });
        s
    }

    fn impact(speed: f64) -> Snapshot {
        let mut s = Snapshot {
            mode: SkierMode::Crashed,
            velocity: DVec3::Z * 4.,
            ..Default::default()
        };
        s.events.push(SimEvent::Crash { energy: 2500. });
        s.events.push(SimEvent::BodyImpact {
            position: DVec3::ZERO,
            speed,
        });
        s
    }

    #[test]
    fn a_fall_needs_a_hard_hit_and_a_continuous_loose_skin() {
        let hill = Plane::preset(45., ColdPowder);
        let release = |hill: &Plane, s: &Snapshot| {
            let mut tiles = SnowTiles::default();
            tiles.advance_sluff(hill, s, &mut Marks::default());
            tiles.sluff.mass()
        };
        let hit = impact(7.);
        let full = release(&hill, &hit);
        assert!(full > 0.);
        let partial = |kg| assert!(kg > 0. && kg < full, "{kg} of {full}");
        partial(release(&hill, &impact(5.)));
        assert_eq!(release(&hill, &impact(4.)), 0.);
        let mut airborne = hit.clone();
        airborne.events[1] = SimEvent::BodyImpact {
            position: DVec3::Y,
            speed: 8.,
        };
        assert_eq!(release(&hill, &airborne), 0.);
        let mut tumble = hit.clone();
        tumble.events.pop();
        tumble.events.push(SimEvent::Landing { speed: 8. });
        assert_eq!(release(&hill, &tumble), 0.);
        for preset in [FirmGroomed, Ice, Slush, WindPacked] {
            assert_eq!(release(&Plane::preset(45., preset), &hit), 0.);
        }
        for slope in [25., 35., 51., 55.] {
            assert_eq!(release(&Plane::preset(slope, ColdPowder), &hit), 0.);
        }
        for slope in [36., 50.] {
            partial(release(&Plane::preset(slope, ColdPowder), &hit));
        }
        let snow = |depth, density, wetness| {
            let mut bed = hill.clone();
            let skin = &mut bed.profile.surface;
            (skin.depth, skin.density, skin.wetness) = (depth, density, wetness);
            release(&bed, &hit)
        };
        assert_eq!(snow(0.06, 100., 0.), 0.);
        assert_eq!(snow(0.30, 190., 0.), 0.);
        assert_eq!(snow(0.30, 100., 0.02), 0.);
        partial(snow(0.08, 70., 0.));
        partial(snow(0.30, 180., 0.));
        partial(snow(0.30, 70., 0.015));
    }

    #[test]
    fn the_skin_splits_passes_a_slow_body_and_settles_once() {
        fn run(hill: &Plane) -> (Sluff, Marks) {
            let mut s = impact(7.);
            let mut t = SnowTiles::default();
            let mut marks = Marks::default();
            t.advance_sluff(hill, &s, &mut marks);
            let first = marks.clone().drain();
            assert_eq!(first.len(), FINGERS);
            let width =
                first[2].position.x - first[0].position.x + 2. * f64::from(first[0].half_width);
            assert!((1.8..2.4).contains(&width));
            assert!(first.iter().all(|m| (0.03..=0.07).contains(&m.depth[0])));
            s.events.clear();
            let mut limb = Sim::new(hill, Spawn::default(), Setup::default())
                .skier
                .feet[0];
            let down = (-DVec3::Y)
                .reject_from(hill.surface(0., 0.).normal())
                .normalize();
            limb.velocity = down * 0.5;
            let mut sides = [false; 2];
            for tick in 1..=4000 {
                s.tick = tick;
                let at = down * (0.8 + tick as f64 * TICK * 0.5);
                limb.pose.p += at - limb.com();
                t.sluff.brush(core::slice::from_mut(&mut limb), TICK, true);
                t.advance_sluff(hill, &s, &mut marks);
                for f in t.sluff.fingers {
                    let d = f.position - at;
                    if f.mass > 0. && (0.0..0.2).contains(&d.dot(down)) && fabs(d.x) > 0.45 {
                        sides[usize::from(d.x > 0.)] = true;
                    }
                }
                if t.sluff.mass() == 0. {
                    std::println!(
                        "slope {:.1}, settled at {tick} ms, span {width:.2} m",
                        hill.slope.to_degrees()
                    );
                    assert!(tick >= 2000);
                    assert_eq!(sides, [true; 2]);
                    assert_eq!(limb.velocity, down * 0.5);
                    assert!(fabs(t.net_mass()) < 1e-5);
                    return (t.sluff, marks);
                }
            }
            panic!("still moving after four seconds")
        }
        for slope in [38., 45., 50.] {
            let hill = Plane::preset(slope, ColdPowder);
            assert_eq!(run(&hill), run(&hill));
        }
    }

    #[test]
    fn only_a_disturbance_on_steep_loose_snow_starts_a_slide() {
        let hill = Plane::preset(40., ColdPowder);
        let release = |hill: &Plane, s: &Snapshot| {
            let mut tiles = SnowTiles::default();
            tiles.advance_sluff(hill, s, &mut Marks::default());
            tiles.sluff.mass()
        };
        let mut s = landing();
        assert!(release(&hill, &s) > 0.);
        for preset in [FirmGroomed, Ice, Corn, WindPacked] {
            assert_eq!(release(&Plane::preset(40., preset), &s), 0.);
        }
        for slope in [25., 56.] {
            assert_eq!(release(&Plane::preset(slope, ColdPowder), &s), 0.);
        }
        s.events[0] = SimEvent::Crash { energy: 100. };
        assert_eq!(release(&hill, &s), 0.);
        s.events.clear();
        s.skis[0].load = 510.;
        assert_eq!(release(&hill, &s), 0.);
        s.skis[0].slip_speed = 2.5;
        assert!(release(&hill, &s) > 0.);
        s.velocity = DVec3::ZERO;
        assert_eq!(release(&hill, &s), 0.);
    }

    #[test]
    fn a_slash_sweeps_up_more_than_a_light_turn() {
        let hill = Plane::preset(40., ColdPowder);
        let mass = |load, slip, stick| {
            let mut tiles = SnowTiles::default();
            let mut s = landing();
            s.events.clear();
            s.skis[0].load = load;
            s.skis[0].slip_speed = slip;
            s.control.stick = stick;
            tiles.advance_sluff(&hill, &s, &mut Marks::default());
            tiles.sluff.mass()
        };
        let light = mass(320., 1.8, 0.1);
        assert!(light > 0.);
        assert!(mass(770., 5., 1.) > light * 2.);
    }

    #[test]
    fn a_light_skid_stops_before_a_loaded_cut_on_the_same_face() {
        let hill = Plane::preset(41., ColdPowder);
        let reach = |load, slip| {
            let mut t = SnowTiles::default();
            let mut marks = Marks::default();
            let mut s = landing();
            s.events.clear();
            s.skis[0].load = load;
            s.skis[0].slip_speed = slip;
            t.advance_sluff(&hill, &s, &mut marks);
            assert!(t.sluff.mass() > 0.);
            s.skis[0].load = 0.;
            for step in 1..=600 {
                s.tick = step * STEP;
                t.advance_sluff(&hill, &s, &mut marks);
                if t.sluff.mass() == 0. {
                    let far = t
                        .sluff
                        .fingers
                        .iter()
                        .map(|f| f.position.length())
                        .fold(0., fmax);
                    return (far, step);
                }
            }
            panic!("release did not settle");
        };
        let (light, early) = reach(320., 1.8);
        let (strong, late) = reach(700., 5.);
        std::println!("travel {light:.1} vs {strong:.1} m, {early} vs {late} steps");
        assert!(light > 1. && strong > light * 1.45);
        assert!(late > early);
    }

    #[test]
    fn a_fan_returns_what_the_fingers_gather_and_replays() {
        let hill = Plane::preset(41., ColdPowder);
        let mut tiles = SnowTiles::default();
        let mut replay = SnowTiles::default();
        let mut marks = Marks::default();
        let mut s = landing();
        let mut peak = 0.;
        for tick in 0..6000 {
            s.tick = tick;
            tiles.advance_sluff(&hill, &s, &mut marks);
            s.events.clear();
            if tick % 50 != 0 {
                continue;
            }
            peak = fmax(peak, tiles.sluff.mass());
            assert!(fabs(tiles.net_mass() + tiles.sluff.mass()) < 1e-5);
            for m in marks.drain() {
                replay.replay_sluff(&m);
            }
            assert!(fabs(tiles.sluff.mass() - replay.sluff.mass()) < 1e-4);
        }
        assert!((20.0..100.0).contains(&peak));
        assert!(tiles.height_change(0., 0.) < -0.03);
        assert_eq!(tiles.sluff.mass(), 0.);
        let mut fan = 0.;
        for (key, tile) in tiles.tiles() {
            for (c, copy) in tile.cells.iter().zip(&replay.tile(key).unwrap().cells) {
                assert!((c.height_change() - copy.height_change()).abs() < 1e-5);
                fan = fmax(fan, c.loose.into());
            }
        }
        std::println!(
            "peak {peak:.3} kg, fan {fan:.3} m, net {:.9} kg",
            tiles.net_mass()
        );
        assert!((0.01..0.16).contains(&fan));
        assert!(tiles.sluff.fingers.iter().all(|f| f.position.z > 8.));
        assert_eq!(replay.sluff.fingers.map(|f| f.settled()), [1.; FINGERS]);
    }

    #[test]
    fn the_moving_front_leaves_loose_clumps_before_the_final_fan() {
        let hill = Plane::preset(41., ColdPowder);
        let mut tiles = SnowTiles::default();
        let mut marks = Marks::default();
        let mut s = landing();
        for tick in 0..=1600 {
            s.tick = tick;
            tiles.advance_sluff(&hill, &s, &mut marks);
            s.events.clear();
        }
        let load = tiles.sluff.mass();
        assert!(load > 5.);
        assert!(
            marks.drain().iter().all(|m| m.depth[0] > 0.),
            "reached runout prematurely"
        );
        let mut kg = 0.;
        let mut raised = 0;
        let mut high = 0.;
        for (_, tile) in tiles.tiles() {
            for c in &tile.cells {
                kg += f64::from(c.loose) * CELL * CELL * DEBRIS;
                high = fmax(high, c.height_change().into());
                if c.height_change() > 0.012 {
                    raised += 1;
                }
            }
        }
        std::println!(
            "moving {load:.3} kg, left {kg:.3} kg, {raised} cells over 12 mm, high {high:.4} m"
        );
        assert!((0.04 * load..load).contains(&kg));
        assert!(raised > 20 && high < 0.12);
        assert!(fabs(load + tiles.net_mass()) < 1e-5);
    }

    #[test]
    fn sweeping_a_footprint_twice_never_mines_the_same_skin() {
        let mut t = SnowTiles::default();
        let finger = Finger {
            velocity: DVec3::Z * 5.,
            ..Finger::default()
        };
        let cut = finger.footprint(1, 0.71, 0.049, 96.);
        let load = t.scour(&cut);
        assert!(load > 0.);
        let after = t.net_mass();
        assert!(fabs(after + load) < 1e-5);
        assert_eq!(t.scour(&cut), 0.);
        assert_eq!(after, t.net_mass());
    }

    #[test]
    fn overlapping_noses_share_momentum_without_losing_the_load() {
        let mut slide = Sluff::default();
        for (i, f) in slide.fingers.iter_mut().enumerate() {
            f.position = DVec3::X * i as f64 * 0.4;
            f.velocity = DVec3::Z * (3. + i as f64);
            f.mass = i as f64;
        }
        let momentum = |s: &Sluff| s.fingers.iter().map(|f| f.mass * f.velocity).sum::<DVec3>();
        let before = momentum(&slide);
        slide.join();
        assert!(momentum(&slide).distance(before) < 1e-10);
        assert!(slide.fingers[1].velocity.x > 0. && slide.fingers[2].velocity.x < 0.);
    }

    #[test]
    fn a_heavy_pair_spreads_back_out_after_it_meets() {
        let mut slide = Sluff::default();
        for (i, f) in slide.fingers[..2].iter_mut().enumerate() {
            f.position = DVec3::X * i as f64 * 0.17;
            f.mass = (i + 1) as f64 * 8.;
            f.velocity = DVec3::Z * 4.;
        }
        for _ in 0..48 {
            slide.join();
            for f in &mut slide.fingers {
                f.position += f.velocity * DT;
            }
        }
        let [a, b, _] = slide.fingers;
        assert!((0.48..0.93).contains(&a.position.distance(b.position)));
        assert!(fabs(a.velocity.x * a.mass + b.velocity.x * b.mass) < 1e-9);
        assert!((a.position.z - b.position.z).abs() < 1e-9);
    }

    #[test]
    fn a_settling_fan_fills_tracks_without_adding_mass() {
        let mut flat = SnowTiles::default();
        let mut tracked = SnowTiles::default();
        let mut replay = SnowTiles::default();
        let mark = Finger {
            velocity: DVec3::Z,
            ..Finger::default()
        }
        .footprint(0, 0.75, -0.008, DEBRIS);
        let mass = -f64::from(mark.depth[0]) * PI * 0.75 * 0.75 * DEBRIS;
        for tiles in [&mut tracked, &mut replay] {
            for i in -15..=15 {
                for x in [-0.025, 0.025] {
                    tiles.edit(x, (f64::from(i) + 0.5) * CELL, |c| c.packed = 0.09);
                }
            }
        }
        flat.fan(&mark, mass);
        tracked.fan(&mark, mass);
        replay.replay_sluff(&mark);
        let caught = |tiles: &SnowTiles| {
            (-15..=15)
                .map(|i| {
                    let z = (f64::from(i) + 0.5) * CELL;
                    tiles.cell(0.025, z).loose + tiles.cell(-0.025, z).loose
                })
                .sum::<f32>()
        };

        assert!(caught(&tracked) > caught(&flat));
        assert_eq!(caught(&tracked), caught(&replay));
        assert!(fabs(tracked.net_mass() - mass) < 1e-5);
    }

    #[test]
    fn a_fallen_limb_splits_the_flow_and_takes_a_bounded_push() {
        let hill = Plane::preset(40., ColdPowder);
        let mut bodies = Sim::new(&hill, Spawn::default(), Setup::default())
            .skier
            .feet;
        bodies[0].velocity = DVec3::ZERO;
        bodies[1].pose.p += DVec3::X * 3.;
        let other = bodies[1];
        let mut flow = Sluff::default();
        let mut head = Finger {
            mass: 9.,
            age: 0.4,
            position: bodies[0].com() - DVec3::new(0.16, 0., 0.26),
            velocity: DVec3::Z * 5.,
            ..Finger::default()
        };
        flow.fingers[0] = head;
        let before = head.mass * head.velocity;
        flow.brush(&mut bodies, TICK, false);
        let pushed = bodies[0].velocity;
        assert!(pushed.z > 0. && pushed.length() <= 4.01 * TICK);
        assert_eq!(bodies[1], other);
        let after = flow.fingers[0];
        assert!(after.velocity.x < 0.);
        assert!((before - after.mass * after.velocity - pushed * bodies[0].mass).length() < 1e-10);
        flow.fingers[0] = head;
        flow.brush(&mut bodies, TICK, true);
        assert_eq!(bodies[0].velocity, pushed);
        assert!(flow.fingers[0].velocity.x < 0.);
        head.position += DVec3::Z;
        flow.fingers[0] = head;
        flow.brush(&mut bodies, TICK, false);
        assert_eq!(pushed, bodies[0].velocity);
    }

    #[test]
    fn a_loaded_foot_is_drawn_towards_the_flow() {
        let hill = Plane::preset(40., ColdPowder);
        let mut sim = Sim::new(&hill, Spawn::default(), Setup::default());
        sim.tiles.advance_sluff(&hill, &landing(), &mut sim.marks);
        let skier = &mut sim.skier;
        skier.feet[0].pose.p = DVec3::ZERO;
        skier.skis[0].report.load = 400.;
        for speed in [0., 15.] {
            skier.feet[0].velocity = DVec3::Z * speed;
            sim.tiles.sluff.drag(skier);
            let change = skier.feet[0].velocity.z - speed;
            assert!(fabs(change) < 0.007);
            assert!(if speed == 0. {
                change > 0.
            } else {
                change < 0.
            });
        }
    }

    #[test]
    fn a_full_slide_only_tugs_loaded_feet() {
        let hill = Plane::preset(41., ColdPowder);
        let mut sim = Sim::new(&hill, Spawn::default(), Setup::default());
        sim.tiles.advance_sluff(&hill, &landing(), &mut sim.marks);
        for f in &mut sim.tiles.sluff.fingers {
            f.mass = 15.;
        }
        let skier = &mut sim.skier;
        let velocity = DVec3::Z * 18.;
        for load in [0., 400.] {
            for (foot, ski) in skier.feet.iter_mut().zip(&mut skier.skis) {
                foot.pose.p = DVec3::ZERO;
                foot.velocity = velocity;
                ski.report.load = load;
            }
            sim.tiles.sluff.drag(skier);
            let pull = skier
                .feet
                .iter()
                .map(|foot| (foot.velocity - velocity) * foot.mass / TICK)
                .sum::<DVec3>();
            if load == 0. {
                assert_eq!(pull, DVec3::ZERO);
            } else {
                assert!(pull.z < 0.);
                assert!(pull.length() < 0.10 * skier.mass() * G);
            }
        }
    }

    #[test]
    fn a_hollow_collects_the_slide_where_a_roll_splits_it() {
        struct Bank(Plane, f64);
        impl Terrain for Bank {
            fn surface(&self, x: f64, z: f64) -> SurfacePoint {
                let mut s = self.0.surface(x, z);
                s.height += self.1 * x * x;
                s.dhdx = self.1 * 2. * x;
                s
            }
            fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
                self.0.profile(x, z, out);
            }
            fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
                self.0.appearance(x, z)
            }
            fn obstacles(&self, _: f64, _: f64, _: f64, _: &mut dyn FnMut(&Obstacle)) {}
            fn bounds(&self) -> Bounds {
                self.0.bounds()
            }
        }
        let span = |curvature| {
            let hill = Bank(Plane::preset(41., ColdPowder), curvature);
            let mut t = SnowTiles::default();
            let mut marks = Marks::default();
            let mut s = landing();
            for step in 0..=145 {
                s.tick = step * STEP;
                t.advance_sluff(&hill, &s, &mut marks);
                s.events.clear();
            }
            assert!(t.sluff.fingers.iter().all(|f| f.mass > 0.));
            let xs = t.sluff.fingers.map(|f| f.position.x);
            xs.into_iter().fold(-100., fmax) - xs.into_iter().fold(100., fmin)
        };
        let widths = [0.095, 0., -0.095].map(span);
        std::println!("hollow, flat and ridge width {widths:.3?} m");
        let [hollow, flat, ridge] = widths;
        assert!(hollow < flat && flat < ridge);
    }

    struct Runout(Plane);
    impl Terrain for Runout {
        fn surface(&self, x: f64, z: f64) -> SurfacePoint {
            let mut p = self.0.surface(x, fmin(6., z));
            if z >= 6. {
                p.dhdz = 0.;
            }
            p
        }
        fn profile(&self, x: f64, z: f64, out: &mut ContactProfile) {
            self.0.profile(x, z, out);
        }
        fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
            self.0.appearance(x, z)
        }
        fn obstacles(&self, _: f64, _: f64, _: f64, visit: &mut dyn FnMut(&Obstacle)) {
            visit(&Obstacle {
                kind: ObstacleKind::Rock,
                position: DVec3::new(0.1, -2., 3.),
                radius: 0.65,
                height: 1.,
                variant: 0,
            });
        }
        fn bounds(&self) -> Bounds {
            self.0.bounds()
        }
    }

    #[test]
    fn fingers_turn_beside_a_rock_and_settle_on_easing_ground() {
        let hill = Runout(Plane::preset(42., ColdPowder));
        let mut s = impact(7.);
        let mut tiles = SnowTiles::default();
        let mut marks = Marks::default();
        for tick in 0..3500 {
            s.tick = tick;
            tiles.advance_sluff(&hill, &s, &mut marks);
            s.events.clear();
            for f in tiles.sluff.fingers {
                assert!((f.position.with_y(0.) - DVec3::new(0.1, 0., 3.)).length() > 0.65);
            }
        }
        assert_eq!(tiles.sluff.mass(), 0.);
        assert!(tiles.sluff.fingers.iter().any(|f| f.position.z > 6.));
        assert!(tiles.sluff.fingers.iter().all(|f| f.position.z < 8.));
        assert!(fabs(tiles.net_mass()) < 1e-5);
    }

    #[test]
    #[ignore = "release timing benchmark for 30 sluff simulations in 16-tick batches"]
    fn sluff_frame_cost() {
        let hill = Plane::preset(41., ColdPowder);
        let mut costs = std::vec::Vec::new();
        for _ in 0..30 {
            let mut tiles = SnowTiles::default();
            let mut marks = Marks::default();
            let mut s = landing();
            let mut skier = Sim::new(&hill, Spawn::default(), Setup::default()).skier;
            for frame in 0..375 {
                let start = std::time::Instant::now();
                for j in 0..16 {
                    s.tick = frame * 16 + j;
                    tiles.sluff.drag(&mut skier);
                    tiles.advance_sluff(&hill, &s, &mut marks);
                    s.events.clear();
                }
                let ms = start.elapsed().as_secs_f64() * 1000.;
                if tiles.sluff.mass() > 0. {
                    costs.push(ms);
                }
            }
        }
        costs.sort_by(f64::total_cmp);
        let n = costs.len();
        let mean = costs.iter().sum::<f64>() / n as f64;
        let variance = costs.iter().map(|v| (v - mean) * (v - mean)).sum::<f64>() / n as f64;
        std::println!(
            "{n} active frames, ms mean {mean:.5}, variance {variance:.8}, p95 {:.5}, max {:.5}",
            costs[n * 95 / 100],
            costs[n - 1]
        );
    }
}
