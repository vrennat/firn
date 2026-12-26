//! A cut through new snow on a steep face can peel off a few metres of
//! the surface. Three fingers share the release. They can't start another.
use super::{CELL, Marks, SkiMark, SnowTiles, SurfaceDesc, SurfaceKind};
use crate::{
    math::{G, PI, clamp, fabs, fmax, fmin, sin},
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
    // How deep a skin the cut broke free, from a light turn to a hard impact.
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

fn loose(s: SurfaceDesc) -> bool {
    s.weight(SurfaceKind::Powder) > 0.62 && s.density < 190. && s.depth > 0.06 && s.wetness < 0.02
}

fn trigger(s: &Snapshot) -> Option<(DVec3, f64)> {
    for event in &s.events {
        match *event {
            SimEvent::Landing { speed } if speed > 1.6 => {
                return Some((s.skis[0].pose.p, clamp(speed / 3., 0., 1.)));
            }
            SimEvent::BodyImpact { position, speed } if speed > 1.8 => {
                return Some((position, clamp(speed / 4., 0., 1.)));
            }
            SimEvent::Crash { .. } => return Some((s.com, 1.)),
            _ => {}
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
        // Only the closest pair share a stream. Attraction to two
        // neighbours would lock the entire sheet into one point.
        let mut closest = 0.41;
        let mut pair = None;
        for i in 1..FINGERS {
            let b = self.fingers[i];
            for (j, a) in self.fingers[..i].iter().enumerate() {
                let d = b.position.distance(a.position);
                if a.mass > 0. && b.mass > 0. && a.spilled + b.spilled == 0 && d < closest {
                    closest = d;
                    pair = Some((j, i));
                }
            }
        }
        if let Some((j, i)) = pair {
            let (earlier, later) = self.fingers.split_at_mut(i);
            let (a, b) = (&mut earlier[j], &mut later[0]);
            let share = a.mass / (a.mass + b.mass);
            let pull = (b.velocity - a.velocity + (b.position - a.position) * 3.)
                * (0.24 * (1. - closest / 0.41));
            a.velocity += pull * (1. - share);
            b.velocity -= pull * share;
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
            let n = hill.surface(at.x, at.z).normal();
            // 35–51 degrees. Steeper ground rarely holds a continuous layer.
            if !(0.63..=0.8192).contains(&n.y) || !loose(hill.appearance(at.x, at.z)) {
                return;
            }
            let along = (-DVec3::Y).reject_from(n).normalize();
            let side = DVec3::Y.cross(along).normalize();
            for i in 0..FINGERS {
                let spread = i as f64 - 1.;
                let p = at + spread * side * 0.58;
                let snow = hill.appearance(p.x, p.z);
                if !loose(snow) {
                    continue;
                }
                // A slash pushes the loose skin out from its downhill
                // edge. After that gravity and the ground steer the head.
                let kick = 1.8 + 1.5 * strength + clamp(s.velocity.dot(along) * 0.46, 0., 3.9);
                let mut f = Finger {
                    strength,
                    position: p.with_y(hill.height(p.x, p.z)),
                    velocity: along * (kick + 0.55 * spread)
                        + side
                            * ((match i {
                                0 => -1.05,
                                1 => 0.38,
                                _ => 0.14,
                            }) + clamp(s.velocity.dot(side) * 0.25, -2., 2.)),
                    ..Default::default()
                };
                f.cut(
                    self,
                    marks,
                    i,
                    snow,
                    0.39 + 0.18 * strength,
                    0.034 + 0.04 * strength,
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
            f.mass += self.scour(m);
        } else {
            let mass = -f64::from(m.depth[0])
                * DEBRIS
                * PI
                * f64::from(m.half_width)
                * f64::from(m.half_width);
            self.fan(m, mass);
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
            self.deposit(q.x, q.z, mass * 0.12, r * 0.34, DEBRIS);
        }
    }

    /// Only take the unbroken skin. Overlapping footprints cannot keep
    /// mining the same cells, or cut through an existing ski trench.
    fn scour(&mut self, mark: &SkiMark) -> f64 {
        let r = f64::from(mark.half_width);
        let n = (r / CELL) as i32;
        let mut mass = 0.;
        for j in -n..=n {
            for i in -n..=n {
                let x = i as f64 * CELL;
                let z = j as f64 * CELL;
                let w = 1. - (x * x + z * z) / (r * r);
                if w <= 0. {
                    continue;
                }
                let depth = mark.depth[0] * (w * w) as f32;
                self.edit(mark.position.x + x, mark.position.z + z, |c| {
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
        mass
    }
}

impl Finger {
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
        let friction = G * (0.49 + 0.045 * roll) * n.y + 0.052 * speed * speed;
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
        self.since_cut += to.distance(p);
        let snow = hill.appearance(to.x, to.z);
        let end = self.age > 3.25 + i as f64 * 0.28
            || speed < 0.65
            || !loose(snow)
            || !hill.bounds().contains(to.x, to.z);
        if self.spilled > 0 || end {
            // Leave a widening fan as the head slows. Split the load so
            // even the last few kilos don't become a single hard bump.
            self.velocity *= 0.95;
            if self.since_cut >= 0.31 || speed < 0.75 || self.spilled == 0 {
                self.since_cut = 0.;
                let mass = self.mass / f64::from(6 - self.spilled);
                let radius = 0.60 + f64::from(self.spilled) * 0.085;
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
            let radius =
                0.36 + 0.22 * self.strength + 0.09 * sin(self.age * 5. + i as f64) + 0.075 * roll;
            let depth = (0.009 + 0.046 * self.strength + 0.006 * roll) / (1. + self.mass * 0.042);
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
        assert!(release(&hill, &s) > 0.);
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
        let mut s = landing();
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
        assert!(fabs(tiles.net_mass()) < 1e-5);
    }

    #[test]
    #[ignore = "measures 16 ticks at a time in release"]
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
