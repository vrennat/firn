//! What the glass in front of the camera does: how much it sees, and how much
//! it bends straight lines. `lens.wgsl` draws with the same formulas.

use glam::{DVec2, Vec4};
use serde::{Deserialize, Serialize};

/// The widest angle from the middle to a corner that is drawn, as a tangent.
const CORNER: f64 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lens {
    /// From the top to the bottom of the picture, degrees.
    pub fov: f64,
    /// Added at full speed, degrees.
    pub widen: f64,
    /// 0 keeps lines straight, 1 is a fisheye that keeps small shapes.
    pub bend: f64,
}

/// How far from the middle a ray lands that leaves the straight ahead by the
/// tangent `r`. This is the picture seen from `bend` behind the middle of a
/// sphere: 0 gives the usual straight picture, 1 the stereographic one.
fn squeeze(r: f64, bend: f64) -> f64 {
    r * (1.0 + bend) / (bend * (1.0 + r * r).sqrt() + 1.0)
}

/// Distance from the middle to the top edge at 1 m, and the bend that fits the
/// shape of the window. Very wide windows bend less, or their corners would
/// look behind the camera.
pub fn edge(fov: f64, bend: f64, aspect: f64) -> (f64, f64) {
    let top = (fov.to_radians() * 0.5).tan();
    // The bend that puts `CORNER` just into the corner: squeeze(top) * across there is
    // squeeze(CORNER). It has to follow the field of view evenly, which changes with speed.
    let corner = top * aspect.hypot(1.0);
    let far = |r: f64| (1.0 + r * r).sqrt();
    let least = corner * far(CORNER) - CORNER * far(top);
    let most = if least > 0.0 {
        ((CORNER - corner) / least).max(0.0)
    } else {
        1.0
    };
    let bend = bend.clamp(0.0, 1.0).min(most);
    (squeeze(top, bend), bend)
}

/// The numbers `lens.wgsl` wants.
pub fn uniform(fov: f64, bend: f64, aspect: f64) -> Vec4 {
    let (half, bend) = edge(fov, bend, aspect);
    if bend == 0.0 {
        return Vec4::ZERO;
    }
    let corner = half * aspect.hypot(1.0) / (1.0 + bend);
    let q = corner * corner;
    let far = 1.0 + bend * (1.0 + q * (1.0 - bend * bend)).sqrt();
    let least = (1.0 - q * bend * bend) * (1.0 + bend) / far;
    glam::DVec4::new(bend, half * aspect, half, 0.8 * least).as_vec4()
}

/// Moves a point of the straight picture, -1 to 1, to its place on the bent one.
pub fn place(at: DVec2, lens: Vec4) -> DVec2 {
    let lens = lens.as_dvec4();
    if lens.x == 0.0 {
        return at;
    }
    let r = (at * DVec2::new(lens.y, lens.z)).length();
    at * (squeeze(r, lens.x) / r.max(1e-9)).max(lens.w)
}

/// How much wider a straight picture must be to hold everything in the bent one.
pub fn cover(lens: Vec4) -> f32 {
    if lens.x == 0.0 { 1.0 } else { 0.8 / lens.w }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_edges_of_the_picture_stay_where_the_field_of_view_puts_them() {
        for aspect in [1.0, 1.54, 1.78, 2.4] {
            for fov in [42.0, 70.0, 95.0, 115.0] {
                for bend in [0.0, 0.3, 0.6, 1.0] {
                    let lens = uniform(fov, bend, aspect);
                    let (half, _) = edge(fov, bend, aspect);
                    let top = (fov.to_radians() * 0.5).tan() / half;
                    let y = place(DVec2::new(0.0, top), lens).y;
                    assert!((y - 1.0).abs() < 1e-5, "{aspect} {fov} {bend}: {y}");
                    // Everything drawn is inside the straight picture used to
                    // leave out trees that cannot be seen.
                    let wide = f64::from(cover(lens));
                    let corner = place(DVec2::splat(wide), lens);
                    assert!(corner.min_element() > 0.999, "{aspect} {fov} {bend}");
                }
            }
            // The lens opens with speed. Nothing jumps across the picture on the way.
            let spot = |fov: f64| {
                let (half, bend) = edge(fov, 0.8, aspect);
                squeeze(1.5, bend) / half
            };
            for tenth in 600..1150 {
                let fov = f64::from(tenth) * 0.1;
                let step = (spot(fov + 0.1) - spot(fov)).abs();
                assert!(step < 0.005, "{aspect} at {fov}: {step}");
            }
        }
    }

    #[test]
    fn a_bent_picture_never_folds_over() {
        for bend in [0.2, 0.6, 1.0] {
            let lens = uniform(95.0, bend, 1.54);
            let mut last = 0.0;
            for i in 1..4000 {
                let x = place(DVec2::new(f64::from(i) * 0.02, 0.0), lens).x;
                assert!(x > last, "{bend} at {i}");
                last = x;
            }
        }
    }

    /// A shader that turns a place into a spot on the picture by itself draws
    /// beside everything else as soon as the lens bends.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn every_shader_draws_through_the_lens() {
        fn scan(dir: &std::path::Path, found: &mut Vec<String>) -> usize {
            let mut files = 0;
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    files += scan(&path, found);
                } else if path.extension().is_some_and(|e| e == "wgsl") {
                    files += 1;
                    for (i, line) in std::fs::read_to_string(&path).unwrap().lines().enumerate() {
                        let plain = line.replace(' ', "");
                        if plain.contains("frame.vp*") {
                            found.push(format!(
                                "{}:{}",
                                path.file_name().unwrap().display(),
                                i + 1
                            ));
                        }
                    }
                }
            }
            files
        }
        let mut found = Vec::new();
        let files = scan(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src")),
            &mut found,
        );
        assert!(files > 8);
        assert_eq!(found.len(), 1, "write onScreen(p) instead: {found:?}");
        assert!(found[0].starts_with("light.wgsl"));
    }
}
