//! What a fall leaves on the snow, for drawing and for replays: every limb, the
//! head, the backpack and both skis, where they really touched. During the
//! rise these same marks compact the snow under the moving body.
use super::*;
use crate::math::{ceil, fabs, smoothstep, sqrt};
use crate::snow::{BODY, CELL, Marks, SkiMark, SnowTiles};
use crate::terrain::Terrain;

/// A part moves this far between two marks, m, and longer at speed, s.
const STEP: f64 = 0.06;
const PACE: f64 = 0.008;
/// A part that sinks in on the spot makes a new mark this much deeper, m.
const DEEPER: f64 = 0.015;
/// A part that hops for longer than this starts anew where it comes down, s.
/// In a shorter hop its clothes still brush the snow.
const CLEAR: f64 = 0.02;
/// Clothes and flesh give way, so a limb lies on more than a line, m.
const GIVE: f64 = 0.025;
/// A ski touches the snow in this many points, each as wide as this to the
/// side, m, and far apart along it.
const POINTS: usize = 10;
const EDGE: f64 = 0.03;
const APART: f64 = 0.22;

/// One end of a limb, or a point on the edge of a ski.
#[derive(Clone, Copy, Debug, Default)]
struct Touch {
    at: Option<DVec3>,
    clear: f64,
    /// Deepest since the last mark, and in it, m.
    depth: f64,
    told: f64,
}

#[derive(Clone, Debug)]
pub(super) struct Trace {
    touches: [Touch; 2 * (SKI + POINTS)],
    pub marks: Marks,
}

impl Default for Trace {
    fn default() -> Self {
        Self {
            touches: [Touch::default(); 2 * (SKI + POINTS)],
            marks: Marks::default(),
        }
    }
}

impl Trace {
    /// Don't carry the last impact depth into a new glove or boot print.
    pub fn end_slide(&mut self) {
        self.touches.fill(Touch::default());
    }

    /// Before the contacts of a step are gone through.
    pub fn lift(&mut self, h: f64) {
        for t in &mut self.touches {
            t.clear += h;
            if t.clear > CLEAR {
                *t = Touch::default();
            }
        }
    }

    /// The `k`th point of a body, `depth` deep in the snow and `radius` thick,
    /// that slides at `speed`.
    pub fn touch(
        &mut self,
        terrain: &dyn Terrain,
        (part, k, body): (usize, usize, &Body),
        at: DVec3,
        depth: f64,
        radius: f64,
        speed: f64,
    ) -> Option<SkiMark> {
        let ski = part.checked_sub(SKI);
        let t = &mut self.touches[ski.map_or(2 * part, |side| 2 * SKI + side * POINTS) + k];
        t.clear = 0.;
        t.depth = t.depth.max(depth);
        let from = t.at.unwrap_or(at);
        let way = (at - from).with_y(0.);
        let far = way.length() >= STEP.max(speed * PACE);
        if t.at.is_some() && !far && t.depth < t.told + DEEPER {
            return None;
        }
        let depth = t.depth;
        *t = Touch {
            at: Some(at),
            told: depth,
            ..Default::default()
        };
        let ground = terrain.surface(at.x, at.z);
        let along = way.normalize_or(DVec3::Z);
        let across = DVec3::Y.cross(along);
        let half_width = if ski.is_some() {
            // The points of a ski that slides sideways scrape one wide band.
            EDGE + APART * smoothstep(0.2, 0.8, fabs(across.dot(body.pose.forward())))
        } else {
            let up = (radius - depth - GIVE).max(0.);
            sqrt(radius * radius - up * up)
        };
        Some(SkiMark {
            weather: 0.,
            position: ((at + from) * 0.5).with_y(ground.height - depth),
            along,
            across,
            half_width: half_width as f32,
            length: way.length() as f32,
            depth: [depth as f32; 2],
            slip: speed as f32,
            pressure: 0.,
            hardness: terrain.appearance(at.x, at.z).hardness,
            ski: BODY + part as u8,
        })
    }
}

impl Ragdoll {
    /// The pose drives this part of the fall. Compress at the actual supports
    /// without applying impact impulses or throwing powder on every step.
    pub(super) fn press_rise(&mut self, terrain: &dyn Terrain, tiles: &mut SnowTiles, h: f64) {
        self.trace.lift(h);
        if (self.elapsed / PACE) as u64 == ((self.elapsed - h) / PACE) as u64 && self.up().is_none()
        {
            return;
        }
        let feet = [0, 1].map(|side| self.stance(side));
        for i in self.order {
            // A released ski skips back to the boot during the rise.
            if !self.linked(i) {
                continue;
            }
            let b = &self.bodies[i];
            let pose = if i >= SKI { feet[i - SKI].0 } else { b.pose };
            for (k, local, radius) in
                super::snow::pads(i, &self.tune, &self.board, self.order[4] != 4, self.elapsed)
            {
                let mut centre = pose.point(local);
                if k == 0
                    && let Some(side) = SHANK.iter().position(|&s| s == i)
                    && !self.attached[side]
                {
                    // The rubber sole is 4 cm above the ski base. A boot
                    // beside the binding can print, a lifted heel cannot.
                    let sole = DVec3::Y * 0.04 - ANKLE;
                    centre = feet[side].1.point(sole + DVec3::Y * radius);
                }
                let surface = terrain.surface(centre.x, centre.z);
                let n = surface.normal();
                let depth = (surface.height - centre.y) * n.y + radius;
                if depth <= 0. {
                    continue;
                }
                // Press the centre of each half of a loaded base. The two
                // traces then meet instead of leaving a ridge down the ski.
                let mut at = centre - n * radius;
                if i >= SKI {
                    at -= pose.left() * (0.5 * local.x);
                }
                terrain.profile(at.x, at.z, &mut self.profile);
                let firm = self.profile.loading(0.).slope > self.tune.firm_stiffness
                    || self.profile.crust_break > 0.;
                let limit = if firm {
                    self.tune.firm_sink
                } else {
                    self.tune.soft_sink.min(0.12)
                };
                let v = b.velocity_at(at);
                let speed = (v - n * v.dot(n)).length();
                if let Some(mut mark) =
                    self.trace
                        .touch(terrain, (i, k, b), at, depth.min(limit), radius, speed)
                {
                    if i >= SKI {
                        // A planted ski supports along its base, even with no
                        // travel. The turned-up ends have a much shorter patch.
                        let axis = pose.forward().with_y(0.);
                        mark.along = axis.normalize_or(DVec3::Z);
                        mark.across = DVec3::Y.cross(mark.along);
                        let patch = if local.z.abs() < 0.68 {
                            2. * APART
                        } else {
                            0.12
                        };
                        let tilt = pose.forward().dot(n).abs();
                        let contact = (2. * depth + 0.01) / tilt.max(0.001);
                        mark.length = (axis.length() * patch.min(contact)) as f32;
                        mark.half_width = EDGE as f32;
                    }
                    press(tiles, &mark);
                    self.trace.marks.push(mark);
                }
            }
        }
    }
}

/// Cells to each side that a limb presses besides the one under its middle.
pub(super) fn reach(radius: f64) -> i32 {
    if radius >= 0.12 {
        2
    } else if radius > 0.08 {
        1
    } else {
        0
    }
}

/// Pack a mark in a replay or under the weight of a skier getting up.
pub fn press(tiles: &mut SnowTiles, mark: &SkiMark) {
    let part = usize::from(mark.ski.saturating_sub(BODY));
    let wide = (CrashTuning::default().radii.get(part)).map_or(0, |radius| reach(*radius));
    let way = mark.along * f64::from(mark.length);
    let steps = (ceil(f64::from(mark.length) / CELL) as u32).max(1);
    for k in 1..=steps {
        let p = mark.position + way * (f64::from(k) / f64::from(steps) - 0.5);
        for offset in -wide..=wide {
            let q = p + mark.across * (CELL * f64::from(offset));
            let depth = mark.depth[0] * if offset == 0 { 1. } else { 0.8 };
            if tiles.cell(q.x, q.z).packed < depth {
                tiles.edit(q.x, q.z, |cell| {
                    cell.packed = depth;
                    cell.churned = true;
                    cell.loose = 0.;
                });
            }
        }
    }
}
