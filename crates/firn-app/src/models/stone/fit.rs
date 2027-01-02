//! Check the exposed stone and ice at riding scale. The slope buries
//! different parts of the foot on each placement.
use super::super::{scenery, shapes};
use firn_world::scenery::{Model, Solid};
use glam::Vec3;

/// Oriented crossings along +X. Several solid pieces may contain p.
fn inside(p: Vec3, faces: &[[Vec3; 3]]) -> bool {
    let mut crossings = 0;
    for &[a, b, c] in faces {
        let u = b - a;
        let v = c - a;
        let n = u.cross(v);
        let w = p - a;
        if n.x == 0. || w.dot(n) * n.x >= 0. {
            continue;
        }
        let s = w.cross(v).x / n.x;
        let t = u.cross(w).x / n.x;
        if s >= 0. && t >= 0. && s + t <= 1. {
            crossings += if n.x > 0. { 1 } else { -1 };
        }
    }
    crossings != 0
}

#[test]
fn springs_fit_their_contacts() {
    for (model, size) in [(Model::Icefall, 26.), (Model::Serac, 14.)] {
        for shape in 0..shapes(model) {
            let mesh = scenery(model, shape, 0);
            let faces: Vec<_> = mesh
                .indices
                .as_chunks::<3>()
                .0
                .iter()
                .map(|f| f.map(|i| Vec3::from(mesh.vertices[i as usize].position)))
                .collect();
            let balls: Vec<_> = model
                .solids()
                .iter()
                .copied()
                .chain(model.serac_toe(shape as u32))
                .map(|s| {
                    let Solid::Ball(x, y, z, r) = s else {
                        unreachable!()
                    };
                    (Vec3::new(x as f32, y as f32, z as f32), r as f32)
                })
                .collect();
            assert!(balls.len() <= 10);
            if model == Model::Icefall {
                // The widest part determines how far every obstacle query searches.
                assert!(balls.iter().all(|&(_, r)| r <= 0.4));
                for (&(cap, r), &(base, s)) in balls[..3].iter().zip(&balls[3..]) {
                    assert_eq!(cap.with_y(0.), base.with_y(0.));
                    assert!(r <= s && cap.distance(base) < r + s);
                }
                // Both tiers overlap across the gaps between streams.
                for tier in [&balls[..3], &balls[3..6]] {
                    for pair in tier.windows(2) {
                        let [(a, r), (b, s)] = [pair[0], pair[1]];
                        assert!(a.distance(b) < r + s);
                    }
                }
            }
            let distance = |p: Vec3| {
                balls
                    .iter()
                    .map(|(c, r)| p.distance(*c) - r)
                    .fold(f32::INFINITY, f32::min)
            };
            let mut skin = vec![];
            for &[a, b, c] in &faces {
                let n = (a.distance(b).max(a.distance(c)) / 0.03).ceil().max(1.) as usize;
                for i in 0..n {
                    for j in 0..n - i {
                        let at = |k: usize| (k as f32 + 0.33) / n as f32;
                        let p = a + (b - a) * at(i) + (c - a) * at(j);
                        if p.y >= 0.05 {
                            assert!(
                                distance(p) * size <= 1.7,
                                "{model:?} {shape} open at {p:?}, {} m",
                                distance(p) * size
                            );
                        }
                        skin.push(p);
                    }
                }
            }
            // Equal-area spiral. Only the outside of the union stops a skier.
            for &(c, r) in &balls {
                for i in 0..128 {
                    let y = 1. - (i as f32 + 0.5) / 64.;
                    let (sin, cos) = (i as f32 * 2.399_963).sin_cos();
                    let p = c + (Vec3::new(cos, 0., sin) * (1. - y * y).sqrt() + Vec3::Y * y) * r;
                    if p.y < 0.05 || distance(p) < -1e-4 {
                        continue;
                    }
                    assert!(
                        skin.iter()
                            .any(|q| q.distance_squared(p) <= (1.5 / size).powi(2))
                            || inside(p, &faces),
                        "{model:?} {shape} invisible wall at {p:?}"
                    );
                }
            }
        }
    }
}
