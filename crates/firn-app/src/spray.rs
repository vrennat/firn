//! What thrown snow looks like: turns the simulation's parcels into the seeds
//! that the particle shader spreads into sheets, clumps, grains and crystals.
//!
//! The simulation decides how much snow flies, from where and how fast. Here
//! only the kind of snow under the ski picks the shape of the spray.

use firn_sim::{
    snapshot::{SimEvent, SkierMode, Snapshot},
    snow::{Parcel, SURFACE_KINDS, SurfaceDesc, SurfaceKind, Thrown},
    terrain::Terrain,
};
use glam::{DVec3, Vec3, Vec4};
use serde::{Deserialize, Serialize};

/// Seeds one drawn frame may add. A tumbling body throws hundreds of parcels a
/// frame, which would push the rest of its own burst out of the buffer.
pub const FRAME_LIMIT: usize = 14;

/// The spray of one kind of snow. `data/spray.ron` explains the fields.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub sheet: f32,
    pub clumps: f32,
    pub veil: f32,
    pub lump: f32,
    pub crumble: f32,
    pub clump: f32,
    pub grain: f32,
    pub air: f32,
    pub fan: f32,
    pub rise: f32,
    pub scatter: f32,
    pub glitter: f32,
    pub wet: f32,
    pub full: f32,
    pub life: f32,
}

impl Look {
    fn add(&mut self, o: &Self, w: f32) {
        let sum = |a: &mut f32, b: f32| *a += b * w;
        sum(&mut self.sheet, o.sheet);
        sum(&mut self.clumps, o.clumps);
        sum(&mut self.veil, o.veil);
        sum(&mut self.lump, o.lump);
        sum(&mut self.crumble, o.crumble);
        sum(&mut self.clump, o.clump);
        sum(&mut self.grain, o.grain);
        sum(&mut self.air, o.air);
        sum(&mut self.fan, o.fan);
        sum(&mut self.rise, o.rise);
        sum(&mut self.scatter, o.scatter);
        sum(&mut self.glitter, o.glitter);
        sum(&mut self.wet, o.wet);
        sum(&mut self.full, o.full);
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
        }
    }

    pub fn seed(&self, looks: &SprayLooks, hill: &dyn Terrain) -> Seed {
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
        let l = looks.blend(&hill.appearance(middle.x, middle.z), parcel.density);
        let load = parcel.mass as f32 / l.full.max(1e-6);
        let v3 = |p: DVec3| (p + lift).as_vec3();
        [
            v3(edge[0]).extend(self.time as f32),
            v3(edge[1]).extend(load.sqrt().min(1.)),
            v3(before[0]).extend(span as f32),
            v3(before[1]).extend(f32::from(self.impact)),
            // A heavy load makes the sheet thicker once all copies are in use.
            parcel
                .velocity
                .as_vec3()
                .extend(load.cbrt().clamp(0.55, 1.6)),
            Vec4::new(
                l.sheet,
                l.sheet + l.clumps,
                l.sheet + l.clumps + l.veil,
                l.lump,
            ),
            Vec4::new(l.crumble, l.clump, l.grain, l.air),
            Vec4::new(l.fan, l.rise, l.scatter, l.glitter),
            Vec4::new(l.wet, l.life, self.spread as f32, 0.),
            hill.surface(middle.x, middle.z)
                .normal()
                .as_vec3()
                .extend(0.),
        ]
    }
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
        let forward = ski.pose.q * DVec3::Z;
        let up = hill.surface(ski.pose.p.x, ski.pose.p.z).normal();
        let left = up.cross(forward).normalize_or(DVec3::X);
        let forward = left.cross(up);
        let along = s.velocity.dot(forward);
        for (side, part) in [1., -1.].iter().flat_map(|a| [(*a, 0), (*a, 1), (*a, 2)]) {
            // Tail, boot and tip. The tip throws furthest.
            let at = |k: f64| {
                let mut p = ski.pose.p + forward * (k * 0.55 - 0.85) + left * (side * 0.06);
                p.y = hill.height(p.x, p.z) + 0.02;
                p
            };
            let edge = [at(f64::from(part) + 1.), at(f64::from(part))];
            let middle = (edge[0] + edge[1]) * 0.5;
            let snow = hill.appearance(middle.x, middle.z);
            let soft = f64::from(1. - snow.hardness.clamp(0., 1.)).powi(2);
            let deep = (l.depth * speed * soft).min(0.3);
            let mass = deep * 0.55 * 0.12 * f64::from(snow.density);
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
            });
        }
    }
    out
}

/// A tile of crumbled snow, `SIDE` texels wide. The shader cuts every lump and
/// clump out of it. Channels: how densely snow gathers, the order in which the
/// specks go when it thins out, each speck's own brightness, and fine relief.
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
    // Smooth noise with `cells` bumps across the tile.
    let noise = |u: f32, v: f32, cells: i64, k: u32| {
        let (x, y) = (u * cells as f32, v * cells as f32);
        let (i, j) = (x.floor() as i64, y.floor() as i64);
        let ease = |t: f32| t * t * (3. - 2. * t);
        let (s, t) = (ease(x - i as f32), ease(y - j as f32));
        let at = |a: i64, b: i64| hash(a.rem_euclid(cells), b.rem_euclid(cells), k);
        let top = at(i, j) + (at(i + 1, j) - at(i, j)) * s;
        let low = at(i, j + 1) + (at(i + 1, j + 1) - at(i, j + 1)) * s;
        top + (low - top) * t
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
    let mut level: Vec<Vec4> = (0..SIDE * SIDE)
        .map(|i| {
            let u = (i % SIDE) as f32 / SIDE as f32;
            let v = (i / SIDE) as f32 / SIDE as f32;
            let gather = [(5, 0.4), (11, 0.28), (23, 0.2), (47, 0.12)]
                .iter()
                .enumerate()
                .map(|(k, (cells, w))| w * noise(u, v, *cells, 3 + k as u32))
                .sum();
            // Big specks among small ones. Their middles go last.
            let (big, one) = speck(u, v, 41, 20);
            let (small, two) = speck(u, v, 83, 30);
            let (order, own) = if big < 0.30 + 0.25 * one {
                (0.35 * one + 0.75 - 0.8 * big, one)
            } else {
                (0.6 * two + 0.35 - 0.6 * small, two)
            };
            Vec4::new(gather, order, own, noise(u, v, 61, 41))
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

/// Wind as the shader wants it: level, and never quite still.
pub fn breeze(wind: DVec3, least: f32) -> Vec3 {
    let level = Vec3::new(wind.x as f32, 0., wind.z as f32);
    if level.length() > 0.05 {
        level
    } else {
        Vec3::X * least
    }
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
        // Powder rolls off in lumps and leaves fine crystals. Firm snow has none.
        assert!(looks.powder.sheet > 0. && looks.powder.veil > 0.);
        for firm in [looks.groomed, looks.ice, looks.wet] {
            assert_eq!(firm.veil, 0.);
            assert!(firm.air > looks.powder.air, "firm grains fly further");
        }
        // Ice has no sheet at all, only splinters that flash.
        assert_eq!(looks.ice.sheet, 0.);
        assert!(looks.ice.glitter > looks.groomed.glitter);
        assert!(
            looks.crust.clump > looks.powder.clump,
            "crust breaks in plates"
        );
        assert!(looks.wet.wet > 0.5 && looks.wet.clumps > looks.groomed.clumps);
        for kind in SurfaceKind::ALL {
            let l = looks.of(kind);
            let shares = l.sheet + l.clumps + l.veil;
            assert!(shares < 1., "{kind:?} has no grains");
            // Longer than this and it hangs like smoke.
            assert!(l.life <= 1. && l.crumble < 0.8, "{kind:?}");
        }
    }

    #[test]
    fn packed_snow_below_the_powder_flies_like_packed_snow() {
        let looks = SprayLooks::default();
        let hill = TestHill::default();
        let snow = hill.appearance(Lane::Powder.centre(), 200.);
        let (fresh, packed) = (looks.blend(&snow, 80.), looks.blend(&snow, 420.));
        assert!(fresh.veil > 0.2);
        assert!(packed.veil < 0.02 && packed.air > fresh.air);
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
