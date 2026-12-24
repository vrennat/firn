//! Records `DemoSim` on `TestHill` and on the real mountain (`firn_world`),
//! plans cinematic replay clips with `Director`, and renders contact sheets
//! (frames per shot) to `evidence/11/replay/` using a CPU software rasterizer.
//!
//! Run with: `cargo run -p firn-app --example replay_strip`

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

use firn_app::character::animate::{AnimView, Animator};
use firn_app::character::skeleton::Skeleton;
use firn_app::character::wear::{self, Detail, Table};
use firn_app::character::{CharacterTuning, Look};
use firn_app::mesh::{SkinMesh, SkinPose};
use firn_app::replay::buffer::snapshot_anchor;
use firn_app::replay::director::{
    CameraSide, has_clear_los, point_clear_of_obstacles, project_point, skier_chest_world,
};
use firn_app::replay::{ReplayBuffer, ReplayClip, ReplayConfig, ReplayFrame, ReplayPlayer, scrub};
use firn_sim::demo::DemoSim;
use firn_sim::ski::{SkiPreset, SkiShape};
use firn_sim::snow::{SnowTuning, SurfaceKind};
use firn_sim::terrain::{Obstacle, ObstacleKind, Terrain};
use firn_sim::test_hill::{Lane, TestHill};
use firn_sim::weather::presets;
use firn_world::{DEFAULT_SEED, World};
use glam::{DQuat, DVec3, Mat3, Mat4, Vec3, Vec4};

const PANEL_W: usize = 420;
const PANEL_H: usize = 240;
const COLS: usize = 4;
const PAD: usize = 6;
const HEADER_H: usize = 20;

struct Framebuffer {
    w: usize,
    h: usize,
    color: Vec<[f32; 3]>,
    depth: Vec<f32>,
}

impl Framebuffer {
    fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            color: vec![[0.05, 0.07, 0.11]; w * h],
            depth: vec![f32::INFINITY; w * h],
        }
    }

    fn clear_sky(&mut self, cam_rot: DQuat) {
        let fwd = (cam_rot * DVec3::Z).as_vec3();
        let sun_dir = Vec3::new(0.45, 0.52, -0.72).normalize();
        for y in 0..self.h {
            let v = y as f32 / (self.h.max(1) - 1) as f32;
            let zenith = Vec3::new(0.09, 0.24, 0.56);
            let horizon = Vec3::new(0.62, 0.80, 0.96);
            let t = (v * 1.15).clamp(0.0, 1.0).powf(0.75);
            let mut c = zenith.lerp(horizon, t);
            // Subtle warm atmospheric haze when facing toward the low sun.
            let sun_amt = fwd.dot(sun_dir).clamp(0.0, 1.0).powi(3);
            c = c.lerp(
                Vec3::new(1.05, 0.92, 0.72),
                sun_amt * 0.28 * (1.0 - v * 0.6),
            );
            for x in 0..self.w {
                let idx = y * self.w + x;
                self.color[idx] = c.to_array();
                self.depth[idx] = f32::INFINITY;
            }
        }
    }

    fn set_pixel_ui(&mut self, x: usize, y: usize, col: [f32; 3]) {
        if x < self.w && y < self.h {
            self.color[y * self.w + x] = col;
        }
    }

    fn fill_rect(&mut self, x0: usize, y0: usize, w: usize, h: usize, col: [f32; 3], alpha: f32) {
        let x1 = (x0 + w).min(self.w);
        let y1 = (y0 + h).min(self.h);
        for y in y0..y1 {
            for x in x0..x1 {
                let idx = y * self.w + x;
                for c in 0..3 {
                    self.color[idx][c] = self.color[idx][c] * (1.0 - alpha) + col[c] * alpha;
                }
            }
        }
    }

    fn draw_text(&mut self, x: usize, y: usize, text: &str, col: [f32; 3]) {
        let mut cx = x;
        for ch in text.chars() {
            let glyph = glyph_5x7(ch);
            for (row, &bits) in glyph.iter().enumerate() {
                for col_i in 0..5 {
                    if (bits >> (4 - col_i)) & 1 != 0 {
                        self.set_pixel_ui(cx + col_i, y + row, col);
                    }
                }
            }
            cx += 6;
        }
    }

    fn blit_from(&mut self, src: &Framebuffer, dst_x: usize, dst_y: usize) {
        for y in 0..src.h {
            if dst_y + y >= self.h {
                break;
            }
            for x in 0..src.w {
                if dst_x + x >= self.w {
                    break;
                }
                self.color[(dst_y + y) * self.w + (dst_x + x)] = src.color[y * src.w + x];
            }
        }
    }

    fn save_png(&self, path: &Path) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create evidence dir");
        }
        let file = File::create(path).expect("create png");
        let w = BufWriter::new(file);
        let mut encoder = png::Encoder::new(w, self.w as u32, self.h as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("png header");

        let mut bytes = Vec::with_capacity(self.w * self.h * 3);
        for &[r, g, b] in &self.color {
            let tm = |x: f32| -> u8 {
                let mapped = x / (1.0 + 0.35 * x);
                let srgb = mapped.clamp(0.0, 1.0).powf(1.0 / 2.2);
                (srgb * 255.0 + 0.5).clamp(0.0, 255.0) as u8
            };
            bytes.push(tm(r));
            bytes.push(tm(g));
            bytes.push(tm(b));
        }
        writer.write_image_data(&bytes).expect("write png data");
    }
}

#[derive(Clone, Copy)]
struct ShadedVert {
    pos: Vec3,
    normal: Vec3,
    color: Vec3,
    gloss: f32,
}

/// Camera using Firn's orientation convention (`+Z` forward, `+Y` up, `+X` left) in local origin coordinates.
struct CamMatrix {
    eye: Vec3,
    vp: Mat4,
}

impl CamMatrix {
    fn from_frame(frame: &ReplayFrame, origin: DVec3, aspect: f32) -> Self {
        let eye = (frame.camera_position - origin).as_vec3();
        let fwd = (frame.camera_orientation * DVec3::Z).as_vec3().normalize();
        let up = (frame.camera_orientation * DVec3::Y).as_vec3().normalize();
        let right = fwd.cross(up).normalize();
        let u = right.cross(fwd);
        let view = Mat4::from_cols(
            Vec4::new(right.x, u.x, -fwd.x, 0.0),
            Vec4::new(right.y, u.y, -fwd.y, 0.0),
            Vec4::new(right.z, u.z, -fwd.z, 0.0),
            Vec4::new(-right.dot(eye), -u.dot(eye), fwd.dot(eye), 1.0),
        );
        let near = 0.12f32;
        let far = 260.0f32;
        let fy = 1.0 / (frame.fov_y_rad * 0.5).tan();
        let fx = fy / aspect.max(1e-4);
        let r = far / (near - far);
        let proj = Mat4::from_cols(
            Vec4::new(fx, 0.0, 0.0, 0.0),
            Vec4::new(0.0, fy, 0.0, 0.0),
            Vec4::new(0.0, 0.0, r, -1.0),
            Vec4::new(0.0, 0.0, r * near, 0.0),
        );
        Self {
            eye,
            vp: proj * view,
        }
    }
}

fn shade(v: ShadedVert, eye: Vec3) -> [f32; 3] {
    let sun_dir = Vec3::new(0.45, 0.72, -0.52).normalize();
    let sun_col = Vec3::new(1.24, 1.15, 1.02);
    let sky_col = Vec3::new(0.30, 0.48, 0.80);
    let bounce_col = Vec3::new(0.38, 0.46, 0.62);

    let n = v.normal.normalize_or_zero();
    let view = (eye - v.pos).normalize_or_zero();
    // Wrapped diffuse gives snow a soft, luminous feel with cool blue shadow fill.
    let ndl = ((n.dot(sun_dir) + 0.18) / 1.18).clamp(0.0, 1.0);
    let hemi = (n.y * 0.5 + 0.5).clamp(0.0, 1.0);
    let ambient = bounce_col.lerp(sky_col, hemi) * 0.52;
    let half_v = (sun_dir + view).normalize_or_zero();
    let spec = Vec3::ONE * (n.dot(half_v).max(0.0).powf(24.0 + v.gloss * 64.0) * 0.35 * v.gloss);
    (v.color * (ambient + sun_col * ndl * 0.92) + spec).to_array()
}

fn rasterize(
    fb: &mut Framebuffer,
    verts: &[ShadedVert],
    indices: &[u32],
    cam: &CamMatrix,
    double_sided: bool,
) {
    let wf = fb.w as f32;
    let hf = fb.h as f32;
    for tri in indices.as_chunks::<3>().0 {
        let va = verts[tri[0] as usize];
        let vb = verts[tri[1] as usize];
        let vc = verts[tri[2] as usize];

        let ca = cam.vp * Vec4::new(va.pos.x, va.pos.y, va.pos.z, 1.0);
        let cb = cam.vp * Vec4::new(vb.pos.x, vb.pos.y, vb.pos.z, 1.0);
        let cc = cam.vp * Vec4::new(vc.pos.x, vc.pos.y, vc.pos.z, 1.0);
        if ca.w <= 0.12 || cb.w <= 0.12 || cc.w <= 0.12 {
            continue;
        }
        let na = ca.truncate() / ca.w;
        let nb = cb.truncate() / cb.w;
        let nc = cc.truncate() / cc.w;
        let sa = Vec3::new((na.x * 0.5 + 0.5) * wf, (0.5 - na.y * 0.5) * hf, na.z);
        let sb = Vec3::new((nb.x * 0.5 + 0.5) * wf, (0.5 - nb.y * 0.5) * hf, nb.z);
        let sc = Vec3::new((nc.x * 0.5 + 0.5) * wf, (0.5 - nc.y * 0.5) * hf, nc.z);

        let area = (sb.x - sa.x) * (sc.y - sa.y) - (sb.y - sa.y) * (sc.x - sa.x);
        if (!double_sided && area >= -1e-4) || area.abs() < 1e-4 {
            continue;
        }
        let inv_area = 1.0 / area;

        let min_x = sa.x.min(sb.x).min(sc.x).floor().max(0.0) as usize;
        let max_x = sa.x.max(sb.x).max(sc.x).ceil().min(wf - 1.0) as usize;
        let min_y = sa.y.min(sb.y).min(sc.y).floor().max(0.0) as usize;
        let max_y = sa.y.max(sb.y).max(sc.y).ceil().min(hf - 1.0) as usize;
        if min_x > max_x || min_y > max_y {
            continue;
        }
        let inv_wa = 1.0 / ca.w;
        let inv_wb = 1.0 / cb.w;
        let inv_wc = 1.0 / cc.w;

        for py in min_y..=max_y {
            let fy = py as f32 + 0.5;
            for px in min_x..=max_x {
                let fx = px as f32 + 0.5;
                let w0 = ((sc.x - sb.x) * (fy - sb.y) - (sc.y - sb.y) * (fx - sb.x)) * inv_area;
                let w1 = ((sa.x - sc.x) * (fy - sc.y) - (sa.y - sc.y) * (fx - sc.x)) * inv_area;
                let w2 = 1.0 - w0 - w1;
                if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                    continue;
                }
                let z = w0 * sa.z + w1 * sb.z + w2 * sc.z;
                let idx = py * fb.w + px;
                if z >= fb.depth[idx] || z < 0.0 {
                    continue;
                }
                fb.depth[idx] = z;

                let pw0 = w0 * inv_wa;
                let pw1 = w1 * inv_wb;
                let pw2 = w2 * inv_wc;
                let inv_pw = 1.0 / (pw0 + pw1 + pw2);
                let (b0, b1, b2) = (pw0 * inv_pw, pw1 * inv_pw, pw2 * inv_pw);
                let v = ShadedVert {
                    pos: va.pos * b0 + vb.pos * b1 + vc.pos * b2,
                    normal: (va.normal * b0 + vb.normal * b1 + vc.normal * b2).normalize_or_zero(),
                    color: va.color * b0 + vb.color * b1 + vc.color * b2,
                    gloss: va.gloss * b0 + vb.gloss * b1 + vc.gloss * b2,
                };
                fb.color[idx] = shade(v, cam.eye);
            }
        }
    }
}

fn render_terrain(fb: &mut Framebuffer, cam: &CamMatrix, terrain: &dyn Terrain, origin: DVec3) {
    let grid = 34usize;
    let half_span = 68.0f64;
    let mut verts = Vec::with_capacity((grid + 1) * (grid + 1));
    let mut indices = Vec::with_capacity(grid * grid * 6);
    let bounds = terrain.bounds();

    for iz in 0..=grid {
        let vz = (iz as f64 / grid as f64) * 2.0 - 1.0;
        // Nonlinear density puts finer mesh resolution near the skier.
        let dz = vz.signum() * vz.abs().powf(1.35) * half_span;
        let wz = (origin.z + dz).clamp(bounds.min_z + 0.5, bounds.max_z - 0.5);
        for ix in 0..=grid {
            let vx = (ix as f64 / grid as f64) * 2.0 - 1.0;
            let dx = vx.signum() * vx.abs().powf(1.35) * half_span;
            let wx = (origin.x + dx).clamp(bounds.min_x + 0.5, bounds.max_x - 0.5);
            let s = terrain.surface(wx, wz);
            let desc = terrain.appearance(wx, wz);
            let base_col = match desc.dominant() {
                SurfaceKind::Powder => Vec3::new(0.89, 0.94, 0.99),
                SurfaceKind::Groomed => Vec3::new(0.84, 0.90, 0.97),
                SurfaceKind::Ice => Vec3::new(0.66, 0.82, 0.96),
                SurfaceKind::Rock => Vec3::new(0.36, 0.39, 0.44),
                _ => Vec3::new(0.85, 0.90, 0.96),
            };
            // Subtle elevation contour bands so terrain relief and rollovers read crisply.
            let contour = (((s.height * 0.25).fract() - 0.5).abs() < 0.03) as i32 as f32;
            let c = base_col * (1.0 - 0.06 * contour);
            verts.push(ShadedVert {
                pos: (DVec3::new(wx, s.height, wz) - origin).as_vec3(),
                normal: s.normal().as_vec3(),
                color: c,
                gloss: 0.22 + 0.55 * desc.hardness,
            });
        }
    }
    let stride = grid + 1;
    for iz in 0..grid {
        for ix in 0..grid {
            let a = (iz * stride + ix) as u32;
            let b = a + 1;
            let c = a + stride as u32;
            let d = c + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    rasterize(fb, &verts, &indices, cam, false);
}

fn render_obstacles(fb: &mut Framebuffer, cam: &CamMatrix, terrain: &dyn Terrain, origin: DVec3) {
    let mut obs = Vec::new();
    terrain.obstacles(origin.x, origin.z, 65.0, &mut |o: &Obstacle| {
        obs.push(*o);
    });
    let mut verts = Vec::new();
    let mut indices = Vec::new();
    for o in obs {
        let p = (o.position - origin).as_vec3();
        match o.kind {
            ObstacleKind::Tree => {
                // Pine tree: brown trunk + 2 tiered dark-evergreen cones.
                let r = (o.radius as f32).max(0.20);
                let h = (o.height as f32).clamp(4.0, 14.0);
                push_cone(
                    &mut verts,
                    &mut indices,
                    p,
                    r * 1.1,
                    h * 0.32,
                    Vec3::new(0.28, 0.19, 0.12),
                );
                push_cone(
                    &mut verts,
                    &mut indices,
                    p + Vec3::Y * (h * 0.20),
                    (r * 5.2).clamp(1.1, 2.2),
                    h * 0.62,
                    Vec3::new(0.11, 0.26, 0.17),
                );
                push_cone(
                    &mut verts,
                    &mut indices,
                    p + Vec3::Y * (h * 0.50),
                    (r * 3.6).clamp(0.8, 1.6),
                    h * 0.50,
                    Vec3::new(0.14, 0.31, 0.20),
                );
            }
            ObstacleKind::Rock => {
                let r = (o.radius as f32).max(0.45);
                push_octahedron(
                    &mut verts,
                    &mut indices,
                    p + Vec3::Y * (r * 0.25),
                    r,
                    Vec3::new(0.38, 0.42, 0.48),
                );
            }
        }
    }
    if !indices.is_empty() {
        rasterize(fb, &verts, &indices, cam, true);
    }
}

fn push_cone(
    verts: &mut Vec<ShadedVert>,
    indices: &mut Vec<u32>,
    base: Vec3,
    radius: f32,
    height: f32,
    col: Vec3,
) {
    let segs = 6usize;
    let apex_idx = verts.len() as u32;
    let apex = base + Vec3::Y * height;
    verts.push(ShadedVert {
        pos: apex,
        normal: Vec3::Y,
        color: col * 1.15,
        gloss: 0.08,
    });
    let ring_start = verts.len() as u32;
    for i in 0..segs {
        let a = (i as f32 / segs as f32) * std::f32::consts::TAU;
        let dir = Vec3::new(a.cos(), 0.0, a.sin());
        let n = (dir + Vec3::Y * 0.45).normalize();
        verts.push(ShadedVert {
            pos: base + dir * radius,
            normal: n,
            color: col,
            gloss: 0.06,
        });
    }
    for i in 0..segs {
        let a = ring_start + i as u32;
        let b = ring_start + ((i + 1) % segs) as u32;
        indices.extend_from_slice(&[apex_idx, b, a]);
    }
}

fn push_octahedron(
    verts: &mut Vec<ShadedVert>,
    indices: &mut Vec<u32>,
    center: Vec3,
    r: f32,
    col: Vec3,
) {
    let base = verts.len() as u32;
    let pts = [
        Vec3::new(0.0, r * 0.85, 0.0),
        Vec3::new(r, 0.0, 0.0),
        Vec3::new(0.0, 0.0, r),
        Vec3::new(-r, 0.0, 0.0),
        Vec3::new(0.0, 0.0, -r),
        Vec3::new(0.0, -r * 0.65, 0.0),
    ];
    for p in pts {
        verts.push(ShadedVert {
            pos: center + p,
            normal: p.normalize(),
            color: col,
            gloss: 0.12,
        });
    }
    let tris = [
        [0, 2, 1],
        [0, 3, 2],
        [0, 4, 3],
        [0, 1, 4],
        [5, 1, 2],
        [5, 2, 3],
        [5, 3, 4],
        [5, 4, 1],
    ];
    for t in tris {
        indices.extend_from_slice(&[base + t[0], base + t[1], base + t[2]]);
    }
}

fn render_tracks_and_spray(
    fb: &mut Framebuffer,
    cam: &CamMatrix,
    clip: &ReplayClip,
    frame: &ReplayFrame,
    origin: DVec3,
    terrain: &dyn Terrain,
) {
    // 1. Ski marks up to replay_time rendered as crisp carved snow tracks.
    let seg = clip
        .sample_snapshot(frame.replay_time)
        .map_or(0, |s| s.segment_id);
    let marks = clip.marks_up_to(frame.replay_time, seg);
    let mut verts = Vec::new();
    let mut indices = Vec::new();
    let step = (marks.len() / 550).max(1);
    for m in marks.iter().step_by(step) {
        let p = m.position;
        if (p - origin).length_squared() > 55.0 * 55.0 {
            continue;
        }
        let g = terrain.height(p.x, p.z);
        let center = (DVec3::new(p.x, g + 0.035, p.z) - origin).as_vec3();
        let along = m.along.as_vec3().normalize_or_zero() * (m.length.max(0.18) * 1.4);
        let across = m.across.as_vec3().normalize_or_zero() * (m.half_width.max(0.08) * 1.3);
        let base = verts.len() as u32;
        let depth = (m.depth[0].max(m.depth[1])).clamp(0.0, 0.35);
        let shade_col =
            Vec3::new(0.46, 0.60, 0.80).lerp(Vec3::new(0.32, 0.45, 0.68), (depth * 3.0).min(1.0));
        for pt in [
            center - along - across,
            center - along + across,
            center + along + across,
            center + along - across,
        ] {
            verts.push(ShadedVert {
                pos: pt,
                normal: Vec3::Y,
                color: shade_col,
                gloss: 0.35,
            });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    if !indices.is_empty() {
        rasterize(fb, &verts, &indices, cam, true);
    }

    // 2. Active spray plumes thrown within the last 0.65 s, integrated ballistically to replay_time.
    let spray_items = clip.spray_in((frame.replay_time - 0.65).max(0.0), frame.replay_time, seg);
    verts.clear();
    indices.clear();
    let right = (frame.camera_orientation * -DVec3::X)
        .as_vec3()
        .normalize_or_zero();
    let up = (frame.camera_orientation * DVec3::Y)
        .as_vec3()
        .normalize_or_zero();
    for sp in spray_items {
        let age = (frame.replay_time - sp.record_time).max(0.0);
        let p = sp.thrown.parcel;
        let pos_w = p.position + p.velocity * age + DVec3::new(0.0, -4.9 * age * age, 0.0);
        let g = terrain.height(pos_w.x, pos_w.z);
        if pos_w.y < g - 0.05 {
            continue;
        }
        let c = (pos_w - origin).as_vec3();
        let rad = (0.12 + 0.36 * age as f32 + (p.mass as f32).sqrt() * 0.50).clamp(0.12, 0.52);
        // Spawn a 3-puff sheet along the throwing edge so spray plumes read vividly.
        let edge_span = (sp.thrown.edge[1] - sp.thrown.edge[0]).as_vec3() * 0.45;
        for &k in &[-0.6f32, 0.0, 0.6] {
            let puff_c = c + edge_span * k + Vec3::Y * (0.06 * k.abs());
            let r = rad * (1.0 - 0.18 * k.abs());
            let base = verts.len() as u32;
            let snow_col = Vec3::new(0.97, 0.99, 1.06);
            for pt in [
                puff_c - right * r,
                puff_c + up * r,
                puff_c + right * r,
                puff_c - up * r,
            ] {
                verts.push(ShadedVert {
                    pos: pt,
                    normal: Vec3::Y,
                    color: snow_col,
                    gloss: 0.15,
                });
            }
            indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }
    if !indices.is_empty() {
        rasterize(fb, &verts, &indices, cam, true);
    }
}

fn render_character(
    fb: &mut Framebuffer,
    cam: &CamMatrix,
    mesh: &(SkinMesh, Table),
    pose: &SkinPose,
    origin: DVec3,
) {
    let (mesh, table) = mesh;
    let shift = (pose.origin - origin).as_vec3();
    let mut verts = Vec::with_capacity(mesh.vertices.len());
    for v in &mesh.vertices {
        let p0 = Vec3::from_array(v.position);
        let [x, y, z, _] = v.normal.map(|n| f32::from(n) / 32767.);
        let n0 = Vec3::new(x, y, z);
        let material = &table[usize::from(v.slot[0])];
        let mut p = Vec3::ZERO;
        let mut n = Vec3::ZERO;
        for k in 0..4 {
            let w = f32::from(v.weights[k]) / 255.;
            if w > 0.0 {
                let m = pose.bones[v.joints[k] as usize];
                p += m.transform_point3(p0) * w;
                n += (Mat3::from_mat4(m) * n0) * w;
            }
        }
        verts.push(ShadedVert {
            pos: p + shift,
            normal: n.normalize_or_zero(),
            color: Vec3::from_array(material.main()),
            gloss: 0.2,
        });
    }
    rasterize(fb, &verts, &mesh.indices, cam, false);
}

fn render_panel(
    frame: &ReplayFrame,
    clip: &ReplayClip,
    terrain: &dyn Terrain,
    mesh: &(SkinMesh, Table),
    tuning: &CharacterTuning,
    shot_idx: usize,
) -> Framebuffer {
    let mut fb = Framebuffer::new(PANEL_W, PANEL_H);
    fb.clear_sky(frame.camera_orientation);

    let origin = snapshot_anchor(&frame.snapshot);
    let aspect = PANEL_W as f32 / PANEL_H as f32;
    let cam = CamMatrix::from_frame(frame, origin, aspect);

    render_terrain(&mut fb, &cam, terrain, origin);
    render_tracks_and_spray(&mut fb, &cam, clip, frame, origin, terrain);
    render_obstacles(&mut fb, &cam, terrain, origin);

    // Animate character cleanly for this frame (skip drawing inside Helmet POV so head doesn't occlude lens).
    if frame.shot_kind != firn_app::replay::ShotKind::Helmet {
        let mut anim = Animator::new(tuning);
        let ground = |x: f64, z: f64| terrain.height(x, z);
        let pose = anim.update(
            &frame.snapshot,
            &AnimView {
                look_ahead: None,
                ground: &ground,
                dt: 1.0 / 60.0,
            },
        );
        render_character(&mut fb, &cam, mesh, &pose, origin);
    }

    // Subtle corner safe-frame marks + top label bar.
    fb.fill_rect(0, 0, PANEL_W, HEADER_H, [0.06, 0.09, 0.15], 0.78);
    let badge = if frame.playback_speed < 0.85 {
        format!("SLO {:.2}X", frame.playback_speed)
    } else {
        format!("{:.1}X", frame.playback_speed)
    };
    let label = format!(
        "S{:02} {} T={:.2}S {}",
        shot_idx + 1,
        frame.shot_kind.label(),
        frame.replay_time,
        badge
    );
    let text_col = if frame.playback_speed < 0.85 {
        [1.0, 0.78, 0.25]
    } else {
        [0.92, 0.96, 1.0]
    };
    fb.draw_text(6, 6, &label, text_col);

    // Corner framing ticks (safe frame box).
    let mx = ((1.0 - 0.68) * 0.5 * PANEL_W as f64) as usize;
    let my = HEADER_H + ((1.0 - 0.68) * 0.5 * (PANEL_H - HEADER_H) as f64) as usize;
    let tick_col = [0.75, 0.85, 0.95];
    for i in 0..8 {
        fb.set_pixel_ui(mx + i, my, tick_col);
        fb.set_pixel_ui(mx, my + i, tick_col);
        fb.set_pixel_ui(PANEL_W - mx - i, my, tick_col);
        fb.set_pixel_ui(PANEL_W - mx, my + i, tick_col);
    }
    fb
}

fn build_contact_sheet(
    name: &str,
    clip: &ReplayClip,
    terrain: &dyn Terrain,
    cfg: &ReplayConfig,
    mesh: &(SkinMesh, Table),
    tuning: &CharacterTuning,
    out_png: &Path,
    summary: &mut String,
) {
    let mut player = ReplayPlayer::new(clip.clone(), terrain, cfg.clone());
    player.set_reduced_motion(true);
    let plan = player.plan().clone();
    let rows = plan.shots.len().max(1);
    let sheet_w = COLS * PANEL_W + (COLS + 1) * PAD;
    let sheet_h = rows * PANEL_H + (rows + 1) * PAD;
    let mut sheet = Framebuffer::new(sheet_w, sheet_h);

    let _ = writeln!(summary, "=== {name} ===");
    let _ = writeln!(
        summary,
        "Clip duration: {:.2} s | Snapshots: {} | Spray: {} | Marks: {} | Shots: {} | Highlights: {}",
        clip.duration(),
        clip.snapshots.len(),
        clip.spray.len(),
        clip.marks.len(),
        plan.shots.len(),
        plan.highlights.len()
    );
    if let Some(ramp) = plan.slow_mo {
        let _ = writeln!(
            summary,
            "Slow-mo peak: t={:.2} s (ramp {:.2}..{:.2}..{:.2}..{:.2} s, min {:.2}x)",
            ramp.peak_time,
            ramp.ramp_in_start,
            ramp.hold_start,
            ramp.hold_end,
            ramp.ramp_out_end,
            ramp.min_scale
        );
    }

    let mut prev_side: Option<CameraSide> = None;
    let mut rule_180_ok = true;

    for (row, shot) in plan.shots.iter().enumerate() {
        if shot.entry_side != CameraSide::Center
            && let Some(ps) = prev_side
            && ps != shot.entry_side
        {
            rule_180_ok = false;
        }
        if shot.exit_side != CameraSide::Center {
            prev_side = Some(shot.exit_side);
        }

        let mut min_clear = f64::INFINITY;
        let mut los_ok = true;
        let mut obs_ok = true;
        let mut ndc_samples = Vec::new();

        for (col, &frac) in [0.12, 0.40, 0.68, 0.92].iter().enumerate() {
            let t = shot.start_time + shot.duration() * frac;
            scrub(&mut player, t);
            let frame = player.step(0.0, terrain).expect("replay frame");
            let g = terrain.height(frame.camera_position.x, frame.camera_position.z);
            min_clear = min_clear.min(frame.camera_position.y - g);
            if !point_clear_of_obstacles(frame.camera_position, 0.35, terrain) {
                obs_ok = false;
            }
            if shot.kind != firn_app::replay::ShotKind::Helmet
                && !has_clear_los(
                    frame.camera_position,
                    skier_chest_world(&frame.snapshot),
                    cfg.director.los_terrain_margin_m,
                    cfg.director.los_step_m,
                    terrain,
                )
            {
                los_ok = false;
            }
            if let Some((nx, ny, dist)) = project_point(
                snapshot_anchor(&frame.snapshot),
                frame.camera_position,
                frame.camera_orientation,
                f64::from(frame.fov_y_rad),
                PANEL_W as f64 / PANEL_H as f64,
            ) {
                ndc_samples.push(format!("({nx:+.2},{ny:+.2},d={dist:.1}m)"));
            }
            let panel = render_panel(&frame, clip, terrain, mesh, tuning, row);
            sheet.blit_from(
                &panel,
                PAD + col * (PANEL_W + PAD),
                PAD + row * (PANEL_H + PAD),
            );
        }

        let _ = writeln!(
            summary,
            "  Shot {:02} [{:.2}..{:.2}s, dur={:.2}s] {:<18} side={:?}->{:?} hl={:?} clear={:.2}m obs={} los={} ndc={}",
            row + 1,
            shot.start_time,
            shot.end_time,
            shot.duration(),
            shot.kind.label(),
            shot.entry_side,
            shot.exit_side,
            shot.highlight,
            min_clear,
            obs_ok,
            los_ok,
            ndc_samples.join(" ")
        );
    }
    let _ = writeln!(summary, "  180-degree rule passed: {rule_180_ok}\n");
    sheet.save_png(out_png);
}

fn record_run(
    terrain: &dyn Terrain,
    start_x: f64,
    start_z: f64,
    speed: f64,
    seconds: f64,
    cfg: &ReplayConfig,
) -> ReplayClip {
    let mut sim = DemoSim::new(start_x, start_z, speed);
    let mut buf = ReplayBuffer::new(cfg);
    let ticks = (seconds * 1000.0) as usize;
    for _ in 0..ticks {
        sim.step(terrain);
        let thrown = sim.spray.drain_new();
        let marks = sim.marks.drain();
        buf.record(sim.snapshot(), &thrown, &marks);
    }
    buf.freeze_clip()
}

fn main() {
    let out_dir = Path::new("evidence/11/replay");
    fs::create_dir_all(out_dir).expect("create evidence/11/replay");

    let cfg = ReplayConfig::load_or_default("data/replay.ron");
    let tuning = CharacterTuning::default();
    let look = Look::default();
    let ski = SkiShape::preset(SkiPreset::AllMountain);
    let skel = Skeleton::fitted([ski.tail(), ski.tip()], look.body);
    let mesh = wear::build(&look, &skel, &ski, Detail::Middle, false);

    let mut summary = String::new();

    // 1. TestHill: DemoSim skiing through Powder lane.
    let hill = TestHill::default();
    let hill_clip = record_run(&hill, Lane::Powder.centre(), 35.0, 14.5, 16.0, &cfg);
    build_contact_sheet(
        "TestHill (Powder lane)",
        &hill_clip,
        &hill,
        &cfg,
        &mesh,
        &tuning,
        &out_dir.join("test_hill_strip.png"),
        &mut summary,
    );

    // 2. Real mountain (firn_world) with Bluebird Powder weather preset:
    //    (a) High-alpine drop point (steep sculpted relief)
    //    (b) Lower treed glade/piste descent (real pine trees & boulders for obstacle/LOS stress!)
    let mut world = World::generate(DEFAULT_SEED).expect("generate world");
    let preset = presets()
        .into_iter()
        .next()
        .expect("bluebird powder preset");
    world.apply_conditions(&preset, &SnowTuning::default());

    let drop = &world.drop_points()[0];
    let mountain_clip = record_run(
        &world,
        drop.position.x,
        drop.position.z + 20.0,
        15.5,
        16.0,
        &cfg,
    );
    build_contact_sheet(
        &format!("Mountain Alpine ({})", drop.name),
        &mountain_clip,
        &world,
        &cfg,
        &mesh,
        &tuning,
        &out_dir.join("mountain_strip.png"),
        &mut summary,
    );

    // Find a scenic lower-mountain glade line with real pine trees & rocks flanking the skier.
    let mut best_glade = (1600.0_f64, 2100.0_f64);
    let mut best_tree_score = 0usize;
    for t in world.trees().iter().step_by(37) {
        let sx = t.position.x + 12.0;
        let sz = t.position.z - 20.0;
        if sx < 120.0 || sx > 3050.0 || sz < 1200.0 || sz > 2500.0 {
            continue;
        }
        // Count nearby flanking trees along the 180 m corridor while keeping centerline clear.
        let mut flank = 0usize;
        let mut center_blocked = false;
        for step_k in 0..8 {
            let cz = sz + step_k as f64 * 24.0;
            world.obstacles(sx + 4.5, cz, 22.0, &mut |o| {
                let dx = o.position.x - (sx + 4.5);
                if dx.abs() < 6.0 {
                    center_blocked = true;
                } else {
                    flank += 1;
                }
            });
        }
        if !center_blocked && flank > best_tree_score {
            best_tree_score = flank;
            best_glade = (sx, sz);
        }
    }
    let glade_clip = record_run(&world, best_glade.0, best_glade.1, 14.5, 16.0, &cfg);
    build_contact_sheet(
        &format!(
            "Mountain Glades (x={:.0}, z={:.0}, trees={best_tree_score})",
            best_glade.0, best_glade.1
        ),
        &glade_clip,
        &world,
        &cfg,
        &mesh,
        &tuning,
        &out_dir.join("mountain_trees_strip.png"),
        &mut summary,
    );

    fs::write(out_dir.join("summary.txt"), &summary).expect("write summary.txt");
    println!("{summary}");
    println!("Saved contact sheets to {}", out_dir.display());
}

/// Minimal 5x7 uppercase ASCII bitmap font for crisp contact-sheet strip overlays.
fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'B' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
        ],
        'C' => [
            0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110,
        ],
        'D' => [
            0b11100, 0b10010, 0b10001, 0b10001, 0b10001, 0b10010, 0b11100,
        ],
        'E' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ],
        'F' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'G' => [
            0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110,
        ],
        'H' => [
            0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'I' => [
            0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        'J' => [
            0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100,
        ],
        'K' => [
            0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001,
        ],
        'L' => [
            0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
        'M' => [
            0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001,
        ],
        'N' => [
            0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001,
        ],
        'O' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'P' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'Q' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101,
        ],
        'R' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001,
        ],
        'S' => [
            0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        'T' => [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'U' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'V' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100,
        ],
        'W' => [
            0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001,
        ],
        'X' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001,
        ],
        'Y' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'Z' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111,
        ],
        '0' => [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111,
        ],
        '3' => [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
        '6' => [
            0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b11100,
        ],
        '.' => [
            0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100,
        ],
        '=' => [
            0b00000, 0b00000, 0b11111, 0b00000, 0b11111, 0b00000, 0b00000,
        ],
        '-' => [
            0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000,
        ],
        ':' => [
            0b00000, 0b00100, 0b00100, 0b00000, 0b00100, 0b00100, 0b00000,
        ],
        '/' => [
            0b00001, 0b00010, 0b00100, 0b00100, 0b01000, 0b10000, 0b00000,
        ],
        _ => [0; 7],
    }
}
