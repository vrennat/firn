//! Draws the rails, boxes and logs of a place. Each one is swept along its own
//! line from the same data the skis slide on, so what is drawn is what is there.
//! They share the pipelines and the instance layout of `objects.rs`.
use crate::{
    mesh::{PropMesh, PropVertex},
    objects::Mesh,
    render::*,
    ride::Ride,
};
use firn_sim::grind::{Frame, Rail, Style};
use firn_sim::math::Pcg32;
use glam::{DVec3, Vec2, Vec3, Vec4};
use std::f32::consts::{FRAC_PI_2, TAU};
use wgpu::*;

/// Farthest one is drawn, m.
const FAR: f32 = 420.;
/// Metres between the rings of a swept shape.
const STEP: f64 = 0.2;

/// Linear RGB. The last number is how readily snow lies on it, or 2 plus how
/// much it shines.
pub(crate) type Colour = [f32; 4];
// The thin crown needs contrast even when the snow and the glint are sunlit.
const STEEL: Colour = [0.14, 0.17, 0.215, 2.6];
const ICE: Colour = [0.018, 0.084, 0.13, 2.16];
const MARK: Colour = [0.74, 0.78, 0.82, 2.16];
const DARK: Colour = [0.035, 0.045, 0.07, 2.12];
const FOOT: Colour = [0.09, 0.10, 0.13, 2.2];
const PLANK: Colour = [0.40, 0.235, 0.115, 0.];
const PALE: Colour = [0.62, 0.43, 0.245, 0.];
const BARK: Colour = [0.10, 0.055, 0.035, 0.5];
const STONE: Colour = [0.15, 0.155, 0.19, 0.];
const COPING: Colour = [0.27, 0.28, 0.33, 0.];
/// Sheets and paint: warm and cold in turn, all far from the blue of the snow.
const PAINT: [Colour; 5] = [
    [0.95, 0.30, 0.02, 2.16],
    [0.02, 0.32, 0.36, 2.16],
    [0.92, 0.55, 0.03, 2.16],
    [0.70, 0.035, 0.09, 2.16],
    [0.16, 0.07, 0.42, 2.16],
];

fn shade([r, g, b, a]: Colour, by: f32) -> Colour {
    [r * by, g * by, b * by, a]
}

/// A mesh around a place of its own.
pub(crate) struct Kit {
    pub mesh: PropMesh,
    home: DVec3,
}

/// One side of a section: from one point to the next, `x` to the left and `y` up
/// from the middle of the top, with the direction each looks in.
type Side = [(Vec2, Vec2); 2];

impl Kit {
    pub fn new(home: DVec3) -> Self {
        Self {
            mesh: PropMesh::default(),
            home,
        }
    }
    /// A place in the world, as the mesh counts it.
    pub fn place(&self, p: DVec3) -> Vec3 {
        (p - self.home).as_vec3()
    }
    fn at(&self, f: &Frame, p: Vec2) -> Vec3 {
        let p = f.p + f.left * f64::from(p.x) + f.up * f64::from(p.y);
        (p - self.home).as_vec3()
    }
    pub fn quad(&mut self, p: [Vec3; 4], n: [Vec3; 4], color: Colour) {
        let first = self.mesh.vertices.len() as u32;
        for (p, n) in p.iter().zip(n) {
            self.mesh.vertices.push(PropVertex::simple(
                p.to_array(),
                n.normalize_or(Vec3::Y).to_array(),
                color,
            ));
        }
        let corners = [0, 1, 2, 2, 1, 3].map(|i| first + i);
        self.mesh.indices.extend(corners);
    }
    /// Pulls one side of a section along the frames.
    fn sweep(&mut self, path: &[Frame], [a, b]: Side, color: Colour) {
        let look = |f: &Frame, n: Vec2| (f.left * f64::from(n.x) + f.up * f64::from(n.y)).as_vec3();
        for pair in path.windows(2) {
            let [f, g] = [&pair[0], &pair[1]];
            let p = [
                self.at(f, a.0),
                self.at(g, a.0),
                self.at(f, b.0),
                self.at(g, b.0),
            ];
            self.quad(
                p,
                [look(f, a.1), look(g, a.1), look(f, b.1), look(g, b.1)],
                color,
            );
        }
    }
    /// A round bar under the frames, `r` thick at each of its `n` sides.
    fn round(
        &mut self,
        path: &[Frame],
        n: usize,
        r: impl Fn(f32) -> f32,
        paint: impl Fn(Vec2) -> Colour,
    ) {
        let top = r(FRAC_PI_2);
        let point = |i: usize| {
            let a = i as f32 * TAU / n as f32;
            let d = Vec2::from_angle(a);
            (d * r(a) - Vec2::Y * top, d)
        };
        for i in 0..n {
            let (a, b) = (point(i), point((i + 1) % n));
            self.sweep(path, [a, b], paint((a.1 + b.1).normalize()));
        }
    }
    /// Walls of a section with sharp corners, listed around it to the left.
    fn walls(&mut self, path: &[Frame], corners: &[Vec2], paint: impl Fn(usize) -> Colour) {
        for i in 0..corners.len() {
            let (a, b) = (corners[i], corners[(i + 1) % corners.len()]);
            let n = -(b - a).perp();
            self.sweep(path, [(a, n), (b, n)], paint(i));
        }
    }
    /// Closes a section at one frame.
    fn cap(&mut self, f: &Frame, corners: &[Vec2], back: bool, color: Colour) {
        let n = f.along.as_vec3() * if back { -1. } else { 1. };
        let middle = self.at(f, corners.iter().sum::<Vec2>() / corners.len() as f32);
        for i in 0..corners.len() {
            let [a, b] = [corners[i], corners[(i + 1) % corners.len()]].map(|c| self.at(f, c));
            self.quad([middle, a, b, b], [n; 4], color);
        }
    }
    /// A straight bar with square ends.
    fn bar(&mut self, a: DVec3, b: DVec3, wide: f32, deep: f32, color: Colour) {
        let along = (b - a).normalize();
        let left = along.cross(DVec3::Y).normalize_or(DVec3::X);
        let up = left.cross(along);
        let frame = |p| Frame {
            p,
            along,
            up,
            left,
            bend: DVec3::ZERO,
        };
        let path = [frame(a), frame(b)];
        let box_ = around(wide, deep, -0.5 * deep);
        self.walls(&path, &box_, |_| color);
        self.cap(&path[0], &box_, true, color);
        self.cap(&path[1], &box_, false, color);
    }
}

/// Corners of an upright rectangle whose top is `down` below the line.
fn around(wide: f32, deep: f32, down: f32) -> [Vec2; 4] {
    let (x, a, b) = (wide * 0.5, -down, -down - deep);
    [
        Vec2::new(x, a),
        Vec2::new(-x, a),
        Vec2::new(-x, b),
        Vec2::new(x, b),
    ]
}

/// The rail every `STEP`, and at both ends.
fn frames(rail: &Rail, from: f64, to: f64) -> Vec<Frame> {
    let n = ((to - from) / STEP).ceil().max(1.) as usize;
    (0..=n)
        .map(|i| rail.at(from + (to - from) * i as f64 / n as f64))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Sheet {
    Even,
    Odd,
    Mark,
}

/// The top of a box from its start to its end: sheets in two tones, so that it
/// can be seen going by, and a pale mark across where it begins and ends.
fn sheets(long: f64) -> Vec<(f64, f64, Sheet)> {
    let mark = [0.25, 0.50];
    let n = (long / 1.25).round().max(1.) as usize | 1;
    let mut all = Vec::new();
    for i in 0..n {
        let tone = if i % 2 == 0 { Sheet::Even } else { Sheet::Odd };
        let [mut a, mut b] = [i, i + 1].map(|k| k as f64 / n as f64 * long);
        if i == 0 {
            all.extend([
                (a, a + mark[0], tone),
                (a + mark[0], a + mark[1], Sheet::Mark),
            ]);
            a += mark[1];
        }
        if i + 1 == n {
            let end = b;
            b -= mark[1];
            all.push((a, b, tone));
            all.extend([(b, end - mark[0], Sheet::Mark), (end - mark[0], end, tone)]);
        } else {
            all.push((a, b, tone));
        }
    }
    all
}

/// Everything of one rail around its start.
fn build(rail: &Rail, box_finish: Option<Colour>, park: bool) -> (DVec3, PropMesh) {
    let home = rail.at(0.).p;
    let mut kit = Kit::new(home);
    let seed = (rail.plan.name.bytes()).fold(7u64, |h, b| h.wrapping_mul(31) + u64::from(b));
    let mut rng = Pcg32::new(seed, 5);
    // At the top of a lane only a few pixels separate the deck and the
    // snow. Use the entire skirt and the turned-down ends as colour cues.
    let paint = match rail.plan.style {
        Style::Box if park => [1., 0.34, 0.008, 2.06],
        Style::Tube | Style::Square if park => [0.96, 0.028, 0.008, 2.08],
        _ => PAINT[seed as usize % PAINT.len()],
    };
    let width = rail.plan.width as f32;
    let long = rail.length();
    let path = frames(rail, 0., long);
    let ends = [path[0], path[path.len() - 1]];
    match rail.plan.style {
        Style::Tube | Style::Square => {
            let hooks = rail.hooks();
            let worn = if park { 0.90 } else { 0.55 };
            // Worn to bare steel where skis go, with paint at both ends.
            for (part, crown) in [
                (path.as_slice(), STEEL),
                (&hooks[0][..], paint),
                (&hooks[1][..], paint),
            ] {
                if rail.plan.style == Style::Tube {
                    kit.round(
                        part,
                        14,
                        |_| width * 0.5,
                        |d| if d.y > worn { crown } else { paint },
                    );
                } else {
                    let (x, b) = (width * 0.5, width * 0.14);
                    let ring = [
                        Vec2::new(x - b, 0.),
                        Vec2::new(b - x, 0.),
                        Vec2::new(-x, -b),
                        Vec2::new(-x, b - width),
                        Vec2::new(b - x, -width),
                        Vec2::new(x - b, -width),
                        Vec2::new(x, b - width),
                        Vec2::new(x, -b),
                    ];
                    kit.walls(part, &ring, |i| {
                        if i == 0 || (!park && matches!(i, 1 | 7)) {
                            crown
                        } else {
                            paint
                        }
                    });
                }
            }
            // A collar of bare paint at every support shows the pace.
            for (s, _) in &rail.posts {
                let part = frames(rail, (s - 0.09).max(0.), (s + 0.09).min(long));
                if rail.plan.style == Style::Tube {
                    kit.round(&part, 14, |_| width * 0.5 + 0.004, |_| shade(paint, 0.8));
                } else {
                    let collar = around(width + 0.012, width + 0.012, -0.004);
                    kit.walls(&part, &collar, |_| shade(paint, 0.8));
                }
            }
        }
        Style::Box => {
            let deck = box_finish.unwrap_or(paint);
            let x = width * 0.5;
            let deep = 0.17;
            let (top, bottom) = if park {
                (-0.04, -0.15)
            } else {
                (-0.075, -0.10)
            };
            let edge = 0.028;
            // The sheets, a steel lip on each side, and a dark skirt with a stripe.
            let up = Vec2::Y;
            let mut across = |from: f64, to: f64, color| {
                let part = frames(rail, from, to);
                kit.sweep(
                    &part,
                    [(Vec2::new(x - edge, 0.), up), (Vec2::new(edge - x, 0.), up)],
                    color,
                );
            };
            for (from, to, sheet) in sheets(long) {
                across(
                    from,
                    to,
                    match sheet {
                        Sheet::Even => deck,
                        Sheet::Odd => shade(deck, 0.72),
                        Sheet::Mark => MARK,
                    },
                );
            }
            for out in [-1., 1.] {
                let side = Vec2::X * out;
                let at = |a: f32, b: f32| Vec2::new(out * a, b);
                kit.sweep(&path, [(at(x - edge, 0.), up), (at(x, 0.), up)], STEEL);
                kit.sweep(&path, [(at(x, 0.), side), (at(x, -0.03), side)], STEEL);
                kit.sweep(
                    &path,
                    [(at(x - 0.012, -0.03), side), (at(x - 0.012, top), side)],
                    DARK,
                );
                kit.sweep(
                    &path,
                    [(at(x - 0.012, top), side), (at(x - 0.012, bottom), side)],
                    shade(paint, 0.8),
                );
                kit.sweep(
                    &path,
                    [(at(x - 0.012, bottom), side), (at(x - 0.012, -deep), side)],
                    DARK,
                );
            }
            for (i, f) in ends.iter().enumerate() {
                kit.cap(
                    f,
                    &around(width - 0.02, deep, 0.002),
                    i == 0,
                    if park { paint } else { DARK },
                );
            }
        }
        Style::Log => {
            let r = width * 0.5;
            let knots: Vec<f32> = (0..12).map(|_| rng.range(0.93, 1.04) as f32).collect();
            let girth = |a: f32| {
                let i = (a / TAU * 12.).round() as usize % 12;
                // The top is planed to the shape the skis slide on.
                if a.sin() > 0.3 { r } else { r * knots[i] }
            };
            kit.round(&path, 12, girth, |d| match d.y {
                y if y > 0.75 => PALE,
                y if y > 0.2 => PLANK,
                _ => BARK,
            });
            for (i, f) in ends.iter().enumerate() {
                for (k, tone) in [(1., 0.62), (0.72, 1.), (0.44, 0.75), (0.2, 1.05)] {
                    let mut face = *f;
                    let out = if i == 0 { -1. } else { 1. };
                    face.p += f.along * (out * 0.004 * (1.3 - f64::from(k)));
                    let ring: Vec<_> = (0..12)
                        .map(|j| Vec2::from_angle(j as f32 * TAU / 12.) * r * k - Vec2::Y * r)
                        .collect();
                    kit.cap(&face, &ring, i == 0, shade(PALE, tone));
                }
            }
        }
        Style::Table => {
            let boards = 5;
            let wide = width / boards as f32;
            for i in 0..boards {
                let x = (i as f32 + 0.5) * wide - width * 0.5;
                let board = around(wide - 0.012, 0.05, 0.).map(|c| c + Vec2::X * x);
                let tone = rng.range(0.85, 1.15) as f32;
                kit.walls(&path, &board, |_| shade(PLANK, tone));
                kit.cap(&ends[0], &board, true, shade(PALE, tone));
                kit.cap(&ends[1], &board, false, shade(PALE, tone));
            }
            // Benches with snow on them, on the same trestles.
            let sit = rail.seat_height() as f32;
            let away = rail.seat_offset() as f32;
            for out in [-1., 1.] {
                let mut seat = PLANK;
                seat[3] = 0.9;
                let board = around(Rail::SEAT_WIDTH as f32, Rail::SEAT_THICKNESS as f32, sit)
                    .map(|c| c + Vec2::X * (away * out));
                kit.walls(&path, &board, |_| seat);
                kit.cap(&ends[0], &board, true, PALE);
                kit.cap(&ends[1], &board, false, PALE);
            }
        }
        Style::Wall => {
            let x = width * 0.5;
            kit.sweep(
                &path,
                [
                    (Vec2::new(x - 0.03, 0.), Vec2::Y),
                    (Vec2::new(0.03 - x, 0.), Vec2::Y),
                ],
                COPING,
            );
            for out in [-1., 1.] {
                let side = Vec2::X * out;
                let at = |a: f32, b: f32| Vec2::new(out * a, b);
                kit.sweep(
                    &path,
                    [(at(x - 0.03, 0.), Vec2::Y), (at(x, 0.), Vec2::Y)],
                    STEEL,
                );
                kit.sweep(&path, [(at(x, 0.), side), (at(x, -0.04), side)], STEEL);
                kit.sweep(&path, [(at(x, -0.04), side), (at(x, -0.12), side)], COPING);
            }
            for (i, f) in ends.iter().enumerate() {
                kit.cap(f, &around(width, 0.12, 0.), i == 0, COPING);
            }
            // Courses of rough blocks down into the snow.
            let tall = rail.plan.height as f32 + 0.5;
            let mut y = 0.12;
            while y < tall {
                let course = rng.range(0.17, 0.26) as f32;
                let mut s = 0.03;
                while s < long - 0.03 {
                    let block = rng.range(0.28, 0.62).min(long - 0.03 - s);
                    let bulge = rng.range(0.0, 0.05) as f32;
                    let tone = rng.range(0.7, 1.35) as f32;
                    let part = [rail.at(s + 0.006), rail.at(s + block - 0.006)];
                    let shape = around(width + bulge - 0.02, course - 0.014, y);
                    let stone = shade(STONE, tone);
                    kit.walls(&part, &shape, |_| stone);
                    kit.cap(&part[0], &shape, true, stone);
                    kit.cap(&part[1], &shape, false, stone);
                    s += block;
                }
                y += course;
            }
            let core = around(width - 0.06, tall, 0.1);
            kit.walls(&path, &core, |_| shade(STONE, 0.35));
        }
    }
    let base = match rail.plan.style {
        Style::Tube | Style::Square => shade(paint, 0.55),
        Style::Log => BARK,
        Style::Table => PLANK,
        Style::Box | Style::Wall => FOOT,
    };
    rail.supports(|a, b, w, d| kit.bar(a, b, w as f32, d as f32, base));
    (home, kit.mesh)
}

struct Drawn {
    mesh: Mesh,
    home: DVec3,
    middle: DVec3,
    reach: f32,
    /// Those of this frame, as a part of all instances.
    seen: std::ops::Range<u32>,
}

#[derive(Default)]
pub struct Rails {
    all: Vec<Drawn>,
    /// How far to the side the same ones stand again.
    copies: Vec<f64>,
    /// One for each copy in sight, rewritten every frame.
    instances: Option<Buffer>,
    ground: Option<u64>,
}

impl Rails {
    /// Takes over the rails of the hill about to be drawn.
    pub fn place(&mut self, d: &Device, ride: &Ride) {
        if self.ground.replace(ride.ground()) == Some(ride.ground()) {
            return;
        }
        // The Afterglow mask preserves the original material near a ski.
        // Give the underlying box the same blue finish as its icy surface.
        // Its valleys repeat, and so do the boxes in them.
        let (rails, box_finish) = match &ride.hill {
            crate::ride::Hill::Descent(slope) => {
                self.copies = firn_afterglow::slope::valleys().collect();
                (slope.boxes(), Some(ICE))
            }
            hill => {
                self.copies = vec![0.];
                (hill.rails(), None)
            }
        };
        let park = ride
            .hill
            .world()
            .is_some_and(|w| w.mountain().id == "horseshoe");
        self.all = (rails.iter())
            .map(|rail| {
                let (home, m) = build(rail, box_finish, park);
                let (middle, reach) = rail.ball();
                Drawn {
                    mesh: Mesh::new(d, &m.vertices, &m.indices),
                    home,
                    middle,
                    reach: reach as f32 + 1.5,
                    seen: 0..0,
                }
            })
            .collect();
        let count = self.all.len() * self.copies.len();
        self.instances = (count > 0).then(|| buffer(d, 48 * count, BufferUsages::VERTEX));
    }

    /// `planes` look into the view. Near ones are drawn anyway for their shadows.
    pub fn update(&mut self, q: &Queue, eye: DVec3, planes: &[Vec4]) {
        let mut data = Vec::with_capacity(self.all.len());
        for r in &mut self.all {
            let first = data.len() as u32;
            for &x in &self.copies {
                let c = (r.middle + DVec3::X * x - eye).as_vec3();
                let inside = |pl: &Vec4| pl.truncate().dot(c) + pl.w > -r.reach;
                let away = c.length() - r.reach;
                if away >= 90. && (away >= FAR || !planes.iter().all(inside)) {
                    continue;
                }
                let fade = ((FAR - away) / 60.).clamp(0., 1.);
                data.push([
                    (r.home + DVec3::X * x - eye).as_vec3().extend(1.),
                    Vec4::new(1., 0., 0., fade),
                    Vec4::new(-1., 0., 0., 0.),
                ]);
            }
            r.seen = first..data.len() as u32;
        }
        if let Some(instances) = &self.instances {
            q.write_buffer(instances, 0, bytemuck::cast_slice(&data));
        }
    }

    /// With the pipeline and groups of the other props already set.
    pub fn draw(&self, p: &mut RenderPass) {
        let Some(instances) = &self.instances else {
            return;
        };
        p.set_vertex_buffer(1, instances.slice(..));
        for r in self.all.iter().filter(|r| !r.seen.is_empty()) {
            r.mesh.draw(p, r.seen.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use firn_sim::terrain::Terrain;

    #[test]
    fn sheets_cover_a_box_from_end_to_end() {
        for long in [2., 5., 6.8, 18.] {
            let all = sheets(long);
            assert_eq!(all[0].0, 0.);
            assert!((all[all.len() - 1].1 - long).abs() < 1e-9);
            for pair in all.windows(2) {
                assert_eq!(pair[0].1, pair[1].0);
                assert_ne!(pair[0].2, pair[1].2);
            }
            assert_eq!(all.iter().filter(|s| s.2 == Sheet::Mark).count(), 2);
        }
    }

    #[test]
    fn icy_finish_keeps_the_deck_and_its_contrast_marks_intact() {
        use firn_sim::grind::{Leg, Plan};
        let plan = Plan {
            name: "Prism".into(),
            style: Style::Box,
            width: 2.6,
            height: 0.38,
            legs: vec![Leg {
                long: 38.,
                up: 0.,
                to: None,
                turn: 0.,
            }],
            round: 0.9,
            lip: Default::default(),
        };
        let rail = Rail::build(&plan, &|_, z| -0.28 * z, 0., 0., DVec3::Z);
        let (home, standard) = build(&rail, None, false);
        let (origin, ice) = build(&rail, Some(ICE), false);
        assert_eq!(home, origin);
        assert_eq!(standard.indices, ice.indices);
        assert_eq!(standard.vertices.len(), ice.vertices.len());
        let mut sheets = 0;
        for (a, b) in standard.vertices.iter().zip(&ice.vertices) {
            assert_eq!(a.position, b.position);
            assert_eq!(a.normal, b.normal);
            let expected = if a.color == PAINT[0] {
                sheets += 1;
                ICE
            } else if a.color == shade(PAINT[0], 0.72) {
                shade(ICE, 0.72)
            } else {
                a.color
            };
            assert_eq!(b.color, expected);
        }
        assert!(sheets > 0);
        for color in [MARK, STEEL, shade(ICE, 0.72), shade(PAINT[0], 0.8)] {
            assert!(ice.vertices.iter().any(|v| v.color == color));
        }
    }

    #[test]
    fn what_is_drawn_is_what_skis_slide_on() {
        let world = firn_world::World::build(firn_world::home()).unwrap();
        for rail in world.rails() {
            let name = &rail.plan.name;
            let (home, mesh) = build(rail, None, false);
            assert!(
                mesh.indices.len() % 3 == 0 && mesh.indices.len() < 60_000,
                "{name}"
            );
            let at = |i: usize| home + DVec3::from(Vec3::from(mesh.vertices[i].position));
            // Along the middle the highest thing drawn is the line of the rail.
            for step in 1..8 {
                let s = rail.length() * f64::from(step) / 8.;
                let f = rail.at(s);
                let mut top = f64::MIN;
                for t in mesh.indices.chunks(3) {
                    let [a, b, c] = [0, 1, 2].map(|k| {
                        let p = at(t[k] as usize) - f.p;
                        DVec3::new(p.dot(f.left), p.dot(f.up), p.dot(f.along))
                    });
                    // Where the upright through (0.004, 0) meets this triangle.
                    let (u, v) = (b - a, c - a);
                    let area = u.x * v.z - u.z * v.x;
                    if area.abs() < 1e-12 {
                        continue;
                    }
                    let (x, z) = (0.004 - a.x, -a.z);
                    let p = (x * v.z - z * v.x) / area;
                    let q = (u.x * z - u.z * x) / area;
                    if p >= -1e-9 && q >= -1e-9 && p + q <= 1. + 1e-9 {
                        top = top.max(a.y + u.y * p + v.y * q);
                    }
                }
                assert!((-0.012..0.012).contains(&top), "{name} at {s}: {top}");
            }
        }
    }
}
