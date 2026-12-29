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
        let mut part = |kind, a, b, radius| {
            add(Contact {
                axis: [self.point(a), self.point(b)],
                radius: radius * self.size,
                kind,
            })
        };
        let up = DVec3::Y;
        match self.model {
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
            Model::SlatFence => {
                let half = DVec3::X * 1.47;
                for i in 0..3 {
                    let p = DVec3::new(0., 0.42 + 0.42 * i as f64, 0.06);
                    part(Barrier, p - half, p + half, 0.105);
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
            Model::SnowBridge => {
                let half = DVec3::X * 1.92;
                for i in 0..6 {
                    let y = 0.35 + 0.5 * i as f64;
                    let p = DVec3::new(0., y, -0.22 + 0.22 * y);
                    part(Barrier, p - half, p + half, 0.1);
                }
                for x in [-1.5, 1.5] {
                    part(
                        Barrier,
                        DVec3::new(x, -0.9, 2.1),
                        DVec3::new(x, 1.9, 0.3),
                        0.075,
                    );
                }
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
            Model::Bell => {
                let half = DVec3::X * 1.8;
                part(Barrier, up * 4.61 - half, up * 4.61 + half, 0.23);
                part(Barrier, up * 3.13, up * 3.91, 0.55);
                let lip = DVec3::X * 0.66;
                part(Barrier, up * 2.92 - lip, up * 2.92 + lip, 0.24);
                part(Barrier, up * 2.45, up * 2.78, 0.15);
                part(Marker, up * 2.45, DVec3::new(0.1, 0.9, 0.), 0.022);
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
            Model::Pylon | Model::GondolaTower => {
                let (height, width, length, radius) = if self.model == Model::Pylon {
                    (10., 2.1, 0.85, 0.18)
                } else {
                    (17.9, 3.4, 1.95, 0.34)
                };
                let mid = up * height;
                let half = DVec3::X * width;
                part(Barrier, mid - half, mid + half, radius);
                for p in [mid - half, mid + half] {
                    let side = DVec3::Z * length;
                    part(Barrier, p - side, p + side, radius);
                }
            }
            Model::Station => {
                // The bullwheel and pitched roof leave room to ski underneath.
                for i in -6_i32..=6 {
                    let x = 0.55 * i as f64;
                    let roof = DVec3::new(x, 6.75 - x.abs() * 1.1 / 2.8, 0.);
                    let half = DVec3::Z * 3.55;
                    part(Barrier, roof - half, roof + half, 0.32);
                    if i.abs() <= 3 {
                        let p = DVec3::new(x, 4.63, 0.);
                        let side = DVec3::Z * (1.8 * 1.8 - x * x).sqrt();
                        part(Barrier, p - side, p + side, 0.28);
                    }
                }
            }
            Model::Chair | Model::FallenChair => {
                let mut rail = |a, b, r| {
                    let lay = |p: DVec3| {
                        if self.model == Model::FallenChair {
                            DVec3::new(p.y + 2.4, 0.42 + 0.62 * p.x + 0.2 * p.z, p.z - 0.5 * p.x)
                        } else {
                            p
                        }
                    };
                    part(Barrier, lay(a), lay(b), r);
                };
                let side = DVec3::X * 0.62;
                for y in [-2.85, -2.53, -2.25] {
                    let p = DVec3::new(0., y, if y < -2.8 { 0.08 } else { -0.2 });
                    rail(p - side, p + side, 0.22);
                }
                rail(DVec3::ZERO, -up * 0.9, 0.04);
                let elbow = DVec3::new(0.75, -1.5, -0.1);
                rail(-up * 0.9, elbow, 0.04);
                rail(elbow, DVec3::new(0.75, -2.9, 0.), 0.04);
            }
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
        for flag in world.markers() {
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
            if (across.abs() - rope.gauge()).abs() > r + 1.5 {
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
    /// The polyline of one cable, including sag.
    pub fn cable(&self, sign: f64) -> impl Iterator<Item = DVec3> + '_ {
        let along = self.along();
        let side = DVec3::new(-along.y, 0., along.x) * (sign * self.gauge());
        let long = self.length();
        let steps = (long / 11.).ceil() as usize;
        (0..=steps).map(move |k| self.point(k as f64 / steps as f64 * long) + side)
    }

    /// Chairs and moving gondolas share the run clock with the skier.
    pub fn carriers(&self, time: f64) -> impl Iterator<Item = Thing> + '_ {
        let (model, spacing, pace) = match self.kind {
            LiftKind::Disused => (Model::Chair, 22., 0.),
            LiftKind::Gondola => (Model::Cabin, 74., 5.5),
        };
        let long = self.length();
        let along = self.along();
        (0..2 * (long / spacing) as usize).filter_map(move |k| {
            let number = k / 2;
            let up = k % 2 == 0;
            let at = (number as f64 * spacing + 9. + pace * time).rem_euclid(long);
            let at = if up { at } else { long - at };
            // Missing seats on the disused lift and none low at its ends.
            if model == Model::Chair
                && ((k * 7 + number * 3) % 11 < 4 || at < RAMP || at > long - RAMP)
            {
                return None;
            }
            let front = if up { along } else { -along };
            let side = DVec2::new(-front.y, front.x);
            let p = self.point(at) + DVec3::new(side.x, 0., side.y) * self.gauge();
            let swing = 0.05 * sin(time * 0.7 + k as f64);
            Some(Thing::new(
                model,
                p,
                (front + side * swing).normalize(),
                1.,
                0,
            ))
        })
    }
}
