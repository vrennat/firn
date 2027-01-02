//! Unified wind-driven cloth simulation for all flags in Firn.
//!
//! Drives finish portal guild & approach pennants (`finishes.rs`), jump/cliff lip
//! markers (`Kicker`, `Cliff`), and Expedition route gates (`Gate`, `LaterGate`)
//! with one Verlet + Position-Based Dynamics aerodynamic solver sampled from
//! Firn's live `Air` wind field (`air.at(pos, time)`).

use crate::{
    branches::Branches,
    mesh::{PropMat, PropVertex},
    render::*,
};
use firn_sim::air::Air;
use glam::{DVec3, Vec2, Vec3, Vec4};
use std::f32::consts::TAU;
use wgpu::{util::DeviceExt, *};

pub(crate) type Colour = [f32; 4];

const CLOTH_COLS: usize = 8;
const CLOTH_ROWS: usize = 4;
const CLOTH_NODES: usize = CLOTH_COLS * CLOTH_ROWS;
const SEAM_1: usize = 2;
const SEAM_2: usize = 4;

/// 10 vertex columns per face (duplicating particle columns 2 and 4 for razor-sharp
/// colour band seams with smooth shared vertex normals across all bands).
pub(crate) const VERTS_PER_PENNANT: usize = (CLOTH_COLS + 2) * CLOTH_ROWS * 2;
pub(crate) const INDICES_PER_PENNANT: usize = (CLOTH_COLS - 1) * (CLOTH_ROWS - 1) * 12;

/// Cloth areal density (kg/m², ripstop alpine nylon) and mountain air density (kg/m³).
const RHO_CLOTH: f32 = 0.13;
const RHO_AIR: f32 = 1.08;
const C_NORMAL: f32 = 1.35;
const C_TANGENT: f32 = 0.40;
const GRAVITY: Vec3 = Vec3::new(0.0, -9.81, 0.0);
const SUBSTEP_HZ: f32 = 90.0;
const WARMUP_STEPS: usize = 72;

// All three pairs on Big Air are visible together from the gate.
pub(crate) fn marker_range(big_air: bool) -> f32 {
    if big_air { 850. } else { 500. }
}

#[derive(Clone, Copy)]
pub(crate) struct TrussClearance {
    pub left: Vec3,
    pub fwd: Vec3,
    pub half_w: f32,
    pub half_d: f32,
    pub top_y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PennantShape {
    /// Linearly tapered alpine pennant (finish portals & bamboo lip markers).
    Tapered,
    /// Broad rectangular alpine trail blaze tapering to a fly point (Expedition gates).
    Blaze,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PennantPattern {
    Solid(Colour),
    TwoBand { hoist: Colour, fly: Colour },
    TriBand { outer: Colour, center: Colour },
}

impl PennantPattern {
    fn band_colors(self) -> [Colour; 3] {
        match self {
            Self::Solid(c) => [c, c, c],
            Self::TwoBand { hoist, fly } => [hoist, hoist, fly],
            Self::TriBand { outer, center } => [outer, center, outer],
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct PennantSpec {
    /// World-space hoist midpoint used to sample Firn's live `Air` wind field.
    pub anchor: DVec3,
    /// Local-space bottom and top of the hoist edge on the mast axis.
    pub hoist_bot: Vec3,
    pub hoist_top: Vec3,
    /// Mast outer radius, m, around which hoist rings swivel cleanly.
    pub pole_r: f32,
    /// Pennant fly length from hoist to tapered tip, m.
    pub length: f32,
    /// Default horizontal fly direction before wind settles.
    pub rest_dir: Vec3,
    pub shape: PennantShape,
    pub pattern: PennantPattern,
    pub seed: u32,
    pub truss: Option<TrussClearance>,
}

/// Verlet + Position-Based Dynamics cloth simulation for a hoisted alpine flag.
///
/// Driven each frame by Firn's live `Air` wind field (`air.at(anchor, time)`), with:
/// - gravity drape in calm air (stretch-only diagonal shear lets fabric hang naturally),
/// - per-quad normal pressure & tangential skin drag scaling with `v^2`,
/// - Strouhal length-scaled vortex-shedding waves for organic billowing & tip whip,
/// - 360-degree mast ring swiveling with cylindrical pole keep-out, and
/// - smooth double-sided dynamic normals for PBR lighting & shadow casting.
pub(crate) struct PennantCloth {
    spec: PennantSpec,
    pos: [Vec3; CLOTH_NODES],
    prev: [Vec3; CLOTH_NODES],
    inv_mass: [f32; CLOTH_NODES],
    rest_h: [[f32; CLOTH_ROWS]; CLOTH_COLS - 1],
    rest_v: [f32; CLOTH_COLS],
    rest_d1: [[f32; CLOTH_ROWS - 1]; CLOTH_COLS - 1],
    rest_d2: [[f32; CLOTH_ROWS - 1]; CLOTH_COLS - 1],
    rest_bend_h: [[f32; CLOTH_ROWS]; CLOTH_COLS - 2],
    swivel: Vec3,
    phase: f32,
    freq_scale: f32,
}

#[inline]
fn node_idx(c: usize, r: usize) -> usize {
    c * CLOTH_ROWS + r
}

#[inline]
fn shape_taper(shape: PennantShape, c: usize) -> f32 {
    let u = c as f32 / (CLOTH_COLS - 1) as f32;
    match shape {
        PennantShape::Tapered => 1.0 - 0.84 * u,
        PennantShape::Blaze => ((1.0 - u) / 0.42).clamp(0.14, 1.0),
    }
}

impl PennantCloth {
    pub(crate) fn new(spec: PennantSpec) -> Self {
        let hoist_h = (spec.hoist_top - spec.hoist_bot).length().max(0.2);
        let dx = spec.length / (CLOTH_COLS - 1) as f32;
        let rest_2d = |c: usize, r: usize| -> (f32, f32) {
            let u = c as f32 / (CLOTH_COLS - 1) as f32;
            let v = r as f32 / (CLOTH_ROWS - 1) as f32;
            (
                u * spec.length,
                (v - 0.5) * hoist_h * shape_taper(spec.shape, c),
            )
        };

        let mut rest_h = [[0.0_f32; CLOTH_ROWS]; CLOTH_COLS - 1];
        let mut rest_v = [0.0_f32; CLOTH_COLS];
        let mut rest_d1 = [[0.0_f32; CLOTH_ROWS - 1]; CLOTH_COLS - 1];
        let mut rest_d2 = [[0.0_f32; CLOTH_ROWS - 1]; CLOTH_COLS - 1];
        let mut rest_bend_h = [[0.0_f32; CLOTH_ROWS]; CLOTH_COLS - 2];

        for c in 0..CLOTH_COLS {
            rest_v[c] = hoist_h * shape_taper(spec.shape, c) / (CLOTH_ROWS - 1) as f32;
        }
        for c in 0..CLOTH_COLS - 1 {
            for r in 0..CLOTH_ROWS {
                let (x0, y0) = rest_2d(c, r);
                let (x1, y1) = rest_2d(c + 1, r);
                rest_h[c][r] = (x1 - x0).hypot(y1 - y0);
            }
            for r in 0..CLOTH_ROWS - 1 {
                let (x00, y00) = rest_2d(c, r);
                let (x11, y11) = rest_2d(c + 1, r + 1);
                let (x01, y01) = rest_2d(c, r + 1);
                let (x10, y10) = rest_2d(c + 1, r);
                rest_d1[c][r] = (x11 - x00).hypot(y11 - y00);
                rest_d2[c][r] = (x10 - x01).hypot(y10 - y01);
            }
        }
        for c in 0..CLOTH_COLS - 2 {
            for r in 0..CLOTH_ROWS {
                let (x0, y0) = rest_2d(c, r);
                let (x2, y2) = rest_2d(c + 2, r);
                rest_bend_h[c][r] = (x2 - x0).hypot(y2 - y0);
            }
        }

        let mut mass = [0.0_f32; CLOTH_NODES];
        for c in 0..CLOTH_COLS - 1 {
            let h_avg = 0.5 * (rest_v[c] + rest_v[c + 1]);
            let quad_mass = (dx * h_avg) * RHO_CLOTH;
            for r in 0..CLOTH_ROWS - 1 {
                for idx in [
                    node_idx(c, r),
                    node_idx(c + 1, r),
                    node_idx(c + 1, r + 1),
                    node_idx(c, r + 1),
                ] {
                    mass[idx] += 0.25 * quad_mass;
                }
            }
        }
        let mut inv_mass = [0.0_f32; CLOTH_NODES];
        for c in 1..CLOTH_COLS {
            for r in 0..CLOTH_ROWS {
                let idx = node_idx(c, r);
                inv_mass[idx] = 1.0 / mass[idx].max(0.0012);
            }
        }

        // Deterministic per-flag hash for independent flutter phase & length-scaled Strouhal pitch.
        let h = spec
            .seed
            .wrapping_mul(0x9E37_79B1)
            .wrapping_add(0x85EB_CA6B);
        let phase = (h & 0xFFFF) as f32 / 65536.0 * TAU;
        let size_freq = (2.0 / spec.length.clamp(0.65, 5.0)).sqrt();
        let freq_scale = size_freq * (0.90 + ((h >> 16) & 0xFF) as f32 / 255.0 * 0.22);

        let mut cloth = Self {
            spec,
            pos: [Vec3::ZERO; CLOTH_NODES],
            prev: [Vec3::ZERO; CLOTH_NODES],
            inv_mass,
            rest_h,
            rest_v,
            rest_d1,
            rest_d2,
            rest_bend_h,
            swivel: spec.rest_dir.with_y(0.0).normalize_or(Vec3::X),
            phase,
            freq_scale,
        };
        cloth.seed_pose(cloth.swivel, 0.22);
        cloth
    }

    /// Updates the local-space hoist endpoints (e.g. while a springy bamboo pole bends).
    pub(crate) fn set_hoist(&mut self, hoist_bot: Vec3, hoist_top: Vec3) {
        self.spec.hoist_bot = hoist_bot;
        self.spec.hoist_top = hoist_top;
    }

    fn pole_point(&self, r: usize) -> Vec3 {
        let v = r as f32 / (CLOTH_ROWS - 1) as f32;
        self.spec.hoist_bot.lerp(self.spec.hoist_top, v)
    }

    fn seed_pose(&mut self, dir: Vec3, droop: f32) {
        let dir = dir.with_y(0.0).normalize_or(Vec3::X);
        let side = Vec3::new(-dir.z, 0.0, dir.x);
        self.swivel = dir;
        let hoist_mid = self.spec.hoist_bot.lerp(self.spec.hoist_top, 0.5);
        let hoist_h = (self.spec.hoist_top - self.spec.hoist_bot).length();
        for c in 0..CLOTH_COLS {
            let u = c as f32 / (CLOTH_COLS - 1) as f32;
            let taper = shape_taper(self.spec.shape, c);
            let out = self.spec.pole_r + u * self.spec.length * (1.0 - 0.35 * droop);
            let drop = u * self.spec.length * droop;
            let ripple = (u * 4.5 + self.phase).sin() * 0.04 * u * self.spec.length.min(2.5);
            for r in 0..CLOTH_ROWS {
                let v = r as f32 / (CLOTH_ROWS - 1) as f32;
                let y_off = (v - 0.5) * hoist_h * taper;
                let p = hoist_mid + dir * out + side * ripple + Vec3::Y * (y_off - drop);
                let idx = node_idx(c, r);
                self.pos[idx] = p;
                self.prev[idx] = p;
            }
        }
    }

    /// Warms up the cloth from a wind-informed seed pose so the very first rendered
    /// frame (and headless captures) shows settled drape or billowing waves with no pop.
    pub(crate) fn warm_up(&mut self, air: &Air, time: f64) {
        let wind = air.at(self.spec.anchor, time).as_vec3();
        let wind_h = wind.with_y(0.0);
        let speed = wind_h.length();
        if speed > 0.75 {
            let droop = (0.55 / (1.0 + 0.14 * speed * speed)).clamp(0.03, 0.45);
            self.seed_pose(wind_h / speed, droop);
        } else {
            self.seed_pose(self.spec.rest_dir, 0.72);
        }
        let sub_dt = 1.0 / SUBSTEP_HZ;
        let start_t = time - WARMUP_STEPS as f64 * f64::from(sub_dt);
        for k in 0..WARMUP_STEPS {
            self.substep(air, start_t + (k + 1) as f64 * f64::from(sub_dt), sub_dt);
        }
    }

    /// Advances the cloth by `dt` seconds under Firn's live `Air` wind field.
    pub(crate) fn step(&mut self, air: &Air, time: f64, dt: f32) {
        if dt <= 0.0 || !dt.is_finite() {
            return;
        }
        let clamped = dt.min(0.05);
        let steps = ((clamped * SUBSTEP_HZ).ceil() as usize).clamp(1, 5);
        let sub_dt = clamped / steps as f32;
        let start_t = time - f64::from(clamped);
        for k in 0..steps {
            self.substep(air, start_t + (k + 1) as f64 * f64::from(sub_dt), sub_dt);
        }
    }

    fn substep(&mut self, air: &Air, time: f64, dt: f32) {
        let base_wind = air.at(self.spec.anchor, time).as_vec3();
        let wind_h = base_wind.with_y(0.0);
        let wind_speed = wind_h.length();
        let (w_dir, w_side) = if wind_speed > 0.08 {
            let d = wind_h / wind_speed;
            (d, Vec3::new(-d.z, 0.0, d.x))
        } else {
            (self.swivel, Vec3::new(-self.swivel.z, 0.0, self.swivel.x))
        };

        let inv_dt = 1.0 / dt;
        let mut vel = [Vec3::ZERO; CLOTH_NODES];
        for i in 0..CLOTH_NODES {
            vel[i] = (self.pos[i] - self.prev[i]) * inv_dt;
        }

        let mut force = [Vec3::ZERO; CLOTH_NODES];
        let omega = (3.4 + 1.35 * wind_speed.min(28.0)) * self.freq_scale;
        let t = time as f32;
        for c in 0..CLOTH_COLS - 1 {
            let u_mid = (c as f32 + 0.5) / (CLOTH_COLS - 1) as f32;
            for r in 0..CLOTH_ROWS - 1 {
                let i00 = node_idx(c, r);
                let i10 = node_idx(c + 1, r);
                let i11 = node_idx(c + 1, r + 1);
                let i01 = node_idx(c, r + 1);

                let wind_local = if wind_speed > 0.15 {
                    let v_eff = wind_speed.min(30.0);
                    let w1 = (omega * t - 5.6 * u_mid + self.phase).sin();
                    let w2 =
                        (omega * 1.71 * t - 9.4 * u_mid + self.phase * 1.9 + r as f32 * 0.45).sin();
                    let lift1 = (omega * 0.92 * t - 5.2 * u_mid + self.phase * 2.3).cos();
                    let lift2 = (omega * 1.63 * t - 8.7 * u_mid + self.phase * 0.7).sin();
                    let lat_amp = v_eff * (0.28 + 0.40 * u_mid);
                    let up_amp = v_eff * (0.14 + 0.22 * u_mid);
                    base_wind
                        + w_side * (lat_amp * (w1 + 0.45 * w2))
                        + Vec3::Y * (up_amp * (lift1 + 0.40 * lift2))
                } else {
                    base_wind
                };

                let v_quad = 0.25 * (vel[i00] + vel[i10] + vel[i11] + vel[i01]);
                let v_rel = (wind_local - v_quad).clamp_length_max(42.0);
                let p00 = self.pos[i00];
                let p10 = self.pos[i10];
                let p11 = self.pos[i11];
                let p01 = self.pos[i01];
                let a_vec = 0.5 * ((p10 - p00).cross(p11 - p00) + (p11 - p00).cross(p01 - p00));
                let area = a_vec.length();
                if area <= 1e-6 {
                    continue;
                }
                let n = a_vec / area;
                let vn = v_rel.dot(n);
                let f_norm = n * (0.5 * RHO_AIR * C_NORMAL * area * vn * vn.abs());
                let v_tan = v_rel - n * vn;
                let f_tan = v_tan * (0.5 * RHO_AIR * C_TANGENT * area * v_tan.length());
                let f_corner = 0.25 * (f_norm + f_tan);
                force[i00] += f_corner;
                force[i10] += f_corner;
                force[i11] += f_corner;
                force[i01] += f_corner;
            }
        }

        let dt2 = dt * dt;
        let damp = 0.994;
        let max_step = (self.spec.length * 0.14).clamp(0.16, 0.42);
        for c in 1..CLOTH_COLS {
            for r in 0..CLOTH_ROWS {
                let i = node_idx(c, r);
                let a_aero = (force[i] * self.inv_mass[i]).clamp_length_max(280.0);
                let cur = self.pos[i];
                let step_vel = ((cur - self.prev[i]) * damp).clamp_length_max(max_step);
                let next = cur + step_vel + (GRAVITY + a_aero) * dt2;
                self.prev[i] = cur;
                self.pos[i] = next;
            }
        }

        let mut c1_dir = Vec3::ZERO;
        for r in 0..CLOTH_ROWS {
            let delta = (self.pos[node_idx(1, r)] - self.pole_point(r)).with_y(0.0);
            c1_dir += delta;
        }
        if c1_dir.length_squared() > 1e-5 {
            let target = c1_dir.normalize();
            let blend = self.swivel.lerp(target, 0.22);
            self.swivel = blend.with_y(0.0).normalize_or(target);
        } else if wind_speed > 0.2 {
            self.swivel = self.swivel.lerp(w_dir, 0.1).normalize_or(w_dir);
        }

        let pole_axis = self.spec.hoist_top - self.spec.hoist_bot;
        let pole_len2 = pole_axis.length_squared().max(1e-6);
        let min_r = self.spec.pole_r + 0.02;
        let min_r2 = min_r * min_r;

        for _ in 0..6 {
            for r in 0..CLOTH_ROWS {
                let i = node_idx(0, r);
                let pinned = self.pole_point(r) + self.swivel * self.spec.pole_r;
                self.pos[i] = pinned;
                self.prev[i] = pinned;
            }

            for c in 0..CLOTH_COLS - 1 {
                for r in 0..CLOTH_ROWS {
                    self.solve_dist(
                        node_idx(c, r),
                        node_idx(c + 1, r),
                        self.rest_h[c][r],
                        0.96,
                        0.72,
                    );
                }
            }

            for c in 1..CLOTH_COLS {
                let rest = self.rest_v[c];
                for r in 0..CLOTH_ROWS - 1 {
                    self.solve_dist(node_idx(c, r), node_idx(c, r + 1), rest, 0.94, 0.72);
                }
            }

            // Soft bias/diagonal shear (real woven fabric shears much more easily on the
            // bias than along warp/weft) so both tapered and broad Blaze flags drape
            // naturally under gravity in calm air.
            for c in 0..CLOTH_COLS - 1 {
                for r in 0..CLOTH_ROWS - 1 {
                    self.solve_dist(
                        node_idx(c, r),
                        node_idx(c + 1, r + 1),
                        self.rest_d1[c][r],
                        0.26,
                        0.02,
                    );
                    self.solve_dist(
                        node_idx(c, r + 1),
                        node_idx(c + 1, r),
                        self.rest_d2[c][r],
                        0.26,
                        0.02,
                    );
                }
            }

            for c in 0..CLOTH_COLS - 2 {
                for r in 0..CLOTH_ROWS {
                    self.solve_dist(
                        node_idx(c, r),
                        node_idx(c + 2, r),
                        self.rest_bend_h[c][r],
                        0.18,
                        0.08,
                    );
                }
            }

            // Cylindrical mast keep-out (supports both vertical & bent poles) + truss clearance.
            for c in 1..CLOTH_COLS {
                for r in 0..CLOTH_ROWS {
                    let i = node_idx(c, r);
                    let mut p = self.pos[i];
                    let rel = p - self.spec.hoist_bot;
                    let proj = (rel.dot(pole_axis) / pole_len2).clamp(-1.5, 1.2);
                    let on_axis = self.spec.hoist_bot + pole_axis * proj;
                    let rad = (p - on_axis).with_y(0.0);
                    let r2 = rad.length_squared();
                    if r2 < min_r2 {
                        let dir = if r2 > 1e-8 {
                            rad / r2.sqrt()
                        } else {
                            self.swivel
                        };
                        p.x = on_axis.x + dir.x * min_r;
                        p.z = on_axis.z + dir.z * min_r;
                    }
                    if let Some(truss) = self.spec.truss {
                        let along_l = p.x * truss.left.x + p.z * truss.left.z;
                        let along_f = p.x * truss.fwd.x + p.z * truss.fwd.z;
                        if along_l.abs() < truss.half_w
                            && along_f.abs() < truss.half_d
                            && p.y < truss.top_y
                        {
                            p.y = truss.top_y;
                        }
                    }
                    self.pos[i] = p;
                }
            }
        }
    }

    #[inline]
    fn solve_dist(&mut self, a: usize, b: usize, rest: f32, stretch: f32, compress: f32) {
        let wa = self.inv_mass[a];
        let wb = self.inv_mass[b];
        let w_sum = wa + wb;
        if w_sum <= 0.0 {
            return;
        }
        let delta = self.pos[b] - self.pos[a];
        let dist = delta.length();
        if dist <= 1e-6 {
            return;
        }
        let stiff = if dist > rest { stretch } else { compress };
        if stiff <= 0.0 {
            return;
        }
        let corr = delta * (((dist - rest) / dist) * stiff);
        self.pos[a] += corr * (wa / w_sum);
        self.pos[b] -= corr * (wb / w_sum);
    }

    /// Writes constant double-sided topology indices for one pennant starting at vertex `base`.
    pub(crate) fn write_indices(base: u32, out: &mut Vec<u32>) {
        let stride = CLOTH_ROWS as u32;
        let back_base = base + ((CLOTH_COLS + 2) * CLOTH_ROWS) as u32;
        for c in 0..CLOTH_COLS - 1 {
            // Quads 0..SEAM_1 -> vertex cols c..c+1 (band 0);
            // Quads SEAM_1..SEAM_2 -> vertex cols c+1..c+2 (band 1);
            // Quads SEAM_2.. -> vertex cols c+2..c+3 (band 2).
            let vc = (if c < SEAM_1 {
                c
            } else if c < SEAM_2 {
                c + 1
            } else {
                c + 2
            }) as u32;
            for r in 0..(CLOTH_ROWS - 1) as u32 {
                let f00 = base + vc * stride + r;
                let f10 = base + (vc + 1) * stride + r;
                let f11 = f10 + 1;
                let f01 = f00 + 1;
                out.extend_from_slice(&[f00, f10, f11, f00, f11, f01]);

                let b00 = back_base + vc * stride + r;
                let b10 = back_base + (vc + 1) * stride + r;
                let b11 = b10 + 1;
                let b01 = b00 + 1;
                out.extend_from_slice(&[b00, b11, b10, b00, b01, b11]);
            }
        }
    }

    /// Emits double-sided smooth-shaded `PropVertex` entries translated by `origin_offset`.
    pub(crate) fn write_vertices(&self, origin_offset: Vec3, out: &mut Vec<PropVertex>) {
        let mut normals = [Vec3::ZERO; CLOTH_NODES];
        for c in 0..CLOTH_COLS - 1 {
            for r in 0..CLOTH_ROWS - 1 {
                let i00 = node_idx(c, r);
                let i10 = node_idx(c + 1, r);
                let i11 = node_idx(c + 1, r + 1);
                let i01 = node_idx(c, r + 1);
                let n = (self.pos[i10] - self.pos[i00]).cross(self.pos[i11] - self.pos[i00])
                    + (self.pos[i11] - self.pos[i00]).cross(self.pos[i01] - self.pos[i00]);
                normals[i00] += n;
                normals[i10] += n;
                normals[i11] += n;
                normals[i01] += n;
            }
        }
        let fallback = Vec3::new(-self.swivel.z, 0.0, self.swivel.x).normalize_or(Vec3::Z);
        for n in &mut normals {
            *n = n.normalize_or(fallback);
        }

        let bands = self.spec.pattern.band_colors();
        let half_thick = (self.spec.length * 0.0022).clamp(0.0035, 0.008);
        // 10 vertex columns: [0,1,2] band0, [2,3,4] band1, [4,5,6,7] band2.
        const COL_MAP: [(usize, usize); CLOTH_COLS + 2] = [
            (0, 0),
            (1, 0),
            (2, 0),
            (2, 1),
            (3, 1),
            (4, 1),
            (4, 2),
            (5, 2),
            (6, 2),
            (7, 2),
        ];
        for (sign, offset) in [(1.0_f32, half_thick), (-1.0_f32, -half_thick)] {
            for &(c, band) in &COL_MAP {
                let color = bands[band];
                let u = c as f32 / (CLOTH_COLS - 1) as f32;
                let ao = 0.86 + 0.12 * u;
                for r in 0..CLOTH_ROWS {
                    let v = r as f32 / (CLOTH_ROWS - 1) as f32;
                    let idx = node_idx(c, r);
                    let n = normals[idx];
                    let p = origin_offset + self.pos[idx] + n * offset;
                    out.push(PropVertex::new(
                        p.to_array(),
                        (n * sign).to_array(),
                        color,
                        [u, v],
                        ao,
                        0.0,
                        PropMat::Plain,
                        0.0,
                    ));
                }
            }
        }
    }

    #[cfg(test)]
    fn tip_mid(&self) -> Vec3 {
        let mut sum = Vec3::ZERO;
        for r in 0..CLOTH_ROWS {
            sum += self.pos[node_idx(CLOTH_COLS - 1, r)];
        }
        sum / CLOTH_ROWS as f32
    }

    #[cfg(test)]
    fn hoist_mid(&self) -> Vec3 {
        self.spec.hoist_bot.lerp(self.spec.hoist_top, 0.5)
    }

    #[cfg(test)]
    fn max_structural_strain(&self) -> f32 {
        let mut max_err = 0.0_f32;
        for c in 0..CLOTH_COLS - 1 {
            for r in 0..CLOTH_ROWS {
                let d = self.pos[node_idx(c, r)].distance(self.pos[node_idx(c + 1, r)]);
                let rest = self.rest_h[c][r];
                max_err = max_err.max((d - rest).abs() / rest);
            }
        }
        for c in 1..CLOTH_COLS {
            let rest = self.rest_v[c];
            for r in 0..CLOTH_ROWS - 1 {
                let d = self.pos[node_idx(c, r)].distance(self.pos[node_idx(c, r + 1)]);
                max_err = max_err.max((d - rest).abs() / rest);
            }
        }
        max_err
    }
}

/// Visual & physical kind of a world flag outside finish portals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WorldFlagKind {
    Kicker,
    BigAir,
    Cliff,
    Gate,
    LaterGate,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct WorldFlagDesc {
    pub foot: DVec3,
    pub out: Vec2,
    pub kind: WorldFlagKind,
    pub seed: u32,
}

struct WorldFlagCloth {
    foot: DVec3,
    kind: WorldFlagKind,
    hoist_y: [f32; 2],
    radius: f32,
    cloth: PennantCloth,
    last_time: Option<f64>,
}

impl WorldFlagCloth {
    fn from_desc(desc: WorldFlagDesc) -> Self {
        let (hoist_y, pole_r, length, shape, pattern, radius) = match desc.kind {
            WorldFlagKind::BigAir => (
                [1.25, 2.96],
                0.036,
                2.55,
                PennantShape::Blaze,
                PennantPattern::Solid([1.0, 0.13, 0.005, 0.0]),
                4.4,
            ),
            WorldFlagKind::Kicker => (
                [1.56, 2.26],
                0.028,
                0.98,
                PennantShape::Tapered,
                PennantPattern::Solid([1.0, 0.13, 0.005, 0.0]),
                2.8,
            ),
            WorldFlagKind::Cliff => (
                [1.56, 2.26],
                0.028,
                0.98,
                PennantShape::Tapered,
                PennantPattern::Solid([0.8, 0.005, 0.24, 0.0]),
                2.8,
            ),
            WorldFlagKind::Gate => (
                [3.48, 6.48],
                0.115,
                4.14,
                PennantShape::Blaze,
                PennantPattern::TriBand {
                    outer: [0.92, 0.03, 0.01, 0.0],
                    center: [0.84, 0.86, 0.88, 0.0],
                },
                8.5,
            ),
            WorldFlagKind::LaterGate => (
                [4.98, 6.48],
                0.115,
                2.07,
                PennantShape::Blaze,
                PennantPattern::TriBand {
                    outer: [0.42, 0.16, 0.13, 0.0],
                    center: [0.60, 0.62, 0.65, 0.0],
                },
                7.5,
            ),
        };
        let mid_y = f64::from(0.5 * (hoist_y[0] + hoist_y[1]));
        let rest_dir = Vec3::new(desc.out.x, 0.0, desc.out.y).normalize_or(Vec3::X);
        let spec = PennantSpec {
            anchor: desc.foot + DVec3::Y * mid_y,
            hoist_bot: Vec3::new(0.0, hoist_y[0], 0.0),
            hoist_top: Vec3::new(0.0, hoist_y[1], 0.0),
            pole_r,
            length,
            rest_dir,
            shape,
            pattern,
            seed: desc.seed,
            truss: None,
        };
        Self {
            foot: desc.foot,
            kind: desc.kind,
            hoist_y,
            radius,
            cloth: PennantCloth::new(spec),
            last_time: None,
        }
    }

    fn update(&mut self, branches: &Branches, air: &Air, time: f64) {
        if matches!(
            self.kind,
            WorldFlagKind::Kicker | WorldFlagKind::Cliff | WorldFlagKind::BigAir
        ) {
            let tall = if self.kind == WorldFlagKind::BigAir {
                3.
            } else {
                2.3
            };
            let lean = branches.lean_at(self.foot);
            let bot = bent_pole_point(self.hoist_y[0], lean, tall);
            let top = bent_pole_point(self.hoist_y[1], lean, tall);
            self.cloth.set_hoist(bot, top);
        }
        match self.last_time {
            None => self.cloth.warm_up(air, time),
            Some(prev) => {
                let dt = time - prev;
                if dt == 0.0 {
                    return;
                }
                if !(0.0..=0.5).contains(&dt) {
                    self.cloth.warm_up(air, time);
                } else {
                    self.cloth.step(air, time, dt as f32);
                }
            }
        }
        self.last_time = Some(time);
    }
}

/// Exact CPU mirror of `objects.wgsl`'s fishing-rod pole bend for a brushed bamboo marker.
fn bent_pole_point(y: f32, lean: Option<(Vec2, f32)>, tall: f32) -> Vec3 {
    let Some((dir, rad)) = lean else {
        return Vec3::new(0.0, y, 0.0);
    };
    let arc = rad * (y / tall).max(0.0);
    if arc.abs() <= 1e-4 {
        return Vec3::new(0.0, y, 0.0);
    }
    let reach = y * (1.0 - arc.cos()) / arc;
    Vec3::new(dir.x * reach, y * arc.sin() / arc, dir.y * reach)
}

/// Batched wind-driven cloth renderer for all non-finish world flags (kicker/cliff
/// lip markers and Expedition route gates), drawn in a single indexed draw call.
pub(crate) struct WorldFlags {
    ground: u64,
    markers: Vec<WorldFlagCloth>,
    route_key: (Vec<[DVec3; 2]>, usize),
    route: Vec<WorldFlagCloth>,
    vbuf: Option<Buffer>,
    ibuf: Option<Buffer>,
    instance: Buffer,
    capacity_flags: usize,
    active_indices: u32,
    scratch: Vec<PropVertex>,
}

impl WorldFlags {
    pub(crate) fn new(d: &Device) -> Self {
        let identity = [
            Vec4::new(0.0, 0.0, 0.0, 1.0),
            Vec4::new(1.0, 0.0, 0.0, 1.0),
            Vec4::new(-1.0, 0.0, 0.0, 0.0),
        ];
        let instance = d.create_buffer_init(&util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&identity),
            usage: BufferUsages::VERTEX,
        });
        Self {
            ground: 0,
            markers: Vec::new(),
            route_key: (Vec::new(), 0),
            route: Vec::new(),
            vbuf: None,
            ibuf: None,
            instance,
            capacity_flags: 0,
            active_indices: 0,
            scratch: Vec::new(),
        }
    }

    pub(crate) fn set_markers(
        &mut self,
        ground: u64,
        markers: impl Iterator<Item = WorldFlagDesc>,
    ) {
        if self.ground == ground {
            return;
        }
        self.ground = ground;
        self.markers = markers.map(WorldFlagCloth::from_desc).collect();
    }

    pub(crate) fn sync_route(&mut self, gates: &[[DVec3; 2]], passed: usize) {
        if self.route_key.1 == passed && self.route_key.0 == gates {
            return;
        }
        self.route_key = (gates.to_vec(), passed);
        self.route.clear();
        for (i, &[a, b]) in gates.iter().enumerate() {
            let kind = if i <= passed {
                WorldFlagKind::Gate
            } else {
                WorldFlagKind::LaterGate
            };
            for (side, (foot, out)) in [(a, Vec2::X), (b, Vec2::NEG_X)].into_iter().enumerate() {
                self.route.push(WorldFlagCloth::from_desc(WorldFlagDesc {
                    foot,
                    out,
                    kind,
                    seed: 1009 + i as u32 * 43 + side as u32 * 17,
                }));
            }
        }
    }

    pub(crate) fn update(
        &mut self,
        g: &Gpu,
        eye: DVec3,
        planes: &[Vec4; 5],
        branches: &Branches,
        air: &Air,
        time: f64,
    ) {
        self.scratch.clear();
        let mut visible = 0usize;
        for flag in self.markers.iter_mut().chain(&mut self.route) {
            let rel = (flag.foot - eye).as_vec3();
            let dist = rel.length();
            if dist >= marker_range(flag.kind == WorldFlagKind::BigAir) {
                continue;
            }
            let center = rel + Vec3::Y * (0.5 * (flag.hoist_y[0] + flag.hoist_y[1]));
            let inside = |pl: &Vec4| pl.truncate().dot(center) + pl.w >= -flag.radius;
            // Keep flags within 90 m simulated/drawn even behind camera so shadows never pop.
            if dist >= 90.0 && !planes.iter().all(inside) {
                continue;
            }
            flag.update(branches, air, time);
            flag.cloth.write_vertices(rel, &mut self.scratch);
            visible += 1;
        }

        self.active_indices = (visible * INDICES_PER_PENNANT) as u32;
        if visible == 0 {
            return;
        }

        if visible > self.capacity_flags {
            let cap = visible.next_power_of_two().max(16);
            self.capacity_flags = cap;
            let mut indices = Vec::with_capacity(cap * INDICES_PER_PENNANT);
            for k in 0..cap {
                PennantCloth::write_indices((k * VERTS_PER_PENNANT) as u32, &mut indices);
            }
            self.vbuf = Some(buffer(
                &g.device,
                cap * VERTS_PER_PENNANT * size_of::<PropVertex>(),
                BufferUsages::VERTEX,
            ));
            self.ibuf = Some(g.device.create_buffer_init(&util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::cast_slice(&indices),
                usage: BufferUsages::INDEX,
            }));
        }

        if let Some(vbuf) = &self.vbuf {
            g.queue
                .write_buffer(vbuf, 0, bytemuck::cast_slice(&self.scratch));
        }
    }

    pub(crate) fn draw(&self, p: &mut RenderPass) {
        if self.active_indices == 0 {
            return;
        }
        let (Some(vbuf), Some(ibuf)) = (&self.vbuf, &self.ibuf) else {
            return;
        };
        p.set_vertex_buffer(1, self.instance.slice(..));
        p.set_vertex_buffer(0, vbuf.slice(..));
        p.set_index_buffer(ibuf.slice(..), IndexFormat::Uint32);
        p.draw_indexed(0..self.active_indices, 0, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_spec(shape: PennantShape, pattern: PennantPattern, length: f32) -> PennantSpec {
        PennantSpec {
            anchor: DVec3::new(120.0, 1850.0, 340.0),
            hoist_bot: Vec3::new(0.0, 2.0, 0.0),
            hoist_top: Vec3::new(0.0, 2.0 + length * 0.55, 0.0),
            pole_r: 0.12,
            length,
            rest_dir: Vec3::X,
            shape,
            pattern,
            seed: 42,
            truss: None,
        }
    }

    #[test]
    fn pennant_drapes_under_gravity_in_calm_air() {
        let calm = Air::default();
        for (shape, len) in [(PennantShape::Tapered, 2.2), (PennantShape::Blaze, 4.14)] {
            let mut cloth = PennantCloth::new(sample_spec(
                shape,
                PennantPattern::TriBand {
                    outer: [0.92, 0.03, 0.01, 0.0],
                    center: [0.84, 0.86, 0.88, 0.0],
                },
                len,
            ));
            cloth.warm_up(&calm, 10.0);
            for k in 1..=90 {
                cloth.step(&calm, 10.0 + k as f64 / 60.0, 1.0 / 60.0);
            }
            let drop = cloth.hoist_mid().y - cloth.tip_mid().y;
            let drop_from_top = cloth.spec.hoist_top.y - cloth.tip_mid().y;
            assert!(
                drop > 0.42 * cloth.spec.length && drop_from_top > 0.65 * cloth.spec.length,
                "{shape:?} calm flag should hang down under gravity, drop={drop:.3}m drop_top={drop_from_top:.3}m"
            );
            assert!(cloth.max_structural_strain() < 0.06);
            let mut verts = Vec::new();
            let mut idx = Vec::new();
            PennantCloth::write_indices(0, &mut idx);
            cloth.write_vertices(Vec3::ZERO, &mut verts);
            assert_eq!(verts.len(), VERTS_PER_PENNANT);
            assert_eq!(idx.len(), INDICES_PER_PENNANT);
            assert!(idx.iter().all(|&i| (i as usize) < verts.len()));
            assert!(verts.iter().all(|v| {
                v.position.iter().all(|x| x.is_finite()) && v.normal.iter().all(|x| x.is_finite())
            }));
        }
    }

    #[test]
    fn all_world_flag_kinds_align_downwind_and_clear_mast() {
        let wind_dirs = [
            DVec3::new(14.0, 0.0, 0.0),
            DVec3::new(-14.0, 0.0, 0.0),
            DVec3::new(0.0, 0.0, 14.0),
            DVec3::new(0.0, 0.0, -14.0),
            DVec3::new(-10.0, 0.0, 10.0),
        ];
        for kind in [
            WorldFlagKind::Kicker,
            WorldFlagKind::Cliff,
            WorldFlagKind::Gate,
            WorldFlagKind::LaterGate,
        ] {
            for mean in wind_dirs {
                let air = Air {
                    mean,
                    gusts: 0.25,
                    change: 0.0,
                    seed: 7,
                };
                let mut wf = WorldFlagCloth::from_desc(WorldFlagDesc {
                    foot: DVec3::new(300.0, 1720.0, -150.0),
                    out: Vec2::X,
                    kind,
                    seed: 13,
                });
                let branches = Branches::default();
                wf.update(&branches, &air, 5.0);
                for k in 1..=60 {
                    wf.update(&branches, &air, 5.0 + k as f64 / 60.0);
                }
                let tip_xz = (wf.cloth.tip_mid() - wf.cloth.hoist_mid()).with_y(0.0);
                let align = tip_xz.normalize().dot(mean.as_vec3().normalize());
                assert!(
                    align > 0.85,
                    "{kind:?} should stream downwind for {mean:?}, got align={align:.3}"
                );
                assert!(
                    tip_xz.length() > 0.78 * wf.cloth.spec.length,
                    "{kind:?} should extend in 14 m/s wind, reach={:.3}m",
                    tip_xz.length()
                );
                for c in 1..CLOTH_COLS {
                    for r in 0..CLOTH_ROWS {
                        let p = wf.cloth.pos[node_idx(c, r)];
                        let rad = p.x.hypot(p.z);
                        assert!(
                            rad >= wf.cloth.spec.pole_r + 0.015,
                            "{kind:?} particle ({c},{r}) clipped mast: r={rad:.4}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn pennant_swivels_around_pole_on_180_degree_wind_reversal_and_flutters() {
        let east = Air {
            mean: DVec3::new(12.0, 0.0, 0.0),
            gusts: 0.3,
            change: 0.0,
            seed: 19,
        };
        let west = Air {
            mean: DVec3::new(-12.0, 0.0, 0.0),
            gusts: 0.3,
            change: 0.0,
            seed: 19,
        };
        let mut cloth = PennantCloth::new(sample_spec(
            PennantShape::Tapered,
            PennantPattern::TwoBand {
                hoist: [0.92, 0.56, 0.04, 0.05],
                fly: [0.86, 0.84, 0.78, 0.05],
            },
            2.2,
        ));
        cloth.warm_up(&east, 2.0);
        let mut min_z = f32::INFINITY;
        let mut max_z = f32::NEG_INFINITY;
        for k in 1..=120 {
            cloth.step(&east, 2.0 + k as f64 / 60.0, 1.0 / 60.0);
            let z = cloth.tip_mid().z;
            min_z = min_z.min(z);
            max_z = max_z.max(z);
        }
        assert!(
            max_z - min_z > 0.12,
            "flag should actively flutter in 12 m/s wind, lateral span={:.3}m",
            max_z - min_z
        );

        for k in 1..=180 {
            cloth.step(&west, 4.0 + k as f64 / 60.0, 1.0 / 60.0);
        }
        let tip_xz = (cloth.tip_mid() - cloth.hoist_mid()).with_y(0.0);
        assert!(
            tip_xz.normalize().dot(Vec3::NEG_X) > 0.85,
            "flag should swivel cleanly 180 deg when wind reverses, tip_xz={tip_xz:?}"
        );
        assert!(
            cloth.max_structural_strain() < 0.06,
            "structural strain exceeded 6%: {:.4}",
            cloth.max_structural_strain()
        );
    }

    #[test]
    fn pennant_remains_stable_and_finite_in_extreme_45_ms_gale() {
        let gale = Air {
            mean: DVec3::new(45.0, 0.0, 12.0),
            gusts: 0.7,
            change: 0.5,
            seed: 99,
        };
        for (shape, len) in [
            (PennantShape::Tapered, 0.98),
            (PennantShape::Tapered, 2.35),
            (PennantShape::Blaze, 4.14),
        ] {
            let mut cloth = PennantCloth::new(sample_spec(
                shape,
                PennantPattern::Solid([1.0, 0.13, 0.005, 0.0]),
                len,
            ));
            cloth.warm_up(&gale, 15.0);
            for k in 1..=120 {
                cloth.step(&gale, 15.0 + k as f64 / 60.0, 1.0 / 60.0);
            }
            assert!(cloth.pos.iter().all(|p| p.is_finite()));
            assert!(
                cloth.max_structural_strain() < 0.08,
                "{shape:?} len={len} extreme gale strain too high: {:.4}",
                cloth.max_structural_strain()
            );
        }
    }

    #[test]
    fn bent_pole_arc_matches_upright_at_zero_and_deflects_along_lean_direction() {
        assert_eq!(bent_pole_point(2.26, None, 2.3), Vec3::new(0.0, 2.26, 0.0));
        let p = bent_pole_point(2.26, Some((Vec2::X, 0.8)), 2.3);
        assert!(p.x > 0.75 && p.y < 2.2 && p.y > 1.8 && p.z.abs() < 1e-5);
    }
}
