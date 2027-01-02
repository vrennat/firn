//! What a tree has left. Only trees that shed need storing. The head of each
//! short chain is the latest release from that part of the tree. Looking
//! back down the chain lets the replay use the live wood, even on a seek.

use firn_sim::{
    math::Pcg32,
    sim::{Setup, Sim},
    snapshot::{RagdollBone, SkierMode, Snapshot},
    terrain::{Obstacle, ObstacleKind, Terrain},
};
use glam::{DVec3, Vec3Swizzles};
use std::collections::HashMap;

const G: f64 = 9.81;
const LEVEL: [f64; 3] = [0.21, 0.47, 0.75];
const SIDES: usize = 4;
const PARTS: usize = LEVEL.len() * SIDES;

fn side(p: DVec3) -> usize {
    usize::from(p.x < 0.) + 2 * usize::from(p.z < 0.)
}

fn key(tree: &Obstacle) -> u64 {
    (u64::from((tree.position.x as f32).to_bits()) << 32)
        | u64::from((tree.position.z as f32).to_bits())
}

fn carries(o: &Obstacle) -> bool {
    o.kind == ObstacleKind::Tree && o.is_whole()
}

/// One release, also for sound. Metres, seconds and kg. The fine dust
/// travels farther than the core and leaves no mark on the snow.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Release {
    pub time: f64,
    pub place: DVec3,
    pub height: f64,
    pub mass: f64,
    pub wind: DVec3,
    pub landing: DVec3,
    pub flight: f64,
    load: f32,
    previous: Option<usize>,
    snowfall: f32,
}

impl Release {
    pub fn at(&self, age: f64) -> DVec3 {
        self.place
            .lerp(self.landing, age / self.flight)
            .with_y(self.place.y - 0.5 * G * age * age)
    }
}

#[derive(Clone, Copy)]
struct Pending {
    tree: Obstacle,
    part: usize,
    time: f64,
    radial: DVec3,
}

#[derive(Default)]
pub(crate) struct Canopy {
    initial: f32,
    /// Most instances have never shed. Skip even the map lookup for
    /// variants we haven't encountered. Collisions only cost a lookup.
    seen: [u64; 32],
    start: usize,
    snow: Vec<f32>,
    trees: HashMap<u64, [Option<usize>; PARTS]>,
    pending: Vec<Pending>,
    releases: Vec<Release>,
    face: Vec<(f64, f32)>,
}

impl Canopy {
    pub fn new(setup: Setup, tick: u64) -> Self {
        Self {
            initial: 1. - setup.branch_loss,
            start: (tick / 250) as usize,
            snow: vec![0.],
            ..Self::default()
        }
    }

    pub fn through(&self, time: f64) -> &[Release] {
        &self.releases[..self.releases.partition_point(|r| r.time <= time)]
    }

    pub fn glass(&self, time: f64) -> f32 {
        let end = self.face.partition_point(|&(t, _)| t <= time);
        self.face[..end].last().map_or(0., |&(t, amount)| {
            let residual = amount * (-1.15 * (time - t) as f32).exp();
            if residual < 0.005 { 0. } else { residual }
        })
    }

    fn initial(&self, tree: &Obstacle) -> f32 {
        if tree.variant.is_multiple_of(13) {
            0.
        } else if self.snow.is_empty() {
            1.
        } else {
            self.initial
        }
    }
    fn snowfall(&self, time: f64) -> f32 {
        self.snow
            .get(((time * 4.) as usize).saturating_sub(self.start))
            .or(self.snow.last())
            .copied()
            .unwrap_or_default()
    }

    fn available(&self, tree: &Obstacle, part: usize) -> f32 {
        let now = self.snow.last().copied().unwrap_or_default();
        let last = self.trees.get(&key(tree)).and_then(|zones| zones[part]);
        last.map_or(self.initial(tree) + now, |i| {
            now - self.releases[i].snowfall
        })
        .min(1.)
    }

    fn shake(&mut self, tree: &Obstacle, part: usize, time: f64, radial: DVec3) {
        if !carries(tree) || self.available(tree, part) < 0.12 {
            return;
        }
        // Once a trunk shock or a falling load is on the way, another
        // contact must not pull the lower tiers forward in the sequence.
        if self
            .pending
            .iter()
            .any(|p| p.part == part && p.tree.position == tree.position)
        {
            return;
        }
        self.pending.push(Pending {
            tree: *tree,
            part,
            time,
            radial,
        });
    }

    fn trunk(&mut self, tree: &Obstacle, time: f64) {
        let mut rng = Pcg32::new(key(tree), 0x7472);
        for part in (0..PARTS).rev() {
            let a = rng.range(0.27, 1.3);
            let radial = DVec3::new(
                if part & 1 == 0 { a.cos() } else { -a.cos() },
                0.,
                if part & 2 == 0 { a.sin() } else { -a.sin() },
            );
            let delay = 0.35 * (2 - part / SIDES) as f64 + rng.range(0., 0.22);
            self.shake(tree, part, time + delay, radial);
        }
    }

    fn release(&mut self, p: Pending, hill: &dyn Terrain, setup: Setup, time: f64) {
        let Pending {
            tree, part, radial, ..
        } = p;
        let load = self.available(&tree, part);
        let band = part / SIDES;
        let mut rng = Pcg32::new(key(&tree), part as u64);
        // The root is on rock. A deep winter pack can bury the first
        // metre or two of branches. Shake the exposed part of this band.
        let foot = tree.position;
        let cover = hill.height(foot.x, foot.z) - foot.y;
        let y = (tree.height * (LEVEL[band] + rng.range(-0.06, 0.06)))
            .max(cover + 0.38)
            .min(tree.height * [0.33, 0.60, 0.93][band]);
        let radius = crate::models::branches(&tree, y);
        let at = tree.position + DVec3::Y * y + radial * radius * rng.range(0.52, 0.91);
        let wind = setup.air().over(hill, at, time);
        let v = radial * rng.range(0.15, 0.55) + wind * 0.055;
        let mut landing = at;
        for _ in 0..3 {
            let flight = (2. * (at.y - landing.y).max(0.) / G).sqrt();
            let spot = at + v * flight;
            landing = spot.with_y(hill.height(spot.x, spot.z));
        }
        let height = at.y - landing.y;
        if height < 0.06 {
            return;
        }
        let flight = (2. * height / G).sqrt();
        let mass = load as f64 * (0.48 + 0.95 * radius * radius).min(4.5);
        self.seen[(tree.variant as usize >> 6) & 31] |= 1 << (tree.variant & 63);
        let previous = self.trees.entry(key(&tree)).or_default()[part].replace(self.releases.len());
        self.releases.push(Release {
            time,
            place: at,
            mass,
            height,
            wind,
            landing,
            flight,
            load,
            previous,
            snowfall: self.snowfall(time),
        });
        if band > 0 {
            let lower = (tree.height * LEVEL[band - 1])
                .max(cover + 0.38)
                .min(tree.height * [0.33, 0.60][band - 1]);
            let dt = (2. * (y - lower) / G).sqrt();
            let from = at + v * dt - tree.position;
            if dt < flight && from.xz().length() < crate::models::branches(&tree, lower) {
                self.shake(
                    &tree,
                    (band - 1) * SIDES + side(from),
                    time + dt,
                    from.with_y(0.).normalize_or(radial),
                );
            }
        }
    }

    fn brush(&mut self, tree: &Obstacle, s: &Snapshot, head: DVec3) {
        let d = (tree.position - s.com).xz().length();
        if !carries(tree) || d > tree.height * 0.18 + 1.6 {
            return;
        }
        let speed = s.velocity.length();
        if speed < 0.8 {
            return;
        }
        let mut touch = |p: DVec3, reach: f64| {
            let from = p - tree.position;
            let radius = crate::models::branches(tree, from.y);
            if radius == 0. || from.xz().length() > radius + reach {
                return;
            }
            let band =
                usize::from(from.y > 0.34 * tree.height) + usize::from(from.y > 0.61 * tree.height);
            self.shake(
                tree,
                band * SIDES + side(from),
                s.time,
                from.with_y(0.).normalize_or(DVec3::X),
            );
        };
        touch(s.pelvis.p, 0.24);
        touch(s.upper.p, 0.26);
        touch(head, 0.16);
        for (i, hand) in [RagdollBone::HandL, RagdollBone::HandR]
            .into_iter()
            .enumerate()
        {
            let at = if s.mode == SkierMode::Crashed {
                s.ragdoll[hand as usize].p
            } else {
                s.upper.p + s.upper.left() * [0.53, -0.53][i] + s.upper.forward() * 0.32
                    - s.upper.up() * 0.21
            };
            touch(at, 0.11);
            let ski = &s.skis[i];
            if ski.attached {
                for node in ski.nodes.iter().step_by(ski.nodes.len() / 2) {
                    touch(ski.pose.point(DVec3::new(0., node.height, node.s)), 0.08);
                }
            }
        }
        let from = head - tree.position;
        let part = side(from) + SIDES * usize::from(from.y > 0.34 * tree.height);
        if speed > 6.
            && self.available(tree, part) > 0.65
            && from.y + 0.85 > tree.height * 0.12
            && from.y < tree.height * 0.5
            && from.xz().length() < crate::models::branches(tree, tree.height * 0.15) + 0.28
        {
            self.shake(
                tree,
                part,
                s.time + 0.05,
                from.with_y(0.).normalize_or(DVec3::X),
            );
        }
    }

    /// Stagger the checks across a quarter second. The wind and the coin
    /// toss are both functions of place and simulation tick, never the camera.
    fn weather(&mut self, hill: &dyn Terrain, setup: Setup, at: DVec3, tick: u64) {
        let air = setup.air();
        let time = tick as f64 * firn_sim::sim::TICK;
        let gusty = air.mean.length() * air.swell(time) > 4.;
        let sun = (1. - setup.sky.murk) * (1. - setup.sky.cloud);
        let group = (tick / 50) % 5;
        hill.forest(at.x, at.z, 44., &mut |tree| {
            if tree.variant as u64 % 5 != group || !carries(tree) {
                return;
            }
            let mut rng = Pcg32::new(key(tree) ^ setup.seed, tick);
            let toss = rng.unit();
            let mut radial =
                DVec3::new(rng.range(-1., 1.), 0., rng.range(-1., 1.)).normalize_or(DVec3::X);
            if toss > (0.00004 + 0.00024 * sun) {
                if !gusty {
                    return;
                }
                let wind = air.at(tree.position, time);
                let speed = wind.length();
                if speed < 12. {
                    return;
                }
                let rising = speed - air.at(tree.position, time - 0.25).length();
                if toss > 0.0005 * (speed - 12.) * rising.max(0.) {
                    return;
                }
                radial = (-wind).normalize_or(radial);
            }
            let band = (rng.unit() * 3.) as usize;
            self.shake(tree, band * SIDES + side(radial), time, radial);
        });
    }

    pub fn tick(&mut self, hill: &dyn Terrain, sim: &Sim) {
        let s = sim.snapshot();
        if let Some(tree) = sim.struck_tree
            && carries(&tree)
        {
            self.trunk(&tree, s.time);
        }
        for e in &s.events {
            if let firn_sim::snapshot::SimEvent::ObstacleHit {
                position,
                speed,
                rock: false,
            } = *e
                && speed > 2.8
            {
                hill.forest(position.x, position.z, 1., &mut |tree| {
                    if carries(tree)
                        && (position - tree.position).xz().length() < tree.radius + 0.32
                    {
                        self.trunk(tree, s.time);
                    }
                });
            }
        }
        if !s.tick.is_multiple_of(10) {
            return;
        }
        if s.tick.is_multiple_of(250) {
            // A continuous full snowfall reloads a bare crown in three minutes.
            let rate = sim.setup.weather(s.time).snow as f32;
            self.snow.push(self.snow.last().unwrap() + rate / 720.);
        }
        let head = if s.mode == SkierMode::Crashed {
            s.ragdoll[RagdollBone::Head as usize].p
        } else {
            s.upper.point(DVec3::new(0., 0.36, 0.04))
        };
        if s.velocity.length_squared() > 0.64 {
            hill.forest(s.com.x, s.com.z, 5., &mut |tree| self.brush(tree, s, head));
        }
        if s.tick.is_multiple_of(50) {
            for f in &sim.tiles.sluff.fingers {
                if f.mass < 0.2 {
                    continue;
                }
                hill.forest(f.position.x, f.position.z, 3., &mut |tree| {
                    let from = f.position - tree.position;
                    if carries(tree) && from.xz().length() < tree.height * 0.11 + 0.3 {
                        self.shake(
                            tree,
                            side(from),
                            s.time,
                            from.with_y(0.).normalize_or(DVec3::X),
                        );
                    }
                });
            }
            self.weather(hill, sim.setup, s.com, s.tick);
        }
        let mut i = 0;
        while i < self.pending.len() {
            if self.pending[i].time <= s.time {
                let p = self.pending.swap_remove(i);
                self.release(p, hill, sim.setup, s.time);
            } else {
                i += 1;
            }
        }
        for r in self.releases.iter().rev() {
            let age = s.time - r.time;
            if age > 4. {
                break;
            }
            if age > 0.045
                && age <= r.flight
                && r.place.y > head.y
                && r.at(age).distance_squared(head) < 0.32 * 0.32
            {
                let dt = self.face.last().map_or(1., |(t, _)| s.time - t);
                if dt > 0.12 {
                    self.face.push((
                        s.time,
                        (self.glass(s.time) + 0.42 * r.mass as f32).min(0.85),
                    ));
                }
                break;
            }
        }
    }
}

impl Canopy {
    /// The common case is one number for the whole tree. Only damaged
    /// crowns need the two words of six nibbles. The far card gets their
    /// area weighted mean (the bottom whorls are wider).
    pub fn crown(&self, o: &Obstacle, time: f64, card: bool) -> [f32; 2] {
        if o.kind != ObstacleKind::Tree {
            return [0.; 2];
        }
        let fresh = self.snowfall(time);
        let full = self.initial(o);
        let common = (full + fresh).min(1.);
        if self.seen[(o.variant as usize >> 6) & 31] & (1 << (o.variant & 63)) == 0 {
            return [1. - common, 0.];
        }
        let Some(slots) = self.trees.get(&key(o)) else {
            return [1. - common, 0.];
        };
        let mut packed = [0u32; 2];
        let mut mean = 0.;
        let mut disturbed = false;
        for (part, &last) in slots.iter().enumerate() {
            let mut slot = last;
            let mut load = common;
            let mut lift = load;
            while let Some(index) = slot {
                let e = &self.releases[index];
                let age = (time - e.time) as f32;
                if age >= 0. {
                    disturbed = true;
                    load = (fresh - e.snowfall).min(1.);
                    lift = load;
                    if age < 0.29 {
                        lift += (-5. * age).exp() * (16. * age).cos() * e.load;
                        load = load.max(lift * (1. - 12. * age).max(0.));
                    }
                    break;
                }
                slot = e.previous;
            }
            mean += load * [0.14, 0.08, 0.03][part / SIDES];
            // 0..10 full to bare, then five steps of overshoot.
            let state = ((1. - lift) * 10.).round().clamp(0., 15.) as u32;
            packed[part / 6] |= state << (4 * (part % 6));
        }
        if !disturbed {
            [1. - common, 0.]
        } else if card {
            [1. - mean, 0.]
        } else {
            [f32::from_bits(0x40000000 | packed[0]), packed[1] as f32]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use firn_sim::{ski::SkiPreset, test_hill::TestHill, weather::presets};
    use glam::DVec3;

    #[test]
    fn a_gust_shakes_some_snow_out_of_a_wood_and_a_breeze_none() {
        let world = firn_world::World::build(firn_world::home()).unwrap();
        // The thickest wood of the mountain.
        let trees = |x: f64, z: f64| {
            let mut n = 0;
            world.obstacles(x, z, 40., &mut |o| {
                n += usize::from(o.kind == ObstacleKind::Tree && o.is_whole());
            });
            n
        };
        let wood = (1..(world.size() / 100.) as usize)
            .flat_map(|i| (1..(world.size() / 100.) as usize).map(move |k| (i, k)))
            .map(|(i, k)| (i as f64 * 100., k as f64 * 100.))
            .max_by_key(|&(x, z)| trees(x, z))
            .map(|(x, z)| DVec3::new(x, world.height(x, z), z))
            .unwrap();
        let storm = Setup::in_weather(SkiPreset::Powder, &presets()[2]);
        let breeze = Setup {
            wind: storm.wind.normalize() * 3.,
            ..storm
        };
        for (setup, expected) in [(breeze, false), (storm, true)] {
            let mut canopy = Canopy::new(setup, 0);
            let mut falls = 0;
            for tick in (50..60_000).step_by(50) {
                canopy.weather(&world, setup, wood, tick);
                // The windward side is always against the wind. Exclude
                // spontaneous falls, which can be on either side.
                for p in canopy.pending.drain(..) {
                    let wind = setup.air().at(p.tree.position, p.time);
                    if p.radial.dot(wind.normalize()) < -0.999999999 {
                        falls += 1;
                    }
                }
            }

            assert_eq!(falls > 0, expected);
            assert!(falls < 500, "{falls}");
        }
    }

    #[test]
    fn releases_empty_one_sector_until_it_snows_and_survive_a_seek() {
        let hill = TestHill::new(&Default::default());
        let setup = Setup::default();
        for part in [0, 4, 8] {
            let mut canopy = Canopy {
                initial: 1.,
                snow: vec![0.; 10],
                ..Default::default()
            };
            let mut tree = Obstacle {
                kind: ObstacleKind::Tree,
                position: DVec3::new(20., 0., 20.),
                radius: 0.22,
                height: 10.,
                variant: 1,
            };
            tree.position.y = hill.height(20., 20.);
            let before = canopy.crown(&tree, 1., true);
            canopy.shake(&tree, part, 2., DVec3::X);
            let pending = canopy.pending.pop().unwrap();
            canopy.release(pending, &hill, setup, 2.);
            let e = canopy.releases[0];
            assert!((e.at(e.flight) - e.landing).length() < 1e-6);
            assert!(canopy.through(1.).is_empty());
            assert_eq!(before, canopy.crown(&tree, 1., true));
            assert_eq!(canopy.available(&tree, part), 0.);
            assert_eq!(canopy.available(&tree, part + 1), 1.);
            assert_eq!(canopy.pending.len(), usize::from(part > 0));
            canopy.pending.clear();
            canopy.shake(&tree, part, 62., DVec3::X);
            assert!(canopy.pending.is_empty());
            canopy.snow.push(0.25);
            assert_eq!(canopy.available(&tree, part), 0.25);
            assert_eq!(canopy.crown(&tree, 1., true), before);
        }
    }

    #[test]
    fn branches_start_loaded_after_calm_cold_snow() {
        for p in presets() {
            let load = 1. - Setup::in_weather(SkiPreset::Powder, &p).branch_loss;
            match p.name.as_str() {
                "Bluebird powder" => assert!(load > 0.9),
                "Spring corn" | "Boilerplate" | "Windblown" | "Heavy snowfall" => {
                    assert!(load < 0.6)
                }
                _ => assert!((0.0..=1.0).contains(&load)),
            }
        }
    }
}
