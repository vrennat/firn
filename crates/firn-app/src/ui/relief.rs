//! Draws a place as a small model on a table, for the menus. The paint list has
//! no depth buffer, so the far ground goes first and the near ground covers it.
use egui::{Color32, Mesh, Pos2, Rect, Shape, Stroke, pos2};
use firn_world::{Cover, Miniature};
use glam::{DVec2, DVec3, dvec2, dvec3};

/// Sine and cosine of the angle from which the viewer looks down, 25 degrees.
const DOWN: DVec2 = dvec2(0.4226, 0.9063);
/// The model turns this far to each side, radians.
const SWAY: f64 = 0.35;
/// The light comes from this far to the left of the viewer, radians.
const LIGHT: f64 = 1.45;
/// Height of the light over the horizon, as a slope.
const LIGHT_SLOPE: f64 = 0.5;
/// Thickness of the model below its lowest ground, as a share of its width.
const BASE: f64 = 0.04;

pub struct Relief {
    ground: Miniature,
    colours: Vec<Color32>,
    /// Unit vector from the middle to where the viewer stands, as (x, z).
    front: DVec2,
    low: f64,
    high: f64,
    /// Half the width, and the reach above and below the middle, whichever way
    /// it turns.
    room: [f64; 3],
}

/// How a point of the model lands on the screen.
pub struct View {
    middle: Pos2,
    scale: f64,
    centre: DVec3,
    front: DVec2,
}

impl View {
    fn right(&self) -> DVec2 {
        dvec2(self.front.y, -self.front.x)
    }
    /// Metres to the right of the middle and above it.
    fn flat(&self, p: DVec3) -> DVec2 {
        let d = p - self.centre;
        let across = dvec2(d.x, d.z);
        let up = d.y * DOWN.y - across.dot(self.front) * DOWN.x;
        dvec2(across.dot(self.right()), up)
    }
    pub fn at(&self, p: DVec3) -> Pos2 {
        let p = self.flat(p) * self.scale;
        pos2(self.middle.x + p.x as f32, self.middle.y - p.y as f32)
    }
}

impl Relief {
    /// `front` points to where the viewer stands: the foot of the lines.
    pub fn new(ground: Miniature, front: DVec2) -> Self {
        let edge = |pick: fn(f32, f32) -> f32| ground.heights.iter().copied().reduce(pick);
        let (low, high) = (edge(f32::min), edge(f32::max));
        let (low, high) = (low.unwrap_or(0.).into(), high.unwrap_or(1.).into());
        let mut relief = Self {
            colours: shade(&ground, front, high),
            ground,
            front,
            low,
            high,
            room: [1.; 3],
        };
        let mut room = [f64::MIN; 3];
        for turn in [-1., -0.5, 0., 0.5, 1.].map(|t| t * SWAY) {
            let view = relief.turned(turn);
            for k in 0..relief.ground.heights.len() {
                let post = relief.post(k);
                let (top, foot) = (view.flat(post), view.flat(post.with_y(relief.foot())));
                room[0] = room[0].max(top.x.abs());
                room[1] = room[1].max(top.y);
                room[2] = room[2].max(-foot.y);
            }
        }
        relief.room = room;
        relief
    }
    fn size(&self) -> DVec2 {
        let posts = dvec2(self.ground.across as f64, self.ground.rows() as f64);
        (posts - 1.) * self.ground.step
    }
    fn foot(&self) -> f64 {
        self.low - BASE * self.size().x
    }
    fn post(&self, k: usize) -> DVec3 {
        let (i, j) = (k % self.ground.across, k / self.ground.across);
        let step = self.ground.step;
        dvec3(
            i as f64 * step,
            self.ground.heights[k].into(),
            j as f64 * step,
        )
    }
    fn turned(&self, turn: f64) -> View {
        let middle = self.size() * 0.5;
        View {
            middle: Pos2::ZERO,
            scale: 1.,
            centre: dvec3(middle.x, self.low, middle.y),
            front: DVec2::from_angle(turn).rotate(self.front),
        }
    }
    /// Fits the model into `rect`, turned to one side or the other: -1 to 1.
    pub fn view(&self, rect: Rect, turn: f64) -> View {
        let [side, above, below] = self.room;
        let scale =
            (f64::from(rect.width()) / (2. * side)).min(f64::from(rect.height()) / (above + below));
        let lift = (above - below) * 0.5 * scale;
        View {
            middle: rect.center() + egui::vec2(0., lift as f32),
            scale,
            ..self.turned(SWAY * turn)
        }
    }
    /// Draws every `every`th post.
    pub fn paint(&self, painter: &egui::Painter, view: &View, every: usize) {
        let g = &self.ground;
        let (across, rows) = ((g.across - 1) / every + 1, (g.rows() - 1) / every + 1);
        let mut mesh = Mesh::default();
        mesh.reserve_vertices(across * rows);
        mesh.reserve_triangles(2 * across * rows);
        for k in 0..across * rows {
            let k = k / across * every * g.across + k % across * every;
            mesh.colored_vertex(view.at(self.post(k)), self.colours[k]);
        }
        // Whatever hides a cell stands nearer in x, in z or in both.
        let far_first = |cells: usize, toward: f64| {
            (0..cells).map(move |i| if toward > 0. { i } else { cells - 1 - i })
        };
        for j in far_first(rows - 1, view.front.y) {
            for i in far_first(across - 1, view.front.x) {
                let k = (j * across + i) as u32;
                let below = k + across as u32;
                mesh.add_triangle(k, k + 1, below);
                mesh.add_triangle(below, k + 1, below + 1);
            }
        }
        painter.add(Shape::mesh(mesh));
        self.paint_sides(painter, view, every);
    }
    /// The cut faces that point to the viewer.
    fn paint_sides(&self, painter: &egui::Painter, view: &View, every: usize) {
        let g = &self.ground;
        let (across, rows) = (g.across, g.rows());
        let sides = [
            (dvec2(0., -1.), 0, 1, across),
            (dvec2(0., 1.), (rows - 1) * across, 1, across),
            (dvec2(-1., 0.), 0, across, rows),
            (dvec2(1., 0.), across - 1, across, rows),
        ];
        for (out, from, step, count) in sides {
            let facing = out.dot(view.front) as f32;
            if facing <= 0. {
                continue;
            }
            let lit = |c: [f32; 3]| {
                let [r, g, b] = c.map(|c| (c * (0.45 + 0.55 * facing)) as u8);
                Color32::from_rgb(r, g, b)
            };
            let mut mesh = Mesh::default();
            let mut rim = vec![];
            for n in (0..count).step_by(every) {
                let post = self.post(from + n * step);
                rim.push(view.at(post));
                mesh.colored_vertex(view.at(post), lit([92., 130., 186.]));
                mesh.colored_vertex(view.at(post.with_y(self.foot())), lit([22., 40., 78.]));
                if n > 0 {
                    let k = mesh.vertices.len() as u32 - 4;
                    mesh.add_triangle(k, k + 1, k + 2);
                    mesh.add_triangle(k + 2, k + 1, k + 3);
                }
            }
            painter.add(Shape::mesh(mesh));
            let edge = Stroke::new(1., Color32::from_white_alpha(70));
            painter.add(Shape::line(rim, edge));
        }
    }
    /// The point on the ground at `x`, `z`, and whether the viewer sees it.
    pub fn ground(&self, view: &View, x: f64, z: f64) -> (DVec3, bool) {
        let g = &self.ground;
        let p = dvec3(x, g.height(x, z), z);
        let size = self.size();
        let mut far = 1.5 * g.step;
        loop {
            let at = dvec2(x, z) + view.front * far;
            let ray = p.y + far * DOWN.x / DOWN.y;
            let outside = at.min_element() < 0. || at.x > size.x || at.y > size.y;
            if ray > self.high || outside {
                return (p, true);
            }
            if g.height(at.x, at.y) > ray + 0.1 * g.step {
                return (p, false);
            }
            far += g.step;
        }
    }
}

/// Colours of the ground in a low sun, with shadows.
fn shade(g: &Miniature, front: DVec2, high: f64) -> Vec<Color32> {
    let sun = DVec2::from_angle(LIGHT).rotate(front);
    let to_sun = dvec3(sun.x, LIGHT_SLOPE, sun.y).normalize();
    let (across, rows) = (g.across as i32, g.rows() as i32);
    let y = |i: i32, j: i32| {
        let k = j.clamp(0, rows - 1) * across + i.clamp(0, across - 1);
        f64::from(g.heights[k as usize])
    };
    let colour = |(k, cover): (usize, &Cover)| {
        let (i, j) = (k as i32 % across, k as i32 / across);
        let here = y(i, j);
        let slope = dvec2(y(i + 1, j) - y(i - 1, j), y(i, j + 1) - y(i, j - 1)) / (2. * g.step);
        let normal = dvec3(-slope.x, 1., -slope.y).normalize();
        // How far the skyline towards the sun reaches above or below it.
        let mut over = f64::MIN;
        let mut far = 1.;
        while here + far * g.step * LIGHT_SLOPE < high {
            let at = dvec2(f64::from(i), f64::from(j)) + sun * far;
            let (a, b) = (at.x.round() as i32, at.y.round() as i32);
            if a < 0 || b < 0 || a >= across || b >= rows {
                break;
            }
            over = over.max((y(a, b) - here) / (far * g.step) - LIGHT_SLOPE);
            far += 1. + 0.04 * far;
        }
        let sunlit = 1. - smooth(-0.07, 0.07, over);
        let direct = sunlit * normal.dot(to_sun).max(0.);
        // Hollows see less of the sky.
        let around = [(4, 0), (-4, 0), (0, 4), (0, -4)].map(|(a, b)| y(i + a, j + b));
        let hollow = (around.iter().sum::<f64>() / 4. - here) / (4. * g.step);
        let sky = (0.72 + 0.28 * normal.y - 1.1 * hollow).clamp(0.45, 1.15);

        let snow = dvec3(0.90, 0.93, 0.97);
        let ground = snow
            .lerp(dvec3(0.80, 0.90, 1.0), cover.groomed.into())
            .lerp(dvec3(0.20, 0.20, 0.23), f64::from(cover.rock).min(0.9))
            .lerp(dvec3(0.035, 0.075, 0.075), 0.9 * f64::from(cover.trees));
        let light = dvec3(0.10, 0.18, 0.36) * sky + dvec3(1.02, 0.88, 0.70) * direct;
        let c = (ground * light).map(|c| c.clamp(0., 1.).powf(1. / 2.2) * 255.);
        Color32::from_rgb(c.x as u8, c.y as u8, c.z as u8)
    };
    g.cover.iter().enumerate().map(colour).collect()
}

fn smooth(from: f64, to: f64, x: f64) -> f64 {
    firn_sim::math::smoothstep(from, to, x)
}
