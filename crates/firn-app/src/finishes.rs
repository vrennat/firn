//! Draws Firn's alpine ski-through finish portals and approach wayfinder pennants.
//!
//! Shares the prop pipelines and instance layout of `objects.rs`, giving every
//! portal full PBR timber, masonry, metal, snow-cap and emissive lantern shading
//! plus shadow casting with zero extra shaders or dependencies.

use crate::{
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

type Colour = [f32; 4];

const TIMBER: Colour = [0.16, 0.068, 0.032, 0.25];
const PLANK: Colour = [0.32, 0.155, 0.068, 0.20];
const MASONRY: Colour = [0.22, 0.21, 0.23, 0.35];
const STEEL: Colour = [0.13, 0.16, 0.21, 0.20];
const BRONZE: Colour = [0.58, 0.31, 0.07, 0.05];
const SNOW: Colour = [0.85, 0.94, 1.0, 1.0];
const IVORY: Colour = [0.86, 0.84, 0.78, 0.05];
const SLATE: Colour = [0.06, 0.11, 0.18, 0.05];
const OCHRE: Colour = [0.92, 0.56, 0.04, 0.05];
const TEAL: Colour = [0.03, 0.26, 0.32, 0.05];
const TERRACOTTA: Colour = [0.86, 0.21, 0.03, 0.05];
const CRIMSON: Colour = [0.84, 0.035, 0.02, 0.05];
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

    fn quad_mat(
        &mut self,
        p: [Vec3; 4],
        n: Vec3,
        color: Colour,
        ao: [f32; 4],
        mat: PropMat,
    ) {
        let w = p[0].distance(p[1]) * 0.45;
        let h = p[0].distance(p[3]) * 0.45;
        self.tri(
            [p[0], p[1], p[2]],
            [n; 3],
            [[0.0, 0.0], [w, 0.0], [w, h]],
            color,
            [ao[0], ao[1], ao[2]],
            mat,
        );
        self.tri(
            [p[0], p[2], p[3]],
            [n; 3],
            [[0.0, 0.0], [w, h], [0.0, h]],
            color,
            [ao[0], ao[2], ao[3]],
            mat,
        );
    }

    /// Double-sided banner or fascia sheet in world coordinates.
    fn sheet(&mut self, corners: [DVec3; 4], color: Colour) {
        let pts = corners.map(|p| self.local(p));
        let n = (pts[1] - pts[0])
            .cross(pts[2] - pts[0])
            .normalize_or(Vec3::Y);
        let lift = n * 0.006;
        self.quad_mat(
            pts.map(|p| p + lift),
            n,
            color,
            [0.95; 4],
            PropMat::Plain,
        );
        let back = [pts[1], pts[0], pts[3], pts[2]].map(|p| p - lift);
        self.quad_mat(back, -n, color, [0.95; 4], PropMat::Plain);
    }

    /// Oriented tapered box in world coordinates.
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
        let c = self.local(center);
        let ax = axis_x.as_vec3();
        let ay = axis_y.as_vec3();
        let az = axis_z.as_vec3();
        let hy = half_y as f32;
        let pt = |sx: f32, sy: f32, sz: f32| {
            let [hx, hz] = if sy > 0.0 { half_top } else { half_bot };
            c + ax * (sx * hx as f32) + ay * (sy * hy) + az * (sz * hz as f32)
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
                self.quad_mat([p1, p0, p3, p2], n, color, [0.78, 0.78, 0.98, 0.98], mat);
            } else {
                self.quad_mat([p0, p1, p2, p3], n, color, [0.78, 0.78, 0.98, 0.98], mat);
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

    /// Straight rectangular beam from `a` to `b` with square cross-section `half_w` x `half_d`.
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
        self.prism(
            a.midpoint(b),
            side,
            along,
            perp,
            [half_w, half_d],
            [half_w, half_d],
            len * 0.5,
            color,
            mat,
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

    // 1. Twin splayed timber A-frame pylons anchored in dressed-stone plinths.
    for (sign, foot) in [(1.0_f64, goal.left_foot), (-1.0_f64, goal.right_foot)] {
        let side = sign * hw;
        let ground = foot.y;

        // Tapered stone plinth sunk deeply so steep/cross slopes never undercut.
        let plinth_bot = ground - 1.5;
        let plinth_top = ground + 1.35;
        kit.prism(
            at_xz(side, 0.0, 0.5 * (plinth_bot + plinth_top)),
            left,
            up,
            fwd,
            [0.82, 1.28],
            [0.64, 1.04],
            0.5 * (plinth_top - plinth_bot),
            MASONRY,
            PropMat::Masonry,
        );
        // Sculpted snow cap over stone plinth shoulders.
        kit.prism(
            at_xz(side, 0.0, plinth_top + 0.08),
            left,
            up,
            fwd,
            [0.68, 1.08],
            [0.54, 0.92],
            0.09,
            SNOW,
            PropMat::Snow,
        );

        // Low painted inner threshold curb framing the snow-level opening.
        let curb_side = side - sign * 0.92;
        kit.prism(
            at_xz(curb_side, 0.0, ground + 0.14),
            left,
            up,
            fwd,
            [0.34, 0.52],
            [0.24, 0.42],
            0.26,
            pal.primary,
            PropMat::Plain,
        );
        kit.prism(
            at_xz(curb_side, 0.0, ground + 0.42),
            left,
            up,
            fwd,
            [0.24, 0.42],
            [0.20, 0.36],
            0.05,
            IVORY,
            PropMat::Plain,
        );

        // Splayed front & back larch-timber A-frame legs rising to the upper chord.
        for splay in [-1.0_f64, 1.0_f64] {
            let base = at_xz(side, splay * 0.88, plinth_top - 0.15);
            let head = at_xz(side, splay * 0.24, upper_y + 0.25);
            kit.beam(base, head, 0.16, 0.16, TIMBER, PropMat::Timber);
        }

        // Steel cross-ties between A-frame legs every ~2.1 m.
        let mut y = plinth_top + 1.1;
        while y < beam_y - 0.4 {
            let frac = ((y - plinth_top) / (upper_y - plinth_top)).clamp(0.0, 1.0);
            let half_splay = 0.88 * (1.0 - frac) + 0.24 * frac;
            kit.beam(
                at_xz(side, -half_splay, y),
                at_xz(side, half_splay, y),
                0.06,
                0.08,
                STEEL,
                PropMat::Metal,
            );
            y += 2.05;
        }

        // High-visibility uphill chevron board on each pylon (~2.2..4.6 m above snow)
        // so the portal edges read clearly even in storm whiteout before the truss enters view.
        let board_low = (plinth_top + 0.7).min(beam_y - 2.6);
        let board_high = (board_low + 2.1).min(beam_y - 0.5);
        if board_high > board_low + 0.8 {
            let b_mid = 0.5 * (board_low + board_high);
            let frac_l = ((board_low - plinth_top) / (upper_y - plinth_top)).clamp(0.0, 1.0);
            let frac_h = ((board_high - plinth_top) / (upper_y - plinth_top)).clamp(0.0, 1.0);
            let z_l = -(0.88 * (1.0 - frac_l) + 0.24 * frac_l) - 0.18;
            let z_h = -(0.88 * (1.0 - frac_h) + 0.24 * frac_h) - 0.18;
            let bw = 0.44;
            for (k, (ya, yb, za, zb, col)) in [
                (board_low, b_mid - 0.35, z_l, 0.5 * (z_l + z_h), pal.primary),
                (
                    b_mid - 0.35,
                    b_mid + 0.35,
                    0.5 * (z_l + z_h),
                    0.5 * (z_l + z_h),
                    pal.stripe,
                ),
                (b_mid + 0.35, board_high, 0.5 * (z_l + z_h), z_h, pal.primary),
            ]
            .into_iter()
            .enumerate()
            {
                let _ = k;
                kit.sheet(
                    [
                        at_xz(side - bw, za, ya),
                        at_xz(side + bw, za, ya),
                        at_xz(side + bw, zb, yb),
                        at_xz(side - bw, zb, yb),
                    ],
                    col,
                );
            }
        }

        // Finial spire extending above the truss with warm alpine lantern beacon.
        kit.beam(
            at_xz(side, 0.0, upper_y - 0.1),
            at_xz(side, 0.0, spire_y),
            0.14,
            0.14,
            PLANK,
            PropMat::Timber,
        );
        // Dark-iron lantern housing & warm glowing glass globe.
        kit.prism(
            at_xz(side, 0.0, spire_y + 0.08),
            left,
            up,
            fwd,
            [0.26, 0.26],
            [0.28, 0.28],
            0.08,
            STEEL,
            PropMat::Metal,
        );
        let lamp_pos = at_xz(side, 0.0, spire_y + 0.44);
        kit.tube(
            lamp_pos - up * 0.28,
            lamp_pos + up * 0.28,
            0.24,
            0.24,
            6,
            LAMP,
            PropMat::Plain,
        );
        kit.tube(
            lamp_pos + up * 0.28,
            lamp_pos + up * 0.54,
            0.34,
            0.0,
            6,
            STEEL,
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
            primary: pal.primary,
            stripe: pal.stripe,
            seed: goal.id as u32 * 37 + if sign > 0.0 { 11 } else { 23 },
            truss: truss_clearance,
        });

        // Angled corner knee brace (high enough to leave full opening clear).
        let knee_foot = at_xz(side - sign * 0.12, 0.0, (beam_y - 2.0).max(plinth_top + 1.2));
        let knee_head = at_xz(side - sign * 2.4, 0.0, beam_y + 0.15);
        kit.beam(knee_foot, knee_head, 0.12, 0.12, TIMBER, PropMat::Timber);
    }

    // 2. Overhead level timber Howe-truss bridge.
    kit.beam(
        at_xz(-hw - 0.55, 0.0, beam_y + 0.18),
        at_xz(hw + 0.55, 0.0, beam_y + 0.18),
        0.18,
        0.22,
        TIMBER,
        PropMat::Timber,
    );
    kit.beam(
        at_xz(-hw - 0.75, 0.0, upper_y),
        at_xz(hw + 0.75, 0.0, upper_y),
        0.16,
        0.24,
        PLANK,
        PropMat::Timber,
    );
    // Snow cap along the top chord.
    kit.prism(
        at_xz(0.0, 0.0, upper_y + 0.21),
        left,
        up,
        fwd,
        [hw + 0.8, 0.28],
        [hw + 0.65, 0.16],
        0.09,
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
            STEEL,
            PropMat::Metal,
        );
        if i < bays {
            let x_next = -hw + span * ((i + 1) as f64 / bays as f64);
            let rising_inward = (i < bays / 2) as usize;
            let (a, b) = if rising_inward == 1 {
                (at_xz(x, 0.0, beam_y + 0.2), at_xz(x_next, 0.0, upper_y))
            } else {
                (at_xz(x, 0.0, upper_y), at_xz(x_next, 0.0, beam_y + 0.2))
            };
            kit.beam(a, b, 0.08, 0.08, TIMBER, PropMat::Timber);
        }
    }

    // 3. Double-sided alpine chevron fascia banner across the central truss.
    let fascia_hw = (hw * 0.76).min(hw - 1.5);
    let stripes = 10usize;
    let f_low = beam_y + 0.34;
    let f_high = upper_y - 0.16;
    let top_u = |u: f64| {
        if u.abs() < 1e-4 {
            0.0
        } else if u < 0.0 {
            (u + 0.34).min(0.0)
        } else {
            (u - 0.34).max(0.0)
        }
    };
    for face_z in [-0.26_f64, 0.26_f64] {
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
            at_xz(-fascia_hw, face_z * 1.15, f_low - 0.06),
            at_xz(fascia_hw, face_z * 1.15, f_low - 0.06),
            0.08,
            0.08,
            CELEBRATE,
            PropMat::Plain,
        );
    }

    // 4. Signature Center Alpine Gable Crest + Apex Lantern.
    let gable_hw = (hw * 0.28).clamp(3.2, 4.4);
    let gable_peak_y = upper_y + 2.15;
    for sign in [-1.0_f64, 1.0_f64] {
        let eave = at_xz(sign * (gable_hw + 0.45), 0.0, upper_y - 0.05);
        let peak = at_xz(0.0, 0.0, gable_peak_y);
        // Heavy timber rafter.
        kit.beam(eave, peak, 0.16, 0.44, TIMBER, PropMat::Timber);
        // Thick snow roof pillow above the rafter.
        kit.beam(
            eave + up * 0.22,
            peak + up * 0.24,
            0.12,
            0.48,
            SNOW,
            PropMat::Snow,
        );
        // Celebratory illuminated eave accent when crossed.
        glow.beam(
            eave - up * 0.16 - fwd * 0.32,
            peak - up * 0.16 - fwd * 0.32,
            0.07,
            0.07,
            CELEBRATE,
            PropMat::Plain,
        );
    }
    // Gable infill triangle panels (front & back) with bold alpine diamond emblem.
    for face_z in [-0.28_f64, 0.28_f64] {
        let p_l = at_xz(-gable_hw, face_z, upper_y + 0.05);
        let p_r = at_xz(gable_hw, face_z, upper_y + 0.05);
        let p_t = at_xz(0.0, face_z, gable_peak_y - 0.15);
        kit.sheet([p_l, p_r, p_t, p_t], pal.secondary);

        // Raised diamond crest medallion in the gable center.
        let dm = at_xz(0.0, face_z * 1.18, upper_y + 0.92);
        let dr = 0.72;
        kit.sheet(
            [
                dm - left * dr,
                dm - up * dr,
                dm + left * dr,
                dm + up * dr,
            ],
            pal.primary,
        );
        let ir = 0.38;
        kit.sheet(
            [
                dm - left * ir - fwd * (face_z.signum() * 0.02),
                dm - up * ir - fwd * (face_z.signum() * 0.02),
                dm + left * ir - fwd * (face_z.signum() * 0.02),
                dm + up * ir - fwd * (face_z.signum() * 0.02),
            ],
            pal.stripe,
        );
    }
    // Apex beacon lantern crowning the gable peak.
    let apex_lamp = at_xz(0.0, 0.0, gable_peak_y + 0.62);
    kit.beam(
        at_xz(0.0, 0.0, gable_peak_y + 0.05),
        apex_lamp - up * 0.24,
        0.09,
        0.09,
        STEEL,
        PropMat::Metal,
    );
    kit.tube(
        apex_lamp - up * 0.32,
        apex_lamp + up * 0.32,
        0.30,
        0.30,
        6,
        LAMP,
        PropMat::Plain,
    );
    kit.tube(
        apex_lamp + up * 0.32,
        apex_lamp + up * 0.62,
        0.42,
        0.0,
        6,
        STEEL,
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

    // 5. Hung bronze alpine bell for shared Station arrivals (Bell House & Village Square).
    if goal.kind == GoalKind::Station {
        let crown = at_xz(0.0, 0.0, beam_y + 0.05);
        kit.beam(crown + up * 0.25, crown - up * 0.12, 0.07, 0.07, STEEL, PropMat::Metal);
        let bell_rings = [
            (0.08, 0.16),
            (0.24, 0.34),
            (0.55, 0.44),
            (0.86, 0.64),
            (0.98, 0.72),
        ];
        for w in bell_rings.windows(2) {
            kit.tube(
                crown - up * w[0].0,
                crown - up * w[1].0,
                w[0].1,
                w[1].1,
                8,
                BRONZE,
                PropMat::Metal,
            );
        }
        kit.tube(
            crown - up * 0.94,
            crown - up * 1.14,
            0.10,
            0.15,
            6,
            STEEL,
            PropMat::Metal,
        );
    }

    // 6. Terrain-conforming snow-dye threshold line across the opening so the
    // exact finish plane reads clearly under the skis at high speed.
    if goal.threshold.len() >= 2 {
        let strip_half = 0.24;
        let lift = 0.035;
        let dye = [
            pal.primary[0] * 0.72 + 0.14,
            pal.primary[1] * 0.72 + 0.14,
            pal.primary[2] * 0.72 + 0.14,
            0.25,
        ];
        for seg in goal.threshold.windows(2) {
            let [a, b] = [seg[0] + up * lift, seg[1] + up * lift];
            let p0 = kit.local(a - fwd * strip_half);
            let p1 = kit.local(b - fwd * strip_half);
            let p2 = kit.local(b + fwd * strip_half);
            let p3 = kit.local(a + fwd * strip_half);
            kit.quad_mat([p0, p1, p2, p3], Vec3::Y, dye, [0.96; 4], PropMat::Plain);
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
                primary: pal.primary,
                stripe: pal.stripe,
                seed: goal.id as u32 * 97 + pair_idx as u32 * 19 + side_bit * 7,
                truss: None,
            });
        }
    }

    (kit.mesh, glow.mesh, pennants, lamps)
}

const CLOTH_COLS: usize = 8;
const CLOTH_ROWS: usize = 4;
const CLOTH_NODES: usize = CLOTH_COLS * CLOTH_ROWS;
const STRIPE_COL: usize = 4;
const VERTS_PER_PENNANT: usize = (CLOTH_COLS + 1) * CLOTH_ROWS * 2;
const INDICES_PER_PENNANT: usize = (CLOTH_COLS - 1) * (CLOTH_ROWS - 1) * 12;

/// Cloth areal density (kg/m², ripstop alpine nylon) and mountain air density (kg/m³).
const RHO_CLOTH: f32 = 0.13;
const RHO_AIR: f32 = 1.08;
const C_NORMAL: f32 = 1.35;
const C_TANGENT: f32 = 0.40;
const GRAVITY: Vec3 = Vec3::new(0.0, -9.81, 0.0);
const SUBSTEP_HZ: f32 = 90.0;
const WARMUP_STEPS: usize = 72;

#[derive(Clone, Copy)]
struct TrussClearance {
    left: Vec3,
    fwd: Vec3,
    half_w: f32,
    half_d: f32,
    top_y: f32,
}

#[derive(Clone, Copy)]
pub(crate) struct PennantSpec {
    /// World-space hoist midpoint used to sample Firn's live `Air` wind field.
    anchor: DVec3,
    /// Portal-local bottom and top of the hoist edge on the mast axis.
    hoist_bot: Vec3,
    hoist_top: Vec3,
    /// Mast outer radius, m, around which hoist rings swivel cleanly.
    pole_r: f32,
    /// Pennant fly length from hoist to tapered tip, m.
    length: f32,
    /// Default horizontal fly direction before wind settles.
    rest_dir: Vec3,
    primary: Colour,
    stripe: Colour,
    seed: u32,
    truss: Option<TrussClearance>,
}

/// Verlet + Position-Based Dynamics cloth simulation for a tapered alpine pennant.
///
/// Driven each frame by Firn's `Air` wind field (`air.at(anchor, time)`), with:
/// - gravity drape in calm air (stretch-only diagonal shear lets fabric hang naturally),
/// - per-quad normal pressure & tangential skin drag scaling with `v^2`,
/// - Strouhal vortex-shedding lateral/vertical turbulence for organic billowing & tip whip,
/// - 360-degree mast ring swiveling with cylindrical pole keep-out, and
/// - smooth double-sided dynamic normals for PBR lighting & shadow casting.
pub(crate) struct PennantCloth {
    spec: PennantSpec,
    pos: [Vec3; CLOTH_NODES],
    prev: [Vec3; CLOTH_NODES],
    inv_mass: [f32; CLOTH_NODES],
    /// Horizontal structural rest lengths: `(c, r) -> (c + 1, r)`.
    rest_h: [[f32; CLOTH_ROWS]; CLOTH_COLS - 1],
    /// Vertical structural rest lengths per column: `(c, r) -> (c, r + 1)`.
    rest_v: [f32; CLOTH_COLS],
    /// Diagonal shear rest lengths: `(c, r) -> (c + 1, r + 1)` and `(c, r + 1) -> (c + 1, r)`.
    rest_d1: [[f32; CLOTH_ROWS - 1]; CLOTH_COLS - 1],
    rest_d2: [[f32; CLOTH_ROWS - 1]; CLOTH_COLS - 1],
    /// Skip-2 horizontal bending rest lengths: `(c, r) -> (c + 2, r)`.
    rest_bend_h: [[f32; CLOTH_ROWS]; CLOTH_COLS - 2],
    /// Current horizontal unit vector from mast axis to hoist grommet rings.
    swivel: Vec3,
    phase: f32,
    freq_scale: f32,
}

#[inline]
fn node_idx(c: usize, r: usize) -> usize {
    c * CLOTH_ROWS + r
}

#[inline]
fn pennant_taper(c: usize) -> f32 {
    let u = c as f32 / (CLOTH_COLS - 1) as f32;
    1.0 - 0.84 * u
}

impl PennantCloth {
    pub(crate) fn new(spec: PennantSpec) -> Self {
        let hoist_h = (spec.hoist_top - spec.hoist_bot).length().max(0.2);
        let dx = spec.length / (CLOTH_COLS - 1) as f32;
        let rest_2d = |c: usize, r: usize| -> (f32, f32) {
            let u = c as f32 / (CLOTH_COLS - 1) as f32;
            let v = r as f32 / (CLOTH_ROWS - 1) as f32;
            (u * spec.length, (v - 0.5) * hoist_h * pennant_taper(c))
        };

        let mut rest_h = [[0.0_f32; CLOTH_ROWS]; CLOTH_COLS - 1];
        let mut rest_v = [0.0_f32; CLOTH_COLS];
        let mut rest_d1 = [[0.0_f32; CLOTH_ROWS - 1]; CLOTH_COLS - 1];
        let mut rest_d2 = [[0.0_f32; CLOTH_ROWS - 1]; CLOTH_COLS - 1];
        let mut rest_bend_h = [[0.0_f32; CLOTH_ROWS]; CLOTH_COLS - 2];

        for c in 0..CLOTH_COLS {
            rest_v[c] = hoist_h * pennant_taper(c) / (CLOTH_ROWS - 1) as f32;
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

        // Physical nodal mass from incident rest quad area * RHO_CLOTH.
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
                inv_mass[idx] = 1.0 / mass[idx].max(0.0018);
            }
        }

        // Deterministic per-pennant hash for independent flutter phase & slight pitch variation.
        let h = spec
            .seed
            .wrapping_mul(0x9E37_79B1)
            .wrapping_add(0x85EB_CA6B);
        let phase = (h & 0xFFFF) as f32 / 65536.0 * TAU;
        let freq_scale = 0.90 + ((h >> 16) & 0xFF) as f32 / 255.0 * 0.22;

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

    fn pole_point(&self, r: usize) -> Vec3 {
        let v = r as f32 / (CLOTH_ROWS - 1) as f32;
        self.spec.hoist_bot.lerp(self.spec.hoist_top, v)
    }

    /// Initializes particle positions in a clean untangled pose pointing along `dir`.
    fn seed_pose(&mut self, dir: Vec3, droop: f32) {
        let dir = dir.with_y(0.0).normalize_or(Vec3::X);
        let side = Vec3::new(-dir.z, 0.0, dir.x);
        self.swivel = dir;
        let hoist_mid = self.spec.hoist_bot.lerp(self.spec.hoist_top, 0.5);
        let hoist_h = (self.spec.hoist_top - self.spec.hoist_bot).length();
        for c in 0..CLOTH_COLS {
            let u = c as f32 / (CLOTH_COLS - 1) as f32;
            let taper = pennant_taper(c);
            let out = self.spec.pole_r + u * self.spec.length * (1.0 - 0.35 * droop);
            let drop = u * self.spec.length * droop;
            let ripple = (u * 4.5 + self.phase).sin() * 0.04 * u;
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

        // 1. Estimate particle velocities from Verlet history.
        let inv_dt = 1.0 / dt;
        let mut vel = [Vec3::ZERO; CLOTH_NODES];
        for i in 0..CLOTH_NODES {
            vel[i] = (self.pos[i] - self.prev[i]) * inv_dt;
        }

        // 2. Accumulate per-quad aerodynamic pressure & skin-friction forces.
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

                // Vortex-shedding travelling waves scale smoothly to 0 in dead calm.
                let wind_local = if wind_speed > 0.15 {
                    let v_eff = wind_speed.min(30.0);
                    let w1 = (omega * t - 5.6 * u_mid + self.phase).sin();
                    let w2 = (omega * 1.71 * t - 9.4 * u_mid + self.phase * 1.9 + r as f32 * 0.45)
                        .sin();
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

        // 3. Verlet integration for free nodes (c >= 1).
        let dt2 = dt * dt;
        let damp = 0.994;
        for c in 1..CLOTH_COLS {
            for r in 0..CLOTH_ROWS {
                let i = node_idx(c, r);
                let a_aero = (force[i] * self.inv_mass[i]).clamp_length_max(280.0);
                let cur = self.pos[i];
                let step_vel = ((cur - self.prev[i]) * damp).clamp_length_max(0.28);
                let next = cur + step_vel + (GRAVITY + a_aero) * dt2;
                self.prev[i] = cur;
                self.pos[i] = next;
            }
        }

        // Update hoist swivel direction smoothly to track column 1 around the mast.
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

        // 4. PBD constraint solver: structural edges, stretch-only diagonal shear, soft bending.
        let pole_x = self.spec.hoist_bot.x;
        let pole_z = self.spec.hoist_bot.z;
        let min_r = self.spec.pole_r + 0.025;
        let min_r2 = min_r * min_r;

        for _ in 0..6 {
            // Pin hoist column c == 0 onto the swivel ring surface of the mast.
            for r in 0..CLOTH_ROWS {
                let i = node_idx(0, r);
                let pinned = self.pole_point(r) + self.swivel * self.spec.pole_r;
                self.pos[i] = pinned;
                self.prev[i] = pinned;
            }

            // Structural horizontal edges (inextensible fabric weft).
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

            // Structural vertical edges (inextensible fabric warp).
            for c in 1..CLOTH_COLS {
                let rest = self.rest_v[c];
                for r in 0..CLOTH_ROWS - 1 {
                    self.solve_dist(node_idx(c, r), node_idx(c, r + 1), rest, 0.94, 0.72);
                }
            }

            // Diagonal shear: strong against stretch, nearly free in compression so calm
            // flags drape naturally downward along the mast instead of sticking out stiffly.
            for c in 0..CLOTH_COLS - 1 {
                for r in 0..CLOTH_ROWS - 1 {
                    self.solve_dist(
                        node_idx(c, r),
                        node_idx(c + 1, r + 1),
                        self.rest_d1[c][r],
                        0.65,
                        0.03,
                    );
                    self.solve_dist(
                        node_idx(c, r + 1),
                        node_idx(c + 1, r),
                        self.rest_d2[c][r],
                        0.65,
                        0.03,
                    );
                }
            }

            // Gentle horizontal bending resistance (skip-2) for crisp ripstop body.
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

            // Cylindrical mast keep-out & optional overhead truss top clearance.
            for c in 1..CLOTH_COLS {
                for r in 0..CLOTH_ROWS {
                    let i = node_idx(c, r);
                    let mut p = self.pos[i];
                    let rx = p.x - pole_x;
                    let rz = p.z - pole_z;
                    let r2 = rx * rx + rz * rz;
                    if r2 < min_r2 {
                        let (dx, dz) = if r2 > 1e-8 {
                            let inv = 1.0 / r2.sqrt();
                            (rx * inv, rz * inv)
                        } else {
                            (self.swivel.x, self.swivel.z)
                        };
                        p.x = pole_x + dx * min_r;
                        p.z = pole_z + dz * min_r;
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

    /// Writes constant topology indices for this pennant starting at vertex `base`.
    fn write_indices(base: u32, out: &mut Vec<u32>) {
        let stride = CLOTH_ROWS as u32;
        let back_base = base + ((CLOTH_COLS + 1) * CLOTH_ROWS) as u32;
        for c in 0..CLOTH_COLS - 1 {
            // Columns 0..STRIPE_COL map to vertex columns c..c+1 (primary band);
            // columns STRIPE_COL.. map to vertex columns c+1..c+2 (stripe band).
            let vc = (if c < STRIPE_COL { c } else { c + 1 }) as u32;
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

    /// Emits double-sided smooth-shaded `PropVertex` entries for the current cloth state.
    fn write_vertices(&self, out: &mut Vec<PropVertex>) {
        let mut normals = [Vec3::ZERO; CLOTH_NODES];
        for c in 0..CLOTH_COLS - 1 {
            for r in 0..CLOTH_ROWS - 1 {
                let i00 = node_idx(c, r);
                let i10 = node_idx(c + 1, r);
                let i11 = node_idx(c + 1, r + 1);
                let i01 = node_idx(c, r + 1);
                let n = (self.pos[i10] - self.pos[i00])
                    .cross(self.pos[i11] - self.pos[i00])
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

        // Front face (+n), then back face (-n), each with a duplicated colour-seam column
        // at STRIPE_COL so normals stay smooth while the two-band alpine colour split stays crisp.
        for (sign, offset) in [(1.0_f32, 0.004_f32), (-1.0_f32, -0.004_f32)] {
            for vc in 0..=CLOTH_COLS {
                let (c, color) = if vc <= STRIPE_COL {
                    (vc, self.spec.primary)
                } else {
                    (vc - 1, self.spec.stripe)
                };
                let u = c as f32 / (CLOTH_COLS - 1) as f32;
                let ao = 0.86 + 0.12 * u;
                for r in 0..CLOTH_ROWS {
                    let v = r as f32 / (CLOTH_ROWS - 1) as f32;
                    let idx = node_idx(c, r);
                    let n = normals[idx];
                    let p = self.pos[idx] + n * offset;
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
            p.write_vertices(&mut cloth_verts);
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
            p.write_vertices(&mut self.cloth_scratch);
        }
        q.write_buffer(&self.cloth_vbuf, 0, bytemuck::cast_slice(&self.cloth_scratch));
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
        self.instances = Some(buffer(d, self.static_portals.len() * 48, BufferUsages::VERTEX));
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

    fn sample_spec() -> PennantSpec {
        PennantSpec {
            anchor: DVec3::new(120.0, 1850.0, 340.0),
            hoist_bot: Vec3::new(0.0, 2.0, 0.0),
            hoist_top: Vec3::new(0.0, 3.2, 0.0),
            pole_r: 0.12,
            length: 2.2,
            rest_dir: Vec3::X,
            primary: OCHRE,
            stripe: IVORY,
            seed: 42,
            truss: None,
        }
    }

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
            assert!(pennants.len() >= 2, "{} should have pylon pennants", goal.label);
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

    #[test]
    fn pennant_drapes_under_gravity_in_calm_air() {
        let calm = Air::default();
        let mut cloth = PennantCloth::new(sample_spec());
        cloth.warm_up(&calm, 10.0);
        for k in 1..=90 {
            cloth.step(&calm, 10.0 + k as f64 / 60.0, 1.0 / 60.0);
        }
        let drop = cloth.hoist_mid().y - cloth.tip_mid().y;
        assert!(
            drop > 0.55 * cloth.spec.length,
            "calm flag should hang down under gravity, got drop={drop:.3}m"
        );
        assert!(cloth.max_structural_strain() < 0.05);
        let mut verts = Vec::new();
        cloth.write_vertices(&mut verts);
        assert_eq!(verts.len(), VERTS_PER_PENNANT);
        assert!(verts.iter().all(|v| {
            v.position.iter().all(|x| x.is_finite()) && v.normal.iter().all(|x| x.is_finite())
        }));
    }

    #[test]
    fn pennant_aligns_downwind_across_all_compass_directions_and_clears_pole() {
        let dirs = [
            DVec3::new(14.0, 0.0, 0.0),
            DVec3::new(-14.0, 0.0, 0.0),
            DVec3::new(0.0, 0.0, 14.0),
            DVec3::new(0.0, 0.0, -14.0),
            DVec3::new(-10.0, 0.0, 10.0),
        ];
        for mean in dirs {
            let air = Air {
                mean,
                gusts: 0.25,
                change: 0.0,
                seed: 7,
            };
            let mut cloth = PennantCloth::new(sample_spec());
            cloth.warm_up(&air, 5.0);
            for k in 1..=60 {
                cloth.step(&air, 5.0 + k as f64 / 60.0, 1.0 / 60.0);
            }
            let tip_xz = (cloth.tip_mid() - cloth.hoist_mid()).with_y(0.0);
            let align = tip_xz.normalize().dot(mean.as_vec3().normalize());
            assert!(
                align > 0.85,
                "flag should stream downwind for wind {mean:?}, got align={align:.3}"
            );
            assert!(
                tip_xz.length() > 0.78 * cloth.spec.length,
                "flag should extend cleanly in 14 m/s wind, got reach={:.3}m",
                tip_xz.length()
            );
            // Every free particle must stay outside the mast cylinder.
            for c in 1..CLOTH_COLS {
                for r in 0..CLOTH_ROWS {
                    let p = cloth.pos[node_idx(c, r)];
                    let rad = (p.x - cloth.spec.hoist_bot.x).hypot(p.z - cloth.spec.hoist_bot.z);
                    assert!(
                        rad >= cloth.spec.pole_r + 0.02,
                        "particle ({c},{r}) clipped mast: r={rad:.4}"
                    );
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
        let mut cloth = PennantCloth::new(sample_spec());
        cloth.warm_up(&east, 2.0);
        // Track dynamic lateral flutter in steady gale.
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

        // Reverse wind 180 degrees and verify clean swivel without tangling.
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
        let mut cloth = PennantCloth::new(sample_spec());
        cloth.warm_up(&gale, 15.0);
        for k in 1..=120 {
            cloth.step(&gale, 15.0 + k as f64 / 60.0, 1.0 / 60.0);
        }
        assert!(cloth.pos.iter().all(|p| p.is_finite()));
        assert!(
            cloth.max_structural_strain() < 0.08,
            "extreme gale strain too high: {:.4}",
            cloth.max_structural_strain()
        );
    }
}
