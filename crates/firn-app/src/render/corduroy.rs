//! Signed distance across a groomed pass stays fixed to the mountain.
//! A pass up to 75 m from a vertex up to 75 m from the lens can matter.
use glam::{DVec2, Vec4};

pub(super) const CAPACITY: usize = 16;
const REACH: f64 = 150.;
type Leg = [DVec2; 2];

fn distance_squared([a, b]: Leg, eye: DVec2) -> f64 {
    let d = b - a;
    let t = ((eye - a).dot(d) / d.length_squared().max(0.001)).clamp(0., 1.);
    eye.distance_squared(a + d * t)
}

pub(super) fn passes(
    mountain: Option<&firn_world::Mountain>,
    eye: DVec2,
) -> ([Vec4; CAPACITY], f32) {
    let mut lines = [Vec4::ZERO; CAPACITY];
    let Some(mountain) = mountain else {
        return (lines, 0.);
    };
    let mut distance = [REACH * REACH; CAPACITY];
    for pair @ [a, b] in mountain.grooming_passes() {
        let r = distance_squared(pair, eye);
        if r >= distance[CAPACITY - 1] || a == b {
            continue;
        }
        let d = b - a;
        let line = Vec4::new(a.x as f32, a.y as f32, d.x as f32, d.y as f32);
        // Several descents can share the same finish.
        let i = distance.partition_point(|&v| v < r);
        if lines[i..].contains(&line) {
            continue;
        }
        distance[i..].rotate_right(1);
        lines[i..].rotate_right(1);
        distance[i] = r;
        lines[i] = line;
    }
    // Within 12 m of the lens, a candidate more than 24 m farther
    // than the closest pass cannot win. Most vertices are this close.
    let near = (distance[0].sqrt() + 24.01).min(REACH);
    let count = distance.partition_point(|&r| r < near * near);
    (lines, count as f32)
}

#[test]
fn the_same_two_passes_cover_both_sides_of_the_daybreak_bend() {
    let hill = firn_world::home().as_ref();
    let before = DVec2::new(4716.878, 2326.941);
    let after = DVec2::new(4717.241, 2327.345);
    let (a, na) = passes(Some(hill), before);
    let (b, nb) = passes(Some(hill), after);
    assert_ne!(hill.grain(before.x, before.y), hill.grain(after.x, after.y));
    assert!(na >= 2. && nb >= 2.);
    assert_eq!(a[0], Vec4::new(4608., 2192., 104., 140.));
    assert_eq!(b[0], Vec4::new(4712., 2332., 150., 138.));
    assert_eq!([a[0], a[1]], [b[1], b[0]]);
    assert_eq!(passes(None, before), ([Vec4::ZERO; CAPACITY], 0.));
}

#[test]
fn all_passes_that_can_reach_a_visible_vertex_fit_together() {
    // Bound a square by its circumscribed circle. Split only where
    // that overestimate could hide a crowded junction.
    fn check(legs: &[Leg], centre: DVec2, half: f64) {
        let limit = (REACH + half * std::f64::consts::SQRT_2).powi(2);
        let near: Vec<_> = legs
            .iter()
            .copied()
            .filter(|&line| distance_squared(line, centre) <= limit)
            .collect();
        if near.len() <= CAPACITY {
            return;
        }
        assert!(half > 0.01, "{} passes near {centre}", near.len());
        for dx in [-0.5, 0.5] {
            for dz in [-0.5, 0.5] {
                check(&near, centre + DVec2::new(dx, dz) * half, half * 0.5);
            }
        }
    }
    for hill in std::iter::once(firn_world::home()).chain(firn_world::other_mountains()) {
        let mut legs = vec![];
        for leg in hill.grooming_passes() {
            if !legs.contains(&leg) {
                legs.push(leg);
            }
        }
        let half = hill.size as f64 * 0.5;
        check(&legs, DVec2::splat(half), half);
    }
}
