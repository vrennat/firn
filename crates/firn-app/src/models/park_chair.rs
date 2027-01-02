//! Detachable quads on the park lines. The two seated parties are baked
//! once into the carrier meshes. No extra poses or per-person draws.
use super::{built, kit::*};
use crate::{
    character::look::{Part, presets},
    mesh::PropMat,
    net::local::CABIN_PARTIES,
};
use glam::Vec3;

const SEAT: f32 = -3.73;
const BAR: f32 = -3.425;
const SKI: f32 = -4.22;

pub(super) fn build(k: &mut Kit, party: Option<usize>, near: bool) {
    built::hanger(k);
    let sides = if near { 6 } else { 3 };
    let tube = |k: &mut Kit, a, b, radius, colour| {
        k.smooth_bar(a, b, radius, radius, sides, colour, PropMat::Plain, [0.; 2]);
    };
    // Shoulder, side frames and the pivoting lap bar.
    let shoulder = |s| v(s * 1.155, -2.08, -0.23);
    let neck = v(-0.22, -1.86, 0.);
    if near {
        k.block(neck, v(0.32, 0.19, 0.26), 0., IRON);
    }
    let pivot = |s| v(s * 1.155, -3.16, -0.30);
    let rail = |s| {
        if party.is_some() {
            v(s * 1.155, BAR, 0.36)
        } else {
            v(s * 1.155, -2.48, -0.08)
        }
    };
    for s in [-1., 1.] {
        tube(k, neck, shoulder(s), 0.064, STEEL);
        tube(
            k,
            shoulder(s),
            v(s * 1.155, SEAT - 0.06, -0.34),
            0.05,
            STEEL,
        );
        tube(k, pivot(s), rail(s), 0.035, IRON);
    }
    tube(k, rail(-1.), rail(1.), 0.037, BLACK);
    k.block(v(0., SEAT - 0.07, -0.045), v(2.32, 0.14, 0.6), 0., BLACK);
    k.taper(
        v(0., SEAT + 0.23, -0.33),
        v(2.31, 0.58, 0.13),
        2.21,
        0.15,
        0.,
        RED,
    );
    for (i, x) in [-0.855, -0.285, 0.285, 0.855].into_iter().enumerate() {
        if near {
            k.taper(
                v(x, SEAT + 0.235, -0.25),
                v(0.552, 0.53, 0.12),
                0.52,
                0.12,
                0.,
                IRON,
            );
        }
        if let Some(p) = party {
            skier(k, x, CABIN_PARTIES[p][i], near);
        }
    }
}

fn skier(k: &mut Kit, x: f32, index: usize, near: bool) {
    let look = presets()[index].look;
    let dye = |part| {
        let [r, g, b] = look.part(part).dyes[0].linear();
        [r, g, b, 0.]
    };
    let coat = dye(Part::Jacket);
    let trousers = dye(Part::Trousers);
    let neck = SEAT + 0.64 + (look.body.step(0) - 7.5) * 0.009;
    let width = 0.184 + (look.body.step(1) - 7.5) * 0.004;
    // Neighbours look across the run and carry their poles on different sides.
    let gaze = [-0.41_f32, 0.18, 0.47, -0.08, 0.34][index % 5];
    let forward = v(gaze.sin(), 0., gaze.cos());
    let helmet = v(x, neck + 0.12, 0.015) + forward * 0.04;
    if near {
        k.lathe(
            v(x, 0., 0.01),
            &[
                (neck + 0.04, 0.1, 1.),
                (neck - 0.05, width, 1.),
                (SEAT + 0.19, width * 0.92, 0.86),
                (SEAT + 0.08, width, 0.74),
                (SEAT + 0.06, 0., 0.7),
            ],
            8,
            coat,
            PropMat::Plain,
            false,
        );
        k.lathe(
            helmet,
            &[
                (0.15, 0., 1.),
                (0.116, 0.104, 1.),
                (0.048, 0.138, 1.),
                (-0.074, 0.126, 0.9),
                (-0.126, 0.082, 0.8),
            ],
            8,
            dye(Part::Headwear),
            PropMat::Plain,
            false,
        );
        // A wrapped strap and a small smoked lens, inset into the helmet.
        k.smooth_bar(
            helmet - Vec3::Y * 0.032,
            helmet + Vec3::Y * 0.02,
            0.138,
            0.145,
            8,
            BLACK,
            PropMat::Plain,
            [0.; 2],
        );
        k.taper(
            helmet + forward * 0.105 - Vec3::Y * 0.016,
            v(0.172, 0.074, 0.063),
            0.205,
            0.063,
            gaze,
            [0.036, 0.068, 0.078, 2.45],
        );
    } else {
        k.taper(
            v(x, (SEAT + neck) * 0.5, 0.01),
            v(0.38, neck - SEAT, 0.32),
            width * 2.6,
            0.29,
            0.,
            coat,
        );
        k.block(helmet, Vec3::splat(0.24), 0., dye(Part::Headwear));
    }
    // The thigh sits on the cushion, the boot on the ski. Keep eight
    // distinct tips even from below where the safety bar hides the hands.
    let reach = (index % 4) as f32 * 0.037 - 0.05;
    let carry = if index.is_multiple_of(2) { 1. } else { -1. };
    for s in [-1., 1.] {
        let leg = x + s * 0.105;
        let knee = v(leg, SEAT + 0.085, 0.31);
        let offset = reach + s * 0.024;
        let heel = v(leg, SKI + 0.10, 0.40 + offset);
        let hand = v(x + s * 0.201, BAR + 0.066, 0.347);
        if near {
            let elbow = v(x + s * 0.204, BAR + 0.008, 0.084);
            k.smooth_bar(
                v(x + s * (width - 0.042), neck - 0.066, 0.),
                elbow,
                0.091,
                0.079,
                6,
                coat,
                PropMat::Plain,
                [0.; 2],
            );
            k.smooth_bar(
                elbow - v(0., 0., 0.047),
                hand,
                0.082,
                0.063,
                6,
                coat,
                PropMat::Plain,
                [0.; 2],
            );
            k.bar(
                hand - v(0., 0., 0.035),
                hand + v(0., 0., 0.072),
                0.069,
                0.052,
                6,
                dye(Part::Gloves),
            );
            k.bar(
                v(leg, SEAT + 0.095, -0.086),
                knee + v(0., 0., 0.05),
                0.1,
                0.087,
                6,
                trousers,
            );
            k.bar(knee + Vec3::Y * 0.055, heel, 0.088, 0.097, 6, trousers);
            k.taper(
                heel + v(0., -0.018, 0.028),
                v(0.139, 0.16, 0.301),
                0.138,
                0.179,
                0.,
                dye(Part::Boots),
            );
            if look.has_poles() {
                // Carry the pair together, clear of the skis.
                let grip = v(x + carry * 0.191 + s * 0.014, BAR + 0.066, 0.377);
                let basket = v(x + carry * 0.192 + s * 0.021, SKI + 0.14, 1.093);
                k.smooth_bar(
                    grip,
                    basket,
                    0.012,
                    0.009,
                    4,
                    dye(Part::Poles),
                    PropMat::Plain,
                    [0.; 2],
                );
                k.bar(
                    basket,
                    basket + v(0., -0.041, 0.047),
                    0.038,
                    0.006,
                    4,
                    BLACK,
                );
            }
        } else {
            k.smooth_bar(
                knee - Vec3::Z * 0.055,
                heel - Vec3::Y * 0.089,
                0.116,
                0.101,
                3,
                trousers,
                PropMat::Plain,
                [0.; 2],
            );
        }
        let edge = |side: f32, z: f32, rise| v(leg + side * 0.052, SKI + rise, z + offset);
        let deck = dye(Part::Skis);
        k.sheet(
            [
                edge(-1., -0.45, 0.),
                edge(1., -0.45, 0.),
                edge(1., 1.08, 0.),
                edge(-1., 1.08, 0.),
            ],
            deck,
        );
        if near {
            k.sheet(
                [
                    edge(-1., 1.08, 0.),
                    edge(1., 1.08, 0.),
                    edge(0.87, 1.175, 0.083),
                    edge(-0.87, 1.175, 0.083),
                ],
                deck,
            );
        }
    }
}

#[test]
fn park_chair_equipment_clears_the_platform_at_full_swing() {
    for party in [None, Some(0), Some(1)] {
        for near in [true, false] {
            let mut chair = Kit::new(0);
            build(&mut chair, party, near);
            let mut skis = [false; 8];
            let budget = if near { 1900 } else { 300 };
            assert!(chair.mesh.indices.len() / 3 <= budget);
            for corner in &chair.mesh.vertices {
                let [x, y, z] = corner.position;
                // 4.6 m over the loading lane. Include the yaw at both
                // ends against the station posts and the hut behind.
                assert!(
                    4.6 + y > 0.30
                        && x.abs() + 0.05 * z.abs() < 1.25
                        && z.abs() + 0.05 * x.abs() < 1.35,
                    "{:?}",
                    corner.position
                );
                if y < SKI + 0.02 && z > 0.97 {
                    let seat = ((x / 0.57) + 1.5).round() as usize;
                    let foot = usize::from(x > (seat as f32 - 1.5) * 0.57);
                    skis[seat * 2 + foot] = true;
                }
            }
            assert_eq!(skis, [party.is_some(); 8]);
        }
    }
}
