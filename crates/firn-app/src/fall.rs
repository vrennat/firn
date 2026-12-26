//! Where somebody in the air comes down. The drawn skier and the camera both get
//! ready for it.

use glam::DVec3;

/// Where and when a flight ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touchdown {
    /// Seconds from now.
    pub secs: f64,
    pub place: DVec3,
}

/// How far to look ahead at once, s. A ridge narrower than that can be missed.
const STRIDE: f64 = 0.3;
/// Closer to the ground than this is down, m.
const NEAR: f64 = 0.03;

/// Upright on the ground at `p`.
pub fn normal(ground: &dyn Fn(f64, f64) -> f64, p: DVec3) -> DVec3 {
    let rise = |x: f64, z: f64| ground(p.x - x, p.z - z) - ground(p.x + x, p.z + z);
    DVec3::new(rise(0.2, 0.), 0.4, rise(0., 0.2)).normalize()
}

/// The end of a flight from `p` with velocity `v`, pulled along by `pull`,
/// m/s². None when it lasts longer than `most` seconds.
pub fn touchdown(
    p: DVec3,
    v: DVec3,
    pull: DVec3,
    ground: &dyn Fn(f64, f64) -> f64,
    most: f64,
) -> Option<Touchdown> {
    let at = |t: f64| p + v * t + pull * (0.5 * t * t);
    let clear = |t: f64| {
        let q = at(t);
        q.y - ground(q.x, q.z)
    };
    // Beside a steep wall the snow is near, and still far below.
    let down = |t: f64, gap: f64| gap < NEAR || gap < 1. && gap * normal(ground, at(t)).y < NEAR;
    let (mut t, mut gap) = (0., clear(0.));
    while !down(t, gap) {
        if t >= most {
            return None;
        }
        // No ground rises faster than about 60 degrees for long.
        let speed = (v + pull * t).length();
        let next = t + (gap / (1.5 * speed + 2.)).clamp(0.02, STRIDE);
        let now = clear(next);
        if now < 0. {
            let secs = t + (next - t) * gap / (gap - now);
            let place = at(secs);
            return Some(Touchdown { secs, place });
        }
        (t, gap) = (next, now);
    }
    Some(Touchdown {
        secs: t,
        place: at(t),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const G: DVec3 = DVec3::new(0., -9.81, 0.);

    #[test]
    fn a_flight_ends_where_it_meets_the_slope() {
        // Straight out from a cliff onto a slope of 30 degrees.
        let ground = |_: f64, z: f64| -8. - z * 30_f64.to_radians().tan();
        let v = DVec3::new(0., 2., 14.);
        let end = touchdown(DVec3::ZERO, v, G, &ground, 8.).unwrap();
        assert!((end.place.y - ground(end.place.x, end.place.z)).abs() < 0.05);
        // -8 - 8.083 t = 2 t - 4.905 t^2
        let exact = (10.083 + (10.083_f64.powi(2) + 4. * 4.905 * 8.).sqrt()) / 9.81;
        assert!((end.secs - exact).abs() < 0.01, "{} {exact}", end.secs);
        assert_eq!(touchdown(DVec3::ZERO, v, G, &ground, 1.), None);
        assert_eq!(touchdown(v * 0., v, G, &|_, _| 0., 1.).unwrap().secs, 0.);
    }

    #[test]
    fn a_skier_who_slides_down_a_wall_is_down() {
        // 80 degrees steep, and the skis 1 cm off it.
        let steep = 80_f64.to_radians();
        let ground = |x: f64, _: f64| x * steep.tan();
        let off = DVec3::new(0., 0.01 / steep.cos(), 0.);
        let along = DVec3::new(-steep.cos(), -steep.sin(), 0.) * 8.;
        assert_eq!(touchdown(off, along, G, &ground, 3.).unwrap().secs, 0.);
        assert!((normal(&ground, off).y - steep.cos()).abs() < 1e-9);
    }

    #[test]
    fn it_looks_no_more_often_than_it_must() {
        let looks = std::cell::Cell::new(0);
        let ground = |_: f64, z: f64| {
            looks.set(looks.get() + 1);
            -30. - 0.6 * z
        };
        touchdown(DVec3::ZERO, DVec3::new(0., 3., 25.), G, &ground, 8.).unwrap();
        assert!(looks.get() < 45, "{} looks", looks.get());
    }
}
