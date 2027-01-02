//! Shade the skied floor in the shared relief texture. Distances and widths
//! are in ground metres, so the banks turn with the map at every zoom.
use super::*;
use crate::game::places::Place;
use firn_world::World;
use glam::Vec3;
use key::grade::Grade;

#[derive(Clone, Copy, Default)]
pub(super) struct Floor {
    tone: Tone,
    depth: u8,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Tone {
    #[default]
    Snow,
    Link,
    Green,
    Blue,
    Expert,
    Park,
    Race,
}

impl Tone {
    fn of(info: &crate::game::DropInfo, kind: LineKind) -> Self {
        match Grade::of(info, kind) {
            Some(Grade::Green) => Self::Green,
            Some(Grade::Blue) => Self::Blue,
            Some(Grade::Black | Grade::Double) => Self::Expert,
            None if kind == LineKind::Race => Self::Race,
            None if kind == LineKind::Park => Self::Park,
            None => Self::Link,
        }
    }

    fn ink(self) -> [u8; 3] {
        match self {
            Self::Green => [22, 128, 77],
            Self::Blue => [32, 104, 183],
            Self::Expert => [34, 52, 70],
            Self::Park => [212, 98, 24],
            Self::Race => [139, 68, 109],
            Self::Snow | Self::Link => [69, 105, 119],
        }
    }
}

pub(super) fn colour(info: &crate::game::DropInfo, kind: LineKind) -> Color32 {
    let [r, g, b] = Tone::of(info, kind).ink();
    Color32::from_rgb(r, g, b)
}

impl Floor {
    pub(super) fn shade(self, outside: Vec3, light: f32, contour: f32) -> Vec3 {
        if self.tone == Tone::Snow {
            return outside;
        }
        let [r, g, b] = self.tone.ink();
        let colour = Vec3::new(r as f32, g as f32, b as f32);
        let snow = Vec3::new(167., 199., 217.).lerp(Vec3::new(255., 254., 244.), light);
        let edge = 1. - (self.depth as f32 / 55.).min(1.);
        snow.lerp(colour, 0.27 + 0.43 * edge + contour * 0.44)
    }
}

pub(super) fn paint(place: &Place, world: &World, w: usize, h: usize, step: f32) -> Vec<Floor> {
    let m = world.mountain();
    let infos = crate::game::build_drop_infos(world);
    let tones: Vec<_> = infos
        .iter()
        .zip(&place.line_kinds)
        .map(|(info, &kind)| Tone::of(info, kind))
        .collect();
    let mut image = vec![Floor::default(); w * h];
    let spacing = f64::from(step);
    let mut draw = |line: &[DVec2], tone: Tone, width: &dyn Fn(f64) -> Option<f64>| {
        let mut distance = 0.;
        for pair in line.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let d = b - a;
            let len = d.length();
            if len < 0.001 {
                continue;
            }
            let start = distance;
            distance += len;
            let half = width(start);
            let end = width(distance);
            // On a shared bench or a purpose-built chute only the trail
            // mask defines the lanes. Never fill the whole groomed apron.

            let side = d.perp() / len;
            let measured = |p: DVec2| {
                if !world.piste(p.x, p.y) {
                    return 0.;
                }
                let mut reach = 0.;
                for sign in [-1., 1.] {
                    let mut r = 2.;
                    while r < m.size as f64 {
                        let q = p + side * (r * sign);
                        if q.min_element() < 0.
                            || q.max_element() > m.size as f64
                            || !world.piste(q.x, q.y)
                        {
                            break;
                        }
                        r += 4.;
                    }
                    reach += r * 0.5;
                }
                reach
            };
            let floor0 = half.unwrap_or_default();
            let floor1 = end.unwrap_or_default();
            let r0 = floor0.max(measured(a));
            let r1 = floor1.max(measured(b));
            let radius = r0.max(r1);
            if radius == 0. {
                continue;
            }
            let min = ((a.min(b) - DVec2::splat(radius)) / spacing)
                .to_array()
                .map(|x| x as usize);
            let max = ((a.max(b) + DVec2::splat(radius)) / spacing)
                .to_array()
                .map(|x| x as usize);
            for j in min[1]..=max[1].min(h - 1) {
                for i in min[0]..=max[0].min(w - 1) {
                    let p = DVec2::new(i as f64 + 0.5, j as f64 + 0.5) * spacing;
                    let t = ((p - a).dot(d) / d.length_squared()).clamp(0., 1.);
                    let radius = r0 + (r1 - r0) * t;
                    let dist = (p - a - d * t).length_squared();
                    let shaped = floor0 + (floor1 - floor0) * t;
                    if dist >= radius * radius || dist >= shaped * shaped && !world.piste(p.x, p.y)
                    {
                        continue;
                    }
                    let cell = &mut image[j * w + i];
                    let depth = ((1. - dist.sqrt() / radius) * 255.) as u8;
                    if cell.tone == Tone::Snow
                        || depth > cell.depth && (tone != Tone::Link || cell.tone == Tone::Link)
                    {
                        *cell = Floor { tone, depth };
                    }
                }
            }
        }
    };
    for (i, (_, line)) in place.lines.iter().enumerate() {
        draw(line, tones[i], &|d| m.floor_half_width(i, d));
    }
    for (i, way) in m.connections().enumerate() {
        // A named descent can be cut from shorter paths, shared by several
        // starts. Use the grade of the descent that follows this branch.
        let grade = m
            .drops
            .iter()
            .zip(&tones)
            .find_map(|(drop, tone)| {
                let mut path = std::iter::once(drop.at).chain(drop.line.iter().copied());
                path.find(|&p| p == way[0])?;
                (path.next() == way.get(1).copied()).then_some(*tone)
            })
            .unwrap_or(Tone::Link);
        let pts: Vec<_> = way.iter().copied().map(DVec2::from).collect();
        draw(&pts, grade, &|d| m.branch_half_width(i, d));
    }
    image
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn floors_follow_the_opening_and_keep_the_park_lanes_apart() {
    let alder = firn_world::home();
    assert_eq!(alder.floor_half_width(0, 0.), Some(39.));
    assert_eq!(alder.floor_half_width(0, 200.), Some(24.));
    let mut settings = crate::settings::UserSettings::default();
    settings.choose_place("horseshoe");
    let mut g = GameSession::new_sync(settings, true).unwrap();
    g.drop_in_sync().unwrap();
    let world = g.ride.hill.world().unwrap();
    let width = world.mountain().size / 2;
    let floor = paint(g.mapped_place(), world, width, width, 2.);
    let on = |x: usize, z: usize| floor[z / 2 * width + x / 2].tone;
    assert!(on(436, 1500) == Tone::Park && on(472, 1500) == Tone::Park);
    assert!(on(490, 1500) == Tone::Snow);
    assert!(on(300, 2260) == Tone::Park && on(300, 2324) == Tone::Park);
    assert!(on(300, 2292) == Tone::Snow);
    assert!(on(2584, 600) == Tone::Expert);
}
