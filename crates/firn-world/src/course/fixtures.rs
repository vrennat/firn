//! Fixed course geometry shared by rendering and contact tests.
use super::Course;
use crate::World;
use Paint::*;
use firn_sim::terrain::Terrain;
use glam::DVec3;

#[derive(Clone, Copy)]
pub enum Paint {
    Wand,
    Red,
    Blue,
    White,
    Black,
    Post,
    Net,
    Wood,
}

pub enum Fixture {
    Bar(DVec3, DVec3, f64, Paint),
    Panel([DVec3; 4], Paint),
}

pub fn fixtures(world: &World, mut add: impl FnMut(Fixture)) {
    for course in &world.mountain().courses {
        let site = Site { world, course };
        site.start(&mut add);
        site.nets(&mut add);
        site.finish(&mut add);
    }
}

fn bar(add: &mut impl FnMut(Fixture), a: DVec3, b: DVec3, radius: f64, paint: Paint) {
    add(Fixture::Bar(a, b, radius, paint));
}

fn panel(add: &mut impl FnMut(Fixture), corners: [DVec3; 4], paint: Paint) {
    add(Fixture::Panel(corners, paint));
}

/// Where things stand beside a course: metres down, to the left, and up.
struct Site<'a> {
    world: &'a World,
    course: &'a Course,
}

impl Site<'_> {
    fn at(&self, s: f64, u: f64, up: f64) -> DVec3 {
        let (x, z) = self.course.way.at(s, u);
        DVec3::new(x, self.world.height(x, z) + up, z)
    }
    /// A board across the course on posts, in squares of two colours.
    fn banner(
        &self,
        add: &mut impl FnMut(Fixture),
        s: f64,
        half: f64,
        (low, high): (f64, f64),
        n: usize,
    ) {
        let top = self.at(s, half, 0.).y.max(self.at(s, -half, 0.).y);
        let corner = |u: f64, up: f64| {
            let p = self.at(s, u, 0.);
            DVec3::new(p.x, top + up, p.z)
        };
        let colors = match n {
            0 => [Blue, Blue],
            _ => [Black, White],
        };
        let (rows, n) = if n == 0 { (1, 1) } else { (3, n) };
        for j in 0..rows {
            for i in 0..n {
                let u = |i: usize| half - 2. * half * i as f64 / n as f64;
                let y = |j: usize| low + (high - low) * j as f64 / rows as f64;
                let [a, b, c, d] = [
                    corner(u(i), y(j)),
                    corner(u(i + 1), y(j)),
                    corner(u(i), y(j + 1)),
                    corner(u(i + 1), y(j + 1)),
                ];
                panel(add, [a, b, c, d], colors[(i + j) % 2]);
            }
        }
    }
    fn start(&self, add: &mut impl FnMut(Fixture)) {
        let s = self.course.start;
        let half = super::WAND;
        for side in [-1., 1.] {
            let u = side * half;
            let (foot, top) = (self.at(s, u, -0.4), self.at(s, u, 3.3));
            bar(add, foot, top, 0.07, Wood);
            // Rails to push off from, back to where the skier stands.
            for back in [2., 4., 6.] {
                let s = s - back;
                bar(add, self.at(s, u, -0.4), self.at(s, u, 1.0), 0.05, Wood);
            }
            bar(
                add,
                self.at(s, u, 0.95),
                self.at(s - 6., u, 0.95),
                0.04,
                Wood,
            );
            // The wand that starts the clock.
            bar(
                add,
                self.at(s, side * 1.2, 0.42),
                self.at(s, side * 0.55, 0.42),
                0.012,
                Wand,
            );
            bar(
                add,
                self.at(s, side * 1.2, -0.3),
                self.at(s, side * 1.2, 0.6),
                0.05,
                Post,
            );
        }
        self.banner(add, s, half + 0.3, (2.75, 3.4), 0);
    }
    /// Low nets along both edges of the piste.
    fn nets(&self, add: &mut impl FnMut(Fixture)) {
        let half = self.course.plan.half + 4.;
        let (from, to) = (self.course.start + 8., self.course.finish - 4.);
        let n = ((to - from) / 9.).round() as usize;
        for side in [-1., 1.] {
            let at = |i: usize, up: f64| {
                let s = from + (to - from) * i as f64 / n as f64;
                self.at(s, side * half, up)
            };
            for i in 0..=n {
                bar(add, at(i, -0.3), at(i, 1.15), 0.025, Post);
                if i == n {
                    break;
                }
                for (low, high) in [(0.12, 0.17), (0.4, 0.44), (0.68, 0.72), (0.96, 1.06)] {
                    let corners = [at(i, low), at(i + 1, low), at(i, high), at(i + 1, high)];
                    panel(add, corners, Net);
                }
            }
        }
    }
    fn finish(&self, add: &mut impl FnMut(Fixture)) {
        let s = self.course.finish;
        let half = 7.5;
        for side in [-1., 1.] {
            let u = side * half;
            let color = if side > 0. { Red } else { Blue };
            bar(add, self.at(s, u, -0.5), self.at(s, u, 5.6), 0.32, color);
        }
        self.banner(add, s, half, (4.3, 5.5), 24);
        // Net the sides past the clock. A through run leads on to the
        // village, so neither the drawn panels nor their colliders close it.
        let half = self.course.plan.half + 5.;
        let end = s + super::RUNOUT;
        let mut path: Vec<(f64, f64)> = Vec::new();
        let steps = 14;
        path.extend((0..=steps).map(|i| (s + 6. + (end - s - 6.) * i as f64 / 14., half)));
        let back = steps..steps + 8;
        path.extend((1..8).map(|i| (end, half - 2. * half * f64::from(i) / 8.)));
        path.extend(
            (0..=steps)
                .rev()
                .map(|i| (s + 6. + (end - s - 6.) * i as f64 / 14., -half)),
        );
        for (i, pair) in path.windows(2).enumerate() {
            let [(s, u), (t, v)] = [pair[0], pair[1]];
            if self.course.plan.through && back.contains(&i) {
                continue;
            }
            bar(add, self.at(s, u, -0.3), self.at(s, u, 1.15), 0.035, Post);
            let color = match i % 4 {
                0 => Red,
                2 => Blue,
                _ => White,
            };
            panel(
                add,
                [
                    self.at(s, u, 0.12),
                    self.at(t, v, 0.12),
                    self.at(s, u, 1.05),
                    self.at(t, v, 1.05),
                ],
                color,
            );
        }
    }
}
