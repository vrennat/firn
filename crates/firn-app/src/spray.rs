//! What thrown snow looks like: turns the simulation's parcels into the seeds
//! that the particle shader spreads into sheets, clumps, grains and crystals.
//!
//! The simulation decides how much snow flies, from where and how fast. Here
//! only the kind of snow under the ski picks the shape of the spray.

use firn_sim::{
    math::smoothstep,
    ski::SkiShape,
    snapshot::{SimEvent, SkierMode, Snapshot},
    snow::{Parcel, SURFACE_KINDS, SurfaceDesc, SurfaceKind, Thrown},
    terrain::Terrain,
};
use glam::{DVec3, Vec4};
use serde::{Deserialize, Serialize};

use crate::character::ski;

/// Seeds one drawn frame may add. A tumbling body throws hundreds of parcels a
/// frame, which would push the rest of its own burst out of the buffer.
pub const FRAME_LIMIT: usize = 14;

/// The spray of one kind of snow. `data/spray.ron` explains the fields.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub body: f32,
    pub clods: f32,
    pub dust: f32,
    pub puff: f32,
    pub dense: f32,
    pub hold: f32,
    pub clod: f32,
    pub grain: f32,
    pub air: f32,
    pub fan: f32,
    pub rise: f32,
    pub scatter: f32,
    pub glitter: f32,
    pub wet: f32,
    pub full: f32,
    pub run: f32,
    pub roll: f32,
    pub life: f32,
}

impl Look {
    fn add(&mut self, o: &Self, w: f32) {
        let sum = |a: &mut f32, b: f32| *a += b * w;
        sum(&mut self.body, o.body);
        sum(&mut self.clods, o.clods);
        sum(&mut self.dust, o.dust);
        sum(&mut self.puff, o.puff);
        sum(&mut self.dense, o.dense);
        sum(&mut self.hold, o.hold);
        sum(&mut self.clod, o.clod);
        sum(&mut self.grain, o.grain);
        sum(&mut self.air, o.air);
        sum(&mut self.fan, o.fan);
        sum(&mut self.rise, o.rise);
        sum(&mut self.scatter, o.scatter);
        sum(&mut self.glitter, o.glitter);
        sum(&mut self.wet, o.wet);
        sum(&mut self.full, o.full);
        sum(&mut self.run, o.run);
        sum(&mut self.roll, o.roll);
        sum(&mut self.life, o.life);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LandingLook {
    pub out: f64,
    pub up: f64,
    pub least: f64,
    /// Soft snow pushed aside for each m/s, m.
    pub depth: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SprayLooks {
    pub powder: Look,
    pub groomed: Look,
    pub wind_pack: Look,
    pub ice: Look,
    pub crust: Look,
    pub wet: Look,
    pub hoar: Look,
    pub rock: Look,
    /// A lake that somebody falls into.
    pub water: Look,
    /// The loose snow behind the finish of an Expedition leg.
    pub heap: Look,
    pub landing: LandingLook,
}

impl Default for SprayLooks {
    fn default() -> Self {
        ron::from_str(include_str!("../../../data/spray.ron")).unwrap()
    }
}

impl SprayLooks {
    pub fn of(&self, kind: SurfaceKind) -> &Look {
        match kind {
            SurfaceKind::Powder => &self.powder,
            SurfaceKind::Groomed => &self.groomed,
            SurfaceKind::WindPack => &self.wind_pack,
            SurfaceKind::Ice => &self.ice,
            SurfaceKind::Crust => &self.crust,
            SurfaceKind::Wet => &self.wet,
            SurfaceKind::Hoar => &self.hoar,
            SurfaceKind::Rock => &self.rock,
        }
    }

    /// The look of snow of this `density` thrown from this surface.
    pub fn blend(&self, surface: &SurfaceDesc, density: f64) -> Look {
        let mut weights = surface.weights;
        // A ski that cuts through fresh snow throws up the packed snow below.
        let t = (((density - 200.) / 150.) as f32).clamp(0., 1.);
        for loose in [SurfaceKind::Powder, SurfaceKind::Hoar] {
            let share = weights[loose as usize] * t;
            weights[loose as usize] -= share;
            weights[SurfaceKind::Groomed as usize] += share;
        }
        let total: f32 = weights.iter().sum();
        let mut out = Look::default();
        if total <= 0. {
            return self.powder;
        }
        for i in 0..SURFACE_KINDS {
            if weights[i] > 0. {
                out.add(self.of(SurfaceKind::ALL[i]), weights[i] / total);
            }
        }
        out
    }
}

/// One throw as the shader reads it.
pub type Seed = [Vec4; 10];

/// A throw, or several close together drawn as one.
#[derive(Clone, Copy, Debug)]
pub struct Burst {
    pub time: f64,
    pub thrown: Thrown,
    /// Spread of speed among the parcels joined, m/s.
    pub spread: f64,
    /// Thrown by a body or a landing, in all directions.
    pub impact: bool,
    /// How much it belongs to the moment the body hits the snow, 0 to 1.
    pub fresh: f64,
    pub matter: Matter,
}

/// What is thrown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Matter {
    /// The snow that lies there.
    Ground,
    /// Water of a lake.
    Lake,
    /// Loose snow of a heap.
    Heap,
}

impl Burst {
    fn new(time: f64, thrown: Thrown) -> Self {
        // Short contact spans come from body impacts.
        let edge = thrown.edge[1] - thrown.edge[0];
        let impact = thrown.span < 0.006 && edge.length_squared() < 0.36;
        Self {
            time,
            thrown,
            spread: 0.,
            impact,
            fresh: 0.,
            matter: Matter::Ground,
        }
    }

    pub fn seed(&self, looks: &SprayLooks, hill: &dyn Terrain) -> Option<Seed> {
        let Thrown {
            parcel,
            edge,
            previous_edge,
            span,
        } = self.thrown;
        let middle = (edge[0] + edge[1]) * 0.5;
        // The ragdoll emits at the surface while its contact is already buried.
        let lift = if self.impact {
            parcel.position - middle
        } else {
            DVec3::ZERO
        };
        // Demo turns can leave a gap of several metres between casts.
        let jumped = edge[0].distance(previous_edge[0]) > 0.25 + 60. * span;
        let before = if jumped { edge } else { previous_edge };
        // A sliding body can scuff bare rock. Read the cover at the
        // contact, before the parcel is lifted out of the surface.
        let own = match self.matter {
            Matter::Ground => None,
            Matter::Lake => Some(looks.water),
            Matter::Heap => Some(looks.heap),
        };
        let (l, normal, cover) = if let Some(look) = own {
            (look, DVec3::Y, 1.)
        } else {
            let surface = hill.appearance(middle.x, middle.z);
            let cover = 1. - surface.weight(SurfaceKind::Rock);
            if surface.depth <= 0. || cover <= 0. {
                return None;
            }
            let normal = hill.surface(middle.x, middle.z).normal();
            (looks.blend(&surface, parcel.density), normal, cover)
        };
        let heavy = parcel.mass as f32 / l.full.max(1e-6);
        let axis = (edge[0] - edge[1]).normalize_or_zero();
        // Powder at the leading end rides with the ski. Measure that
        // motion from the recorded sweep, including through a replay
        // or switch turn, before thinning out the trailing spray.
        let run = ((edge[0] - before[0]) + (edge[1] - before[1])).dot(axis) * 0.5;
        let ride = if self.impact || span < 1e-4 || run.abs() < 0.01 {
            0.
        } else {
            let speed = run / span;
            let fraction = parcel.velocity.dot(axis) / speed;
            (smoothstep(0.64, 0.91, fraction)
                * smoothstep(4., 10., speed.abs())
                * (1. - smoothstep(125., 205., parcel.density))
                * smoothstep(0.00008, 0.0012, parcel.mass)) as f32
        };
        // The carried mass leaves roughly a third as much edge. Its
        // local load drives lift. Opacity still follows the actual mass.
        let local = heavy * (1. + 2.1 * ride);
        let (share, throw) = if self.impact {
            (1., 1.)
        } else {
            let cut = cutting(parcel.velocity, axis, normal) as f32;
            let share = l.run + (1. - l.run) * cut.max(ride);
            (share, effort(share * local))
        };
        let load = cover * share * local.min(1.);
        // The simulation throws all snow about as fast. A little snow brushed aside stays low, and
        // much of it, cut hard, piles up and is flung high.
        let along = axis * parcel.velocity.dot(axis);
        let velocity = along + (parcel.velocity - along) * f64::from(throw);
        let v3 = |p: DVec3| (p + lift).as_vec3();
        Some([
            v3(edge[0]).extend(self.time as f32),
            v3(edge[1]).extend(load.sqrt()),
            v3(before[0]).extend(span as f32),
            v3(before[1]).extend(f32::from(self.impact) + self.fresh as f32 - ride),
            // A heavy load makes the sheet thicker once all copies are in use.
            velocity
                .as_vec3()
                .extend((share * heavy).cbrt().clamp(0.55, 1.6)),
            Vec4::new(l.body, l.body + l.clods, l.body + l.clods + l.dust, l.puff),
            Vec4::new(l.hold, l.clod, l.grain, l.air),
            Vec4::new(l.fan, l.rise, l.scatter, l.glitter),
            Vec4::new(l.wet, l.life, self.spread as f32, l.dense),
            normal.as_vec3().extend(l.roll),
        ])
    }
}

/// How much a ski cuts and pushes sideways, 0 to 1, from the snow it throws. A
/// ski that runs straight parts the snow and leaves most of it where it is.
fn cutting(velocity: DVec3, edge: DVec3, normal: DVec3) -> f64 {
    let axis = edge.normalize_or_zero();
    let along = velocity.dot(axis);
    let aside = (velocity - axis * along).reject_from(normal).length();
    // What `firn_sim`'s ski throws aside without any slip, m/s.
    let running = 0.3 + 0.092 * along.abs();
    let t = ((aside - running - 0.3) / 2.2).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// How fast snow leaves the ski, as a share of what the simulation says, from how much is cut: 1
/// for a full throw.
fn effort(snow: f32) -> f32 {
    (0.3 + 0.7 * snow.max(0.).powf(0.4)).min(1.7)
}

/// Joins parcels thrown close together until `limit` bursts are left. Mass and
/// momentum stay, and what the joined parcels disagreed on becomes spread.
pub fn gather(items: impl Iterator<Item = (f64, Thrown)>, limit: usize) -> Vec<Burst> {
    let mut out: Vec<Burst> = Vec::new();
    let mut skis = Vec::new();
    for (time, thrown) in items {
        if thrown.parcel.mass <= 0. {
            continue;
        }
        let new = Burst::new(time, thrown);
        if !new.impact {
            skis.push(new);
            continue;
        }
        let full = out.len() >= limit;
        let gap = |o: &Burst| o.thrown.parcel.position.distance(thrown.parcel.position);
        let near = out
            .iter_mut()
            .min_by(|a, b| gap(a).total_cmp(&gap(b)))
            .filter(|o| full || gap(o) < 0.12);
        match near {
            Some(o) => join(o, &new),
            None => out.push(new),
        }
    }
    skis.extend(out);
    skis
}

fn join(into: &mut Burst, other: &Burst) {
    let (a, b): (Parcel, Parcel) = (into.thrown.parcel, other.thrown.parcel);
    let mass = a.mass + b.mass;
    let t = b.mass / mass;
    let apart = a.velocity.distance(b.velocity);
    into.spread =
        (into.spread.powi(2) * (1. - t) + (t * (1. - t)) * apart * apart + other.spread * t).sqrt();
    into.time += (other.time - into.time) * t;
    into.thrown.parcel = Parcel {
        position: a.position.lerp(b.position, t),
        velocity: a.velocity.lerp(b.velocity, t),
        mass,
        density: a.density + (b.density - a.density) * t,
        age: 0.,
    };
    if t > 0.5 {
        into.thrown.edge = other.thrown.edge;
        into.thrown.previous_edge = other.thrown.previous_edge;
    }
}

/// The snow both skis push out as they come down.
pub fn landing(s: &Snapshot, looks: &SprayLooks, hill: &dyn Terrain) -> Vec<Burst> {
    let speed = s.events.iter().fold(0., |most: f64, e| match e {
        SimEvent::Landing { speed } => most.max(*speed),
        _ => most,
    });
    let l = looks.landing;
    // There is no snow on top of a rail.
    if speed < l.least || s.mode == SkierMode::Crashed || s.grind.on {
        return Vec::new();
    }
    let mut out = Vec::new();
    for ski in s.skis.iter().filter(|ski| ski.attached) {
        let shape = SkiShape::preset(ski.preset.unwrap_or_default());
        let forward = ski.pose.q * DVec3::Z;
        let up = hill.surface(ski.pose.p.x, ski.pose.p.z).normal();
        let left = up.cross(forward).normalize_or(DVec3::X);
        let forward = left.cross(up);
        let along = s.velocity.dot(forward);
        for (side, part) in [1., -1.].iter().flat_map(|a| [(*a, 0), (*a, 1), (*a, 2)]) {
            // A tail-first landing can have both tips well above the snow.
            // Follow each edge of the bent ski, including its roll and twist.
            let span = (shape.wide_tail + shape.wide_tip) / 3.;
            let start = f64::from(part) * span - shape.wide_tail;
            let at = |along: f64| {
                let z = start + along * span;
                let (h, twist) = ski::sample(&ski.nodes, z);
                let x = side * shape.half_width(z);
                let p = ski
                    .pose
                    .point(DVec3::new(x * twist.cos(), h + x * twist.sin(), z));
                let snow = hill.height(p.x, p.z);
                (p.with_y(snow + 0.02), p.y - snow)
            };
            // Trim a partly lifted section at the point where even the
            // loose snow on top stops reaching it.
            const REACH: f64 = 0.075;
            let (middle, gap) = at(0.5);
            let contact = 1. - smoothstep(0.015, REACH, gap);
            if contact == 0. {
                continue;
            }
            let edge = [1., 0.].map(|end| {
                let (p, height) = at(end);
                if height > REACH {
                    middle.lerp(p, (REACH - gap) / (height - gap))
                } else {
                    p
                }
            });
            let snow = hill.appearance(middle.x, middle.z);
            let soft = f64::from(1. - snow.hardness.clamp(0., 1.)).powi(2);
            let deep = (l.depth * speed * soft).min(0.3);
            let width = 2. * shape.half_width(start + 0.5 * span);
            let mass = deep * edge[0].distance(edge[1]) * width * contact * f64::from(snow.density);
            let reach = 0.8 + 0.2 * f64::from(part);
            let velocity = left * (side * l.out * speed * reach)
                + up * (l.up * speed * reach * (0.4 + 0.6 * soft))
                + forward * (0.45 * along);
            out.push(Burst {
                time: s.time,
                thrown: Thrown {
                    parcel: Parcel {
                        position: middle,
                        velocity,
                        mass,
                        density: f64::from(snow.density),
                        age: 0.,
                    },
                    edge,
                    previous_edge: edge,
                    span: 0.03,
                },
                spread: 0.12 * speed,
                impact: false,
                fresh: 0.,
                matter: Matter::Ground,
            });
        }
    }
    out
}

/// A tile of loose snow, `SIDE` texels wide, for the soft body of the spray.
/// Channels: threads along the way it flies, the order in which fine specks go when it thins out,
/// and the way the threads face across and down the tile, 0.5 for flat.
pub const SIDE: usize = 256;

pub fn crumbs() -> Vec<Vec<[u8; 4]>> {
    let hash = |x: i64, y: i64, k: u32| {
        let n = (x as u32)
            .wrapping_mul(0x9e37_79b1)
            .wrapping_add((y as u32).wrapping_mul(0x85eb_ca77))
            .wrapping_add(k.wrapping_mul(0xc2b2_ae3d));
        let n = (n ^ (n >> 15)).wrapping_mul(0x2c1b_3c6d);
        let n = (n ^ (n >> 12)).wrapping_mul(0x297a_2d39);
        ((n ^ (n >> 15)) >> 8) as f32 / 16_777_216.
    };
    // The nearest of `cells` × `cells` scattered specks: distance and identity.
    let speck = |u: f32, v: f32, cells: i64, k: u32| {
        let (x, y) = (u * cells as f32, v * cells as f32);
        let (i, j) = (x.floor() as i64, y.floor() as i64);
        let mut best = (9f32, 0f32);
        for b in j - 1..=j + 1 {
            for a in i - 1..=i + 1 {
                let (wa, wb) = (a.rem_euclid(cells), b.rem_euclid(cells));
                let dx = a as f32 + hash(wa, wb, k) - x;
                let dy = b as f32 + hash(wa, wb, k + 1) - y;
                let d = dx.hypot(dy);
                if d < best.0 {
                    best = (d, hash(wa, wb, k + 2));
                }
            }
        }
        best
    };
    // Smooth noise from 0 to 1 with so many cells across and down.
    let wave = |u: f32, v: f32, [a, b]: [i64; 2], k: u32| {
        let (x, y) = (u * a as f32, v * b as f32);
        let (i, j) = (x.floor(), y.floor());
        let ease = |t: f32| t * t * (3. - 2. * t);
        let (s, t) = (ease(x - i), ease(y - j));
        let at = |di: i64, dj: i64| {
            hash(
                (i as i64 + di).rem_euclid(a),
                (j as i64 + dj).rem_euclid(b),
                k,
            )
        };
        let (top, low) = (
            at(0, 0) + (at(1, 0) - at(0, 0)) * s,
            at(0, 1) + (at(1, 1) - at(0, 1)) * s,
        );
        top + (low - top) * t
    };
    let mut level: Vec<Vec4> = (0..SIDE * SIDE)
        .map(|i| {
            let u = (i % SIDE) as f32 / SIDE as f32;
            let v = (i / SIDE) as f32 / SIDE as f32;
            // Threads of snow that flew together, long across the tile, fine down it and never
            // quite straight, with loose lumps in them.
            let bent = v + 0.10 * wave(u, v, [5, 3], 70) + 0.03 * wave(u, v, [13, 7], 71);
            let threads = [(3, 8, 0.27), (4, 19, 0.22), (7, 43, 0.11)];
            let lumps = [(13, 4, 0.20), (27, 9, 0.13), (57, 19, 0.07)];
            let billow = threads
                .iter()
                .chain(&lumps)
                .enumerate()
                .map(|(k, (a, b, w))| w * wave(u, bent, [*a, *b], 60 + k as u32))
                .sum();
            // Big specks among small ones. Their middles go last.
            let (big, one) = speck(u, v, 41, 20);
            let (small, two) = speck(u, v, 83, 30);
            let order = if big < 0.30 + 0.25 * one {
                0.35 * one + 0.75 - 0.8 * big
            } else {
                0.6 * two + 0.35 - 0.6 * small
            };
            Vec4::new(billow, order, 0.5, 0.5)
        })
        .collect();
    // Even out the first two, so that a share of 0.3 covers 0.3 of the area.
    for channel in 0..2 {
        let mut order: Vec<usize> = (0..level.len()).collect();
        order.sort_by(|a, b| level[*a][channel].total_cmp(&level[*b][channel]));
        for (rank, i) in order.into_iter().enumerate() {
            level[i][channel] = rank as f32 / (SIDE * SIDE) as f32;
        }
    }
    let height = |x: usize, y: usize| level[(y % SIDE) * SIDE + x % SIDE].x;
    let facing: Vec<[f32; 2]> = (0..SIDE * SIDE)
        .map(|i| {
            let (x, y) = (i % SIDE + SIDE, i / SIDE + SIDE);
            let across = height(x - 2, y) - height(x + 2, y);
            let down = height(x, y - 2) - height(x, y + 2);
            [across, down].map(|d| 0.5 + 1.6 * d)
        })
        .collect();
    for (texel, [across, down]) in level.iter_mut().zip(facing) {
        (texel.z, texel.w) = (across, down);
    }
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    let mut side = SIDE;
    let mut out = Vec::new();
    while side >= 8 {
        out.push(
            level
                .iter()
                .map(|v| [byte(v.x), byte(v.y), byte(v.z), byte(v.w)])
                .collect(),
        );
        let half = side / 2;
        level = (0..half * half)
            .map(|i| {
                let (x, y) = (i % half * 2, i / half * 2);
                (level[y * side + x]
                    + level[y * side + x + 1]
                    + level[(y + 1) * side + x]
                    + level[(y + 1) * side + x + 1])
                    * 0.25
            })
            .collect();
        side = half;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use firn_sim::test_hill::{Lane, TestHill};

    fn blow(x: f64, velocity: DVec3, mass: f64) -> (f64, Thrown) {
        let position = DVec3::X * x;
        let thrown = Thrown {
            parcel: Parcel {
                position,
                velocity,
                mass,
                density: 100.,
                age: 0.,
            },
            edge: [position, position + DVec3::Z * 0.1],
            previous_edge: [position, position + DVec3::Z * 0.1],
            span: 0.004,
        };
        (1., thrown)
    }

    #[test]
    fn every_kind_of_snow_flies_in_its_own_way() {
        let looks = SprayLooks::default();
        // How much a full throw covers with its soft body.
        let cloud = |l: &Look| l.body * l.puff * l.puff * l.dense;
        // Powder is a big soft body and leaves fine dust. Firm snow has none.
        assert!(looks.powder.dust > 0.);
        for firm in [looks.groomed, looks.ice, looks.wet] {
            assert_eq!(firm.dust, 0.);
            assert!(firm.air > looks.powder.air, "firm grains fly further");
            assert!(cloud(&firm) < 0.25 * cloud(&looks.powder) && firm.rise < looks.powder.rise);
        }
        // Ice is a thin short scrape that flashes.
        assert!(cloud(&looks.ice) < 0.25 * cloud(&looks.groomed));
        assert!(looks.ice.hold < looks.groomed.hold);
        assert!(looks.ice.glitter > looks.groomed.glitter);
        assert!(looks.crust.clods > looks.powder.clods, "crust breaks up");
        assert!(looks.wet.wet > 0.5 && looks.wet.clods > looks.groomed.clods);
        for kind in SurfaceKind::ALL {
            let l = looks.of(kind);
            let shares = l.body + l.clods + l.dust;
            assert!(shares < 1., "{kind:?} has no grains");
            // Longer than this and it hangs like smoke.
            assert!(l.life <= 1. && l.hold < 0.8, "{kind:?}");
            // The player called hard white flakes goofy: solid pieces stay small and few.
            assert!(l.clod <= 0.01 && l.clods < 0.15, "{kind:?}");
        }
    }

    #[test]
    fn packed_snow_below_the_powder_flies_like_packed_snow() {
        let looks = SprayLooks::default();
        let hill = TestHill::default();
        let snow = hill.appearance(Lane::Powder.centre(), 200.);
        let (fresh, packed) = (looks.blend(&snow, 80.), looks.blend(&snow, 420.));
        assert!(fresh.dust > 0.02);
        assert!(packed.dust < 0.01 && packed.air > fresh.air);
    }

    #[test]
    fn a_fall_throws_snow_only_where_the_face_has_cover() {
        use firn_sim::snow::{SnowColumn, SnowPreset, SnowTuning};
        use firn_sim::test_hill::Plane;

        let looks = SprayLooks::default();
        let (_, thrown) = blow(0., DVec3::Y * 6., 0.2);
        let burst = Burst::new(1., thrown);
        let seed = |column: &SnowColumn| {
            let hill = Plane::new(69., column, &SnowTuning::default());
            burst.seed(&looks, &hill)
        };
        assert!(seed(&SnowColumn::default()).is_none());
        let powder = SnowPreset::ColdPowder;
        let thin = seed(&powder.column(0.02)).unwrap()[1].w;
        let deep = seed(&powder.column(0.50)).unwrap()[1].w;
        assert!(thin > 0. && thin < deep);
        assert_eq!(deep, 1.);
    }

    #[test]
    fn blows_of_a_fall_join_without_losing_snow_or_push() {
        let blows: Vec<_> = (0..180)
            .map(|i| {
                let i = f64::from(i);
                blow(i * 0.03, DVec3::new(i.sin(), 2., i.cos()), 0.01 + 0.001 * i)
            })
            .collect();
        let sum = |all: &[Thrown]| {
            let mass: f64 = all.iter().map(|t| t.parcel.mass).sum();
            let push: DVec3 = all.iter().map(|t| t.parcel.velocity * t.parcel.mass).sum();
            (mass, push)
        };
        let joined = gather(blows.iter().copied(), FRAME_LIMIT);
        assert!(joined.len() <= FRAME_LIMIT, "{}", joined.len());
        assert!(
            joined.iter().any(|b| b.spread > 0.3),
            "the disorder is kept"
        );
        let before = sum(&blows.iter().map(|b| b.1).collect::<Vec<_>>());
        let after = sum(&joined.iter().map(|b| b.thrown).collect::<Vec<_>>());
        assert!((before.0 - after.0).abs() < 1e-9);
        assert!((before.1 - after.1).length() < 1e-9);
    }

    #[test]
    fn a_landing_only_kicks_snow_from_edges_in_reach() {
        let hill = TestHill::default();
        let looks = SprayLooks::default();
        let mut s = Snapshot::default();
        let x = Lane::Powder.centre();
        let z = 200.;
        for ski in &mut s.skis {
            ski.attached = true;
            ski.pose.p = DVec3::new(x, hill.height(x, z), z);
            ski.pose.q = glam::DQuat::from_rotation_arc(DVec3::Y, hill.surface(x, z).normal());
        }
        s.events = vec![SimEvent::Landing { speed: 5. }];
        let mass = |s: &Snapshot| {
            landing(s, &looks, &hill)
                .iter()
                .map(|b| b.thrown.parcel.mass)
                .sum::<f64>()
        };
        let both = mass(&s);
        assert!(both > 0.);
        s.skis[1].pose.p.y += 0.35;
        let one = mass(&s);
        assert!(
            (2. * one - both).abs() < 1e-6,
            "one ski {one} kg, both {both} kg"
        );
        s.skis[0].pose.q *= glam::DQuat::from_rotation_x(-0.32);
        let tail = landing(&s, &looks, &hill);
        assert!(!tail.is_empty() && tail.iter().all(|b| b.thrown.parcel.position.z <= z + 0.1));
        // A gentler tilt leaves the middle of the forward section in
        // reach, but the raised end must not draw a line of spray.
        s.skis[0].pose.q *= glam::DQuat::from_rotation_x(0.20);
        let front = landing(&s, &looks, &hill)
            .into_iter()
            .flat_map(|b| b.thrown.edge)
            .map(|p| (s.skis[0].pose.q.conjugate() * (p - s.skis[0].pose.p)).z)
            .fold(0., f64::max);
        assert!((0.50..0.69).contains(&front), "spray ends at {front} m");
    }

    #[test]
    fn a_landing_throws_to_both_sides_and_more_from_deep_snow() {
        let hill = TestHill::default();
        let looks = SprayLooks::default();
        let land_on = |lane: Lane, speed: f64, rail: bool| {
            let mut s = Snapshot::default();
            s.grind.on = rail;
            for ski in &mut s.skis {
                ski.attached = true;
                ski.pose.p = DVec3::new(lane.centre(), 0., 200.);
            }
            s.events = vec![SimEvent::Landing { speed }];
            landing(&s, &looks, &hill)
        };
        let land = |lane, speed| land_on(lane, speed, false);
        assert!(land_on(Lane::Powder, 6., true).is_empty(), "off a rail");
        let mass = |b: &[Burst]| b.iter().map(|b| b.thrown.parcel.mass).sum::<f64>();
        let hard = land(Lane::Powder, 6.);
        let to = |sign: f64| hard.iter().any(|b| b.thrown.parcel.velocity.x * sign > 1.);
        assert!(to(1.) && to(-1.), "both sides");
        assert!(hard.iter().all(|b| b.thrown.parcel.velocity.y > 0.));
        assert!(mass(&hard) > 1.5 * mass(&land(Lane::Powder, 3.)));
        assert!(mass(&hard) > 5. * mass(&land(Lane::Ice, 6.)));
        assert!(
            land(Lane::Powder, 0.4).is_empty(),
            "a small hop shows nothing"
        );
    }

    /// The player's straight runs left two feathery strips behind the skis.
    #[test]
    fn a_ski_that_runs_straight_throws_little() {
        let looks = SprayLooks::default();
        let hill = TestHill::default();
        let load = |aside: f64| {
            let at = DVec3::new(Lane::Powder.centre(), 0., 200.);
            let n = hill.surface(at.x, at.z).normal();
            let forward = DVec3::X.cross(n);
            let edge = [at + forward * 0.8, at];
            let (_, mut thrown) = blow(0., forward * 5.7 + DVec3::X * aside + n * 1.4, 0.4);
            (thrown.edge, thrown.previous_edge, thrown.span) = (edge, edge, 0.014);
            let seed = Burst::new(1., thrown).seed(&looks, &hill).unwrap();
            seed[1].w.powi(2)
        };
        // Sideways speed at 15 m/s without slip, and with 4 m/s of it.
        let (straight, turning) = (load(0.83), load(4.1));
        assert!(straight < 0.15 * turning, "{straight} of {turning}");
    }

    #[test]
    fn the_carried_spray_follows_the_recorded_sweep_in_either_direction() {
        let looks = SprayLooks::default();
        let hill = TestHill::default();
        let at = DVec3::new(Lane::Powder.centre(), 0., 200.);
        let n = hill.surface(at.x, at.z).normal();
        let forward = DVec3::X.cross(n).normalize();
        let edge = [at + forward * 0.25, at];
        let kind = |thrown| Burst::new(1., thrown).seed(&looks, &hill).unwrap()[3].w;
        for speed in [15., -15.] {
            let run = forward * speed;
            let (_, mut thrown) = blow(0., run * 0.95 + n * 2., 0.02);
            thrown.edge = edge;
            thrown.previous_edge = edge.map(|p| p - run * 0.014);
            assert_eq!(kind(thrown), 1.); // body impact
            thrown.span = 0.014;
            assert_eq!(kind(thrown), -1.);
            let mut ordinary = thrown;
            ordinary.parcel.velocity = run * 0.38 + n * 2.;
            assert_eq!(kind(ordinary), 0.);
            ordinary = thrown;
            ordinary.parcel.density = 300.;
            assert_eq!(kind(ordinary), 0.);
            for gap in [0., 3.] {
                thrown.previous_edge = edge.map(|p| p - forward * gap);
                assert_eq!(kind(thrown), 0.);
            }
        }
    }

    /// The shader asks for a share of the specks and must get that share, or
    /// thin snow turns solid.
    #[test]
    fn a_share_of_the_crumbs_is_that_share_of_the_area() {
        let tile = &crumbs()[0];
        for share in [0.1, 0.35, 0.8] {
            let kept = tile
                .iter()
                .filter(|t| f32::from(t[1]) >= 255. * (1. - share));
            let got = kept.count() as f32 / tile.len() as f32;
            assert!((got - share).abs() < 0.01, "{got} for {share}");
        }
    }
}
