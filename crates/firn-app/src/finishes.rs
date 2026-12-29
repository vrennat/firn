//! Draws Firn's alpine ski-through finish portals and approach wayfinder pennants.
//!
//! Shares the prop pipelines and instance layout of `objects.rs`, giving every
//! portal full PBR timber, masonry, metal, snow-cap and emissive lantern shading
//! plus shadow casting with zero extra shaders or dependencies.

use crate::{
    flags::{
        Colour, INDICES_PER_PENNANT, PennantCloth, PennantPattern, PennantShape, PennantSpec,
        TrussClearance, VERTS_PER_PENNANT,
    },
    mesh::{PropMat, PropMesh, PropVertex},
    objects::Mesh,
    render::*,
    ride::Ride,
};
use firn_sim::air::Air;
use firn_world::{FinishGoal, GoalKind};
use glam::{DVec3, Vec3, Vec4};
use std::f32::consts::TAU;
use wgpu::{util::DeviceExt, *};

/// Visibility distance for alpine finish portals, m.
const FAR: f32 = 960.0;

// Architectural alpine material palette (low vertical snow-stick so stone, timber
// and forged iron keep crisp close-up grain and contrast).
const TIMBER: Colour = [0.11, 0.046, 0.020, 0.04];
const PLANK: Colour = [0.32, 0.155, 0.060, 0.04];
const STONE: Colour = [0.22, 0.215, 0.205, 0.05];
const QUOIN: Colour = [0.31, 0.295, 0.275, 0.07];
const IRON: Colour = [0.048, 0.052, 0.062, 0.05];
const ROOF_SLATE: Colour = [0.085, 0.092, 0.11, 0.18];
const BELL_BRONZE: Colour = [0.60, 0.35, 0.095, 0.03];
const BELL_RING: Colour = [0.74, 0.48, 0.14, 0.02];
const SNOW: Colour = [0.85, 0.94, 1.0, 1.0];
const IVORY: Colour = [0.84, 0.81, 0.74, 0.04];
const SLATE: Colour = [0.065, 0.105, 0.165, 0.04];
const OCHRE: Colour = [0.80, 0.45, 0.045, 0.04];
const TEAL: Colour = [0.035, 0.25, 0.30, 0.04];
const TERRACOTTA: Colour = [0.78, 0.20, 0.035, 0.04];
const CRIMSON: Colour = [0.76, 0.04, 0.025, 0.04];
const LAMP: Colour = [1.0, 0.56, 0.14, -7.5];
const CELEBRATE: Colour = [1.0, 0.78, 0.24, -10.5];

struct Palette {
    primary: Colour,
    secondary: Colour,
    stripe: Colour,
}

fn palette(kind: GoalKind) -> Palette {
    match kind {
        GoalKind::Station => Palette {
            primary: OCHRE,
            secondary: SLATE,
            stripe: IVORY,
        },
        GoalKind::Run => Palette {
            primary: TEAL,
            secondary: OCHRE,
            stripe: IVORY,
        },
        GoalKind::Park => Palette {
            primary: TERRACOTTA,
            secondary: SLATE,
            stripe: IVORY,
        },
        GoalKind::Expedition => Palette {
            primary: CRIMSON,
            secondary: IVORY,
            stripe: CRIMSON,
        },
    }
}

struct PortalKit {
    mesh: PropMesh,
    home: DVec3,
}

impl PortalKit {
    fn new(home: DVec3) -> Self {
        Self {
            mesh: PropMesh::default(),
            home,
        }
    }

    fn local(&self, p: DVec3) -> Vec3 {
        (p - self.home).as_vec3()
    }

    fn tri(
        &mut self,
        pos: [Vec3; 3],
        nor: [Vec3; 3],
        uv: [[f32; 2]; 3],
        color: Colour,
        ao: [f32; 3],
        mat: PropMat,
    ) {
        let base = self.mesh.vertices.len() as u32;
        for k in 0..3 {
            self.mesh.vertices.push(PropVertex::new(
                pos[k].to_array(),
                nor[k].normalize_or(Vec3::Y).to_array(),
                color,
                uv[k],
                ao[k],
                0.0,
                mat,
                0.0,
            ));
        }
        self.mesh.indices.extend([base, base + 1, base + 2]);
    }

    fn quad_uv(
        &mut self,
        p: [Vec3; 4],
        n: Vec3,
        color: Colour,
        ao: [f32; 4],
        uv: [[f32; 2]; 4],
        mat: PropMat,
    ) {
        self.tri(
            [p[0], p[1], p[2]],
            [n; 3],
            [uv[0], uv[1], uv[2]],
            color,
            [ao[0], ao[1], ao[2]],
            mat,
        );
        self.tri(
            [p[0], p[2], p[3]],
            [n; 3],
            [uv[0], uv[2], uv[3]],
            color,
            [ao[0], ao[2], ao[3]],
            mat,
        );
    }

    fn uv_scale(mat: PropMat) -> f32 {
        match mat {
            PropMat::Masonry => 0.82,
            PropMat::Stone => 0.52,
            PropMat::Metal | PropMat::Roof | PropMat::Snow => 0.72,
            PropMat::Timber => 0.55,
            _ => 0.45,
        }
    }

    /// Subdivided quad with material-appropriate UV scaling and optional swapped
    /// UV axes (`grain_along_h`) so timber beams always carry lengthwise wood grain
    /// without horizontal plank seams slicing across a post.
    #[allow(clippy::too_many_arguments)]
    fn quad_mat_ex(
        &mut self,
        p: [Vec3; 4],
        n: Vec3,
        color: Colour,
        ao: [f32; 4],
        mat: PropMat,
        grain_along_h: bool,
        max_seg: f32,
    ) {
        let w_len = p[0].distance(p[1]).max(p[3].distance(p[2]));
        let h_len = p[0].distance(p[3]).max(p[1].distance(p[2]));
        let scale = Self::uv_scale(mat);
        let (su, sv) = if grain_along_h {
            // Lengthwise timber grain: run U along beam length (`h_len`), and keep V
            // within a single plank course across the narrow beam face.
            (h_len * scale, (w_len * 0.28).min(0.11))
        } else {
            (w_len * scale, h_len * scale)
        };
        let nx = ((w_len / max_seg).ceil() as usize).clamp(1, 10);
        let ny = ((h_len / max_seg).ceil() as usize).clamp(1, 10);
        let bilerp = |u: f32, v: f32| {
            let bot = p[0].lerp(p[1], u);
            let top = p[3].lerp(p[2], u);
            bot.lerp(top, v)
        };
        let bilerp_ao = |u: f32, v: f32| {
            let bot = ao[0] + (ao[1] - ao[0]) * u;
            let top = ao[3] + (ao[2] - ao[3]) * u;
            bot + (top - bot) * v
        };
        let uv_at = |u: f32, v: f32| {
            if grain_along_h {
                [v * su, 0.015 + u * sv]
            } else {
                [u * su, v * sv]
            }
        };
        for iy in 0..ny {
            let v0 = iy as f32 / ny as f32;
            let v1 = (iy + 1) as f32 / ny as f32;
            for ix in 0..nx {
                let u0 = ix as f32 / nx as f32;
                let u1 = (ix + 1) as f32 / nx as f32;
                self.quad_uv(
                    [
                        bilerp(u0, v0),
                        bilerp(u1, v0),
                        bilerp(u1, v1),
                        bilerp(u0, v1),
                    ],
                    n,
                    color,
                    [
                        bilerp_ao(u0, v0),
                        bilerp_ao(u1, v0),
                        bilerp_ao(u1, v1),
                        bilerp_ao(u0, v1),
                    ],
                    [
                        uv_at(u0, v0),
                        uv_at(u1, v0),
                        uv_at(u1, v1),
                        uv_at(u0, v1),
                    ],
                    mat,
                );
            }
        }
    }

    fn quad_mat(&mut self, p: [Vec3; 4], n: Vec3, color: Colour, ao: [f32; 4], mat: PropMat) {
        self.quad_mat_ex(p, n, color, ao, mat, false, 2.4);
    }

    /// Double-sided panel sheet in world coordinates with explicit PBR material.
    fn sheet_mat(&mut self, corners: [DVec3; 4], color: Colour, mat: PropMat) {
        let pts = corners.map(|p| self.local(p));
        let n = (pts[1] - pts[0])
            .cross(pts[2] - pts[0])
            .normalize_or(Vec3::Y);
        let lift = n * 0.008;
        self.quad_mat(pts.map(|p| p + lift), n, color, [0.95; 4], mat);
        let back = [pts[1], pts[0], pts[3], pts[2]].map(|p| p - lift);
        self.quad_mat(back, -n, color, [0.95; 4], mat);
    }

    /// Double-sided painted fascia sheet in world coordinates.
    fn sheet(&mut self, corners: [DVec3; 4], color: Colour) {
        self.sheet_mat(corners, color, PropMat::Plain);
    }

    /// Oriented tapered box in world coordinates.
    #[allow(clippy::too_many_arguments)]
    fn prism_ex(
        &mut self,
        center: DVec3,
        axis_x: DVec3,
        axis_y: DVec3,
        axis_z: DVec3,
        half_bot: [f64; 2],
        half_top: [f64; 2],
        half_y: f64,
        color: Colour,
        mat: PropMat,
        grain_along_y: bool,
    ) {
        let c = self.local(center);
        let ax = axis_x.as_vec3();
        let ay = axis_y.as_vec3();
        let az = axis_z.as_vec3();
        let hy = half_y as f32;
        let pt = |sx: f32, sy: f32, sz: f32| {
            let [hx, hz] = if sy > 0.0 { half_top } else { half_bot };
            c + ax * (sx * hx as f32) + ay * (sy * hy) + az * (sz * hz as f32)
        };
        let low_ao = if mat == PropMat::Snow { 0.90 } else { 0.78 };
        let max_seg = if matches!(mat, PropMat::Timber | PropMat::Masonry | PropMat::Stone) {
            1.8
        } else {
            2.6
        };
        let ring = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
        for i in 0..4 {
            let (x0, z0) = ring[i];
            let (x1, z1) = ring[(i + 1) % 4];
            let p0 = pt(x0, -1.0, z0);
            let p1 = pt(x1, -1.0, z1);
            let p2 = pt(x1, 1.0, z1);
            let p3 = pt(x0, 1.0, z0);
            let mut n = (p1 - p0).cross(p2 - p0).normalize_or(Vec3::Y);
            if n.dot((p0 + p2) * 0.5 - c) < 0.0 {
                n = -n;
                self.quad_mat_ex(
                    [p1, p0, p3, p2],
                    n,
                    color,
                    [low_ao, low_ao, 0.98, 0.98],
                    mat,
                    grain_along_y,
                    max_seg,
                );
            } else {
                self.quad_mat_ex(
                    [p0, p1, p2, p3],
                    n,
                    color,
                    [low_ao, low_ao, 0.98, 0.98],
                    mat,
                    grain_along_y,
                    max_seg,
                );
            }
        }
        // Top and bottom caps.
        let top = [
            pt(-1.0, 1.0, -1.0),
            pt(1.0, 1.0, -1.0),
            pt(1.0, 1.0, 1.0),
            pt(-1.0, 1.0, 1.0),
        ];
        let mut nt = (top[1] - top[0]).cross(top[2] - top[0]).normalize_or(ay);
        if nt.dot(ay) < 0.0 {
            nt = -nt;
            self.quad_mat([top[0], top[3], top[2], top[1]], nt, color, [1.0; 4], mat);
        } else {
            self.quad_mat(top, nt, color, [1.0; 4], mat);
        }
        let bot = [
            pt(-1.0, -1.0, -1.0),
            pt(1.0, -1.0, -1.0),
            pt(1.0, -1.0, 1.0),
            pt(-1.0, -1.0, 1.0),
        ];
        let mut nb = (bot[1] - bot[0]).cross(bot[2] - bot[0]).normalize_or(-ay);
        if nb.dot(-ay) < 0.0 {
            nb = -nb;
            self.quad_mat([bot[0], bot[3], bot[2], bot[1]], nb, color, [0.72; 4], mat);
        } else {
            self.quad_mat(bot, nb, color, [0.72; 4], mat);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn prism(
        &mut self,
        center: DVec3,
        axis_x: DVec3,
        axis_y: DVec3,
        axis_z: DVec3,
        half_bot: [f64; 2],
        half_top: [f64; 2],
        half_y: f64,
        color: Colour,
        mat: PropMat,
    ) {
        self.prism_ex(
            center, axis_x, axis_y, axis_z, half_bot, half_top, half_y, color, mat, false,
        );
    }

    /// Straight rectangular beam from `a` to `b` with square cross-section `half_w` x `half_d`.
    /// Orients timber UVs along the beam length so posts and chords show lengthwise grain.
    fn beam(&mut self, a: DVec3, b: DVec3, half_w: f64, half_d: f64, color: Colour, mat: PropMat) {
        let span = b - a;
        let len = span.length();
        if len < 1e-4 {
            return;
        }
        let along = span / len;
        let up_ref = if along.y.abs() > 0.92 {
            DVec3::Z
        } else {
            DVec3::Y
        };
        let side = along.cross(up_ref).normalize_or(DVec3::X);
        let perp = side.cross(along).normalize_or(DVec3::Y);
        self.prism_ex(
            a.midpoint(b),
            side,
            along,
            perp,
            [half_w, half_d],
            [half_w, half_d],
            len * 0.5,
            color,
            mat,
            mat == PropMat::Timber,
        );
    }

    /// Tapered round bar or bell ring from `a` to `b`.
    #[allow(clippy::too_many_arguments)]
    fn tube(
        &mut self,
        a: DVec3,
        b: DVec3,
        r0: f64,
        r1: f64,
        sides: usize,
        color: Colour,
        mat: PropMat,
    ) {
        let span = b - a;
        let len = span.length();
        if len < 1e-4 {
            return;
        }
        let along = (span / len).as_vec3();
        let ref_v = if along.y.abs() > 0.92 {
            Vec3::Z
        } else {
            Vec3::Y
        };
        let u = along.cross(ref_v).normalize_or(Vec3::X);
        let v = u.cross(along).normalize_or(Vec3::Y);
        let pa = self.local(a);
        let pb = self.local(b);
        let dir = |i: usize| {
            let ang = i as f32 * TAU / sides as f32;
            u * ang.cos() + v * ang.sin()
        };
        for i in 0..sides {
            let d0 = dir(i);
            let d1 = dir(i + 1);
            let p0 = pa + d0 * r0 as f32;
            let p1 = pa + d1 * r0 as f32;
            let q0 = pb + d0 * r1 as f32;
            let q1 = pb + d1 * r1 as f32;
            if r1 > 1e-4 {
                self.tri(
                    [p0, p1, q1],
                    [d0, d1, d1],
                    [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]],
                    color,
                    [0.82, 0.82, 0.96],
                    mat,
                );
                self.tri(
                    [p0, q1, q0],
                    [d0, d1, d0],
                    [[0.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                    color,
                    [0.82, 0.96, 0.96],
                    mat,
                );
            } else {
                self.tri(
                    [p0, p1, pb],
                    [d0, d1, along],
                    [[0.0, 0.0], [1.0, 0.0], [0.5, 1.0]],
                    color,
                    [0.82, 0.82, 1.0],
                    mat,
                );
            }
        }
    }
}

/// Builds the static alpine arrival portal mesh, the celebratory crossed-state
/// accent mesh, dynamic cloth pennant specs, and warm lantern world positions.
pub(crate) fn build_portal_meshes(
    goal: &FinishGoal,
) -> (PropMesh, PropMesh, Vec<PennantSpec>, Vec<(DVec3, f32)>) {
    let pal = palette(goal.kind);
    let fwd = DVec3::new(goal.forward.x, 0.0, goal.forward.y);
    let left = DVec3::new(goal.left.x, 0.0, goal.left.y);
    let up = DVec3::Y;
    let hw = goal.half_width;
    let beam_y = goal.beam_y;
    let upper_y = beam_y + 1.55;
    let spire_y = upper_y + 2.45;

    let mut kit = PortalKit::new(goal.center);
    let mut glow = PortalKit::new(goal.center);
    let mut pennants = Vec::with_capacity(6);
    let mut lamps = Vec::with_capacity(3);
    let truss_top_y = (upper_y + 0.34 - goal.center.y) as f32;
    let truss_clearance = Some(TrussClearance {
        left: left.as_vec3(),
        fwd: fwd.as_vec3(),
        half_w: hw as f32 + 0.90,
        half_d: 0.42,
        top_y: truss_top_y,
    });

    let at_xz = |side: f64, along: f64, y: f64| {
        DVec3::new(
            goal.center.x + left.x * side + fwd.x * along,
            y,
            goal.center.z + left.z * side + fwd.z * along,
        )
    };

    // 1. Twin splayed timber A-frame pylons anchored in dressed-stone piers with
    // cut-stone corner quoins, overhanging coping caps, and forged-iron post shoes.
    for (sign, foot) in [(1.0_f64, goal.left_foot), (-1.0_f64, goal.right_foot)] {
        let side = sign * hw;
        let ground = foot.y;

        // Compact, collision-matched dressed-stone pier sunk deeply into snow.
        let plinth_bot = ground - 1.5;
        let plinth_top = ground + 1.04;
        // Stepped alpine granite footing.
        kit.prism(
            at_xz(side, 0.0, 0.5 * (plinth_bot + ground + 0.24)),
            left,
            up,
            fwd,
            [0.64, 0.76],
            [0.58, 0.70],
            0.5 * (ground + 0.24 - plinth_bot),
            STONE,
            PropMat::Stone,
        );
        // Coursed stone masonry pier shaft.
        kit.prism(
            at_xz(side, 0.0, 0.5 * (ground + 0.20 + plinth_top)),
            left,
            up,
            fwd,
            [0.56, 0.68],
            [0.50, 0.60],
            0.5 * (plinth_top - (ground + 0.20)),
            STONE,
            PropMat::Masonry,
        );
        // Staggered cut-stone corner quoins on all four corners of the pier.
        for sx in [-1.0_f64, 1.0] {
            for sz in [-1.0_f64, 1.0] {
                for row in 0..3 {
                    let qy = ground + 0.34 + row as f64 * 0.26;
                    let frac = ((qy - (ground + 0.20)) / (plinth_top - (ground + 0.20)))
                        .clamp(0.0, 1.0);
                    let px = 0.56 * (1.0 - frac) + 0.50 * frac;
                    let pz = 0.68 * (1.0 - frac) + 0.60 * frac;
                    let (qw, qd) = if row % 2 == 0 {
                        (0.16, 0.11)
                    } else {
                        (0.11, 0.16)
                    };
                    kit.prism(
                        at_xz(side + sx * (px - qw * 0.45), sz * (pz - qd * 0.45), qy),
                        left,
                        up,
                        fwd,
                        [qw, qd],
                        [qw, qd],
                        0.11,
                        QUOIN,
                        PropMat::Stone,
                    );
                }
            }
        }
        // Overhanging chamfered cut-stone coping cap (matches PYLON_PLINTH_HEIGHT = 1.18).
        let cap_top = ground + 1.18;
        kit.prism(
            at_xz(side, 0.0, 0.5 * (plinth_top + cap_top)),
            left,
            up,
            fwd,
            [0.56, 0.66],
            [0.48, 0.58],
            0.5 * (cap_top - plinth_top),
            QUOIN,
            PropMat::Stone,
        );
        // Subtle sculpted snow pillow tucked inside the stone cap rim.
        kit.prism(
            at_xz(side, 0.0, cap_top + 0.045),
            left,
            up,
            fwd,
            [0.43, 0.52],
            [0.34, 0.42],
            0.045,
            SNOW,
            PropMat::Snow,
        );

        // Low chamfered dark-timber & bronze threshold bumper post beside the footing
        // (replaces the old painted block curb).
        let curb_side = side - sign * 0.78;
        kit.beam(
            at_xz(curb_side, 0.0, ground - 0.35),
            at_xz(curb_side, 0.0, ground + 0.42),
            0.11,
            0.11,
            TIMBER,
            PropMat::Timber,
        );
        kit.prism(
            at_xz(curb_side, 0.0, ground + 0.44),
            left,
            up,
            fwd,
            [0.125, 0.125],
            [0.105, 0.105],
            0.035,
            BELL_BRONZE,
            PropMat::Metal,
        );

        // Splayed front & back oiled-spruce A-frame legs rising from forged-iron post shoes.
        let splay_bot = 0.44_f64;
        let splay_top = 0.22_f64;
        for splay in [-1.0_f64, 1.0_f64] {
            let z_foot = splay * splay_bot;
            let base = at_xz(side, z_foot, cap_top - 0.02);
            let head = at_xz(side, splay * splay_top, upper_y + 0.25);
            // Forged-iron anchor base plate & bolted saddle shoe clasping the timber foot.
            kit.prism(
                at_xz(side, z_foot, cap_top + 0.025),
                left,
                up,
                fwd,
                [0.21, 0.21],
                [0.20, 0.20],
                0.03,
                IRON,
                PropMat::Metal,
            );
            kit.prism(
                at_xz(side, z_foot, cap_top + 0.19),
                left,
                up,
                fwd,
                [0.185, 0.185],
                [0.175, 0.175],
                0.15,
                IRON,
                PropMat::Metal,
            );
            kit.beam(base, head, 0.155, 0.155, TIMBER, PropMat::Timber);
        }

        // Forged-iron tie rods & collar straps between A-frame legs every ~1.95 m.
        let mut y = cap_top + 1.05;
        while y < beam_y - 0.45 {
            let frac = ((y - cap_top) / (upper_y - cap_top)).clamp(0.0, 1.0);
            let half_splay = splay_bot * (1.0 - frac) + splay_top * frac;
            kit.beam(
                at_xz(side, -half_splay - 0.17, y),
                at_xz(side, half_splay + 0.17, y),
                0.055,
                0.075,
                IRON,
                PropMat::Metal,
            );
            y += 1.95;
        }

        // Solid timber-framed alpine marker board mounted neatly against the A-frame
        // legs with forged-iron straps (high visibility in storms without flat paper cards).
        let board_low = (cap_top + 0.85).min(beam_y - 2.5);
        let board_high = (board_low + 1.95).min(beam_y - 0.55);
        if board_high > board_low + 0.8 {
            let b_mid = 0.5 * (board_low + board_high);
            let b_half_h = 0.5 * (board_high - board_low);
            let frac_m = ((b_mid - cap_top) / (upper_y - cap_top)).clamp(0.0, 1.0);
            let z_face = -(splay_bot * (1.0 - frac_m) + splay_top * frac_m) - 0.175;
            let bw = 0.36;
            // Solid oiled-larch backing board.
            kit.prism(
                at_xz(side, z_face, b_mid),
                left,
                up,
                fwd,
                [bw, 0.045],
                [bw, 0.045],
                b_half_h,
                PLANK,
                PropMat::Timber,
            );
            // Dark-spruce perimeter frame stiles & rails.
            for sx in [-1.0_f64, 1.0] {
                kit.beam(
                    at_xz(side + sx * (bw + 0.03), z_face - 0.01, board_low - 0.04),
                    at_xz(side + sx * (bw + 0.03), z_face - 0.01, board_high + 0.04),
                    0.045,
                    0.055,
                    TIMBER,
                    PropMat::Timber,
                );
            }
            for ey in [board_low - 0.02, board_high + 0.02] {
                kit.beam(
                    at_xz(side - bw - 0.06, z_face - 0.01, ey),
                    at_xz(side + bw + 0.06, z_face - 0.01, ey),
                    0.045,
                    0.06,
                    TIMBER,
                    PropMat::Timber,
                );
                // Forged-iron mounting strap back to the timber leg.
                kit.beam(
                    at_xz(side, z_face + 0.02, ey),
                    at_xz(side, z_face + 0.24, ey),
                    0.06,
                    0.035,
                    IRON,
                    PropMat::Metal,
                );
            }
            // Recessed 3-band painted-wood alpine enamel inlay inside the timber frame.
            let iw = bw - 0.04;
            let z_inlay = z_face - 0.048;
            for (ya, yb, col) in [
                (board_low + 0.04, b_mid - 0.30, pal.primary),
                (b_mid - 0.30, b_mid + 0.30, pal.stripe),
                (b_mid + 0.30, board_high - 0.04, pal.primary),
            ] {
                kit.prism(
                    at_xz(side, z_inlay, 0.5 * (ya + yb)),
                    left,
                    up,
                    fwd,
                    [iw, 0.014],
                    [iw, 0.014],
                    0.5 * (yb - ya),
                    col,
                    PropMat::Timber,
                );
            }
            // Crisp dark-timber divider battens separating the painted enamel bands.
            for dy in [b_mid - 0.30, b_mid + 0.30] {
                kit.beam(
                    at_xz(side - iw - 0.01, z_inlay - 0.014, dy),
                    at_xz(side + iw + 0.01, z_inlay - 0.014, dy),
                    0.018,
                    0.018,
                    TIMBER,
                    PropMat::Timber,
                );
            }
        }

        // Finial spire extending above the truss with a wrought-iron caged alpine lantern.
        kit.beam(
            at_xz(side, 0.0, upper_y - 0.1),
            at_xz(side, 0.0, spire_y),
            0.135,
            0.135,
            PLANK,
            PropMat::Timber,
        );
        // Iron collar & lantern base plate.
        kit.prism(
            at_xz(side, 0.0, spire_y + 0.06),
            left,
            up,
            fwd,
            [0.24, 0.24],
            [0.27, 0.27],
            0.07,
            IRON,
            PropMat::Metal,
        );
        let lamp_pos = at_xz(side, 0.0, spire_y + 0.42);
        kit.tube(
            lamp_pos - up * 0.27,
            lamp_pos + up * 0.27,
            0.22,
            0.22,
            8,
            LAMP,
            PropMat::Plain,
        );
        // Four wrought-iron corner cage muntins framing the lantern glass.
        for (cx, cz) in [(-0.23, -0.23), (0.23, -0.23), (0.23, 0.23), (-0.23, 0.23)] {
            kit.beam(
                at_xz(side + cx, cz, spire_y + 0.12),
                at_xz(side + cx, cz, spire_y + 0.70),
                0.022,
                0.022,
                IRON,
                PropMat::Metal,
            );
        }
        kit.tube(
            lamp_pos + up * 0.27,
            lamp_pos + up * 0.56,
            0.35,
            0.02,
            8,
            IRON,
            PropMat::Metal,
        );
        lamps.push((lamp_pos, 1.45));

        // Celebratory bright halo around the shoulder lantern once crossed.
        glow.tube(
            lamp_pos - up * 0.34,
            lamp_pos + up * 0.34,
            0.34,
            0.34,
            6,
            CELEBRATE,
            PropMat::Plain,
        );

        // Wind-driven alpine guild pennant mounted on the finial mast above the truss.
        let hoist_bot = at_xz(side, 0.0, upper_y + 0.62);
        let hoist_top = at_xz(side, 0.0, upper_y + 1.84);
        let rest_dir = (left * sign).as_vec3().normalize_or(Vec3::X);
        pennants.push(PennantSpec {
            anchor: hoist_bot.midpoint(hoist_top),
            hoist_bot: kit.local(hoist_bot),
            hoist_top: kit.local(hoist_top),
            pole_r: 0.21,
            length: 2.35,
            rest_dir,
            shape: PennantShape::Tapered,
            pattern: PennantPattern::TwoBand {
                hoist: pal.primary,
                fly: pal.stripe,
            },
            seed: goal.id as u32 * 37 + if sign > 0.0 { 11 } else { 23 },
            truss: truss_clearance,
        });

        // Angled corner knee brace with iron gusset collar (keeps opening fully clear).
        let knee_foot = at_xz(
            side - sign * 0.12,
            0.0,
            (beam_y - 2.0).max(cap_top + 1.2),
        );
        let knee_head = at_xz(side - sign * 2.4, 0.0, beam_y + 0.15);
        kit.beam(knee_foot, knee_head, 0.12, 0.12, TIMBER, PropMat::Timber);
    }

    // 2. Overhead level timber Howe-truss bridge with forged-iron gusset plates.
    kit.beam(
        at_xz(-hw - 0.55, 0.0, beam_y + 0.18),
        at_xz(hw + 0.55, 0.0, beam_y + 0.18),
        0.18,
        0.24,
        TIMBER,
        PropMat::Timber,
    );
    kit.beam(
        at_xz(-hw - 0.75, 0.0, upper_y),
        at_xz(hw + 0.75, 0.0, upper_y),
        0.16,
        0.26,
        TIMBER,
        PropMat::Timber,
    );
    // Slate weather flashing beneath the top snow cap.
    kit.prism(
        at_xz(0.0, 0.0, upper_y + 0.15),
        left,
        up,
        fwd,
        [hw + 0.84, 0.30],
        [hw + 0.80, 0.28],
        0.035,
        ROOF_SLATE,
        PropMat::Roof,
    );
    // Snow cap along the top chord.
    kit.prism(
        at_xz(0.0, 0.0, upper_y + 0.24),
        left,
        up,
        fwd,
        [hw + 0.78, 0.26],
        [hw + 0.62, 0.15],
        0.075,
        SNOW,
        PropMat::Snow,
    );

    let span = hw * 2.0;
    let bays = ((span / 3.2).round() as usize).clamp(4, 10);
    for i in 0..=bays {
        let x = -hw + span * (i as f64 / bays as f64);
        kit.beam(
            at_xz(x, 0.0, beam_y + 0.2),
            at_xz(x, 0.0, upper_y),
            0.055,
            0.055,
            IRON,
            PropMat::Metal,
        );
        // Forged-iron truss gusset collars at bottom & top chord nodes.
        for ny in [beam_y + 0.20, upper_y - 0.02] {
            kit.prism(
                at_xz(x, 0.0, ny),
                left,
                up,
                fwd,
                [0.14, 0.265],
                [0.14, 0.265],
                0.11,
                IRON,
                PropMat::Metal,
            );
        }
        if i < bays {
            let x_next = -hw + span * ((i + 1) as f64 / bays as f64);
            let rising_inward = (i < bays / 2) as usize;
            let (a, b) = if rising_inward == 1 {
                (at_xz(x, 0.0, beam_y + 0.2), at_xz(x_next, 0.0, upper_y))
            } else {
                (at_xz(x, 0.0, upper_y), at_xz(x_next, 0.0, beam_y + 0.2))
            };
            kit.beam(a, b, 0.085, 0.085, PLANK, PropMat::Timber);
        }
    }

    // 3. Framed double-sided alpine chevron fascia mounted cleanly into the truss.
    let fascia_hw = (hw * 0.76).min(hw - 1.5);
    let stripes = 10usize;
    let f_low = beam_y + 0.36;
    let f_high = upper_y - 0.18;
    let top_u = |u: f64| {
        if u.abs() < 1e-4 {
            0.0
        } else if u < 0.0 {
            (u + 0.34).min(0.0)
        } else {
            (u - 0.34).max(0.0)
        }
    };
    for face_z in [-0.25_f64, 0.25_f64] {
        // Continuous dark-spruce fascia cornice trim top & bottom.
        for ty in [f_low - 0.03, f_high + 0.03] {
            kit.beam(
                at_xz(-fascia_hw - 0.08, face_z, ty),
                at_xz(fascia_hw + 0.08, face_z, ty),
                0.045,
                0.055,
                TIMBER,
                PropMat::Timber,
            );
        }
        // End-cap timber stiles closing both ends of the fascia.
        for sx in [-1.0_f64, 1.0] {
            kit.beam(
                at_xz(sx * (fascia_hw + 0.04), face_z, f_low - 0.05),
                at_xz(sx * (fascia_hw + 0.04), face_z, f_high + 0.05),
                0.05,
                0.06,
                TIMBER,
                PropMat::Timber,
            );
        }
        for i in 0..stripes {
            let u0 = -fascia_hw + 2.0 * fascia_hw * (i as f64 / stripes as f64);
            let u1 = -fascia_hw + 2.0 * fascia_hw * ((i + 1) as f64 / stripes as f64);
            let mid_dist = (i as isize * 2 + 1 - stripes as isize).unsigned_abs();
            let col = match mid_dist {
                0 | 1 => pal.stripe,
                2 | 3 => pal.primary,
                4 | 5 => pal.secondary,
                _ => pal.primary,
            };
            kit.sheet(
                [
                    at_xz(u0, face_z, f_low),
                    at_xz(u1, face_z, f_low),
                    at_xz(top_u(u1), face_z, f_high),
                    at_xz(top_u(u0), face_z, f_high),
                ],
                col,
            );
        }
        // Celebration gold light bar along lower fascia lip when crossed.
        glow.beam(
            at_xz(-fascia_hw, face_z * 1.18, f_low - 0.07),
            at_xz(fascia_hw, face_z * 1.18, f_low - 0.07),
            0.08,
            0.08,
            CELEBRATE,
            PropMat::Plain,
        );
    }

    // 4. Signature Center Alpine Gable Crest (slate roof, timber pediment, cast bronze crest & caged apex lantern).
    let gable_hw = (hw * 0.28).clamp(3.2, 4.4);
    let gable_peak_y = upper_y + 2.15;
    for sign in [-1.0_f64, 1.0_f64] {
        let eave = at_xz(sign * (gable_hw + 0.50), 0.0, upper_y - 0.06);
        let peak = at_xz(0.0, 0.0, gable_peak_y);
        // Heavy dark-spruce timber rafter / bargeboard.
        kit.beam(eave, peak, 0.14, 0.44, TIMBER, PropMat::Timber);
        // Slate roof deck over the timber rafter.
        kit.beam(
            eave + up * 0.14,
            peak + up * 0.15,
            0.07,
            0.50,
            ROOF_SLATE,
            PropMat::Roof,
        );
        // Sculpted snow roof pillow above the slate.
        kit.beam(
            eave + up * 0.25,
            peak + up * 0.26,
            0.10,
            0.46,
            SNOW,
            PropMat::Snow,
        );
        // Celebratory illuminated eave accent when crossed.
        glow.beam(
            eave - up * 0.16 - fwd * 0.34,
            peak - up * 0.16 - fwd * 0.34,
            0.07,
            0.07,
            CELEBRATE,
            PropMat::Plain,
        );
    }
    // Gable pediment in oiled larch timber with raised bronze-framed alpine diamond medallion.
    for face_z in [-0.26_f64, 0.26_f64] {
        let p_l = at_xz(-gable_hw, face_z, upper_y + 0.06);
        let p_r = at_xz(gable_hw, face_z, upper_y + 0.06);
        let p_t = at_xz(0.0, face_z, gable_peak_y - 0.16);
        kit.sheet_mat([p_l, p_r, p_t, p_t], PLANK, PropMat::Timber);

        // Stepped cast-bronze & painted alpine diamond crest medallion.
        let out_z = face_z.signum();
        let dm = at_xz(0.0, face_z + out_z * 0.03, upper_y + 0.90);
        let br = 0.78;
        kit.sheet_mat(
            [dm - left * br, dm - up * br, dm + left * br, dm + up * br],
            IRON,
            PropMat::Metal,
        );
        let dr = 0.66;
        let dm2 = dm + fwd * (out_z * 0.025);
        kit.sheet(
            [
                dm2 - left * dr,
                dm2 - up * dr,
                dm2 + left * dr,
                dm2 + up * dr,
            ],
            pal.primary,
        );
        let ir = 0.34;
        let dm3 = dm2 + fwd * (out_z * 0.025);
        kit.sheet(
            [
                dm3 - left * ir,
                dm3 - up * ir,
                dm3 + left * ir,
                dm3 + up * ir,
            ],
            pal.stripe,
        );
    }
    // Caged apex beacon lantern crowning the gable peak.
    let apex_lamp = at_xz(0.0, 0.0, gable_peak_y + 0.64);
    kit.beam(
        at_xz(0.0, 0.0, gable_peak_y + 0.05),
        apex_lamp - up * 0.28,
        0.09,
        0.09,
        IRON,
        PropMat::Metal,
    );
    kit.prism(
        apex_lamp - up * 0.31,
        left,
        up,
        fwd,
        [0.32, 0.32],
        [0.34, 0.34],
        0.06,
        IRON,
        PropMat::Metal,
    );
    kit.tube(
        apex_lamp - up * 0.28,
        apex_lamp + up * 0.28,
        0.27,
        0.27,
        8,
        LAMP,
        PropMat::Plain,
    );
    for (cx, cz) in [(-0.29, -0.29), (0.29, -0.29), (0.29, 0.29), (-0.29, 0.29)] {
        kit.beam(
            at_xz(cx, cz, gable_peak_y + 0.34),
            at_xz(cx, cz, gable_peak_y + 0.94),
            0.025,
            0.025,
            IRON,
            PropMat::Metal,
        );
    }
    kit.tube(
        apex_lamp + up * 0.28,
        apex_lamp + up * 0.64,
        0.44,
        0.02,
        8,
        IRON,
        PropMat::Metal,
    );
    lamps.push((apex_lamp, 2.2));
    glow.tube(
        apex_lamp - up * 0.38,
        apex_lamp + up * 0.38,
        0.42,
        0.42,
        6,
        CELEBRATE,
        PropMat::Plain,
    );

    // 5. Cast bronze alpine bell with wrought-iron yoke for shared Station arrivals.
    if goal.kind == GoalKind::Station {
        let crown = at_xz(0.0, 0.0, beam_y + 0.02);
        // Wrought-iron yoke & headstock beam beneath the lower chord.
        kit.beam(
            crown - left * 0.52 - up * 0.04,
            crown + left * 0.52 - up * 0.04,
            0.075,
            0.085,
            IRON,
            PropMat::Metal,
        );
        kit.beam(
            crown + up * 0.22,
            crown - up * 0.14,
            0.07,
            0.07,
            IRON,
            PropMat::Metal,
        );
        let bell_rings = [
            (0.08, 0.17, BELL_BRONZE),
            (0.22, 0.32, BELL_BRONZE),
            (0.46, 0.40, BELL_BRONZE),
            (0.72, 0.54, BELL_BRONZE),
            (0.88, 0.68, BELL_RING),
            (0.98, 0.74, BELL_RING),
        ];
        for w in bell_rings.windows(2) {
            kit.tube(
                crown - up * w[0].0,
                crown - up * w[1].0,
                w[0].1,
                w[1].1,
                12,
                w[1].2,
                PropMat::Metal,
            );
        }
        // Cast-iron clapper stem & strike ball.
        kit.tube(
            crown - up * 0.82,
            crown - up * 1.06,
            0.05,
            0.05,
            8,
            IRON,
            PropMat::Metal,
        );
        kit.tube(
            crown - up * 1.02,
            crown - up * 1.18,
            0.13,
            0.07,
            8,
            BELL_RING,
            PropMat::Metal,
        );
    }

    // 6. Terrain-conforming snow-dye threshold line across the opening so the
    // exact finish plane reads clearly under the skis at high speed.
    if goal.threshold.len() >= 2 {
        let strip_half = 0.16;
        let lift = 0.025;
        let dye = [
            pal.primary[0] * 0.58 + 0.34,
            pal.primary[1] * 0.58 + 0.34,
            pal.primary[2] * 0.58 + 0.34,
            0.55,
        ];
        for seg in goal.threshold.windows(2) {
            let [a, b] = [seg[0] + up * lift, seg[1] + up * lift];
            let p0 = kit.local(a - fwd * strip_half);
            let p1 = kit.local(b - fwd * strip_half);
            let p2 = kit.local(b + fwd * strip_half);
            let p3 = kit.local(a + fwd * strip_half);
            kit.quad_mat([p0, p1, p2, p3], Vec3::Y, dye, [0.96; 4], PropMat::Snow);
        }
    }

    // 7. Uphill approach wayfinder pennants funneling the player cleanly into the portal.
    for (pair_idx, &[l_foot, r_foot]) in goal.approach.iter().enumerate() {
        let tall = if pair_idx == 0 { 3.6 } else { 3.1 };
        let inward_len = if pair_idx == 0 { 1.45 } else { 1.2 };
        let mid_xz = l_foot.midpoint(r_foot);
        for foot in [l_foot, r_foot] {
            let inward = (mid_xz - foot).with_y(0.0).normalize_or(left);
            // Compact snow mound around pole foot.
            kit.tube(
                foot - up * 0.35,
                foot + up * 0.20,
                0.42,
                0.08,
                6,
                SNOW,
                PropMat::Snow,
            );
            // Tapered dark-timber guide pole.
            kit.tube(
                foot - up * 0.45,
                foot + up * tall,
                0.06,
                0.04,
                6,
                TIMBER,
                PropMat::Timber,
            );
            // Glowing ember reflector cap at the top of the approach pole.
            kit.tube(
                foot + up * tall,
                foot + up * (tall + 0.22),
                0.09,
                0.09,
                6,
                LAMP,
                PropMat::Plain,
            );
            // Wind-driven alpine approach pennant mounted on the guide pole.
            let p_top = foot + up * (tall - 0.06);
            let p_bot = foot + up * (tall - 1.06);
            let side_bit = if foot == l_foot { 1u32 } else { 2u32 };
            pennants.push(PennantSpec {
                anchor: p_bot.midpoint(p_top),
                hoist_bot: kit.local(p_bot),
                hoist_top: kit.local(p_top),
                pole_r: 0.068,
                length: (inward_len + 0.12) as f32,
                rest_dir: inward.as_vec3().normalize_or(Vec3::X),
                shape: PennantShape::Tapered,
                pattern: PennantPattern::TwoBand {
                    hoist: pal.primary,
                    fly: pal.stripe,
                },
                seed: goal.id as u32 * 97 + pair_idx as u32 * 19 + side_bit * 7,
                truss: None,
            });
        }
    }

    (kit.mesh, glow.mesh, pennants, lamps)
}

struct BuiltPortal {
    id: usize,
    home: DVec3,
    radius: f32,
    base: Mesh,
    glow: Mesh,
    pennants: Vec<PennantCloth>,
    cloth_vbuf: Buffer,
    cloth_ibuf: Buffer,
    cloth_indices: u32,
    cloth_scratch: Vec<PropVertex>,
    last_time: Option<f64>,
    lamps: Vec<(DVec3, f32)>,
}

impl BuiltPortal {
    fn from_goal(d: &Device, goal: &FinishGoal) -> Self {
        let (base_mesh, glow_mesh, specs, lamps) = build_portal_meshes(goal);
        let pennants: Vec<PennantCloth> = specs.into_iter().map(PennantCloth::new).collect();
        let mut cloth_verts = Vec::with_capacity(pennants.len() * VERTS_PER_PENNANT);
        let mut cloth_indices = Vec::with_capacity(pennants.len() * INDICES_PER_PENNANT);
        for (k, p) in pennants.iter().enumerate() {
            PennantCloth::write_indices((k * VERTS_PER_PENNANT) as u32, &mut cloth_indices);
            p.write_vertices(Vec3::ZERO, &mut cloth_verts);
        }
        let cloth_vbuf = d.create_buffer_init(&util::BufferInitDescriptor {
            label: None,
            contents: if cloth_verts.is_empty() {
                &[0u8; size_of::<PropVertex>()]
            } else {
                bytemuck::cast_slice(&cloth_verts)
            },
            usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
        });
        let cloth_ibuf = d.create_buffer_init(&util::BufferInitDescriptor {
            label: None,
            contents: if cloth_indices.is_empty() {
                bytemuck::cast_slice(&[0u32, 0, 0])
            } else {
                bytemuck::cast_slice(&cloth_indices)
            },
            usage: BufferUsages::INDEX,
        });
        Self {
            id: goal.id,
            home: goal.center,
            radius: (goal.half_width as f32 + 40.0).max(52.0),
            base: Mesh::new(d, &base_mesh.vertices, &base_mesh.indices),
            glow: Mesh::new(d, &glow_mesh.vertices, &glow_mesh.indices),
            pennants,
            cloth_vbuf,
            cloth_ibuf,
            cloth_indices: cloth_indices.len() as u32,
            cloth_scratch: cloth_verts,
            last_time: None,
            lamps,
        }
    }

    fn update_cloth(&mut self, q: &Queue, air: &Air, time: f64) {
        if self.pennants.is_empty() {
            return;
        }
        match self.last_time {
            None => {
                for p in &mut self.pennants {
                    p.warm_up(air, time);
                }
            }
            Some(prev) => {
                let dt = time - prev;
                if dt == 0.0 {
                    return;
                }
                if !(0.0..=0.5).contains(&dt) {
                    for p in &mut self.pennants {
                        p.warm_up(air, time);
                    }
                } else {
                    for p in &mut self.pennants {
                        p.step(air, time, dt as f32);
                    }
                }
            }
        }
        self.last_time = Some(time);
        self.cloth_scratch.clear();
        for p in &self.pennants {
            p.write_vertices(Vec3::ZERO, &mut self.cloth_scratch);
        }
        q.write_buffer(
            &self.cloth_vbuf,
            0,
            bytemuck::cast_slice(&self.cloth_scratch),
        );
    }

    fn draw_cloth(&self, p: &mut RenderPass, instance_idx: u32) {
        if self.cloth_indices == 0 {
            return;
        }
        p.set_vertex_buffer(0, self.cloth_vbuf.slice(..));
        p.set_index_buffer(self.cloth_ibuf.slice(..), IndexFormat::Uint32);
        p.draw_indexed(0..self.cloth_indices, 0, instance_idx..instance_idx + 1);
    }
}

#[derive(Default)]
pub struct Finishes {
    ground: u64,
    static_portals: Vec<BuiltPortal>,
    /// Active Expedition leg finish portal (replaces static portals during Expedition).
    expedition_goal: Option<FinishGoal>,
    expedition_portal: Option<BuiltPortal>,
    expedition_crossed: bool,
    /// Static goal IDs crossed in the current run (lights up their celebratory glow).
    crossed: Vec<usize>,
    seen: Vec<bool>,
    instances: Option<Buffer>,
    exp_instance: Option<Buffer>,
    exp_seen: bool,
}

impl Finishes {
    /// Builds static finish portal meshes when a new mountain or weather settles.
    pub fn place(&mut self, d: &Device, ride: &Ride) {
        if self.ground == ride.ground() {
            return;
        }
        self.ground = ride.ground();
        self.static_portals.clear();
        self.seen.clear();
        self.instances = None;
        let Some(world) = ride.hill.world() else {
            return;
        };
        let goals = world.finishes();
        if goals.is_empty() {
            return;
        }
        self.static_portals = goals.iter().map(|g| BuiltPortal::from_goal(d, g)).collect();
        self.seen = vec![false; self.static_portals.len()];
        self.instances = Some(buffer(
            d,
            self.static_portals.len() * 48,
            BufferUsages::VERTEX,
        ));
    }

    /// Sets the active Expedition finish portal (or `None` for normal free-ride/runs)
    /// and the list of crossed static goal IDs in the current run.
    pub fn sync_state(
        &mut self,
        expedition: Option<&FinishGoal>,
        expedition_crossed: bool,
        crossed_ids: &[usize],
    ) {
        self.expedition_crossed = expedition_crossed;
        self.crossed.clear();
        self.crossed.extend_from_slice(crossed_ids);
        if self.expedition_goal.as_ref() != expedition {
            self.expedition_goal = expedition.cloned();
            self.expedition_portal = None;
        }
    }

    /// Warm lantern world positions of whichever finish portals are currently active.
    pub fn lamps(&self) -> Vec<(DVec3, f32)> {
        if let Some(p) = &self.expedition_portal {
            return p.lamps.clone();
        }
        self.static_portals
            .iter()
            .flat_map(|p| p.lamps.iter().copied())
            .collect()
    }

    pub fn update(&mut self, g: &Gpu, eye: DVec3, planes: &[Vec4; 5], air: &Air, time: f64) {
        if let Some(goal) = &self.expedition_goal
            && self.expedition_portal.is_none()
        {
            self.expedition_portal = Some(BuiltPortal::from_goal(&g.device, goal));
            if self.exp_instance.is_none() {
                self.exp_instance = Some(buffer(&g.device, 48, BufferUsages::VERTEX));
            }
        }

        if let Some(p) = &mut self.expedition_portal {
            let rel = (p.home - eye).as_vec3();
            let dist = rel.length();
            let inside = |pl: &Vec4| pl.truncate().dot(rel) + pl.w >= -p.radius;
            self.exp_seen = dist < 120.0 || (dist < FAR && planes.iter().all(inside));
            let fade = ((FAR - dist) / 80.0).clamp(0.0, 1.0);
            let data = [
                rel.extend(1.0),
                Vec4::new(1.0, 0.0, 0.0, fade),
                Vec4::new(-1.0, 0.0, 0.0, 0.0),
            ];
            if let Some(buf) = &self.exp_instance {
                g.queue.write_buffer(buf, 0, bytemuck::cast_slice(&data));
            }
            if self.exp_seen {
                p.update_cloth(&g.queue, air, time);
            }
            return;
        }

        if self.static_portals.is_empty() {
            return;
        }
        let mut data = Vec::with_capacity(self.static_portals.len());
        self.seen.clear();
        for p in &mut self.static_portals {
            let rel = (p.home - eye).as_vec3();
            let dist = rel.length();
            let inside = |pl: &Vec4| pl.truncate().dot(rel) + pl.w >= -p.radius;
            let visible = dist < 120.0 || (dist < FAR && planes.iter().all(inside));
            self.seen.push(visible);
            let fade = ((FAR - dist) / 80.0).clamp(0.0, 1.0);
            data.push([
                rel.extend(1.0),
                Vec4::new(1.0, 0.0, 0.0, fade),
                Vec4::new(-1.0, 0.0, 0.0, 0.0),
            ]);
            if visible {
                p.update_cloth(&g.queue, air, time);
            }
        }
        if let Some(buf) = &self.instances {
            g.queue.write_buffer(buf, 0, bytemuck::cast_slice(&data));
        }
    }

    pub fn draw(&self, p: &mut RenderPass) {
        if let Some(portal) = &self.expedition_portal {
            if let (Some(buf), true) = (&self.exp_instance, self.exp_seen) {
                p.set_vertex_buffer(1, buf.slice(..));
                portal.base.draw(p, 0..1);
                portal.draw_cloth(p, 0);
                if self.expedition_crossed {
                    portal.glow.draw(p, 0..1);
                }
            }
            return;
        }
        let Some(buf) = &self.instances else {
            return;
        };
        p.set_vertex_buffer(1, buf.slice(..));
        for (i, portal) in self.static_portals.iter().enumerate() {
            if self.seen.get(i).copied().unwrap_or(false) {
                portal.base.draw(p, i as u32..i as u32 + 1);
                portal.draw_cloth(p, i as u32);
                if self.crossed.contains(&portal.id) {
                    portal.glow.draw(p, i as u32..i as u32 + 1);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpine_portal_meshes_are_valid_and_grounded_on_alderhorn() {
        let world =
            firn_world::World::build(firn_world::mountain(firn_world::HOME).unwrap()).unwrap();
        assert!(!world.finishes().is_empty());
        for goal in world.finishes() {
            let (base, glow, pennants, lamps) = build_portal_meshes(goal);
            assert!(!base.vertices.is_empty());
            assert_eq!(base.indices.len() % 3, 0);
            assert!(!glow.vertices.is_empty());
            assert_eq!(glow.indices.len() % 3, 0);
            assert!(
                pennants.len() >= 2,
                "{} should have pylon pennants",
                goal.label
            );
            assert_eq!(lamps.len(), 3);
            assert!(
                base.indices.len() / 3 < 6000,
                "{} has too many triangles: {}",
                goal.label,
                base.indices.len() / 3
            );
            for v in base.vertices.iter().chain(&glow.vertices) {
                assert!(v.position.iter().all(|x| x.is_finite()));
                assert!(v.normal.iter().all(|x| x.is_finite()));
            }
        }
    }
}
