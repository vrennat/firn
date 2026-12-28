//! Older stone pines keep a broader, less regular crown than the forest firs.
use super::{BARK, Kit, PINE, PropMat, Vec3, level, v};
use crate::models::{COARSE, FINE, bough, bough_cap, branch, foliage_card, skirt};
use glam::Mat3;

struct Limb {
    root: Vec3,
    direction: Vec3,
    reach: f32,
    width: f32,
    lift: f32,
    loaded: bool,
    shoot: bool,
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
        } else if self.loaded && lod != 4 {
            bough_cap(&mut k.mesh, dir, y, r, w, lod <= 2);
        }
        let rows = if lod == 0 { FINE } else { COARSE };
        let sprays = if lod <= 1 {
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
                1.09 * r,
                1.54 * w,
                0.63 * r,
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
    let spine = [
        (v(0., -0.12, 0.), 0.037),
        (v(0.008, 0.24, 0.004), 0.026),
        (v(-0.013, 0.49, 0.019), 0.020),
        (v(0.016, 0.72, -0.006), 0.013),
        (v(0.024, 0.95, -0.012), 0.004),
    ];
    // Sample the whole tree before emitting any geometry. Detail levels
    // may spend different numbers of random draws on needles and snow.
    let phase = k.range(0., std::f32::consts::TAU);
    const LIMBS: usize = 48;
    let limbs: [_; LIMBS] = std::array::from_fn(|i| {
        let fraction = i as f32 / LIMBS as f32;
        let y = 0.238 + fraction * 0.715 + k.range(-0.009, 0.009);
        let pair = spine.windows(2).find(|p| p[1].0.y >= y).unwrap();
        let (a, b) = (pair[0].0, pair[1].0);
        let root = a.lerp(b, (y - a.y) / (b.y - a.y));
        let direction = level(phase + i as f32 * 2.4 + k.range(-0.26, 0.26));
        let reach = (0.264 - 0.19 * fraction.powf(1.69)) * k.range(0.72, 1.13);
        // Shorter shoots hang between the mature branches. The top
        // carries them almost to the leader, above the last broad whorl.
        let shoot = i % 3 == 1;
        Limb {
            root,
            direction,
            shoot,
            reach: reach * if shoot { 0.74 } else { 1. },
            width: reach * k.range(0.26, 0.37),
            lift: k.range(-0.06, 0.31) + fraction * 0.34 - if shoot { 0.29 } else { 0. },
            loaded: k.range(0., 1.) > 0.18,
        }
    });

    let simple = [spine[0], spine[4]];
    let stem = if lod >= 3 { &simple[..] } else { &spine[..] };
    for pair in stem.windows(2) {
        let [(a, r), (b, s)] = [pair[0], pair[1]];
        k.smooth_bar(
            a,
            b,
            r,
            s,
            [9, 6, 4, 4, 3][lod],
            BARK,
            PropMat::Bark,
            [0., 0.],
        );
    }
    for limb in &limbs {
        // Keep fine wood on the large forks. A small shoot needs just
        // one rounded cap and two sprays, even in the nearest model.
        limb.draw(k, if limb.shoot { lod.max(1) } else { lod });
    }
    for (i, limb) in limbs.iter().step_by(6).enumerate() {
        let start = k.mesh.vertices.len();
        skirt(
            &mut k.mesh,
            i as u64,
            [7, 6, 5, 4, 3][lod],
            [0.56 * limb.reach, -0.069],
            0.106,
            PINE,
        );
        k.shift(start, limb.root);
    }
    let leader = spine[4].0;
    for roll in [0., std::f32::consts::FRAC_PI_2] {
        k.foliage_card(
            leader - Vec3::Y * 0.08,
            leader + Vec3::Y * 0.05,
            0.035,
            roll,
            PINE,
            1.,
            [0.08, 0.65],
        );
    }
}
