//! Draws a place as a carved perspective diorama on a table, for the menus.
//! Exact quadrant-split painter's order around the camera nadir keeps occlusion
//! artifact-free without a hardware depth buffer, while lighting, contours and
//! snow sheen respond live as the mountain turns.
mod chart;
pub use chart::Projection;

use egui::{Color32, Mesh, Pos2, Rect, Shape, Stroke, pos2};
use firn_world::{Cover, Miniature};
use glam::{DVec2, DVec3, Vec3, dvec2, dvec3};

/// Sine and cosine of the angle from which the viewer looks down (~26.5 degrees).
const DOWN: DVec2 = dvec2(0.4462, 0.8949);
/// Distance of the perspective camera from the model centre, in model widths.
const CAM_DIST: f64 = 2.65;
/// The model turns this far to each side by default, radians.
const SWAY: f64 = 0.38;
/// World-fixed key light azimuth relative to the mountain's front, radians.
const LIGHT: f64 = 1.38;
/// Height of the key light over the horizon, as a slope.
const LIGHT_SLOPE: f64 = 0.48;
/// Thickness of the carved plinth below lowest ground, as a share of width.
const BASE: f64 = 0.046;

#[derive(Clone, Copy)]
struct PostShade {
    normal: Vec3,
    albedo: Vec3,
    sun_vis: f32,
    sky_ao: f32,
    gloss: f32,
    contour: f32,
    elev: f32,
    canopy_lift: f32,
}

pub struct Relief {
    ground: Miniature,
    posts: Vec<PostShade>,
    /// Unit vector from the middle to where the viewer stands, as (x, z).
    front: DVec2,
    to_sun: Vec3,
    low: f64,
    high: f64,
    /// Half the width, and the reach above and below the middle, whichever way
    /// it turns.
    room: [f64; 3],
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
        let posts = bake_posts(&ground, sun2, low, high);
        let mut relief = Self {
            posts,
            ground,
            front,
            to_sun,
            low,
            high,
            room: [1.; 3],
        };
        let mut room = [f64::MIN; 3];
        for turn in [-2.0, -1., -0.5, 0., 0.5, 1., 2.0].map(|t| t * SWAY) {
            let view = relief.turned(turn);
            let step = (relief.ground.across / 80).max(1);
            for j in (0..relief.ground.rows()).step_by(step) {
                for i in (0..relief.ground.across).step_by(step) {
                    let post = relief.post(j * relief.ground.across + i);
                    let (top, foot) = (view.flat(post), view.flat(post.with_y(relief.foot())));
                    room[0] = room[0].max(top.x.abs()).max(foot.x.abs());
                    room[1] = room[1].max(top.y);
                    room[2] = room[2].max(-foot.y);
                }
            }
        }
        relief.room = room.map(|v| v * 1.03);
        relief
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
        let y = f64::from(self.ground.heights[k]) + f64::from(self.posts[k].canopy_lift);
        dvec3(i as f64 * step, y, j as f64 * step)
    }
    fn raw_post(&self, k: usize) -> DVec3 {
        let (i, j) = (k % self.ground.across, k / self.ground.across);
        let step = self.ground.step;
        dvec3(
            i as f64 * step,
            self.ground.heights[k].into(),
            j as f64 * step,
        )
    }
    fn turned(&self, turn: f64) -> View {
        self.camera(DVec2::from_angle(turn).rotate(self.front), DOWN)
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
    /// Fits the model into `rect`, turned to one side or the other.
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
    /// Draws every `every`th post with live perspective, specular snow sheen and contours.
    pub fn paint(&self, painter: &egui::Painter, view: &View, every: usize) {
        if every <= 2 {
            self.paint_table_shadow(painter, view);
        }
        painter.add(Shape::mesh(self.surface(view, every, None)));
        self.paint_sides(painter, view, every);
    }

    fn surface(&self, view: &View, every: usize, chart: Option<egui::TextureId>) -> Mesh {
        let g = &self.ground;
        let (across, rows) = ((g.across - 1) / every + 1, (g.rows() - 1) / every + 1);
        let mut mesh = Mesh::with_texture(chart.unwrap_or_default());
        let size = self.size();
        mesh.reserve_vertices(across * rows);
        mesh.reserve_triangles(2 * (across - 1) * (rows - 1));

        // Keep sun fixed relative to the mountain or give a subtle studio rim as it orbits.
        // Rotating a studio key light slightly toward the viewer keeps rotating faces dramatic.
        let view_sun_2d = DVec2::from_angle(LIGHT * 0.72).rotate(view.front);
        let key_dir = Vec3::new(
            view_sun_2d.x as f32,
            LIGHT_SLOPE as f32,
            view_sun_2d.y as f32,
        )
        .normalize();
        // Mix baked terrain self-shadow sun with studio rim key so rotating feels alive!
        let to_sun = (self.to_sun * 0.65 + key_dir * 0.35).normalize();
        let to_eye = (view.eye - view.centre).normalize().as_vec3();
        let half_vec = (to_sun + to_eye).normalize_or_zero();
        let contour_weight = if every <= 2 { 1.0 } else { 0.0 };

        for row in 0..rows {
            let gj = (row * every).min(g.rows() - 1);
            for col in 0..across {
                let gi = (col * every).min(g.across - 1);
                let idx = gj * g.across + gi;
                if chart.is_some() {
                    let pt = self.raw_post(idx);
                    mesh.vertices.push(egui::epaint::Vertex {
                        pos: view.at(pt),
                        uv: pos2((pt.x / size.x) as f32, (pt.z / size.y) as f32),
                        color: Color32::WHITE,
                    });
                } else {
                    let p = self.post(idx);
                    let color =
                        self.shade_live(&self.posts[idx], to_sun, to_eye, half_vec, contour_weight);
                    mesh.colored_vertex(view.at(p), color);
                }
            }
        }

        // Exact perspective back-to-front painter's order: split at camera nadir `(cam_col, cam_row)`
        // and sweep from outer edges inward toward the nadir cell.
        let step_e = g.step * every as f64;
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

    fn shade_live(
        &self,
        s: &PostShade,
        to_sun: Vec3,
        to_eye: Vec3,
        half_vec: Vec3,
        contour_weight: f32,
    ) -> Color32 {
        let ndl = s.normal.dot(to_sun).max(0.0);
        // Smooth wrap on snow slopes so subtle bowl rolls show tonal gradation.
        let wrap = ((s.normal.dot(to_sun) + 0.14) / 1.14).clamp(0.0, 1.0);
        let direct = s.sun_vis * (0.68 * ndl + 0.32 * wrap * wrap);
        let ndv = s.normal.dot(to_eye).clamp(0.0, 1.0);
        let rim = (1.0 - ndv).powi(3);
        let spec = s.normal.dot(half_vec).max(0.0).powf(26.0) * s.gloss * (0.35 + 0.65 * s.sun_vis);

        let sky_col = Vec3::new(0.115, 0.215, 0.42) * s.sky_ao
            + Vec3::new(0.055, 0.11, 0.22) * rim * (0.5 + 0.5 * s.elev);
        let sun_col = Vec3::new(1.06, 0.90, 0.72) * direct;
        let mut lin = s.albedo * (sky_col + sun_col)
            + Vec3::new(0.95, 0.97, 1.0) * spec * 0.28
            + Vec3::new(0.24, 0.46, 0.78) * rim * s.gloss * 0.12;

        // Subtle topographic contour lines on open snow/alpine faces.
        lin *= 1.0 - s.contour * contour_weight;

        // Delicate cold valley mist at lower elevations for aerial depth.
        let mist = (1.0 - s.elev).powi(2) * 0.16;
        lin = lin.lerp(Vec3::new(0.11, 0.21, 0.38), mist);

        let to_srgb = |c: f32| (c.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0 + 0.5) as u8;
        Color32::from_rgb(to_srgb(lin.x), to_srgb(lin.y), to_srgb(lin.z))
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
    fn paint_sides(&self, painter: &egui::Painter, view: &View, every: usize) {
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
            let mut rim = Vec::with_capacity(count / every + 2);
            let indices: Vec<usize> = (0..count)
                .step_by(every)
                .chain((!(count - 1).is_multiple_of(every)).then_some(count - 1))
                .collect();
            for (col_idx, &n) in indices.iter().enumerate() {
                let idx = from + n * step;
                let top = self.raw_post(idx);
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
                if col_idx > 0 {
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
                if every <= 2 { 1.2 } else { 0.8 },
                Color32::from_rgba_unmultiplied(210, 236, 255, (55. + 65. * facing) as u8),
            );
            painter.add(Shape::line(rim, edge));
        }
    }

    /// The point on the ground at `x`, `z`, and whether the viewer sees it past ridges.
    pub fn ground(&self, view: &View, x: f64, z: f64) -> (DVec3, bool) {
        let g = &self.ground;
        let p = dvec3(x, g.height(x, z), z);
        let size = self.size();
        let to_eye = view.eye - p;
        let flat = dvec2(to_eye.x, to_eye.z);
        let dist = flat.length();
        if dist < 1e-3 {
            return (p, true);
        }
        let dir = flat / dist;
        let rise = to_eye.y / dist;
        let mut far = 1.35 * g.step;
        while far < dist {
            let at = dvec2(x, z) + dir * far;
            let ray = p.y + far * rise;
            let outside = at.min_element() < 0. || at.x > size.x || at.y > size.y;
            if ray > self.high || outside {
                return (p, true);
            }
            if g.height(at.x, at.y) > ray + 0.12 * g.step {
                return (p, false);
            }
            far += g.step * 0.9;
        }
        (p, true)
    }
}

/// Precomputes view-independent normals, ray-marched horizon shadows, multi-scale
/// sky occlusion, contours and surface albedo for every post.
fn bake_posts(g: &Miniature, sun: DVec2, low: f64, high: f64) -> Vec<PostShade> {
    let to_sun = dvec3(sun.x, LIGHT_SLOPE, sun.y).normalize();
    let (across, rows) = (g.across as i32, g.rows() as i32);
    let span_y = (high - low).max(1.0);
    let y = |i: i32, j: i32| {
        let k = j.clamp(0, rows - 1) * across + i.clamp(0, across - 1);
        f64::from(g.heights[k as usize])
    };
    g.cover
        .iter()
        .enumerate()
        .map(|(k, cover): (usize, &Cover)| {
            let (i, j) = (k as i32 % across, k as i32 / across);
            let here = y(i, j);
            let slope = dvec2(y(i + 1, j) - y(i - 1, j), y(i, j + 1) - y(i, j - 1)) / (2. * g.step);
            let grad = slope.length();
            let normal = dvec3(-slope.x, 1., -slope.y).normalize();

            // Horizon shadow march toward sun.
            let mut over = f64::MIN;
            let mut far = 1.;
            while here + far * g.step * LIGHT_SLOPE < high {
                let at = dvec2(f64::from(i), f64::from(j)) + sun * far;
                let (a, b) = (at.x.round() as i32, at.y.round() as i32);
                if a < 0 || b < 0 || a >= across || b >= rows {
                    break;
                }
                over = over.max((y(a, b) - here) / (far * g.step) - LIGHT_SLOPE);
                far += 1. + 0.045 * far;
            }
            let sun_vis = (1. - smooth(-0.055, 0.055, over)) as f32;
            let _ = to_sun;

            // Two-scale sky ambient occlusion (tight gully + broad bowl).
            let ring = |r: i32| {
                [
                    (r, 0),
                    (-r, 0),
                    (0, r),
                    (0, -r),
                    (r, r),
                    (-r, -r),
                    (r, -r),
                    (-r, r),
                ]
                .iter()
                .map(|&(a, b)| y(i + a, j + b))
                .sum::<f64>()
                    / 8.
            };
            let tight = (ring(2) - here) / (2. * g.step);
            let broad = (ring(6) - here) / (6. * g.step);
            let sky_ao =
                (0.76 + 0.24 * normal.y - 0.85 * tight - 0.75 * broad).clamp(0.36, 1.16) as f32;

            let elev = ((here - low) / span_y).clamp(0.0, 1.0) as f32;
            let steep_rock = smooth(0.76, 0.56, normal.y) as f32;
            let rock_share = cover
                .rock
                .max(cover.cliff * 0.85)
                .max(steep_rock * 0.82)
                .min(0.95);
            let tree_share = (cover.trees * (1.0 - rock_share * 0.65)).clamp(0.0, 1.0);

            // Hypsometric snow tint: crisp cold blue-white in bowls, pure bright crest snow up high.
            let snow = Vec3::new(0.85, 0.91, 0.97).lerp(Vec3::new(0.94, 0.96, 0.99), elev);
            let groomed = Vec3::new(0.76, 0.90, 1.0);
            let dyed = Vec3::new(0.58, 0.82, 1.0);
            // Stratified alpine rock: warm ochre/granite bands mixed into dark slate.
            let band = ((here * 0.055 + f64::from(i) * 0.03).sin() * 0.5 + 0.5) as f32;
            let rock = Vec3::new(0.11, 0.13, 0.17).lerp(Vec3::new(0.25, 0.21, 0.18), band * 0.65);
            // Frosted evergreen canopy with subtle stipple variation.
            let stipple = ((((i as u32).wrapping_mul(73_856_093)
                ^ (j as u32).wrapping_mul(19_349_663))
                & 255) as f32)
                / 255.0;
            let pine = Vec3::new(0.025, 0.072, 0.076)
                .lerp(Vec3::new(0.16, 0.26, 0.30), 0.28 * stipple * elev);

            let albedo = snow
                .lerp(groomed, cover.groomed * 0.85)
                .lerp(dyed, cover.piste * 0.45)
                .lerp(rock, rock_share)
                .lerp(pine, 0.92 * tree_share);

            let gloss = ((0.35 + 0.55 * cover.groomed + 0.25 * elev)
                * (1.0 - rock_share * 0.85)
                * (1.0 - tree_share * 0.9))
                .clamp(0.04, 1.0);

            // Clean anti-aliased 50 m minor and 200 m major contours on open snow.
            let pitch = grad.max(0.035);
            let line = |step: f64, width: f64| {
                let d = (here - (here / step).round() * step).abs() / (pitch * g.step);
                (1.0 - smooth(width * 0.45, width, d)) as f32
            };
            let open_snow = (1.0 - tree_share) * (1.0 - rock_share * 0.65);
            let contour = (0.085 * line(50.0, 0.85) + 0.16 * line(200.0, 1.15)) * open_snow;
            // Slight physical canopy relief so forested valleys have tactile texture.
            let canopy_lift = tree_share * (1.8 + 2.4 * stipple);

            PostShade {
                normal: normal.as_vec3(),
                albedo,
                sun_vis,
                sky_ao,
                gloss,
                contour,
                elev,
                canopy_lift,
            }
        })
        .collect()
}

fn smooth(from: f64, to: f64, x: f64) -> f64 {
    firn_sim::math::smoothstep(from, to, x)
}
