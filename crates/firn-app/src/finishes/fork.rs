//! Soft route markers for the blind turns on Horseshoe. Like the course
//! pennants, they carry no solid geometry into the ski or crash simulation.
use super::*;
use firn_sim::terrain::Terrain;

const EAST: Colour = [0.025, 0.19, 0.49, -0.12];
const WEST: Colour = [0.82, 0.14, 0.025, -0.12];
const WHITE: Colour = [0.97, 0.98, 1., -0.34];

const RIM: Colour = [0.012, 0.32, 0.22, -0.12];

struct Arm {
    name: &'static str,
    arrow: f64,
    color: Colour,
    // Two flag feet on the shoulders, in metres east and south.
    feet: [(f64, f64); 2],
}

pub(super) fn directions(d: &Device, world: &firn_world::World) -> [BuiltPortal; 6] {
    [
        rib(d, world),
        east_bowl(d, world),
        // Looking south, east is on the skier's left.
        junction(
            d,
            world,
            (2742., 1498.),
            (-1., 0.36),
            &[
                Arm {
                    name: "SOUNDING",
                    arrow: -1.,
                    color: EAST,
                    feet: [(2709., 1674.), (2735., 1674.)],
                },
                Arm {
                    name: "KEEL",
                    arrow: 1.,
                    color: WEST,
                    feet: [(2641., 1674.), (2667., 1674.)],
                },
            ],
            true,
        ),
        junction(
            d,
            world,
            (2666., 1102.),
            (-1., 0.12),
            &[
                Arm {
                    name: "DROP",
                    arrow: 0.,
                    color: WEST,
                    feet: [(2647., 1258.), (2665., 1258.)],
                },
                Arm {
                    name: "BYPASS",
                    arrow: 1.,
                    color: RIM,
                    feet: [(2609., 1268.), (2625., 1274.)],
                },
            ],
            false,
        ),
        junction(
            d,
            world,
            (2858., 454.),
            (-0.61, 0.79),
            &[
                Arm {
                    name: "EAST RIM",
                    arrow: -1.,
                    color: RIM,
                    feet: [(2965., 508.), (2971., 526.)],
                },
                Arm {
                    name: "ANCHOR",
                    arrow: 0.,
                    color: EAST,
                    feet: [(2992., 533.), (2986., 556.)],
                },
                Arm {
                    name: "BOWLINE",
                    arrow: 1.,
                    color: WEST,
                    feet: [(2955., 551.), (2941., 561.)],
                },
            ],
            false,
        ),
        junction(
            d,
            world,
            (3399., 716.),
            (-0.79, 0.61),
            &[
                Arm {
                    name: "ANCHOR",
                    arrow: 0.,
                    color: EAST,
                    feet: [(3455., 839.), (3478., 834.)],
                },
                Arm {
                    name: "BOWLINE",
                    arrow: 1.,
                    color: WEST,
                    feet: [(3434., 804.), (3447., 816.)],
                },
            ],
            false,
        ),
    ]
}

fn junction(
    d: &Device,
    world: &firn_world::World,
    site: (f64, f64),
    axis: (f64, f64),
    arms: &[Arm],
    rope: bool,
) -> BuiltPortal {
    let at = |x, z| DVec3::new(x, world.height(x, z), z);
    let board = at(site.0, site.1);
    let home = board.midpoint(at(arms[0].feet[0].0, arms[0].feet[0].1));
    let mut k = PortalKit::new(home);
    let up = DVec3::Y;
    let right = DVec3::new(axis.0, 0., axis.1).normalize();
    let top = 2.35 + 2.6 * arms.len() as f64;
    for sign in [-1., 1.] {
        let p = board + right * sign * 4.6;
        k.beam(
            at(p.x, p.z) - up,
            p + up * top,
            0.14,
            0.14,
            TIMBER,
            PropMat::Timber,
        );
    }
    let mut flags = Vec::new();
    for (i, arm) in arms.iter().enumerate() {
        let color = arm.color;
        panel(
            &mut k,
            board + up * (top - 1.3 - 2.6 * i as f64),
            right,
            arm.name,
            Some(arm.arrow),
            color,
        );
        for (j, &(x, z)) in arm.feet.iter().enumerate() {
            let p = at(x, z);
            let other = arm.feet[1 - j];
            let across = DVec3::new(other.0 - x, 0., other.1 - z).normalize();
            k.tube(p - up, p + up * 15.75, 0.21, 0.14, 8, SLATE, PropMat::Plain);
            for j in [2., 6., 10., 15.75] {
                k.tube(
                    p + up * (j - 1.05),
                    p + up * j,
                    0.235,
                    0.235,
                    8,
                    color,
                    PropMat::Plain,
                );
            }
            flags.push(PennantSpec {
                anchor: p + up * 12.9,
                hoist_bot: k.local(p + up * 10.35),
                hoist_top: k.local(p + up * 15.45),
                pole_r: 0.18,
                length: 6.6,
                rest_dir: across.as_vec3(),
                shape: PennantShape::Blaze,
                pattern: PennantPattern::TriBand {
                    outer: color,
                    center: WHITE,
                },
                seed: 57 + flags.len() as u32 * 13,
                truss: None,
            });
        }
    }
    // The rope guards the nose between the routes. Both turns pass outside it.
    if rope {
        let mut last = None;
        for i in 0..=12 {
            let p = at(2676. + 2. * f64::from(i), 1662.);
            let sag = f64::from(i % 6 - 3).powi(2) * 0.05;
            let q = p + up * (1.55 + sag);
            if i % 6 == 0 {
                k.tube(
                    p - up * 0.5,
                    p + up * 2.35,
                    0.12,
                    0.1,
                    6,
                    CRIMSON,
                    PropMat::Plain,
                );
            }
            if let Some(a) = last {
                k.tube(a, q, 0.055, 0.055, 5, SLATE, PropMat::Plain);
                let t = q - DVec3::X * 0.7;
                k.sheet(
                    [
                        t,
                        t - DVec3::X * 0.8,
                        t - DVec3::X * 0.63 - up * 0.7,
                        t - DVec3::X * 0.17 - up * 0.7,
                    ],
                    OCHRE,
                );
            }
            last = Some(q);
        }
    }
    BuiltPortal::upload(
        d,
        usize::MAX,
        home,
        168.,
        (k.mesh, PropMesh::default(), flags, vec![]),
    )
}

fn crowbar_gap(d: &Device, world: &firn_world::World) -> BuiltPortal {
    let home = DVec3::new(527., world.height(527., 1103.), 1103.);
    let mut k = PortalKit::new(home);
    let mut flags = Vec::new();
    // The near pennant stays below the far one in the view from Pry.
    for (x, z, dir, height, length) in [(520., 1112.5, 1., 3.6, 1.5), (536., 1114.5, -1., 5.4, 2.4)]
    {
        let p = DVec3::new(x, world.height(x, z), z);
        let top = p + DVec3::Y * height;
        k.tube(p - DVec3::Y, top, 0.1, 0.07, 8, EAST, PropMat::Plain);
        flags.push(PennantSpec {
            anchor: top - DVec3::Y,
            hoist_bot: k.local(top - DVec3::Y * 2.1),
            hoist_top: k.local(top - DVec3::Y * 0.1),
            pole_r: 0.08,
            length,
            rest_dir: glam::Vec3::X * dir,
            shape: PennantShape::Blaze,
            pattern: PennantPattern::TriBand {
                outer: EAST,
                center: WHITE,
            },
            seed: 71 + flags.len() as u32,
            truss: None,
        });
    }
    BuiltPortal::upload(
        d,
        usize::MAX,
        home,
        22.,
        (k.mesh, PropMesh::default(), flags, vec![]),
    )
}

// The pace is for the first lip. The two longer landings take the
// extra speed carried through the bottom of each transition.
pub(super) fn park_boards(d: &Device, world: &firn_world::World) -> [BuiltPortal; 9] {
    let board = |(x, z), right: DVec3, rows: &[(f64, &str, Option<f64>, Colour)]| {
        let base = DVec3::new(x, world.height(x, z), z);
        let right = right.normalize();
        let mut k = PortalKit::new(base);
        for side in [-4.6, 4.6] {
            let p = base + right * side;
            k.beam(
                p.with_y(world.height(p.x, p.z) - 0.8),
                p + DVec3::Y * (rows[0].0 + 1.3),
                0.14,
                0.14,
                TIMBER,
                PropMat::Timber,
            );
        }
        for &(h, text, dir, color) in rows {
            panel(&mut k, base + DVec3::Y * h, right, text, dir, color);
        }
        BuiltPortal::upload(
            d,
            usize::MAX,
            base,
            18.,
            (k.mesh, PropMesh::default(), vec![], vec![]),
        )
    };
    [
        crowbar_gap(d, world),
        board(
            (540., 1125.),
            DVec3::new(-0.08, 0., 1.),
            &[
                (8.3, "BIG AIR", Some(-1.), EAST),
                (5.7, "PRY", Some(0.), WEST),
            ],
        ),
        board(
            (452., 1142.),
            DVec3::new(-1., 0., 0.22),
            &[
                (8.3, "BIG AIR", Some(0.), EAST),
                (5.7, "55-70 MPH", None, SLATE),
                (3.1, "BYPASS", Some(1.), RIM),
            ],
        ),
        board(
            (416., 1970.),
            DVec3::new(-1., 0., -0.04),
            &[
                (5.7, "SWITCHYARD", Some(-1.), RIM),
                (3.1, "CHAIR", Some(1.), EAST),
            ],
        ),
        guard(d, world),
        // Warn skiers approaching the shared landing on Small from
        // both sides, clear of the turn and the log.
        board(
            (624., 2224.),
            DVec3::new(-1., 0., 0.6),
            &[(5.1, "SLOW", None, WEST)],
        ),
        board(
            (642., 2385.),
            DVec3::new(-0.08, 0., 1.),
            &[(5.1, "SLOW", None, WEST)],
        ),
        board(
            (219., 2389.),
            DVec3::new(0.23, 0., 1.),
            &[
                (8.3, "SMALL", Some(-1.), RIM),
                (5.7, "MEDIUM", Some(0.), EAST),
                (3.1, "LARGE", Some(1.), WEST),
            ],
        ),
        board(
            (217., 2229.),
            DVec3::new(0.36, 0., 1.),
            &[
                (5.7, "FLATS", Some(0.), RIM),
                (3.1, "CHAIR", Some(-1.), EAST),
            ],
        ),
    ]
}

// A wide lens bends each vertex before the triangles are drawn. A coarse
// backing behind a finer sheet can then cut through the paint. Give the
// board a single painted front and keep the cells small beside the letters.
fn board(k: &mut PortalKit, centre: DVec3, right: DVec3, paint: Colour) {
    let up = DVec3::Y;
    let normal = right.cross(up);
    let mut face = |q: [DVec3; 4], axis: DVec3, c| {
        let local = q.map(|p| k.local(p));
        k.quad_mat(local, axis.as_vec3(), c, [0.95; 4], PropMat::Plain);
    };
    let cuts = |span: f64, inside: f64, count: usize| {
        let mut points = vec![-span];
        points.extend((0..=count).map(|i| inside * (2. * i as f64 / count as f64 - 1.)));
        points.push(span);
        points
    };
    let xs = cuts(6.2, 6.15, 31);
    let ys = cuts(1.22, 1.18, 6);
    for (i, x) in xs.windows(2).enumerate() {
        for (j, y) in ys.windows(2).enumerate() {
            let edge = [j == 0, i + 2 == xs.len(), j + 2 == ys.len(), i == 0];
            let colour = if edge.contains(&true) { SLATE } else { paint };
            let corners = |d: f64| {
                [(0, 0), (1, 0), (1, 1), (0, 1)]
                    .map(|(a, b)| centre + right * x[a] + up * y[b] + normal * d)
            };
            let f = corners(0.21);
            let b = corners(-0.21);
            face(f, normal, colour);
            face([b[1], b[0], b[3], b[2]], -normal, SLATE);
            for (side, axis) in [-up, right, up, -right].into_iter().enumerate() {
                if edge[side] {
                    let next = (side + 1) % 4;
                    face([b[side], b[next], f[next], f[side]], axis, SLATE);
                }
            }
        }
    }
}

fn panel(
    k: &mut PortalKit,
    centre: DVec3,
    right: DVec3,
    name: &str,
    arrow: Option<f64>,
    color: Colour,
) {
    use crate::ui::theme::{glyph_segments, glyph_width};
    let normal = right.cross(DVec3::Y);
    let point = |x: f64, y: f64| centre + right * x + DVec3::Y * y + normal * 0.21;
    board(k, centre, right, color);
    let mut stroke = |a: DVec3, b: DVec3, r: f64| {
        let along = (b - a).normalize() * r * 0.64;
        let off = normal.cross((b - a).normalize()) * r;
        let corners = [
            a - along - off,
            b + along - off,
            b + along + off,
            a - along + off,
        ]
        .map(|p| k.local(p + normal * 0.06));
        k.quad_mat_ex(
            corners,
            normal.as_vec3(),
            WHITE,
            [0.95; 4],
            PropMat::Plain,
            false,
            0.35,
        );
    };
    let sign = arrow.map_or(0., |dir| if dir == 0. { 1. } else { dir });
    if let Some(dir) = arrow {
        if dir == 0. {
            stroke(point(4.48, -0.8), point(4.48, 0.8), 0.16);
            for x in [-0.66, 0.66] {
                stroke(point(4.48 + x, 0.16), point(4.48, 0.84), 0.16);
            }
        } else {
            stroke(point(3.59 * dir, 0.), point(5.44 * dir, 0.), 0.16);
            for y in [-0.69, 0.69] {
                stroke(point(4.84 * dir, y), point(5.49 * dir, 0.), 0.16);
            }
        }
    }
    let size = if name.len() > 9 {
        1.0
    } else if arrow.is_none() {
        1.20
    } else {
        1.37
    };
    let advance = |ch| size * (f64::from(glyph_width(ch)) + 0.215);
    let mut x = -sign * 1.18 - 0.5 * (name.chars().map(advance).sum::<f64>() - size * 0.215);
    for letter in name.chars() {
        let width = f64::from(glyph_width(letter)) * size;
        let pen = |(u, v): (f32, f32)| point(x + width * f64::from(u), size * (0.5 - f64::from(v)));
        let segments = match letter {
            '5' => &[
                ((0.9, 0.), (0.1, 0.)),
                ((0.1, 0.), (0.1, 0.47)),
                ((0.1, 0.47), (0.88, 0.47)),
                ((0.88, 0.47), (0.88, 1.)),
                ((0.88, 1.), (0.1, 1.)),
            ][..],
            '7' => &[((0.08, 0.), (0.9, 0.)), ((0.9, 0.), (0.32, 1.))][..],
            _ => glyph_segments(letter),
        };
        for &(a, b) in segments {
            stroke(pen(a), pen(b), 0.116);
        }
        x += advance(letter);
    }
}

// The safety net follows the same survey as the collision barrier.
fn guard(d: &Device, world: &firn_world::World) -> BuiltPortal {
    let at = |x, z| DVec3::new(x, world.height(x, z), z);
    let home = at(436., 2137.);
    let up = DVec3::Y;
    let mut k = PortalKit::new(home);
    let mut flags = Vec::new();
    let mut last = None;
    for (i, p) in world.switchyard_fence().into_iter().enumerate() {
        if i % 2 == 0 {
            let tall = i % 4 == 0;
            k.tube(
                p - up * 0.5,
                p + up * if tall { 6.8 } else { 4.0 },
                0.095,
                0.08,
                6,
                SLATE,
                PropMat::Plain,
            );
            if tall {
                flags.push(PennantSpec {
                    anchor: p + up * 5.5,
                    hoist_bot: k.local(p + up * 4.3),
                    hoist_top: k.local(p + up * 6.7),
                    pole_r: 0.09,
                    length: 2.8,
                    rest_dir: DVec3::new(p.z - 2070., 0., 506. - p.x)
                        .normalize()
                        .as_vec3(),
                    shape: PennantShape::Blaze,
                    pattern: PennantPattern::TriBand {
                        outer: WEST,
                        center: WHITE,
                    },
                    seed: 157 + i as u32,
                    truss: None,
                });
            }
        }
        if let Some(q) = last {
            for h in [0.32, 1.1, 1.88, 2.66, 3.44] {
                k.sheet(
                    [
                        q + up * h,
                        p + up * h,
                        p + up * (h + 0.42),
                        q + up * (h + 0.42),
                    ],
                    WEST,
                );
            }
        }
        last = Some(p);
    }
    BuiltPortal::upload(
        d,
        usize::MAX,
        home,
        80.,
        (k.mesh, PropMesh::default(), flags, vec![]),
    )
}

// The steep dividing face is hidden from the Sounding side. Stop the
// warning line where it drops below eight metres and the lanes merge.
fn rib(d: &Device, world: &firn_world::World) -> BuiltPortal {
    // Follow the actual crest. A fixed x can put poles on the blind
    // side when the rib turns away from the run.
    let at = |z| {
        let x = (2684..=2698)
            .step_by(2)
            .map(f64::from)
            .max_by(|a, b| world.height(*a, z).total_cmp(&world.height(*b, z)))
            .unwrap();
        DVec3::new(x, world.height(x, z), z)
    };
    warning(d, 108, |i| at(1184. + 3. * f64::from(i)))
}

// A skier running wide at the long right bend can drop into the
// enclosed powder bowl before the far wall comes into view.
fn east_bowl(d: &Device, world: &firn_world::World) -> BuiltPortal {
    let edge: [(f64, f64); 12] = [
        (3070., 2010.),
        (3060., 2040.),
        (3040., 2100.),
        (3032., 2140.),
        (3032., 2170.),
        (3044., 2200.),
        (3058., 2230.),
        (3080., 2260.),
        (3106., 2290.),
        (3140., 2314.),
        (3180., 2332.),
        (3220., 2345.),
    ];
    let mut points = Vec::new();
    for pair in edge.windows(2) {
        let ((x, z), (u, v)) = (pair[0], pair[1]);
        let steps = 4 * ((u - x).hypot(v - z) / 12.).round() as usize;
        for i in 0..steps {
            let t = i as f64 / steps as f64;
            let (x, z) = (x + (u - x) * t, z + (v - z) * t);
            points.push(DVec3::new(x, world.height(x, z), z));
        }
    }
    let (x, z) = edge[edge.len() - 1];
    points.push(DVec3::new(x, world.height(x, z), z));
    warning(d, points.len() as u32 - 1, |i| points[i as usize])
}

fn warning(d: &Device, count: u32, at: impl Fn(u32) -> DVec3) -> BuiltPortal {
    let home = at(count / 2);
    let radius = home.distance(at(0)).max(home.distance(at(count))) + 12.;
    let up = DVec3::Y;
    let mut k = PortalKit::new(home);
    let mut flags = Vec::new();
    let mut last = None;
    for i in 0..=count {
        let p = at(i);
        if i % 4 == 0 {
            k.tube(
                p - up * 0.5,
                p + up * 4.6,
                0.095,
                0.08,
                6,
                WEST,
                PropMat::Plain,
            );
            k.tube(
                p + up * 2.,
                p + up * 2.5,
                0.1,
                0.1,
                6,
                WHITE,
                PropMat::Plain,
            );
            if i % 8 == 0 {
                flags.push(PennantSpec {
                    anchor: p + up * 3.6,
                    hoist_bot: k.local(p + up * 2.7),
                    hoist_top: k.local(p + up * 4.5),
                    pole_r: 0.09,
                    length: 2.6,
                    rest_dir: glam::Vec3::Z,
                    shape: PennantShape::Blaze,
                    pattern: PennantPattern::TriBand {
                        outer: WEST,
                        center: WHITE,
                    },
                    seed: 417 + i,
                    truss: None,
                });
            }
        }
        let q = p + up * (1.35 + 0.075 * (f64::from(i % 4) - 2.).powi(2));
        if let Some(prev) = last {
            k.tube(prev, q, 0.065, 0.065, 5, SLATE, PropMat::Plain);
        }
        last = Some(q);
    }
    BuiltPortal::upload(
        d,
        usize::MAX,
        home,
        radius as f32,
        (k.mesh, PropMesh::default(), flags, vec![]),
    )
}
