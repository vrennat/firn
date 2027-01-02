//! Terrain mesh for the mountain map. The contour texture, route overlay
//! and pointer all use the same projected surface.
mod chart;
pub use chart::Projection;

use egui::{Color32, Mesh, Pos2, Rect, Shape, Stroke, pos2};
use firn_world::Miniature;
use glam::{DVec2, DVec3, Vec3, dvec2, dvec3};

/// Distance of the perspective camera from the model centre, in model widths.
const CAM_DIST: f64 = 2.65;
/// World-fixed key light azimuth relative to the mountain's front, radians.
const LIGHT: f64 = 1.38;
/// Height of the key light over the horizon, as a slope.
const LIGHT_SLOPE: f64 = 0.48;
/// Thickness of the carved plinth below lowest ground, as a share of width.
const BASE: f64 = 0.046;

pub struct Relief {
    ground: Miniature,
    to_sun: Vec3,
    low: f64,
    high: f64,
}

/// How a point of the model lands on the screen under tabletop perspective.
#[derive(Clone, Copy, PartialEq)]
pub struct View {
    down: DVec2,
    middle: Pos2,
    scale: f64,
    centre: DVec3,
    front: DVec2,
    eye: DVec3,
    focal: f64,
}

impl View {
    fn right(&self) -> DVec2 {
        dvec2(self.front.y, -self.front.x)
    }
    /// Camera-space `(right, up)` projected onto the focal plane at `centre`.
    fn flat(&self, p: DVec3) -> DVec2 {
        let d = p - self.centre;
        let across = dvec2(d.x, d.z);
        let toward = across.dot(self.front);
        let up = d.y * self.down.y - toward * self.down.x;
        // Positive depth is farther from the viewer than `centre`.
        let depth = -toward * self.down.y - d.y * self.down.x;
        let persp = self.focal / (self.focal + depth).max(0.25 * self.focal);
        dvec2(across.dot(self.right()) * persp, up * persp)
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
        let sun2 = DVec2::from_angle(LIGHT).rotate(front);
        let to_sun = dvec3(sun2.x, LIGHT_SLOPE, sun2.y).normalize().as_vec3();
        Self {
            ground,
            to_sun,
            low,
            high,
        }
    }
    fn size(&self) -> DVec2 {
        let posts = dvec2(self.ground.across as f64, self.ground.rows() as f64);
        (posts - 1.) * self.ground.step
    }
    fn foot(&self) -> f64 {
        self.low - BASE * self.size().x.max(self.size().y)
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
    fn camera_span(&self) -> f64 {
        self.size().max_element().max(200.)
    }
    fn camera(&self, front: DVec2, down: DVec2) -> View {
        let middle = self.size() * 0.5;
        let focal = self.camera_span() * CAM_DIST;
        let centre = dvec3(middle.x, self.low + (self.high - self.low) * 0.22, middle.y);
        let eye = centre
            + dvec3(
                front.x * down.y * focal,
                down.x * focal,
                front.y * down.y * focal,
            );
        View {
            down,
            middle: Pos2::ZERO,
            scale: 1.,
            centre,
            front,
            eye,
            focal,
        }
    }

    fn surface(&self, view: &View, chart: egui::TextureId) -> Mesh {
        let g = &self.ground;
        let (across, rows) = (g.across, g.rows());
        let mut mesh = Mesh::with_texture(chart);
        let size = self.size();
        mesh.reserve_vertices(across * rows);
        mesh.reserve_triangles(2 * (across - 1) * (rows - 1));
        for idx in 0..across * rows {
            let pt = self.post(idx);
            mesh.vertices.push(egui::epaint::Vertex {
                pos: view.at(pt),
                uv: pos2((pt.x / size.x) as f32, (pt.z / size.y) as f32),
                color: Color32::WHITE,
            });
        }

        // Exact perspective back-to-front painter's order: split at camera nadir `(cam_col, cam_row)`
        // and sweep from outer edges inward toward the nadir cell.
        let step_e = g.step;
        let cam_col =
            ((view.eye.x / step_e).floor() as isize).clamp(0, (across - 1) as isize) as usize;
        let cam_row =
            ((view.eye.z / step_e).floor() as isize).clamp(0, (rows - 1) as isize) as usize;

        let row_order = (0..cam_row.min(rows - 1)).chain((cam_row.min(rows - 1)..rows - 1).rev());
        for j in row_order {
            let col_order =
                (0..cam_col.min(across - 1)).chain((cam_col.min(across - 1)..across - 1).rev());
            for i in col_order {
                let k = (j * across + i) as u32;
                let below = k + across as u32;
                mesh.add_triangle(k, k + 1, below);
                mesh.add_triangle(below, k + 1, below + 1);
            }
        }
        mesh
    }

    /// Soft grounded drop-shadow beneath the carved mountain block.
    fn paint_table_shadow(&self, painter: &egui::Painter, view: &View) {
        let size = self.size();
        let foot = self.foot();
        let pad = size * 0.045;
        let corners = [
            dvec3(-pad.x, foot, -pad.y),
            dvec3(size.x + pad.x, foot, -pad.y),
            dvec3(size.x + pad.x, foot, size.y + pad.y),
            dvec3(-pad.x, foot, size.y + pad.y),
        ];
        let centre =
            view.at(dvec3(size.x * 0.5, foot, size.y * 0.5) + dvec3(0.0, -size.x * 0.012, 0.0));
        for (grow, alpha) in [(1.07_f32, 34_u8), (1.02, 58), (0.97, 85)] {
            let mut mesh = Mesh::default();
            mesh.colored_vertex(centre, Color32::from_black_alpha(alpha));
            for c in corners {
                let p = view.at(c);
                let out = centre + (p - centre) * grow + egui::vec2(2.0, 6.0 * grow);
                mesh.colored_vertex(out, Color32::TRANSPARENT);
            }
            for i in 0..4_u32 {
                mesh.add_triangle(0, 1 + i, 1 + (i + 1) % 4);
            }
            painter.add(Shape::mesh(mesh));
        }
    }

    /// Carved geological strata plinth faces with a crisp snowpack rim.
    fn paint_sides(&self, painter: &egui::Painter, view: &View) {
        let g = &self.ground;
        let (across, rows) = (g.across, g.rows());
        let size = self.size();
        let foot = self.foot();
        let sides = [
            (dvec2(0., -1.), dvec3(size.x * 0.5, foot, 0.), 0, 1, across),
            (
                dvec2(0., 1.),
                dvec3(size.x * 0.5, foot, size.y),
                (rows - 1) * across,
                1,
                across,
            ),
            (
                dvec2(-1., 0.),
                dvec3(0., foot, size.y * 0.5),
                0,
                across,
                rows,
            ),
            (
                dvec2(1., 0.),
                dvec3(size.x, foot, size.y * 0.5),
                across - 1,
                across,
                rows,
            ),
        ];
        for (out, mid_edge, from, step, count) in sides {
            let to_cam =
                dvec2(view.eye.x - mid_edge.x, view.eye.z - mid_edge.z).normalize_or_zero();
            let facing = out.dot(to_cam) as f32;
            if facing <= 0.01 {
                continue;
            }
            let sun_side = out
                .dot(dvec2(self.to_sun.x as f64, self.to_sun.z as f64))
                .max(0.0) as f32;
            let shade = 0.42 + 0.38 * facing + 0.28 * sun_side;
            let lit = |c: [f32; 3]| {
                let [r, gr, b] = c.map(|v| (v * shade).clamp(0., 255.) as u8);
                Color32::from_rgb(r, gr, b)
            };
            let mut mesh = Mesh::default();
            let mut rim = Vec::with_capacity(count);
            for n in 0..count {
                let idx = from + n * step;
                let top = self.post(idx);
                let crust_y = (top.y - (top.y - foot) * 0.09).max(foot);
                let strata_y = foot + (top.y - foot) * 0.44;
                let p_top = view.at(top);
                let p_crust = view.at(top.with_y(crust_y));
                let p_strata = view.at(top.with_y(strata_y));
                let p_foot = view.at(top.with_y(foot));
                rim.push(p_top);

                // Snowpack cap -> dark slate upper bed -> deep granite base.
                let snow_cap = self.ground.cover[idx].rock < 0.55;
                let c_top = if snow_cap {
                    lit([172., 204., 238.])
                } else {
                    lit([74., 88., 112.])
                };
                let c_upper = lit([46., 64., 96.]);
                let c_mid = lit([32., 47., 76.]);
                let c_low = lit([15., 25., 48.]);
                for (pt, col) in [
                    (p_top, c_top),
                    (p_crust, c_upper),
                    (p_strata, c_mid),
                    (p_foot, c_low),
                ] {
                    mesh.colored_vertex(pt, col);
                }
                if n > 0 {
                    let base = mesh.vertices.len() as u32 - 8;
                    for band in 0..3_u32 {
                        let a = base + band;
                        let b = a + 1;
                        let c = a + 4;
                        let d = c + 1;
                        mesh.add_triangle(a, c, b);
                        mesh.add_triangle(b, c, d);
                    }
                }
            }
            painter.add(Shape::mesh(mesh));
            let edge = Stroke::new(
                1.2,
                Color32::from_rgba_unmultiplied(210, 236, 255, (55. + 65. * facing) as u8),
            );
            painter.add(Shape::line(rim, edge));
        }
    }
}
