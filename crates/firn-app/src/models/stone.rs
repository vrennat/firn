//! Rock and ice, one metre high.
use super::kit::*;
use crate::mesh::{PropMat, PropVertex};
use glam::{Mat3, Vec3};

/// The colours of the mountain's own cliffs, from its dark beds to its warm ones.
fn stone(grain: f32) -> Colour {
    mix(
        [0.048, 0.057, 0.075, 0.045],
        [0.215, 0.193, 0.17, 0.11],
        grain,
    )
}
fn chalk(grain: f32) -> Colour {
    mix([0.36, 0.37, 0.42, 0.3], [0.8, 0.75, 0.64, 0.3], grain)
}
fn ice(grain: f32) -> Colour {
    mix([0.17, 0.33, 0.42, 0.08], [0.70, 0.84, 0.88, 0.15], grain)
}

/// Turned to `yaw`, its beds dipping by `dip` along x and `roll` along z.
fn pose(yaw: f32, dip: f32, roll: f32) -> Mat3 {
    Mat3::from_rotation_z(dip) * Mat3::from_rotation_x(roll) * Mat3::from_rotation_y(yaw)
}
pub(super) mod granite;
pub(super) mod perch;

/// A tower that thins to a point.
pub fn needle(k: &mut Kit, white: bool) {
    let paint: fn(f32) -> Colour = if white { chalk } else { stone };
    let dip = k.range(-0.09, 0.09);
    // Block on block, each a little narrower and turned.
    let mut y = -0.12;
    let count = if white { 6 } else { 5 };
    for i in 0..count {
        let t = i as f32 / count as f32;
        let h = 0.12 * k.range(0.85, 1.15) * if white { 0.84 } else { 1. };
        let w = 0.18 * (1. - 0.72 * t);
        let turn = pose(k.range(0., 1.5), dip, k.range(-0.05, 0.05));
        let x = -dip * (y + h) + k.range(-0.012, 0.012);
        k.rooted_rock(
            v(x, y + h, 0.),
            v(w, h * 1.12, w * 0.9),
            turn,
            1,
            0.22,
            &paint,
            SNOW,
            false,
        );
        y += 2. * h;
    }
    for (x, z, h) in [
        (0.13, 0.06, 0.26),
        (-0.13, -0.03, 0.17),
        (0.02, -0.13, 0.12),
    ] {
        let h = h * k.range(0.8, 1.2);
        let turn = pose(k.range(0., 1.5), dip, 0.);
        k.rooted_rock(
            v(x, h * 0.75, z),
            v(0.09, h, 0.085),
            turn,
            1,
            0.45,
            &paint,
            SNOW,
            false,
        );
    }
}
/// Gives the bare faces of some blocks their material. By its colour alone warm rock
/// would pass for wood. What is below the foot goes down with the slope, and a cap of
/// snow that reaches there would hang as a wall of snow, so it is `bare` too.
fn made_of(blocks: &mut [PropVertex], mat: PropMat, bare: Colour) {
    for face in blocks.as_chunks_mut::<3>().0 {
        let cap = face[0].color == SNOW;
        if cap && face.iter().all(|p| p.position[1] >= 0.) {
            continue;
        }
        for p in face {
            if cap {
                p.color = bare;
            }
            p.meta[2] = mat as u8 as f32;
        }
    }
}

const DEEP: f32 = 1e5;

/// Horizontal sections through a spring and the wider block under it.
#[derive(Clone, Copy)]
struct Bed {
    at: Vec3,
    radius: f32,
    top: f32,
    crown: f32,
}

impl Bed {
    fn width(self, y: f32) -> f32 {
        let span = |r: f32, h: f32| r * r - (y - h) * (y - h);
        span(self.radius, self.at.y)
            .max(span(self.crown, self.top))
            .max(0.)
            .sqrt()
    }

    /// Height of the seam where the pedestal meets the crown.
    fn seam(self) -> f32 {
        let gap = self.top - self.at.y;
        (self.top + self.at.y + (self.radius * self.radius - self.crown * self.crown) / gap) * 0.5
    }

    fn front(self, x: f32, y: f32) -> f32 {
        let w = self.width(y);
        self.at.z + (w * w - (x - self.at.x).powi(2)).max(0.).sqrt()
    }
}

/// Cut broad planes around each solid with a common dip. The ledges
/// overlap at their backs so no slot opens between adjacent flows.
fn ledge(k: &mut Kit, bed: Bed, dip: f32) {
    const N: usize = 12;
    let a = bed.at;
    let r = bed.crown;
    let h = bed.top;
    let phase = k.range(-0.09, 0.09);
    let dirs: [Vec3; N] = std::array::from_fn(|i| {
        let angle = i as f32 * std::f32::consts::TAU / N as f32 + phase + k.range(-0.046, 0.046);
        v(angle.cos(), 0., angle.sin())
    });
    let mut levels = vec![h + 0.89 * r, h + 0.65 * r, h + 0.35 * r, h];
    if h > a.y {
        let joint = bed.seam();
        levels.extend([joint, joint - 0.048, a.y]);
    }
    levels.extend([0.025, -0.32 / DEEP, -0.68 / DEEP, -0.14]);
    let rows: Vec<[Vec3; N]> = levels
        .iter()
        .enumerate()
        .map(|(j, &y)| {
            dirs.map(|dir| {
                let rise = if y > 0.04 {
                    dip * dir.x + k.range(-0.009, 0.009)
                } else {
                    0.
                };
                let shift = match j {
                    0 | 2 | 5 => 0.019,
                    4 => -0.009,
                    _ => 0.003,
                };
                let width = bed.width((y + rise).max(0.025)) + shift + k.range(-0.013, 0.01);
                let mut p = a.with_y(y + rise) + dir * width;
                // The lower rear step gives the skier room to pass under the overhang.
                if a.x > 0.7 && a.z < -0.3 && y < 0. {
                    p.z = p.z.max(-0.59 + 0.012 * (p.x * 38.).sin());
                }
                p
            })
        })
        .collect();
    for i in 0..N {
        let j = (i + 1) % N;
        let tip = a.with_y(h + r + 0.008);
        k.face(a, [tip, rows[0][i], rows[0][j]], SNOW);
        let grain = k.range(0.18, 0.81);
        for (layer, pair) in rows.windows(2).enumerate() {
            let tint = match layer {
                0 => SNOW,
                2 | 5 => stone(grain * 0.33),
                _ => stone(grain),
            };
            k.quad(
                a.with_y(pair[0][i].y),
                [pair[0][i], pair[0][j], pair[1][j], pair[1][i]],
                tint,
            );
        }
        let last = rows.last().unwrap();
        k.face(a, [a.with_y(-0.14), last[i], last[j]], stone(0.4));
    }
}

/// Water fans out over each shelf. Neighbouring folds fuse along
/// their broad backs. A few freeze before they reach the next step.
fn runnel(k: &mut Kit, path: &[Vec3], width: f32, ribs: usize, bed: Option<Bed>) {
    const SIDES: usize = 5;
    let spacing = width / ribs as f32;
    for i in 0..ribs {
        let across = (i as f32 + 0.5) / ribs as f32 - 0.5;
        let edge = i == 0 || i + 1 == ribs;
        let hangs = ribs >= 4 && (i == 0 || i % 5 == 3);
        let end = match (bed, hangs) {
            (Some(_), true) if i == 0 => path.len() - 4,
            (_, true) => path.len() - 2,
            _ => path.len(),
        };
        let weight = k.range(0.56, 1.) * if edge { 0.66 } else { 1. };
        let mut rings = Vec::<([Vec3; SIDES], f32)>::new();
        for (j, &p) in path[..end].iter().enumerate() {
            let t = j as f32 / path.len() as f32;
            let mass = weight * k.range(0.55, 1.12);
            let spread = 0.69 + 0.45 * t + k.range(-0.12, 0.12);
            let x = p.x + width * across * spread;
            let y = p.y + k.range(-0.012, 0.012);
            let half = spacing * (0.42 + 0.60 * mass);
            let depth = (spacing * mass).min(0.033);
            let front = |u| bed.map_or(p.z, |b| b.front(u, y));
            let ring = [
                (-1., -0.46),
                (-0.63, 0.76),
                (0.21, 1.),
                (1., 0.24),
                (0.51, -0.76),
            ]
            .map(|(u, z)| {
                let px = x + u * half;
                v(px, y, front(px) + depth * z)
            });
            rings.push((ring, mass));
        }
        let (last, mass) = rings[end - 1];
        let foot = if hangs {
            let mut tip = last[2] - Vec3::Y * k.range(0.06, 0.17);
            if let Some(b) = bed {
                tip.z = tip.z.min(b.front(tip.x, tip.y) + 0.043);
            }
            last.map(|p| tip + (p - last[2]) * 0.06)
        } else {
            last.map(|p| p.with_y(-0.18))
        };
        rings.push((foot, if hangs { 0. } else { mass }));
        for pair in rings.windows(2) {
            let [(a, ma), (b, mb)] = [pair[0], pair[1]];
            let inside = (a.iter().chain(&b).copied().sum::<Vec3>()) / (2 * SIDES) as f32;
            for side in 0..SIDES {
                let next = (side + 1) % SIDES;
                let start = k.mesh.vertices.len();
                k.quad(inside, [a[side], a[next], b[next], b[side]], ice(0.5));
                for p in &mut k.mesh.vertices[start..] {
                    let mass = if p.position[1] == a[side].y { ma } else { mb };
                    let clear = (mass * 1.4 - 0.38).clamp(0., 1.);
                    p.meta[2] = PropMat::Ice as u8 as f32;
                    p.color = if p.position[1] < 0. {
                        SNOW
                    } else {
                        ice(1. - clear)
                    };
                }
            }
        }
    }
}

/// Three springs, their pedestals, and the stone to either side.
/// The upper sections sit directly over the broader bases.
pub fn icefall(k: &mut Kit) {
    use firn_world::scenery::{Model, Solid};
    let solids = Model::Icefall.solids();
    let dip = k.range(-0.016, 0.016);
    for (i, &solid) in solids[3..].iter().enumerate() {
        let Solid::Ball(x, y, z, r) = solid else {
            unreachable!()
        };
        let at = v(x as f32, y as f32, z as f32);
        let radius = r as f32;
        let (top, crown) = match solids[..3].get(i) {
            Some(&Solid::Ball(_, y, _, r)) => (y as f32, r as f32),
            _ => (at.y, radius),
        };
        let bed = Bed {
            at,
            radius,
            top,
            crown,
        };
        let start = k.mesh.vertices.len();
        ledge(k, bed, dip);
        made_of(&mut k.mesh.vertices[start..], PropMat::Stone, stone(0.4));
        if i >= 3 {
            continue;
        }
        let (width, ribs) = [(0.24, 4), (0.42, 8), (0.29, 5)][i];
        let mut path = [Vec3::ZERO; 9];
        let drift = k.range(-0.075, 0.075);
        for (p, y) in path.iter_mut().zip([
            top + crown * 0.96,
            top + crown * 0.84,
            top + crown * 0.60,
            top + crown * 0.35,
            top,
            top - 0.08,
            bed.seam(),
            0.19,
            0.07,
        ]) {
            *p = v(at.x + drift * (1. - y) + k.range(-0.014, 0.014), y, 0.);
        }
        runnel(k, &path, width, ribs, Some(bed));
    }
}

#[test]
fn icefall_clears_the_skier_below_the_rear_corner() {
    use firn_world::scenery::Model;
    for shape in 0..super::shapes(Model::Icefall) {
        let mesh = super::scenery(Model::Icefall, shape, 0);
        // A 15 m icefall over a 55.54 m drop. Follow the same negative
        // vertices as placed() in objects.wgsl, then sight along local Z.
        let section = |x, y| {
            let mut rear = f32::INFINITY;
            let mut front = f32::NEG_INFINITY;
            for face in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] = face.map(|i| {
                    let [x, y, z] = mesh.vertices[i as usize].position;
                    v(x, y - 55.54 / 15. * (-y * DEEP).clamp(0., 1.), z)
                });
                let ab = b - a;
                let ac = c - a;
                let area = ab.cross(ac).z;
                if area.abs() < 1e-8 {
                    continue;
                }
                let p = v(x, y, 0.) - a;
                let u = p.cross(ac).z / area;
                let w = ab.cross(p).z / area;
                if u >= 0. && w >= 0. && u + w <= 1. {
                    let z = a.z + u * ab.z + w * ac.z;
                    rear = rear.min(z);
                    front = front.max(z);
                }
            }
            (rear, front)
        };
        // The outside shin passes at z = -0.638. Keep the face on the
        // other side, the adjoining catch and the overhang above it.
        let (rear, front) = section(0.857, -1.12);
        assert!((-0.62..-0.55).contains(&rear), "shape {shape} rear {rear}");
        assert!(front > 0.03);
        assert!(section(1.065, -0.53).0 < -0.38);
        assert!(section(0.86, 0.16).0 < -0.64);
    }
}

/// A spring on the split crown. The main flow steps down over the toe,
/// and a thinner sheet freezes on the back that faces the approaching skier.
pub fn serac(k: &mut Kit, lod: usize) {
    let from = k.mesh.vertices.len();
    let (yaw, lean) = (k.range(-0.3, 0.3), k.range(-0.08, 0.08));
    let blocks = [
        (v(-0.1, 0.46, 0.), v(0.3, 0.52, 0.29), 0., 5),
        (v(0.3, 0.26, 0.04), v(0.25, 0.36, 0.27), 0.26, 4),
        (v(-0.42, 0.16, 0.08), v(0.2, 0.24, 0.22), -0.2, 4),
        (v(0.12, 0.08, 0.36), v(0.2, 0.15, 0.13), 0.12, 3),
    ];
    for (mid, half, dip, cuts) in blocks {
        let half = half * v(1., k.range(0.9, 1.06), 1.);
        let turn = pose(yaw + k.range(-0.35, 0.35), dip + lean, k.range(-0.1, 0.1));
        k.rooted(mid, half, turn, cuts, 0.16, &stone, SNOW);
    }
    // Snow slips off the steep cut through the top of the tower.
    for p in &mut k.mesh.vertices[from..] {
        if p.color == SNOW && p.normal[1] < 0.96 {
            p.color = stone(0.46);
        }
    }
    made_of(&mut k.mesh.vertices[from..], PropMat::Stone, stone(0.4));
    if lod > 0 {
        return;
    }
    // The tower narrows under the broken crown. Keep its foot and
    // the shoulder the skier can brush at full width.
    for p in &mut k.mesh.vertices[from..] {
        let [x, y, z] = p.position;
        if y > 0.68 {
            p.position = [-0.1 + 0.62 * (x + 0.1), 0.68 + 0.42 * (y - 0.68), 0.72 * z];
        }
    }
    // Overlapping beds follow the same dip. Only the broken edge
    // of each one stands proud of the tower beneath the water.
    for (x, y, z, w, h, d) in [
        (-0.11, 0.82, -0.015, 0.31, 0.18, 0.31),
        (-0.105, 0.68, -0.012, 0.345, 0.13, 0.33),
        (-0.14, 0.48, -0.018, 0.355, 0.14, 0.35),
        (0.16, 0.265, 0.08, 0.26, 0.10, 0.295),
        (-0.20, 0.30, -0.005, 0.27, 0.11, 0.31),
    ] {
        k.sculpted_rock(
            v(x, y, z),
            v(w, h, d),
            pose(yaw * 0.3, -0.15, -0.05),
            1,
            0.12,
            &stone,
            SNOW,
            false,
        );
    }
    let crown = k.mesh.vertices[from..]
        .iter()
        .map(|p| p.position[1])
        .fold(0., f32::max);
    let lip = (crown - 0.055).min(0.94);
    k.blob(v(-0.1, lip, -0.05), v(0.19, 0.045, 0.18), SNOW, SNOW);
    runnel(
        k,
        &[
            v(-0.10, lip - 0.02, 0.),
            v(-0.09, lip, 0.20),
            v(-0.085, lip - 0.09, 0.277),
            v(-0.08, 0.61, 0.28),
            v(-0.045, 0.52, 0.333),
            v(-0.025, 0.36, 0.34),
            v(0.04, 0.29, 0.37),
            v(0.085, 0.247, 0.445),
        ],
        0.185,
        5,
        None,
    );
    runnel(
        k,
        &[
            v(-0.10, lip - 0.03, 0.),
            v(-0.12, lip - 0.01, -0.195),
            v(-0.13, 0.795, -0.264),
            v(-0.155, 0.74, -0.316),
            v(-0.15, 0.61, -0.31),
            v(-0.12, 0.55, -0.33),
            v(-0.115, 0.41, -0.315),
        ],
        0.21,
        9,
        None,
    );
    // A seep follows the exposed end of the shelves, across the strike
    // of the main flow. Its width runs along z instead of x.
    let side = k.mesh.vertices.len();
    runnel(
        k,
        &[
            v(-0.08, 0.775, 0.20),
            v(-0.09, 0.72, 0.38),
            v(-0.085, 0.64, 0.385),
            v(-0.10, 0.565, 0.416),
            v(-0.10, 0.40, 0.435),
            v(-0.08, 0.34, 0.47),
        ],
        0.125,
        6,
        None,
    );
    for vertex in &mut k.mesh.vertices[side..] {
        for vector in [&mut vertex.position, &mut vertex.normal] {
            *vector = [-vector[2], vector[1], vector[0]];
        }
    }
    runnel(
        k,
        &[
            v(0.24, 0.52, 0.18),
            v(0.25, 0.46, 0.29),
            v(0.25, 0.35, 0.31),
            v(0.24, 0.31, 0.38),
        ],
        0.08,
        2,
        None,
    );
}

/// A wind-scoured crust breaks into low flakes. The unbroken end disappears
/// into the slope and the raised end shows a thin, freshly fractured face.
pub fn lumps(k: &mut Kit, shape: usize) {
    for (at, half, yaw) in firn_world::scenery::lumps(shape) {
        let (at, half) = (at.as_vec3(), half.as_vec3());
        let turn = Mat3::from_rotation_y(yaw as f32);
        let place = |x, y, z| at + turn * (half * v(x, y, z));
        let lift = k.range(0.68, 0.96);
        let tilt = k.range(-0.21, 0.21);
        let lip = k.range(0.2, 0.47);
        let mut cap = vec![place(lip, lift, 0.)];
        let mut foot = Vec::new();
        let mut faces = Vec::new();
        // Keep the same footprint and scale as the individual crust contacts.
        const N: usize = 7;
        for i in 0..N {
            let a = (i as f32 + k.range(-0.25, 0.25)) * std::f32::consts::TAU / N as f32;
            let x = a.cos() * k.range(0.78, 1.03);
            let z = a.sin() * k.range(0.64, 1.);
            let y = lift - 0.24 - (lip - x).max(0.) * 0.74 + tilt * z + k.range(-0.13, 0.13);
            cap.push(place(x, y, z));
            foot.push(place(x * 1.1, -1.25, z * 1.18));
            faces.push([0, 1 + (i + 1) % N, 1 + i]);
        }
        k.snow(&cap, &faces, |i| cap[i].y < 0.);
        let inside = place(0., -0.65, 0.);
        for i in 0..N {
            let j = (i + 1) % N;
            let shade = mix([0.70, 0.80, 0.88, 0.6], SNOW, k.range(0.1, 0.7));
            k.quad(inside, [cap[i + 1], foot[i], foot[j], cap[j + 1]], shade);
            k.face(inside, [place(0., -1.25, 0.), foot[i], foot[j]], SNOW);
        }
    }
}

/// Flat stones piled up by hand, 1.3 m high in metres.
pub fn cairn(k: &mut Kit, sunk: f32) {
    let grey = |g: f32| mix(MASONRY, SILVER, g);
    let mut y = -0.25 - sunk;
    let mut r = 0.8;
    while r > 0.16 {
        let n = if r > 0.5 {
            4
        } else if r > 0.32 {
            3
        } else {
            1
        };
        let h = k.range(0.12, 0.17);
        for i in 0..n {
            let a = (i as f32 + k.range(-0.15, 0.15)) * std::f32::consts::TAU / n as f32 + y * 5.;
            let out = if n == 1 { 0. } else { r * 0.52 };
            let turn = pose(a, k.range(-0.09, 0.09), k.range(-0.09, 0.09));
            let half = v(r * 0.62, h, r * 0.5);
            let mid = v(a.cos() * out, y + h, a.sin() * out);
            if y < 0.1 {
                k.rooted(mid, half, turn, 6, 0., &grey, SNOW);
            } else {
                k.chunk(mid, half, turn, 6, 0., &grey, SNOW);
            }
        }
        y += 1.8 * h;
        r *= 0.8;
    }
}

#[test]
fn frozen_runs_cross_stone_and_reach_below_the_snow() {
    use super::Model;
    for model in [Model::Serac, Model::Icefall] {
        for shape in 0..super::shapes(model) {
            let mesh = super::scenery(model, shape, 0);
            let mut stone = false;
            let mut source = false;
            let mut buried = false;
            for p in &mesh.vertices {
                let mat = p.meta[2] as u8;
                assert!(mat != PropMat::Timber as u8 && mat != PropMat::Masonry as u8);
                let [_, y, z] = p.position;
                stone |= mat == PropMat::Stone as u8 && y > 0.3;
                if mat == PropMat::Ice as u8 {
                    source |= y > 0.7;
                    buried |= y < -0.05;
                    assert!(z.abs() <= 0.5, "{model:?} {shape} at {:?}", p.position);
                }
            }
            assert!(stone && source && buried, "{model:?} {shape}");
            if model == Model::Serac {
                let rock = super::scenery(model, shape, 1);
                assert!(
                    rock.vertices
                        .iter()
                        .all(|p| p.meta[2] != PropMat::Ice as u8 as f32)
                );
                assert!(rock.indices.len() < mesh.indices.len());
            }
        }
    }
}

#[test]
fn no_snow_hangs_below_the_foot() {
    let mut kit = vec![];
    for y in [0.1, -0.1] {
        let p = PropVertex {
            position: [0., y, 0.],
            color: SNOW,
            ..bytemuck::Zeroable::zeroed()
        };
        kit.extend([p; 3]);
    }
    made_of(&mut kit, PropMat::Ice, ice(0.5));
    assert_eq!(kit[0].color, SNOW);
    assert_eq!(kit[3].color, ice(0.5));
}

#[cfg(test)]
mod fit;
