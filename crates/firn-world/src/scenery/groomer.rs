//! The wide tools are low enough to jump. Keep the space outside the
//! tracks clear between them, even when the machine is across the slope.
use firn_sim::terrain::ContactKind::{self, Barrier};
use glam::DVec3;

pub(super) fn contacts(mut part: impl FnMut(ContactKind, DVec3, DVec3, f64)) {
    let p = DVec3::new;
    for s in [-1., 1.] {
        // Belts, lift arms and the tiller's drawbar.
        for x in [1.12, 1.46] {
            part(Barrier, p(s * x, 0.46, -1.72), p(s * x, 0.46, 1.72), 0.445);
        }
        let mut rail = |x, y, a, b, r| part(Barrier, p(s * x, y, a), p(s * x, y, b), r);
        rail(1.61, 0.92, -1.89, 1.89, 0.173);
        rail(1.28, 1.62, -1.71, -0.31, 0.04);
        rail(0.69, 1.36, -1.84, -0.22, 0.23);
        rail(1.08, 2.67, -0.06, 1.81, 0.14);
        rail(0.89, 1.26, 1.88, 1.96, 0.15);
        part(
            Barrier,
            p(s * 1.49, 2.1, 1.46),
            p(s * 1.49, 2.34, 1.46),
            0.09,
        );
        part(
            Barrier,
            p(s * 2.46, 1.1, 3.46),
            p(s * 2.46, 1.6, 3.46),
            0.04,
        );
        part(Barrier, p(s * 0.88, 2.84, 0.45), p(s * 0.88, 3., 0.45), 0.1);
        part(
            Barrier,
            p(s * 0.63, 0.45, 1.78),
            p(s * 1.21, 0.46, 3.08),
            0.12,
        );
        part(
            Barrier,
            p(s * 0.61, 0.81, -1.91),
            p(s * 1.21, 0.36, -3.25),
            0.11,
        );
    }
    part(Barrier, p(-0.72, 1.51, -0.6), p(-0.72, 2.4, -0.6), 0.08);
    for s in [-1., 1.] {
        for end in [-2., 2.] {
            part(
                Barrier,
                p(s * 0.87, 0.55, end),
                p(s * 1.73, 0.55, end),
                0.18,
            );
        }
    }
    let mut across = |x: f64, y, z, r| part(Barrier, p(-x, y, z), p(x, y, z), r);
    for z in [-1.61, -0.95, -0.3, 0.35, 1., 1.6] {
        across(0.55, 0.95, z, 0.48);
    }
    for y in [1.42, 1.95, 2.43] {
        for z in [0.43, 0.95, 1.42] {
            across(0.72, y, z, 0.45);
        }
    }
    across(1.55, 0.46, 3.08, 0.1);
    across(0.76, 1.39, -1.91, 0.205);
    across(1.07, 1.38, 1.84, 0.173);
    for z in [-1.87, 1.87] {
        across(0.67, 0.63, z, 0.22);
    }
    for z in [-0.04, 1.77] {
        across(1., 2.7, z, 0.15);
    }
    for z in [-3.23, -3.64] {
        across(2.26, 0.46, z, 0.19);
    }
    across(2.12, 0.32, -3.42, 0.34);
    across(2.28, 0.14, -3.92, 0.18);
    // Each end of the blade sweeps forward another 32 cm.
    for (y, z) in [
        (0.1, 3.4),
        (0.34, 3.28),
        (0.58, 3.17),
        (0.82, 3.15),
        (1.06, 3.2),
    ] {
        part(Barrier, p(-1.61, y, z), p(1.61, y, z), 0.14);
        for s in [-1., 1.] {
            part(Barrier, p(s * 1.61, y, z), p(s * 2.41, y, z + 0.29), 0.14);
        }
    }
}

// The renderer needs both sides of a bend at once. Segment endpoints keep
// the distance across a pass local, even far from the mountain origin.
impl crate::Mountain {
    pub fn grooming_passes(&self) -> impl Iterator<Item = [glam::DVec2; 2]> + '_ {
        let runs = self.drops.iter().filter(|d| d.is_groomed());
        let ways = self.ways.iter().filter(|w| w.run.groomed);
        let first = runs.clone().map(|d| [d.at, d.line[0]]);
        let rest = runs.map(|d| &d.line).chain(ways.map(|w| &w.path));
        first
            .chain(rest.flat_map(|l| l.array_windows().copied()))
            .map(|pair| pair.map(glam::DVec2::from))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenery::{Model, Thing};
    use firn_sim::terrain::Terrain;
    use glam::DVec2;

    #[test]
    fn groomer_tracks_and_tools_stop_a_skier_but_leave_air_above_and_between() {
        let mut t = Thing::new(Model::Groomer, DVec3::ZERO, DVec2::new(0.8, 0.6), 1., 0);
        t.settle(&|x, z| 70. + x * 0.13 - z * 0.18);
        let hit = |x, y, z| {
            let at = t.point(DVec3::new(x, y, z));
            let mut found = false;
            t.contacts(|c| {
                assert_eq!(c.kind, Barrier);
                let [a, b] = c.axis;
                let d = b - a;
                let near = a + d * ((at - a).dot(d) / d.length_squared()).clamp(0., 1.);
                found |= at.distance(near) <= c.radius;
            });
            found
        };
        for s in [-1., 1.] {
            assert!(hit(s * 1.82, 0.46, 0.));
            assert!(hit(s * 2.38, 0.34, 3.55));
            assert!(hit(s * 2.3, 0.32, -3.42));
            assert!(hit(s * 1.02, 2.25, 1.));
            assert!(!hit(s * 2.1, 0.46, 0.));
            assert!(!hit(s * 2., 0.35, -2.61));
        }
        assert!(!hit(0., 1.45, 3.2));
        assert!(!hit(0., 0.85, -3.4));
    }

    #[test]
    fn parked_groomers_fit_the_snow_and_have_live_contacts() {
        let mut w = crate::World::build(crate::home()).unwrap();
        w.apply_conditions(&firn_sim::weather::presets()[0], &Default::default());
        let mut count = 0;
        w.things(0., 0., 1e4, &mut |t| {
            if t.model != Model::Groomer {
                return;
            }
            count += 1;
            for x in [-1.7, 1.7] {
                for z in [-1.6, 0., 1.6] {
                    let p = t.point(DVec3::new(x, 0., z));
                    let depth = w.height(p.x, p.z) - p.y;
                    assert!((-0.025..0.24).contains(&depth), "{p:?} depth {depth}");
                }
            }
            t.contacts(|contact| {
                let [a, b] = contact.axis;
                let p = a.midpoint(b);
                let mut found = false;
                w.contacts(p.x, p.z, 0., 0., &mut |c| found |= c == contact);
                assert!(found, "{contact:?}");
            });
        });
        assert_eq!(count, 2);
    }
}
