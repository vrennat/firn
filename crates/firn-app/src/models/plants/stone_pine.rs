//! Wind-bent stone pines carry separate, flat fans above exposed wood.
use super::{BARK, Kit, PINE, PropMat, Vec3, level};
use crate::models::{COARSE, FINE, bough, bough_cap, branch, foliage_card, skirt, tri_ext};
use glam::Mat3;

struct Limb {
    root: Vec3,
    direction: Vec3,
    reach: f32,
    width: f32,
    lift: f32,
    loaded: bool,
}

impl Limb {
    fn draw(&self, k: &mut Kit, lod: usize) {
        let (dir, r, w) = (self.direction, self.reach, self.width);
        let side = dir.cross(Vec3::Y);
        let first = k.mesh.vertices.len();
        // Draw in a frame whose origin is the attachment point on the trunk.
        let y = -0.24 * r;
        if lod == 0 {
            bough(&mut k.mesh, dir, y, r, w, PINE, !self.loaded);
        } else if self.loaded {
            bough_cap(&mut k.mesh, dir, y, r, w, lod == 1);
        }
        // From across the valley each spray is only a few pixels. Keep
        // its two outer tips and the dark fringe beyond the snow.
        if lod == 4 {
            let tip = dir * (1.19 * r) - Vec3::Y * (0.68 * r + 0.15 * w);
            let span = (side * 0.95 + Vec3::Y * 0.31) * (1.20 * w);
            tri_ext(
                &mut k.mesh,
                [Vec3::Y * (0.10 * r), tip + span, tip - span],
                [Vec3::Y, Vec3::Y + dir, Vec3::Y + dir],
                [[0.5, 0.], [1., 1.], [0., 1.]],
                PINE,
                [0.43, 1., 1.],
                [0.04, 1., 1.],
                PropMat::Foliage,
                1.,
            );
        }
        let rows = if lod == 0 { FINE } else { COARSE };
        let sprays = if lod == 4 {
            &[][..]
        } else if lod <= 1 {
            &[0.55, -0.64][..]
        } else {
            &[0.32][..]
        };
        for &roll in sprays {
            foliage_card(
                &mut k.mesh,
                rows,
                Vec3::ZERO,
                dir,
                side,
                1.19 * r,
                1.54 * w,
                0.68 * r,
                roll,
                PINE,
                1.,
                0.43,
                0.04,
            );
        }
        // Forks emerge from the curved wood, with their own drifts. The main
        // spray still reaches the same spot once those fine details fade.
        if lod <= 1 && r > 0.085 {
            for sign in [-1., 1.] {
                let t = 0.46 + 0.11 * sign;
                let at = dir * (t * r) + Vec3::Y * branch(y, r, t);
                let out = (dir + side * sign * 0.94).normalize();
                let len = (0.54 - t * 0.26) * r;
                let start = k.mesh.vertices.len();
                if lod == 0 && self.loaded {
                    bough(&mut k.mesh, out, -0.24 * len, len, w * 0.57, PINE, false);
                }
                k.foliage_card(
                    Vec3::ZERO,
                    out * len - Vec3::Y * (len * 0.59),
                    w * 0.93,
                    sign * 0.72,
                    PINE,
                    1.,
                    [0.28, 1.],
                );
                k.shift(start, at);
            }
        }
        let pitch = Mat3::from_axis_angle(side, self.lift);
        for vertex in &mut k.mesh.vertices[first..] {
            vertex.position = (self.root + pitch * Vec3::from(vertex.position)).to_array();
            vertex.normal = (pitch * Vec3::from(vertex.normal)).to_array();
        }
    }
}

pub fn old_pine(k: &mut Kit, lod: usize) {
    // Keep the foot upright. The exposed leader crooks back over the
    // elbow, then runs downwind again to carry the highest table.
    use firn_world::scenery::trunk;
    let tree = trunk::pine(&mut k.rng);
    let spine = tree.spine.map(|(p, r)| (p.as_vec3(), r as f32));
    let wind = spine[6].0.with_y(0.).normalize();
    let side = wind.cross(Vec3::Y);
    let sides = [9, 5, 4, 3, 3][lod];
    for &[(a, r), (b, s)] in spine.array_windows() {
        if lod >= 3 && a.y > 0. {
            // Ribbons keep the elbow and every attachment point.
            for axis in [wind, side].into_iter().take(5 - lod) {
                k.quad(
                    a - axis.cross(b - a),
                    [a - axis * r, a + axis * r, b + axis * s, b - axis * s],
                    BARK,
                );
            }
            continue;
        }
        let along = (b - a).normalize();
        k.smooth_bar(
            a - along * r * 0.4,
            b + along * s * 0.4,
            r,
            s,
            sides,
            BARK,
            PropMat::Bark,
            [0., 0.],
        );
    }

    let phase = k.range(0., std::f32::consts::TAU);
    let arms = tree.arms.map(|(i, p, r)| (i, p.as_vec3(), r as f32));
    for (i, (joint, crown, radius)) in arms.into_iter().chain([(6, spine[6].0, 0.213)]).enumerate()
    {
        let start = spine[joint].0;
        if joint != 6 && lod >= 2 {
            let along = (crown - start).normalize();
            let span = along.cross(side).normalize() * 0.015;
            k.face(start - side, [start - span, start + span, crown], BARK);
            if lod == 2 {
                let cross = along.cross(span);
                k.face(start - span, [start - cross, start + cross, crown], BARK);
            }
        } else if joint != 6 {
            let bend = trunk::bend(start.as_dvec3(), crown.as_dvec3()).as_vec3();
            k.smooth_bar(
                start,
                bend,
                0.014,
                0.009,
                sides,
                BARK,
                PropMat::Bark,
                [0., 0.08],
            );
            k.smooth_bar(
                bend,
                crown,
                0.01,
                0.005,
                sides,
                BARK,
                PropMat::Bark,
                [0.08, 0.16],
            );
        }
        // A whorl at the end of each arm rather than around the stem.
        for j in 0..7 {
            let angle = phase + i as f32 * 1.7 + j as f32 * std::f32::consts::TAU / 7.;
            let dir = level(angle + k.range(-0.1, 0.1));
            let reach = radius * k.range(0.76, 1.08);
            let limb = Limb {
                root: crown,
                direction: dir,
                reach,
                width: reach * 0.42,
                lift: k.range(0.24, 0.45),
                loaded: (i + 2 * j) % 5 != 0,
            };
            limb.draw(k, lod);
        }
        if lod >= 3 {
            continue;
        }
        let first = k.mesh.vertices.len();
        skirt(
            &mut k.mesh,
            i as u64,
            [8, 7, 6][lod],
            [radius * 0.75, -radius * 0.27],
            radius * 0.17,
            PINE,
        );
        k.shift(first, crown);
    }
}
