//! Headless CPU software rasterizer that renders Stage 7 character captures
//! into `evidence/7/*.png`.
//!
//! Run with: `cargo run -p firn-app --example character_sheet`

use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

use firn_app::character::CharacterTuning;
use firn_app::character::animate::{AnimView, Animator};
use firn_app::character::mesh::{build_character_mesh, default_ski_profile};
use firn_app::character::skeleton::{BONE_COUNT, Bone};
use firn_app::mesh::{SkinMesh, SkinPose};
use firn_sim::demo::DemoSim;
use firn_sim::math::{Pose, look_rotation};
use firn_sim::snapshot::{RAGDOLL_BODIES, RagdollBone, SKI_NODES, SkiNode, SkierMode, Snapshot};
use firn_sim::snow::SurfaceKind;
use firn_sim::terrain::Terrain;
use firn_sim::test_hill::{Lane, TestHill};
use glam::{DQuat, DVec3, Mat3, Mat4, Vec3, Vec4};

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
            color: vec![[0.0; 3]; w * h],
            depth: vec![f32::INFINITY; w * h],
        }
    }

    fn clear_sky(&mut self) {
        for y in 0..self.h {
            let v = y as f32 / (self.h.max(1) - 1) as f32; // 0 top, 1 bottom
            let zenith = Vec3::new(0.10, 0.25, 0.58);
            let horizon = Vec3::new(0.58, 0.76, 0.94);
            let t = (v * 1.15).clamp(0.0, 1.0).powf(0.75);
            let c = zenith.lerp(horizon, t);
            for x in 0..self.w {
                let idx = y * self.w + x;
                self.color[idx] = c.to_array();
                self.depth[idx] = f32::INFINITY;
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
            // Simple filmic-ish tone map + sRGB gamma.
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
}

struct Camera {
    eye: Vec3,
    target: Vec3,
    up: Vec3,
    fov_y: f32,
}

impl Camera {
    fn view_proj(&self, aspect: f32) -> Mat4 {
        let f = (self.target - self.eye).normalize();
        let s = f.cross(self.up).normalize();
        let u = s.cross(f);
        let view = Mat4::from_cols(
            Vec4::new(s.x, u.x, -f.x, 0.0),
            Vec4::new(s.y, u.y, -f.y, 0.0),
            Vec4::new(s.z, u.z, -f.z, 0.0),
            Vec4::new(-s.dot(self.eye), -u.dot(self.eye), f.dot(self.eye), 1.0),
        );
        let near = 0.05f32;
        let far = 200.0f32;
        let fy = 1.0 / (self.fov_y * 0.5).tan();
        let fx = fy / aspect.max(1e-4);
        let r = far / (near - far);
        let proj = Mat4::from_cols(
            Vec4::new(fx, 0.0, 0.0, 0.0),
            Vec4::new(0.0, fy, 0.0, 0.0),
            Vec4::new(0.0, 0.0, r, -1.0),
            Vec4::new(0.0, 0.0, r * near, 0.0),
        );
        proj * view
    }
}

#[derive(Clone, Copy)]
struct ShadedVert {
    pos: Vec3,
    normal: Vec3,
    color: Vec3,
    gloss: f32,
    metal: f32,
    snow_mask: f32,
}

fn skin_mesh(mesh: &SkinMesh, pose: &SkinPose) -> Vec<ShadedVert> {
    let mut out = Vec::with_capacity(mesh.vertices.len());
    for v in &mesh.vertices {
        let p0 = Vec3::from_array(v.position);
        let n0 = Vec3::from_array(v.normal);
        let mut p = Vec3::ZERO;
        let mut n = Vec3::ZERO;
        for k in 0..4 {
            let w = v.weights[k];
            if w > 0.0 {
                let m = pose.bones[v.joints[k] as usize];
                p += m.transform_point3(p0) * w;
                let r = Mat3::from_mat4(m);
                n += (r * n0) * w;
            }
        }
        out.push(ShadedVert {
            pos: p,
            normal: n.normalize_or_zero(),
            color: Vec3::new(v.color[0], v.color[1], v.color[2]),
            gloss: v.material[0],
            metal: v.material[1],
            snow_mask: v.material[2],
        });
    }
    out
}

fn shade_pixel(v: ShadedVert, eye: Vec3, snow_cling: f32) -> Vec3 {
    let sun_dir = Vec3::new(0.55, 0.78, 0.45).normalize();
    let sun_col = Vec3::new(1.22, 1.16, 1.05);
    let sky_col = Vec3::new(0.26, 0.42, 0.70);
    let bounce_col = Vec3::new(0.42, 0.46, 0.54);

    let n = v.normal.normalize_or_zero();
    let view_dir = (eye - v.pos).normalize_or_zero();

    // Snow cling frost dusts upward-facing surfaces without washing out saturated sides.
    let upward = ((n.y - 0.15) / 0.85).clamp(0.0, 1.0).powf(1.3);
    let cling_amt = (snow_cling * v.snow_mask * (0.08 + 0.82 * upward)).clamp(0.0, 0.88);
    let base_col = v.color.lerp(Vec3::new(0.88, 0.93, 0.99), cling_amt);

    let ndl = n.dot(sun_dir).max(0.0);
    let hemi = (n.y * 0.5 + 0.5).clamp(0.0, 1.0);
    let ambient = bounce_col.lerp(sky_col, hemi) * 0.56;

    let half_vec = (sun_dir + view_dir).normalize_or_zero();
    let ndh = n.dot(half_vec).max(0.0);
    let shininess = 8.0 + v.gloss * 110.0;
    let spec_strength = (0.04 + 0.65 * v.gloss) * (1.0 - 0.75 * cling_amt);
    let spec_tint = Vec3::ONE.lerp(base_col, v.metal);
    let spec = spec_tint * (ndh.powf(shininess) * spec_strength);

    // Rich sky & horizon reflection on glossy goggles, helmet, and metal edges.
    let refl = (-view_dir).reflect(n);
    let horizon_band = (1.0 - refl.y.abs() * 2.2).clamp(0.0, 1.0);
    let sky_refl_col = Vec3::new(0.20, 0.45, 0.88).lerp(Vec3::new(0.95, 0.98, 1.0), horizon_band)
        * Vec3::ONE.lerp(base_col * 1.4, v.metal * 0.65);
    let fresnel = (1.0 - n.dot(view_dir).max(0.0)).powf(2.4);
    let env_refl = sky_refl_col * (v.gloss * v.gloss * (0.10 + 0.55 * fresnel + 0.42 * v.metal));

    let diffuse = base_col * (1.0 - 0.50 * v.metal) * (ambient + sun_col * ndl * 0.90);
    diffuse + spec + env_refl
}

fn rasterize_triangles(
    fb: &mut Framebuffer,
    verts: &[ShadedVert],
    indices: &[u32],
    cam: &Camera,
    snow_cling: f32,
) {
    let aspect = fb.w as f32 / fb.h.max(1) as f32;
    let vp = cam.view_proj(aspect);
    let wf = fb.w as f32;
    let hf = fb.h as f32;

    for tri in indices.as_chunks::<3>().0 {
        let va = verts[tri[0] as usize];
        let vb = verts[tri[1] as usize];
        let vc = verts[tri[2] as usize];

        let ca = vp * Vec4::new(va.pos.x, va.pos.y, va.pos.z, 1.0);
        let cb = vp * Vec4::new(vb.pos.x, vb.pos.y, vb.pos.z, 1.0);
        let cc = vp * Vec4::new(vc.pos.x, vc.pos.y, vc.pos.z, 1.0);

        if ca.w <= 0.05 || cb.w <= 0.05 || cc.w <= 0.05 {
            continue;
        }

        let ndc_a = ca.truncate() / ca.w;
        let ndc_b = cb.truncate() / cb.w;
        let ndc_c = cc.truncate() / cc.w;

        let sa = Vec3::new(
            (ndc_a.x * 0.5 + 0.5) * wf,
            (0.5 - ndc_a.y * 0.5) * hf,
            ndc_a.z,
        );
        let sb = Vec3::new(
            (ndc_b.x * 0.5 + 0.5) * wf,
            (0.5 - ndc_b.y * 0.5) * hf,
            ndc_b.z,
        );
        let sc = Vec3::new(
            (ndc_c.x * 0.5 + 0.5) * wf,
            (0.5 - ndc_c.y * 0.5) * hf,
            ndc_c.z,
        );

        // Screen-space area (note Y flipped down, so CCW world front face has area < 0).
        let area = (sb.x - sa.x) * (sc.y - sa.y) - (sb.y - sa.y) * (sc.x - sa.x);
        if area >= -1e-4 {
            continue; // Backface culled.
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

                // Perspective-correct interpolation for smooth Phong shading.
                let pw0 = w0 * inv_wa;
                let pw1 = w1 * inv_wb;
                let pw2 = w2 * inv_wc;
                let inv_pw = 1.0 / (pw0 + pw1 + pw2);
                let b0 = pw0 * inv_pw;
                let b1 = pw1 * inv_pw;
                let b2 = pw2 * inv_pw;

                let interp = ShadedVert {
                    pos: va.pos * b0 + vb.pos * b1 + vc.pos * b2,
                    normal: (va.normal * b0 + vb.normal * b1 + vc.normal * b2).normalize_or_zero(),
                    color: va.color * b0 + vb.color * b1 + vc.color * b2,
                    gloss: va.gloss * b0 + vb.gloss * b1 + vc.gloss * b2,
                    metal: va.metal * b0 + vb.metal * b1 + vc.metal * b2,
                    snow_mask: va.snow_mask * b0 + vb.snow_mask * b1 + vc.snow_mask * b2,
                };
                fb.color[idx] = shade_pixel(interp, cam.eye, snow_cling).to_array();
            }
        }
    }
}

/// Renders a snow ground plane (optionally sloped) with a subtle contact shadow blob.
fn render_snow_ground(
    fb: &mut Framebuffer,
    cam: &Camera,
    ground_y: f32,
    slope_pitch: f32,
    shadow_center: Vec3,
) {
    let grid = 16usize;
    let extent = 12.0f32;
    let mut verts = Vec::with_capacity((grid + 1) * (grid + 1));
    let mut indices = Vec::with_capacity(grid * grid * 6);
    let rot = glam::Quat::from_rotation_x(slope_pitch);
    let normal = (rot * Vec3::Y).normalize();

    for iz in 0..=grid {
        for ix in 0..=grid {
            let x = -extent + 2.0 * extent * (ix as f32 / grid as f32);
            let z = -extent + 2.0 * extent * (iz as f32 / grid as f32);
            let p = Vec3::new(0.0, ground_y, 0.0) + rot * Vec3::new(x, 0.0, z);
            // Subtle snow tint + soft blue contact shadow near skier.
            let d = Vec3::new(p.x - shadow_center.x, 0.0, p.z - shadow_center.z).length();
            let shadow = 1.0 - 0.38 * (-d * d / 0.85).exp();
            let stripe = if ((x * 2.0).floor() as i32 + (z * 2.0).floor() as i32) % 2 == 0 {
                1.0
            } else {
                0.965
            };
            let c = Vec3::new(0.84, 0.89, 0.97) * shadow * stripe;
            verts.push(ShadedVert {
                pos: p,
                normal,
                color: c,
                gloss: 0.25,
                metal: 0.0,
                snow_mask: 0.0,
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
            // Looking down from +Y onto XZ plane: CCW is (a, c, b) and (b, c, d).
            // Check: (c - a) x (b - a) = (+Z) x (+X) = +Y (upward!).
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    rasterize_triangles(fb, &verts, &indices, cam, 0.0);
}

fn fill_ski_nodes(bend: f64, tip_rocker: f64) -> [SkiNode; SKI_NODES] {
    let mut nodes = [SkiNode::default(); SKI_NODES];
    for (j, node) in nodes.iter_mut().enumerate() {
        let u = j as f64 / (SKI_NODES - 1) as f64 * 2.0 - 1.0;
        let tip = if u > 0.72 {
            ((u - 0.72) / 0.28).powi(2) * tip_rocker
        } else {
            0.0
        };
        let tail = if u < -0.82 {
            ((-u - 0.82) / 0.18).powi(2) * (tip_rocker * 0.35)
        } else {
            0.0
        };
        *node = SkiNode {
            s: u * 0.88,
            height: bend * u * u + tip + tail,
            twist: 0.0,
        };
    }
    nodes
}

/// Constructs a synthetic athletic skiing snapshot for clean studio & pose captures.
fn make_pose_snapshot(
    edge_deg: f64,
    tuck: f64,
    powder_sink: f64,
    airborne_h: f64,
    effort: f64,
    speed: f64,
    time: f64,
) -> Snapshot {
    let edge = edge_deg.to_radians();
    let tilt = DQuat::from_rotation_z(edge);
    // Body leans ~75% of edge angle; hip/spine angulation supplies the rest.
    let body_lean = DQuat::from_rotation_z(edge * 0.72);
    let upper_q = DQuat::from_rotation_z(edge * 0.28)
        * DQuat::from_rotation_y(-edge * 0.22) // subtle counter-rotation into fall line!
        * DQuat::from_rotation_x(0.32 + tuck * 0.58);

    let crouch = 0.88 - tuck * 0.22 - edge.abs() * 0.06;
    let base_y = airborne_h - powder_sink;
    let base_p = DVec3::new(0.0, base_y, 0.0);

    let mut snap = Snapshot {
        tick: (time * 60.0) as u64 + 1,
        time,
        mode: if airborne_h > 0.15 {
            SkierMode::Airborne
        } else {
            SkierMode::Skiing
        },
        velocity: DVec3::new(0.0, 0.0, speed),
        pelvis: Pose::new(
            base_p + body_lean * DVec3::new(0.0, crouch, -0.09 - tuck * 0.06),
            body_lean * DQuat::from_rotation_x(0.10 + tuck * 0.25),
        ),
        upper: Pose::new(
            base_p + body_lean * DVec3::new(0.0, crouch + 0.38, 0.05 + tuck * 0.10),
            upper_q,
        ),
        ..Snapshot::default()
    };

    let stance_half = 0.155 + (powder_sink > 0.05) as i32 as f64 * 0.025;
    let bend = 0.015 + edge.abs() * 0.045;
    let nodes = fill_ski_nodes(bend, 0.065);
    for i in 0..2 {
        let side = if i == 0 { 1.0 } else { -1.0 };
        // Slight inside-ski lead in a carve (authentic skiing technique!).
        let lead_z = if edge > 0.0 {
            if i == 1 {
                0.08 * edge.abs()
            } else {
                -0.04 * edge.abs()
            }
        } else if edge < 0.0 {
            if i == 0 {
                0.08 * edge.abs()
            } else {
                -0.04 * edge.abs()
            }
        } else {
            0.0
        };
        let ski_pose = Pose::new(DVec3::new(side * stance_half, base_y, lead_z), tilt);
        snap.boots[i] = Pose::new(ski_pose.point(DVec3::new(0.0, 0.14, -0.03)), ski_pose.q);
        let ski = &mut snap.skis[i];
        ski.pose = ski_pose;
        ski.nodes = nodes;
        ski.attached = true;
        ski.edge_angle = edge;
        ski.load = if airborne_h > 0.15 {
            0.0
        } else {
            460.0 * (1.0 + edge.abs())
        };
        ski.sinkage = powder_sink;
        ski.spray_rate = if powder_sink > 0.05 {
            9.0
        } else {
            2.0 * edge.abs()
        };
        ski.surface = if powder_sink > 0.05 {
            SurfaceKind::Powder
        } else {
            SurfaceKind::Groomed
        };
        ski.hardness = if powder_sink > 0.05 { 0.15 } else { 0.80 };
    }
    snap.control.edge_target = edge;
    snap.control.tuck = tuck;
    snap.control.effort = effort;
    snap
}

fn settle_pose(anim: &mut Animator, snap: &Snapshot, ground_y: f64, frames: usize) -> SkinPose {
    let ground = |_x: f64, _z: f64| ground_y;
    let mut s = snap.clone();
    let mut pose = SkinPose::default();
    for _ in 0..frames {
        s.tick += 1;
        s.time += 1.0 / 60.0;
        pose = anim.update(
            &s,
            &AnimView {
                look_ahead: None,
                ground: &ground,
                dt: 1.0 / 60.0,
            },
        );
    }
    pose
}

fn render_single(
    w: usize,
    h: usize,
    mesh: &SkinMesh,
    pose: &SkinPose,
    cam: &Camera,
    ground_y_rel: f32,
    slope_pitch: f32,
) -> Framebuffer {
    let mut fb = Framebuffer::new(w, h);
    fb.clear_sky();
    render_snow_ground(&mut fb, cam, ground_y_rel, slope_pitch, Vec3::ZERO);
    let verts = skin_mesh(mesh, pose);
    rasterize_triangles(&mut fb, &verts, &mesh.indices, cam, pose.snow_cling);
    fb
}

fn main() {
    let out_dir = Path::new("evidence/7");
    fs::create_dir_all(out_dir).expect("create evidence/7");

    let tuning = CharacterTuning::default();
    let ski_profile = default_ski_profile();
    let skel = firn_app::character::skeleton::Skeleton::new(tuning.ski_half_length);
    let meshes: Vec<SkinMesh> = tuning
        .palettes
        .iter()
        .map(|p| build_character_mesh(&skel, p, &ski_profile))
        .collect();
    let mesh = &meshes[0];

    println!(
        "Built character mesh: {} vertices, {} triangles, {} bones",
        mesh.vertices.len(),
        mesh.indices.len() / 3,
        BONE_COUNT
    );

    // 1. Turntable (2x2: Front, 3/4 Front-Left, Side, Back) in athletic neutral skiing stance.
    let mut anim = Animator::new(&tuning);
    let base_snap = make_pose_snapshot(0.0, 0.0, 0.0, 0.0, 0.0, 12.0, 0.0);
    let base_pose = settle_pose(&mut anim, &base_snap, 0.0, 40);
    let ground_rel = -base_pose.origin.y as f32;
    let center = Vec3::new(0.0, 0.05, 0.0);

    let views = [
        ("front", Vec3::new(0.0, 0.25, 3.2)),
        ("three_quarter", Vec3::new(2.2, 0.45, 2.35)),
        ("side", Vec3::new(3.2, 0.20, 0.15)),
        ("back", Vec3::new(0.4, 0.45, -3.1)),
    ];
    let mut turntable = Framebuffer::new(1200, 1200);
    for (i, &(_name, eye)) in views.iter().enumerate() {
        let cam = Camera {
            eye,
            target: center,
            up: Vec3::Y,
            fov_y: 38.0f32.to_radians(),
        };
        let panel = render_single(600, 600, mesh, &base_pose, &cam, ground_rel, 0.0);
        let dx = (i % 2) * 600;
        let dy = (i / 2) * 600;
        turntable.blit_from(&panel, dx, dy);
    }
    turntable.save_png(&out_dir.join("turntable.png"));

    // 2. Three outfit palettes + 40 m distance silhouette check.
    let mut pal_sheet = Framebuffer::new(1200, 800);
    let carve_preview_snap = make_pose_snapshot(35.0, 0.0, 0.0, 0.0, 0.2, 16.0, 0.0);
    let mut anim_pal = Animator::new(&tuning);
    let carve_preview_pose = settle_pose(&mut anim_pal, &carve_preview_snap, 0.0, 40);
    let g_rel_p = -carve_preview_pose.origin.y as f32;
    for p_idx in 0..3 {
        let cam = Camera {
            eye: Vec3::new(1.8, 0.65, -3.8), // ~4.3 m behind three-quarter
            target: Vec3::new(0.0, 0.0, 0.0),
            up: Vec3::Y,
            fov_y: 36.0f32.to_radians(),
        };
        let panel = render_single(
            400,
            400,
            &meshes[p_idx],
            &carve_preview_pose,
            &cam,
            g_rel_p,
            0.0,
        );
        pal_sheet.blit_from(&panel, p_idx * 400, 0);
    }
    // Bottom row: 5 m behind chase view (left) and 40 m far silhouette view (right).
    let cam_5m = Camera {
        eye: Vec3::new(0.35, 1.15, -5.0),
        target: Vec3::new(0.0, 0.0, 0.0),
        up: Vec3::Y,
        fov_y: 42.0f32.to_radians(),
    };
    let panel_5m = render_single(600, 400, mesh, &carve_preview_pose, &cam_5m, g_rel_p, 0.0);
    pal_sheet.blit_from(&panel_5m, 0, 400);

    let cam_40m = Camera {
        eye: Vec3::new(4.0, 6.0, -39.5),
        target: Vec3::new(0.0, 0.1, 0.0),
        up: Vec3::Y,
        fov_y: 18.0f32.to_radians(), // telephoto-ish framing so 40m silhouette is inspectable
    };
    let panel_40m = render_single(600, 400, mesh, &carve_preview_pose, &cam_40m, g_rel_p, 0.0);
    pal_sheet.blit_from(&panel_40m, 600, 400);
    pal_sheet.save_png(&out_dir.join("palettes_and_distance.png"));

    // 3. Left carve 60 deg.
    let mut anim_cl = Animator::new(&tuning);
    let snap_cl = make_pose_snapshot(-60.0, 0.0, 0.0, 0.0, 0.35, 22.0, 0.0);
    let pose_cl = settle_pose(&mut anim_cl, &snap_cl, 0.0, 45);
    let cam_cl = Camera {
        eye: Vec3::new(-1.8, 0.45, 2.7),
        target: Vec3::new(0.15, -0.05, 0.0),
        up: Vec3::Y,
        fov_y: 40.0f32.to_radians(),
    };
    let fb_cl = render_single(
        720,
        720,
        mesh,
        &pose_cl,
        &cam_cl,
        -pose_cl.origin.y as f32,
        0.0,
    );
    fb_cl.save_png(&out_dir.join("carve_left_60.png"));

    // 4. Right carve 60 deg.
    let mut anim_cr = Animator::new(&tuning);
    let snap_cr = make_pose_snapshot(60.0, 0.0, 0.0, 0.0, 0.35, 22.0, 0.0);
    let pose_cr = settle_pose(&mut anim_cr, &snap_cr, 0.0, 45);
    let cam_cr = Camera {
        eye: Vec3::new(1.8, 0.45, 2.7),
        target: Vec3::new(-0.15, -0.05, 0.0),
        up: Vec3::Y,
        fov_y: 40.0f32.to_radians(),
    };
    let fb_cr = render_single(
        720,
        720,
        mesh,
        &pose_cr,
        &cam_cr,
        -pose_cr.origin.y as f32,
        0.0,
    );
    fb_cr.save_png(&out_dir.join("carve_right_60.png"));

    // 5. Full aerodynamic tuck.
    let mut anim_tuck = Animator::new(&tuning);
    let snap_tuck = make_pose_snapshot(0.0, 1.0, 0.0, 0.0, 0.1, 35.0, 0.0);
    let pose_tuck = settle_pose(&mut anim_tuck, &snap_tuck, 0.0, 45);
    let cam_tuck = Camera {
        eye: Vec3::new(2.5, 0.25, 1.6),
        target: Vec3::new(0.0, 0.0, 0.0),
        up: Vec3::Y,
        fov_y: 38.0f32.to_radians(),
    };
    let fb_tuck = render_single(
        720,
        720,
        mesh,
        &pose_tuck,
        &cam_tuck,
        -pose_tuck.origin.y as f32,
        0.0,
    );
    fb_tuck.save_png(&out_dir.join("tuck.png"));

    // 6. Deep powder (sunk 0.20 m into powder, high wide hands, snow cling).
    let mut anim_pow = Animator::new(&tuning);
    let snap_pow = make_pose_snapshot(28.0, 0.0, 0.20, 0.0, 0.35, 14.0, 0.0);
    let pose_pow = settle_pose(&mut anim_pow, &snap_pow, 0.0, 120);
    let cam_pow = Camera {
        eye: Vec3::new(2.1, 0.55, 2.3),
        target: Vec3::new(0.0, 0.05, 0.0),
        up: Vec3::Y,
        fov_y: 40.0f32.to_radians(),
    };
    let fb_pow = render_single(
        720,
        720,
        mesh,
        &pose_pow,
        &cam_pow,
        -pose_pow.origin.y as f32,
        0.0,
    );
    fb_pow.save_png(&out_dir.join("powder.png"));

    // 7. Airborne off-balance pose.
    let mut anim_air = Animator::new(&tuning);
    let snap_air = make_pose_snapshot(12.0, 0.0, 0.0, 1.6, 0.85, 18.0, 0.4);
    let pose_air = settle_pose(&mut anim_air, &snap_air, 0.0, 35);
    let cam_air = Camera {
        eye: Vec3::new(2.8, 0.15, 2.4),
        target: Vec3::new(0.0, -0.30, 0.0),
        up: Vec3::Y,
        fov_y: 44.0f32.to_radians(),
    };
    let fb_air = render_single(
        720,
        720,
        mesh,
        &pose_air,
        &cam_air,
        -pose_air.origin.y as f32,
        0.0,
    );
    fb_air.save_png(&out_dir.join("air.png"));

    // 8. Pole plant captured live from DemoSim on TestHill!
    let hill = TestHill::default();
    let mut sim = DemoSim::new(Lane::Groomed.centre(), 35.0, 14.0);
    let mut anim_pp = Animator::new(&tuning);
    let ground_hill = |x: f64, z: f64| hill.height(x, z);
    let mut pose_pp = SkinPose::default();
    let mut snap_pp = Snapshot::default();
    let mut planted_side = 0usize;
    let mut found_plant = false;
    for _ in 0..300 {
        for _ in 0..17 {
            sim.step(&hill);
        }
        let s = sim.snapshot().clone();
        let p = anim_pp.update(
            &s,
            &AnimView {
                look_ahead: None,
                ground: &ground_hill,
                dt: 1.0 / 60.0,
            },
        );
        let d = anim_pp.diagnostics();
        if d.pole_planted[0] || d.pole_planted[1] {
            planted_side = if d.pole_planted[0] { 0 } else { 1 };
            // Advance 8 frames (~0.13 s) to capture peak touchdown when the tip is pinned to snow!
            for _ in 0..8 {
                for _ in 0..17 {
                    sim.step(&hill);
                }
                let s2 = sim.snapshot().clone();
                pose_pp = anim_pp.update(
                    &s2,
                    &AnimView {
                        look_ahead: None,
                        ground: &ground_hill,
                        dt: 1.0 / 60.0,
                    },
                );
                snap_pp = s2;
            }
            found_plant = true;
            break;
        }
        pose_pp = p;
        snap_pp = s;
    }
    assert!(found_plant, "expected DemoSim to trigger a pole plant");
    let surf_pp = hill.surface(snap_pp.pelvis.p.x, snap_pp.pelvis.p.z);
    let ground_rel_pp = (surf_pp.height - pose_pp.origin.y) as f32;
    let fwd_pp = (snap_pp.pelvis.q * DVec3::Z).as_vec3();
    let left_pp = (snap_pp.pelvis.q * DVec3::X).as_vec3();
    let side_cam = if planted_side == 0 { 1.0 } else { -1.0 };
    let cam_pp = Camera {
        eye: fwd_pp * 2.4 + left_pp * (side_cam * 2.1) + Vec3::new(0.0, 0.55, 0.0),
        target: Vec3::new(0.0, -0.10, 0.0),
        up: Vec3::Y,
        fov_y: 42.0f32.to_radians(),
    };
    let fb_pp = render_single(
        720,
        720,
        mesh,
        &pose_pp,
        &cam_pp,
        ground_rel_pp,
        (-surf_pp.dhdz).atan() as f32,
    );
    fb_pp.save_png(&out_dir.join("pole_plant.png"));

    // 9. Ragdoll crash pose with anatomically connected joints, detached skis, and heavy snow cling!
    let mut anim_rag = Animator::new(&tuning);
    let mut snap_rag = make_pose_snapshot(10.0, 0.0, 0.0, 0.0, 0.8, 8.0, 0.0);
    settle_pose(&mut anim_rag, &snap_rag, 0.0, 10);

    snap_rag.mode = SkierMode::Crashed;
    let body_rot = look_rotation(
        DVec3::new(0.85, 0.10, 0.50).normalize(),
        DVec3::new(-0.15, 0.95, 0.25).normalize(),
    ) * DQuat::from_rotation_x(1.42);
    let pelvis_r = Pose::new(DVec3::new(0.0, 0.36, 0.0), body_rot);
    let abd_r = Pose::new(
        pelvis_r.point(DVec3::new(0.0, 0.14, 0.0)),
        body_rot * DQuat::from_rotation_z(0.14),
    );
    let chest_r = Pose::new(
        abd_r.point(DVec3::new(0.0, 0.26, 0.0)),
        abd_r.q * DQuat::from_rotation_z(0.18),
    );
    let head_r = Pose::new(
        chest_r.point(DVec3::new(0.0, 0.29, 0.02)),
        chest_r.q * DQuat::from_rotation_y(-0.30) * DQuat::from_rotation_x(0.18),
    );
    let pack_r = Pose::new(chest_r.point(DVec3::new(0.0, -0.08, -0.16)), chest_r.q);

    // Connected arms: pivot -> center = q * (0, -half_len, 0).
    let shldr_l = chest_r.point(DVec3::new(0.215, 0.06, 0.0));
    let uarm_l_q = chest_r.q * DQuat::from_rotation_z(1.35) * DQuat::from_rotation_x(-0.25);
    let uarm_l_c = shldr_l + uarm_l_q * DVec3::new(0.0, -0.155, 0.0);
    let elbow_l = shldr_l + uarm_l_q * DVec3::new(0.0, -0.31, 0.0);
    let farm_l_q = uarm_l_q * DQuat::from_rotation_x(-0.55);
    let farm_l_c = elbow_l + farm_l_q * DVec3::new(0.0, -0.14, 0.0);
    let wrist_l = elbow_l + farm_l_q * DVec3::new(0.0, -0.28, 0.0);
    let hand_l_c = wrist_l + farm_l_q * DVec3::new(0.0, -0.07, 0.0);

    let shldr_r = chest_r.point(DVec3::new(-0.215, 0.06, 0.0));
    let uarm_r_q = chest_r.q * DQuat::from_rotation_z(-1.15) * DQuat::from_rotation_x(-0.55);
    let uarm_r_c = shldr_r + uarm_r_q * DVec3::new(0.0, -0.155, 0.0);
    let elbow_r = shldr_r + uarm_r_q * DVec3::new(0.0, -0.31, 0.0);
    let farm_r_q = uarm_r_q * DQuat::from_rotation_x(-0.85);
    let farm_r_c = elbow_r + farm_r_q * DVec3::new(0.0, -0.14, 0.0);
    let wrist_r = elbow_r + farm_r_q * DVec3::new(0.0, -0.28, 0.0);
    let hand_r_c = wrist_r + farm_r_q * DVec3::new(0.0, -0.07, 0.0);

    // Connected legs: hip -> thigh center -> knee -> shank center.
    let hip_l = pelvis_r.point(DVec3::new(0.115, 0.0, 0.0));
    let thigh_l_q = pelvis_r.q * DQuat::from_rotation_z(0.28) * DQuat::from_rotation_x(-0.35);
    let thigh_l_c = hip_l + thigh_l_q * DVec3::new(0.0, -0.225, 0.0);
    let knee_l = hip_l + thigh_l_q * DVec3::new(0.0, -0.45, 0.0);
    let shank_l_q = thigh_l_q * DQuat::from_rotation_x(0.85);
    let shank_l_c = knee_l + shank_l_q * DVec3::new(0.0, -0.225, 0.0);

    let hip_r = pelvis_r.point(DVec3::new(-0.115, 0.0, 0.0));
    let thigh_r_q = pelvis_r.q * DQuat::from_rotation_z(-0.22) * DQuat::from_rotation_x(-0.65);
    let thigh_r_c = hip_r + thigh_r_q * DVec3::new(0.0, -0.225, 0.0);
    let knee_r = hip_r + thigh_r_q * DVec3::new(0.0, -0.45, 0.0);
    let shank_r_q = thigh_r_q * DQuat::from_rotation_x(1.05);
    let shank_r_c = knee_r + shank_r_q * DVec3::new(0.0, -0.225, 0.0);

    let mut rag = [Pose::IDENTITY; RAGDOLL_BODIES];
    rag[RagdollBone::Pelvis as usize] = pelvis_r;
    rag[RagdollBone::Abdomen as usize] = abd_r;
    rag[RagdollBone::Chest as usize] = chest_r;
    rag[RagdollBone::Head as usize] = head_r;
    rag[RagdollBone::Pack as usize] = pack_r;
    rag[RagdollBone::UpperArmL as usize] = Pose::new(uarm_l_c, uarm_l_q);
    rag[RagdollBone::ForearmL as usize] = Pose::new(farm_l_c, farm_l_q);
    rag[RagdollBone::HandL as usize] = Pose::new(hand_l_c, farm_l_q);
    rag[RagdollBone::UpperArmR as usize] = Pose::new(uarm_r_c, uarm_r_q);
    rag[RagdollBone::ForearmR as usize] = Pose::new(farm_r_c, farm_r_q);
    rag[RagdollBone::HandR as usize] = Pose::new(hand_r_c, farm_r_q);
    rag[RagdollBone::ThighL as usize] = Pose::new(thigh_l_c, thigh_l_q);
    rag[RagdollBone::ShankL as usize] = Pose::new(shank_l_c, shank_l_q);
    rag[RagdollBone::ThighR as usize] = Pose::new(thigh_r_c, thigh_r_q);
    rag[RagdollBone::ShankR as usize] = Pose::new(shank_r_c, shank_r_q);
    snap_rag.ragdoll = rag;
    // Left ski detached and lying 1.1 m away!
    snap_rag.skis[0].attached = false;
    snap_rag.skis[0].pose = Pose::new(DVec3::new(1.15, 0.01, 0.55), DQuat::from_rotation_y(0.7));
    snap_rag.skis[1].attached = false;
    snap_rag.skis[1].pose = Pose::new(DVec3::new(-0.95, 0.01, -0.65), DQuat::from_rotation_y(-1.1));
    snap_rag.pelvis = pelvis_r;

    let pose_rag = settle_pose(&mut anim_rag, &snap_rag, 0.0, 35);
    let cam_rag = Camera {
        eye: Vec3::new(2.2, 1.35, 2.6),
        target: Vec3::new(0.0, -0.05, 0.0),
        up: Vec3::Y,
        fov_y: 44.0f32.to_radians(),
    };
    let fb_rag = render_single(
        720,
        720,
        mesh,
        &pose_rag,
        &cam_rag,
        -pose_rag.origin.y as f32,
        0.0,
    );
    fb_rag.save_png(&out_dir.join("ragdoll.png"));

    // 10. Deep landing compression vs uneven +/-8 cm bump absorption side-by-side!
    let mut anim_land = Animator::new(&tuning);
    let land_base = make_pose_snapshot(0.0, 0.0, 0.0, 0.0, 0.1, 15.0, 0.0);
    settle_pose(&mut anim_land, &land_base, 0.0, 60);
    let mut land_snap = land_base.clone();
    land_snap
        .events
        .push(firn_sim::snapshot::SimEvent::Landing { speed: 5.5 });
    let ground_zero = |_x: f64, _z: f64| 0.0;
    let mut pose_land = SkinPose::default();
    for k in 0..10 {
        land_snap.tick += 1;
        land_snap.time += 1.0 / 60.0;
        if k > 0 {
            land_snap.events.clear();
        }
        pose_land = anim_land.update(
            &land_snap,
            &AnimView {
                look_ahead: None,
                ground: &ground_zero,
                dt: 1.0 / 60.0,
            },
        );
    }
    let cam_land = Camera {
        eye: Vec3::new(2.3, 0.35, 2.2),
        target: Vec3::new(0.0, -0.05, 0.0),
        up: Vec3::Y,
        fov_y: 40.0f32.to_radians(),
    };
    let fb_land = render_single(
        600,
        600,
        mesh,
        &pose_land,
        &cam_land,
        -pose_land.origin.y as f32,
        0.0,
    );

    // Uneven bump: left ski pushed +8 cm up, right ski dropped -6 cm down!
    let mut anim_bump = Animator::new(&tuning);
    settle_pose(&mut anim_bump, &land_base, 0.0, 60);
    let mut bump_snap = land_base.clone();
    bump_snap.boots[0].p.y += 0.08;
    bump_snap.skis[0].pose.p.y += 0.08;
    bump_snap.boots[1].p.y -= 0.06;
    bump_snap.skis[1].pose.p.y -= 0.06;
    let pose_bump = settle_pose(&mut anim_bump, &bump_snap, 0.0, 8);
    let cam_bump = Camera {
        eye: Vec3::new(0.3, 0.35, 3.0),
        target: Vec3::new(0.0, 0.05, 0.0),
        up: Vec3::Y,
        fov_y: 40.0f32.to_radians(),
    };
    let fb_bump = render_single(
        600,
        600,
        mesh,
        &pose_bump,
        &cam_bump,
        -pose_bump.origin.y as f32,
        0.0,
    );

    let mut suspension_sheet = Framebuffer::new(1200, 600);
    suspension_sheet.blit_from(&fb_land, 0, 0);
    suspension_sheet.blit_from(&fb_bump, 600, 0);
    suspension_sheet.save_png(&out_dir.join("landing_and_bumps.png"));

    // Sanity print of boot positions and cruising knee angle.
    let boot_l = skel.world_bone_position(Bone::BootL, base_pose.origin, &base_pose.bones);
    let boot_r = skel.world_bone_position(Bone::BootR, base_pose.origin, &base_pose.bones);
    let q_th = skel.world_bone_rotation(Bone::ThighL, &base_pose.bones);
    let q_sh = skel.world_bone_rotation(Bone::ShankL, &base_pose.bones);
    let cruise_knee = firn_app::character::animate::hinge_bend_angle(q_th, q_sh).to_degrees();
    println!(
        "Rendered all captures into evidence/7/ (cruise_knee={cruise_knee:.1} deg, boot_l={boot_l:.3}, boot_r={boot_r:.3})"
    );
}
