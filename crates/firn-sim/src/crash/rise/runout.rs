//! Clearance for rolling away after a get-up. Check the ski line on
//! both sides of the boots, and the width of the gap between obstacles.
use crate::{math::closest, terrain::Terrain};
use glam::DVec3;

pub(super) fn clear(terrain: &dyn Terrain, start: DVec3, way: DVec3) -> bool {
    let flat = |p: DVec3| p.with_y(0.);
    let path = [flat(start), flat(start) + way * 12.];
    for rail in &terrain.rails()[terrain.rails_near(start)] {
        let (centre, radius) = rail.ball();
        if flat(centre - start).length() > radius + 13. {
            continue;
        }
        // A broad box or table has no centre beam between its supports.
        if !rail.has_beam() {
            let mut s = 0.;
            while s <= rail.length() {
                let point = flat(rail.at(s).p) - path[0];
                if (point - way * point.dot(way).clamp(0., 12.)).length() < rail.half() + 1. {
                    return false;
                }
                s += 0.4;
            }
        }
        for &(axis, r) in &rail.bars {
            let bar = axis.map(flat);
            let (a, b) = closest(path, bar);
            if path[0].lerp(path[1], a).distance(bar[0].lerp(bar[1], b)) < r + 0.8 {
                return false;
            }
        }
    }
    let bounds = terrain.bounds();
    let side = way.cross(DVec3::Y);
    for offset in [-0.4, 0., 0.4] {
        let from = start + side * offset;
        let mut y = terrain.height(from.x, from.z);
        for i in 1..=24 {
            let p = from + way * (0.5 * f64::from(i));
            if !bounds.contains(p.x, p.z) {
                return false;
            }
            let ground = terrain.surface(p.x, p.z);
            // Do not roll over a lip, up a bank or onto a cliff face.
            if y - ground.height > 0.75 || ground.height - y > 0.15 || ground.normal().y < 0.55 {
                return false;
            }
            y = ground.height;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        grind::{Leg, LipPlan, Plan, Rail, Style},
        snow::{ContactProfile, SnowPreset, SurfaceDesc},
        terrain::{Bounds, Obstacle, SurfacePoint},
        test_hill::Plane,
    };
    struct Slope {
        ground: Plane,
        rails: alloc::vec::Vec<Rail>,
    }
    impl Terrain for Slope {
        fn surface(&self, x: f64, z: f64) -> SurfacePoint {
            let mut s = self.ground.surface(x, z);
            if z >= 6. && x < 0. {
                s.height -= 4.;
            }
            s
        }
        fn profile(&self, x: f64, z: f64, p: &mut ContactProfile) {
            self.ground.profile(x, z, p)
        }
        fn appearance(&self, x: f64, z: f64) -> SurfaceDesc {
            self.ground.appearance(x, z)
        }
        fn rails(&self) -> &[Rail] {
            &self.rails
        }
        fn obstacles(&self, _: f64, _: f64, _: f64, _: &mut dyn FnMut(&Obstacle)) {}
        fn bounds(&self) -> Bounds {
            self.ground.bounds()
        }
    }
    #[test]
    fn check_both_skis_at_a_lip_and_the_far_end_of_a_rail() {
        let ground = Plane::preset(24., SnowPreset::FirmGroomed);
        for style in [Style::Tube, Style::Box] {
            let rail = Rail::build(
                &Plan {
                    name: "crossing".into(),
                    style,
                    width: 0.4,
                    height: 0.4,
                    legs: alloc::vec![Leg {
                        long: 6.,
                        ..Default::default()
                    }],
                    round: 0.9,
                    lip: LipPlan::default(),
                },
                &|x, z| ground.height(x, z),
                5.,
                9.,
                DVec3::X,
            );
            let hill = Slope {
                ground: ground.clone(),
                rails: alloc::vec![rail],
            };
            let safe = |x| clear(&hill, DVec3::X * x, DVec3::Z);
            assert!(!safe(0.2));
            assert!(safe(3.));
            assert!(!safe(8.));
        }
    }
}
