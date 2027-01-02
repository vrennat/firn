//! The same small pieces in the mesh and under the skis.
use super::*;
use crate::course::fixtures::{Fixture, Paint, fixtures};
use firn_sim::terrain::{Contact, ContactKind::*};

/// The roots and broken limbs stick out past the ends and sides of a fallen log.
pub struct FallenLog {
    pub trunk: [DVec3; 2],
    pub roots: [DVec3; 7],
    pub limbs: [[DVec3; 2]; 6],
}

pub fn fallen_log() -> FallenLog {
    let mut rng = Pcg32::new(Model::Log as u64 * 31, 457);
    let trunk = [DVec3::new(-3.4, 0.25, 0.), DVec3::new(3.4, 0.22, 0.)];
    let roots = std::array::from_fn(|i| {
        let t = i as f64 * std::f64::consts::TAU / 7.;
        DVec3::new(
            -3.5 - rng.range(0.1, 0.5),
            0.25 + sin(t) * 0.9,
            cos(t) * 0.9,
        )
    });
    let limbs = std::array::from_fn(|i| {
        let from = trunk[0].lerp(trunk[1], 0.35 + 0.1 * i as f64);
        let side = if i % 2 == 0 { 1. } else { -1. };
        let tip = from + DVec3::new(0.3, rng.range(0.5, 1.1), side * rng.range(0.3, 0.9));
        [from, tip]
    });
    FallenLog {
        trunk,
        roots,
        limbs,
    }
}

/// Centre, half extents and yaw of each piece of broken crust, in model space.
/// Keep the layout independent of the random cuts made by the mesh builder.
pub fn lumps(shape: usize) -> [(DVec3, DVec3, f64); 7] {
    let mut rng = Pcg32::new(Model::Lumps as u64 * 31 + shape as u64, 457);
    std::array::from_fn(|i| {
        let big = if i < 2 { 1. } else { rng.range(0.25, 0.65) };
        let at = DVec3::new(rng.range(-4.5, 4.5), 0.12 * big, rng.range(-1.6, 1.6));
        let half = DVec3::new(rng.range(0.7, 1.3), 0.5, rng.range(0.5, 0.9)) * big;
        (at, half, rng.range(-1.5, 1.5))
    })
}

/// Loose rocks at the foot of a fin. Each has a separate centre and size.
pub fn scree(shape: usize) -> [(DVec3, DVec3); 8] {
    let mut rng = Pcg32::new(Model::Fin as u64 * 31 + shape as u64, 457);
    std::array::from_fn(|i| {
        let half = DVec3::new(rng.range(0.12, 0.27), rng.range(0.08, 0.22), 0.14);
        let x = rng.range(-0.63, 0.6);
        let z = rng.range(0.11, 0.25) * if i % 2 == 0 { 1. } else { -1. };
        (DVec3::new(x, half.y * 0.72, z), half)
    })
}

impl Thing {
    /// Slender parts and soft branches, in addition to any solid posts.
    pub(crate) fn contacts(&self, mut add: impl FnMut(Contact)) {
        let mut part = |kind, a: DVec3, b: DVec3, radius| {
            let mut piece = |a, b| {
                add(Contact {
                    axis: [self.point(a), self.point(b)],
                    radius: radius * self.size,
                    kind,
                })
            };
            // What is below the foot goes down with the slope. What is above stays.
            if a.y.min(b.y) < 0. && a.y.max(b.y) > 0. {
                let foot = (a.lerp(b, a.y / (a.y - b.y))).with_y(0.);
                piece(a, foot);
                piece(foot, b);
            } else {
                piece(a, b);
            }
        };
        let up = DVec3::Y;
        let shape_rng = |count| {
            let shape = self.variant as usize % count;
            Pcg32::new(self.model as u64 * 31 + shape as u64, 457)
        };
        match self.model {
            Model::OldPine => {
                let tree = trunk::pine(&mut shape_rng(trunk::PINES));
                for &[(a, r), (b, s)] in tree.spine[1..].array_windows() {
                    part(Barrier, a, b, (r + s) * 0.5);
                }
                for (joint, tip, _) in tree.arms {
                    let base = tree.spine[joint].0;
                    let bend = trunk::bend(base, tip);
                    part(Barrier, base, bend, 0.0115);
                    part(Barrier, bend, tip, 0.0075);
                }
            }
            Model::Birch => {
                for stem in trunk::birch(&mut shape_rng(trunk::BIRCHES)) {
                    part(Barrier, trunk::FORK, stem.knee, 0.0125);
                    part(Barrier, stem.knee, stem.split, 0.009);
                    part(Barrier, stem.split, stem.top, 0.005);
                }
            }
            Model::Sapling => part(Foliage, up * 0.08, up * 0.81, 0.16),
            Model::Bush => part(Foliage, up * 0.22, up * 0.61, 0.48),
            Model::Straw => part(Foliage, up * 0.18, DVec3::new(0.12, 0.58, 0.), 0.4),
            Model::Dwarf => {
                // The crown leans along +X. The lowest boughs spread across
                // it, close enough to the snow to catch just one ski.
                part(
                    Foliage,
                    DVec3::new(0.02, 0.22, 0.),
                    DVec3::new(0.5, 0.52, 0.),
                    0.48,
                );
                let p = DVec3::new(0.39, 0.2, 0.);
                let half = DVec3::Z * 0.32;
                part(Foliage, p - half, p + half, 0.27);
            }
            Model::Pole => part(Marker, DVec3::ZERO, up * 1.9, 0.035),
            Model::Log => {
                let log = fallen_log();
                for tip in log.roots {
                    part(Barrier, log.trunk[0], tip, 0.075);
                }
                for [base, tip] in log.limbs {
                    part(Foliage, base, tip, 0.035);
                }
            }
            Model::Lumps => {
                for (at, half, yaw) in lumps(self.variant as usize % 3) {
                    let end = DVec3::new(cos(yaw), 0., -sin(yaw)) * (half.x - half.y);
                    part(Crust, at - end, at + end, half.y);
                }
            }
            Model::Hut | Model::RimeHut => {
                let pole = DVec3::new(-3.9, 0., 1.6);
                part(Barrier, pole - up * 0.5, pole + up * 6.4, 0.055);
                let cloth = pole + up * 5.9;
                part(Marker, cloth, cloth + DVec3::new(-1.3, -0.16, 0.28), 0.35);
                let chimney = DVec3::new(1.9, 4., -0.9);
                part(Barrier, chimney, chimney + up, 0.45);
            }
            Model::Chalet | Model::Refuge => {
                // Leave the way underneath the balcony open.
                let (half, z, height) = if self.model == Model::Chalet {
                    (4.5, 4.95, 2.65)
                } else {
                    (6.7, 5.3, 3.)
                };
                let side = DVec3::X * half;
                for (y, inset, radius) in [(height, 0.15, 0.13), (height + 0.9, 0., 0.08)] {
                    let p = DVec3::new(0., y, z - inset);
                    part(Barrier, p - side, p + side, radius);
                }
                let mut chimney = |x, z, base, top, radius| {
                    part(
                        Barrier,
                        DVec3::new(x, base, z),
                        DVec3::new(x, top, z),
                        radius,
                    );
                };
                if self.model == Model::Chalet {
                    chimney(2.6, -1., 7., 8.5, 0.5);
                } else {
                    chimney(3.8, -1.2, 8.8, 10.9, 0.65);
                }
            }
            Model::Church => {
                let top = DVec3::new(-7., 0., 0.);
                part(Barrier, top + up * 18.8, top + up * 21.3, 0.44);
                part(Barrier, top + up * 21.4, top + up * 23.2, 0.065);
                let cross = top + up * 22.6;
                let half = DVec3::X * 0.45;
                part(Barrier, cross - half, cross + half, 0.065);
            }
            Model::Sign => {
                for (y, a, length) in SIGN_BOARDS {
                    let dir = DVec3::new(cos(a), 0., sin(a));
                    part(Barrier, up * y, up * y + dir * (length + 0.06), 0.14);
                }
            }
            Model::Lantern => {
                part(Barrier, up * 2.72, DVec3::new(0.72, 2.72, 0.), 0.06);
                part(
                    Barrier,
                    DVec3::new(0.66, 2.15, 0.),
                    DVec3::new(0.66, 2.45, 0.),
                    0.17,
                );
            }
            Model::PaperLantern => {
                part(Barrier, up * 1.9, DVec3::new(0.3, 2.25, 0.), 0.035);
                part(
                    Barrier,
                    DVec3::new(0.55, 1.78, 0.),
                    DVec3::new(0.55, 2., 0.),
                    0.24,
                );
            }
            Model::Mast => {
                for i in 0..3 {
                    let a = i as f64 * std::f64::consts::TAU / 3. + 0.5;
                    let d = DVec3::new(cos(a), 0., sin(a));
                    part(Barrier, up * 23. + d * 0.4, d * 12. - up * 1.5, 0.022);
                }
            }
            Model::Cross => {
                let half = DVec3::X * 0.93;
                part(Barrier, up * 3.76 - half, up * 3.76 + half, 0.17);
            }
            Model::Floodlight => {
                let half = DVec3::X * 1.37;
                part(Barrier, up * 9.15 - half, up * 9.15 + half, 0.1);
                for x in [-0.89, 0.89] {
                    let p = DVec3::new(x, 9.6, 0.);
                    let side = DVec3::X * 0.25;
                    part(Barrier, p - side, p + side, 0.42);
                }
            }
            Model::GondolaTower => {
                // The lower rungs stand proud of the tapered mast.
                let ladder = |x, y: f64| DVec3::new(x, y, 0.81 - 0.23 * y / 16.3);
                for x in [-0.20, 0.20] {
                    part(Barrier, ladder(x, 2.4), ladder(x, 15.8), 0.028);
                }
                for i in 0..=12 {
                    let y = 2.6 + 0.5 * f64::from(i);
                    part(Barrier, ladder(-0.20, y), ladder(0.20, y), 0.022);
                }
                let mid = up * 17.9;
                let half = DVec3::X * 3.4;
                part(Barrier, mid - half, mid + half, 0.34);
                for p in [mid - half, mid + half] {
                    let side = DVec3::Z * 1.95;
                    part(Barrier, p - side, p + side, 0.34);
                }
            }
            Model::WestDock => dock::contacts(|a, b, r| part(Barrier, a, b, r)),
            Model::EastDock => head::EAST_DOCK.contacts(|a, b, r| part(Barrier, a, b, r)),
            Model::Icehouse => head::ICEHOUSE.contacts(|a, b, r| part(Barrier, a, b, r)),
            Model::Crowbar => head::CROWBAR.contacts(|a, b, r| part(Barrier, a, b, r)),
            Model::CrowbarHut => hut::contacts(|a, b, r| part(Barrier, a, b, r)),
            Model::Sugarhouse => head::SUGARHOUSE.contacts(|a, b, r| part(Barrier, a, b, r)),
            Model::Station => {
                for (mid, size) in station_rails() {
                    let radius = size.x * 0.5;
                    let half = (size - DVec3::splat(size.x)) * 0.5;
                    part(Barrier, mid - half, mid + half, radius);
                }
                // The bullwheel and pitched roof leave room to ski underneath.
                for i in -4..=4 {
                    let x = STATION_POST * f64::from(i) / 4.;
                    let roof = DVec3::new(x, 6.88 - x.abs() * 1.15 / STATION_POST, 0.);
                    let half = DVec3::Z * 3.2;
                    part(Barrier, roof - half, roof + half, 0.32);
                    let p = DVec3::new(x, 4.63, 0.);
                    let side = DVec3::Z * (1.8 * 1.8 - x * x).sqrt();
                    part(Barrier, p - side, p + side, 0.28);
                }
                for side in [-1., 1.] {
                    let at = |x| DVec3::new(side * x, 4.63, -STATION_LEAD);
                    part(Barrier, at(1.7), at(3.4), 0.34);
                }
            }
            Model::Groomer => groomer::contacts(part),
            Model::Cabin => {
                part(Barrier, DVec3::ZERO, -up * 2., 0.08);
                part(Barrier, -up * 3.38, -up * 2.99, 1.1);
            }
            _ => {}
        }
    }
}

/// Height, angle in radians and plank length of each trail sign.
pub const SIGN_BOARDS: [(f64, f64, f64); 3] =
    [(2.45, 0.35, 1.2), (2.08, -0.5, 1.05), (1.7, 2.9, 0.9)];

impl Props {
    pub(super) fn place_contacts(&mut self, world: &World) {
        self.contact_bins.iter_mut().for_each(Vec::clear);
        self.reach = 0.;
        let mut add = |contact: Contact| {
            let [a, b] = contact.axis;
            let cell = bin(self.side, a.midpoint(b));
            self.reach = self
                .reach
                .max(contact.radius + 0.5 * (a - b).with_y(0.).length());
            self.contact_bins[cell].push(contact);
        };
        for thing in &self.things {
            thing.contacts(&mut add);
        }
        world.guard_switchyard(&mut add);
        fixtures(world, |fixture| match fixture {
            Fixture::Bar(a, b, radius, paint) => {
                // The flexible starting wand gives way.
                let kind = if matches!(paint, Paint::Wand) {
                    Marker
                } else {
                    Barrier
                };
                add(Contact {
                    kind,
                    axis: [a, b],
                    radius,
                });
            }
            Fixture::Panel([a, b, c, d], _) => {
                let rows = (a.distance(c) / 0.24).ceil().max(1.) as usize;
                for i in 0..rows {
                    let t = (i as f64 + 0.5) / rows as f64;
                    let axis = [a.lerp(c, t), b.lerp(d, t)];
                    add(Contact {
                        kind: Barrier,
                        axis,
                        radius: 0.12,
                    });
                }
            }
        });
        for rope in &self.ropes {
            for sign in [-1., 1.] {
                let mut points = rope.cable(sign);
                let mut a = points.next().unwrap();
                for b in points {
                    add(Contact {
                        kind: Barrier,
                        axis: [a, b],
                        radius: 0.03,
                    });
                    a = b;
                }
            }
        }
        for flag in world.mountain().markers() {
            let p = DVec3::new(flag.x, world.height(flag.x, flag.z), flag.z);
            let out = DVec3::new(flag.out.0, 0., flag.out.1);
            add(Contact {
                kind: Marker,
                axis: [p, p + DVec3::Y * 2.3],
                radius: 0.028,
            });
            let middle = p + DVec3::Y * 1.91;
            add(Contact {
                kind: Marker,
                axis: [middle, middle + out * 0.77],
                radius: 0.2,
            });
        }
    }

    pub(crate) fn add_finish_contacts(&mut self, goals: &[crate::FinishGoal]) {
        let mut add = |contact: Contact| {
            let [a, b] = contact.axis;
            let cell = bin(self.side, a.midpoint(b));
            self.reach = self
                .reach
                .max(contact.radius + 0.5 * (a - b).with_y(0.).length());
            self.contact_bins[cell].push(contact);
        };
        for goal in goals {
            let top_y = goal.beam_y + 1.4;
            for foot in [goal.left_foot, goal.right_foot] {
                let cap_y = foot.y + crate::finishes::PYLON_PLINTH_HEIGHT;
                add(Contact {
                    kind: Barrier,
                    axis: [foot - DVec3::Y * 0.5, DVec3::new(foot.x, cap_y, foot.z)],
                    radius: crate::finishes::PYLON_PLINTH_RADIUS,
                });
                add(Contact {
                    kind: Barrier,
                    axis: [
                        DVec3::new(foot.x, cap_y, foot.z),
                        DVec3::new(foot.x, top_y, foot.z),
                    ],
                    radius: crate::finishes::PYLON_RADIUS,
                });
            }
            for &[l, r] in &goal.approach {
                for foot in [l, r] {
                    add(Contact {
                        kind: Marker,
                        axis: [foot, foot + DVec3::Y * 3.4],
                        radius: 0.04,
                    });
                }
            }
        }
    }

    pub(crate) fn contacts(
        &self,
        x: f64,
        z: f64,
        r: f64,
        time: f64,
        visit: &mut dyn FnMut(Contact),
    ) {
        let p = DVec3::new(x, 0., z);
        for rope in &self.ropes {
            let along = rope.along();
            let d = p - rope.posts[0];
            let across = d.z * along.x - d.x * along.y;
            if (across.abs() - Rope::GAUGE).abs() > r + 1.5 {
                continue;
            }
            for t in rope.carriers(time) {
                if (t.position - p).with_y(0.).length_squared() < (r + 1.5).powi(2) {
                    t.contacts(&mut *visit);
                }
            }
        }
        for cell in self.cells(x, z, r + self.reach) {
            for c in &self.contact_bins[cell] {
                let [a, b] = c.axis;
                let d = (b - a).with_y(0.);
                let t = ((p - a).dot(d) / d.length_squared().max(1e-12)).clamp(0., 1.);
                if (p - a - t * d).with_y(0.).length_squared() <= (r + c.radius).powi(2) {
                    visit(*c);
                }
            }
        }
    }
}

impl Rope {
    const CABIN_SPEED: f64 = 5.5;

    fn cabin_offsets(&self, long: f64) -> impl Iterator<Item = f64> {
        let (spacing, lead) = self.cabins;
        (0..(long / spacing) as usize).map(move |i| i as f64 * spacing + lead)
    }

    /// Boarding to unloading in run seconds, for each uphill cabin on
    /// the line at time zero. Each repeats after one trip's duration.
    pub fn ascents(&self) -> impl Iterator<Item = std::ops::Range<f64>> + '_ {
        let long = self.length();
        self.cabin_offsets(long).map(move |at| {
            let start = -at / Self::CABIN_SPEED;
            start..start + long / Self::CABIN_SPEED
        })
    }

    /// The polyline of one cable, including sag.
    pub fn cable(&self, sign: f64) -> impl Iterator<Item = DVec3> + '_ {
        let along = self.along();
        let side = DVec3::new(-along.y, 0., along.x) * (sign * Self::GAUGE);
        let long = self.length();
        let steps = (long / 11.).ceil() as usize;
        let samples = (0..=steps).map(|k| self.point(k as f64 / steps as f64 * long));
        let line = gondola_line(&self.posts, samples);
        // Continue the fixed cable into the drive at either end. The
        // carriers still stop at the station posts, so travel is unchanged.
        let lead = DVec3::new(along.x, 0., along.y) * STATION_LEAD;
        std::iter::once(self.posts[0] - lead)
            .chain(line)
            .chain([self.posts[self.posts.len() - 1] + lead])
            .map(move |p| p + side)
    }

    /// Moving cabins share the run clock with the skier.
    pub fn carriers(&self, time: f64) -> impl Iterator<Item = Thing> + '_ {
        let long = self.length();
        let along = self.along();
        self.cabin_offsets(long)
            .flat_map(|at| [at, at])
            .enumerate()
            .map(move |(k, offset)| {
                let up = k % 2 == 0;
                let at = (offset + Self::CABIN_SPEED * time).rem_euclid(long);
                let at = if up { at } else { long - at };
                let front = if up { along } else { -along };
                let side = DVec2::new(-front.y, front.x);
                let p = self.point(at) + DVec3::new(side.x, 0., side.y) * Self::GAUGE;
                let swing = 0.05 * sin(time * 0.7 + k as f64);
                Thing::new(Model::Cabin, p, (front + side * swing).normalize(), 1., 0)
            })
    }
}
