//! One tilted slab at the edge of The Perch. Each section runs from the
//! face seen from the chutes to the back of the rock above the lake.
use super::{Thing, perch_cap};
use firn_sim::terrain::SurfacePoint;
use glam::{DVec3, Vec3};
use std::sync::LazyLock;

// Easting and the near and far faces. Follow the turn up at the toe
// closely enough that the drawing stays within 2 cm of the skis.
const SECTIONS: [(f32, f32, f32); 15] = [
    (-1.50, -0.16, 0.17),
    (-1.40, -0.24, 0.24),
    (-1.26, -0.31, 0.31),
    (-0.98, -0.35, 0.25),
    (-0.70, -0.24, 0.34),
    (-0.28, -0.36, 0.30),
    (0.21, -0.31, 0.36),
    (0.68, -0.35, 0.26),
    (0.90, -0.27, 0.35),
    (1.00, -0.25, 0.27),
    (1.10, -0.34, 0.29),
    (1.20, -0.24, 0.23),
    (1.30, -0.23, 0.24),
    (1.40, -0.22, 0.23),
    (1.50, -0.21, 0.21),
];

// Outside the ski line the drift rolls over broken ledges. Its two edges
// reach beyond the stone independently, then curl down to meet the beds.
pub fn drift() -> [[Vec3; 7]; SECTIONS.len()] {
    std::array::from_fn(|i| {
        let (x, near, far) = SECTIONS[i];
        let y = match i {
            0 => 0.4,
            1 => 0.88,
            _ => perch_cap(f64::from(x)).0 as f32,
        };
        let edge = |z: f32, extra: f32| {
            let w = z.signum() * (0.86 * z.abs() + extra).max(0.205);
            let fall = (0.037 + extra * 0.36).min(0.68 * y);
            [
                Vec3::new(x, y - fall, w),
                Vec3::new(x, y - fall * 0.26, 0.5 * w + 0.09 * w.signum()),
                Vec3::new(x, y, 0.18 * w.signum()),
            ]
        };
        let [a, b, c] = edge(near, [0.01, 0.057, -0.025, 0.076, 0.025][i % 5]);
        let [g, f, e] = edge(far, [0.048, -0.012, 0.019, 0.076, 0.028, 0.006][i % 6]);
        [a, b, c, Vec3::new(x, y, 0.), e, f, g]
    })
}

/// Exposed sides and ends, with the inside reference point used for winding.
/// A stone bed has a tone. The underside of the snow has none.
pub fn walls(lod: usize, mut quad: impl FnMut(Vec3, [Vec3; 4], Option<f32>)) {
    // A dark joint beneath a lighter bed. Keep the same skyline at distance.
    let beds: &[(f32, f32, f32)] = match lod {
        0 => &[
            (-0.2, 1., 0.),
            (0.24, 1., 0.34),
            (0.28, 0.94, 0.03),
            (0.41, 1., 0.62),
            (0.69, 0.91, 0.26),
            (0.73, 0.89, 0.05),
            (1., 0.86, 0.52),
        ],
        1 => &[
            (-0.2, 1., 0.),
            (0.37, 1., 0.48),
            (0.69, 0.91, 0.16),
            (1., 0.86, 0.52),
        ],
        _ => &[(-0.2, 1., 0.), (1., 0.86, 0.35)],
    };
    let rows = drift();
    let section = |i: usize, level: f32, width: f32| {
        let (x, near, far) = SECTIONS[i];
        let height = match i {
            0 => 0.33,
            1 => 0.81,
            _ => (perch_cap(f64::from(x)).0 as f32 - 0.088).max(0.002),
        };
        let y = if level < 0. { level } else { height * level };
        let lean = (1. - x.abs() / 1.5) * (1. - level) * 0.05;
        [near, far].map(|z| Vec3::new(x + lean, y, z * width))
    };
    let inside = Vec3::new(0., 0.1, 0.);
    for i in 0..SECTIONS.len() - 1 {
        for bed in beds.windows(2) {
            let (y, w, _) = bed[0];
            let (top, width, tone) = bed[1];
            let a = section(i, y, w);
            let b = section(i + 1, y, w);
            let c = section(i + 1, top, width);
            let d = section(i, top, width);
            let colour = Some(tone * 0.62 + 0.045 * (i % 3) as f32);
            for j in 0..2 {
                let centre = ((a[j] + b[j] + c[j] + d[j]) * 0.25).with_z(0.);
                quad(centre, [a[j], b[j], c[j], d[j]], colour);
            }
            if i == 0 {
                quad(inside, [a[0], a[1], d[1], d[0]], colour);
            }
            if i + 2 == SECTIONS.len() {
                quad(inside, [b[0], b[1], c[1], c[0]], colour);
            }
        }
        // The ground renderer fills in the top with the shelf's snow.
        // Turn the two eaves under, leaving the stone visible below.
        let a = rows[i];
        let b = rows[i + 1];
        let lower = section(i, 1., 0.86);
        let next = section(i + 1, 1., 0.86);
        for (j, side) in [(0, 0), (6, 1)] {
            let centre = a[j].with_z(0.);
            quad(centre, [lower[side], a[j], b[j], next[side]], None);
        }
        if i == 0 || i + 2 == SECTIONS.len() {
            let (row, base) = if i == 0 { (a, lower) } else { (b, next) };
            for j in 0..6 {
                let foot = |k| base[0].lerp(base[1], k as f32 / 6.);
                quad(inside, [foot(j), row[j], row[j + 1], foot(j + 1)], None);
            }
        }
    }
}

/// Bake once after settling, in the same order and with the same diagonal
/// and outward winding as the close-up rock mesh.
pub(super) fn facets(t: &Thing, ground: &dyn Fn(f64, f64) -> f64, faces: &mut Vec<[DVec3; 3]>) {
    walls(0, |inside, [a, b, c, d], _| {
        for [a, b, c] in [[a, b, c], [a, c, d]] {
            let out = (b - a).cross(c - a).dot((a + b + c) / 3. - inside) >= 0.;
            let triangle = if out { [a, b, c] } else { [a, c, b] };
            let world = triangle.map(|p| t.point(p.as_dvec3()));
            // A ski can sink through the soft snow over the buried toe.
            // Only exposed panels should stop it like a wall.
            if world.iter().any(|p| p.y >= ground(p.x, p.z)) {
                faces.push(world);
            }
        }
    });
}

// Local coordinates, in units of the model. Interpolate along the same
// diagonal as the woven snow. Keep the smooth toe down the ski line.
pub(super) fn surface(t: &Thing, x: f64, z: f64) -> Option<SurfacePoint> {
    static ROWS: LazyLock<[[DVec3; 7]; SECTIONS.len()]> =
        LazyLock::new(|| drift().map(|row| row.map(|v| v.as_dvec3())));
    let i = ROWS
        .partition_point(|row| row[0].x < x)
        .clamp(1, ROWS.len() - 1);
    let (a, b) = (&ROWS[i - 1], &ROWS[i]);
    let u = ((x - a[0].x) / (b[0].x - a[0].x)).clamp(0., 1.);
    let across = |j: usize| a[j].z + (b[j].z - a[j].z) * u;
    if z < across(0) - 1e-9 || z > across(6) + 1e-9 {
        return None;
    }
    let j = (1..6).find(|&j| z <= across(j)).unwrap_or(6);
    let diagonal = a[j].z + (b[j - 1].z - a[j].z) * u;
    let p = if z <= diagonal { a[j - 1] } else { b[j] };
    let n = (a[j] - p).cross(b[j - 1] - p);
    let (mut dx, dz) = (-n.x / n.y, -n.z / n.y);
    let mut y = p.y + dx * (x - p.x) + dz * (z - p.z);
    if i >= 3 {
        let (height, pitch) = perch_cap(x);
        y += height - (a[3].y + (b[3].y - a[3].y) * u);
        dx += pitch - (b[3].y - a[3].y) / (b[3].x - a[3].x);
    }
    Some(SurfacePoint {
        height: t.position.y - t.sink + y * t.size,
        dhdx: dx * t.front.y + dz * t.front.x,
        dhdz: dz * t.front.y - dx * t.front.x,
    })
}
