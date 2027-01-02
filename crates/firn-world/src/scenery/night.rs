//! Two passes along Ptarmigan's east shoulder, climbing on the outside
//! and turning back downhill at the upper end.
use super::{Model, Thing};
use crate::World;
use firn_sim::{
    math::{PI, cos, floor, sin},
    terrain::{Contact, Terrain},
};
use glam::{DVec2, DVec3};

const EAST: f64 = 344.5;
const NORTH: f64 = 1400.;
const PASS: f64 = 70.;
const RADIUS: f64 = 4.;
const HALF: f64 = PASS + PI * RADIUS;
const SPEED: f64 = 1.6;
const PERIOD: f64 = 2. * HALF / SPEED;

/// Metres and unit heading at a time on the run clock. Half a lap later
/// the same pose is turned through 180 degrees around the middle.
fn route(time: f64) -> (DVec2, DVec2) {
    let distance = (time - PERIOD * floor(time / PERIOD)) * SPEED;
    let (sign, d) = if distance < HALF {
        (1., distance)
    } else {
        (-1., distance - HALF)
    };
    let angle = (d - PASS).max(0.) / RADIUS;
    let (s, c) = (sin(angle), cos(angle));
    let mid = DVec2::new(EAST, NORTH + PASS * 0.5);
    let offset = DVec2::new(RADIUS * c, d.min(PASS) - PASS * 0.5 + RADIUS * s);
    (mid + offset * sign, DVec2::new(-s, c) * sign)
}

/// Recent centre points of the comb in travel order, newest first.
/// A seek needs no earlier frames and the strip bends around the turn.
pub fn tiller_path(time: f64) -> [DVec2; 7] {
    std::array::from_fn(|i| {
        let (at, front) = route(time - i as f64 * 1.25);
        at - front * 4.1
    })
}

impl World {
    pub fn night_shift(&self) -> bool {
        self.props.night_shift
    }

    pub fn set_night_shift(&mut self, night: bool) {
        self.props.night_shift = night && self.mountain().id == crate::HOME;
    }

    /// Rendering, the sound field and skier contacts ask for the same pose.
    /// Reject distant queries before fitting either tool to the snow.
    pub fn working_groomer(&self, x: f64, z: f64, range: f64, time: f64) -> Option<Thing> {
        if !self.props.night_shift
            || (x - EAST).abs() > RADIUS + range
            || z < NORTH - RADIUS - range
            || z > NORTH + PASS + RADIUS + range
        {
            return None;
        }
        let (at, front) = route(time);
        if at.distance_squared(DVec2::new(x, z)) > range * range {
            return None;
        }
        let mut t = Thing::new(Model::Groomer, DVec3::new(at.x, 0., at.y), front, 1., 1);
        t.settle(&|x, z| self.height(x, z));
        Some(t)
    }

    pub(crate) fn groomer_contacts(
        &self,
        x: f64,
        z: f64,
        r: f64,
        time: f64,
        visit: &mut dyn FnMut(Contact),
    ) {
        let Some(t) = self.working_groomer(x, z, r + 5., time) else {
            return;
        };
        let p = DVec3::new(x, 0., z);
        t.contacts(|c| {
            let [a, b] = c.axis;
            let d = (b - a).with_y(0.);
            let u = ((p - a).dot(d) / d.length_squared().max(1e-12)).clamp(0., 1.);
            if (p - a - d * u).with_y(0.).length_squared() <= (r + c.radius).powi(2) {
                visit(c);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use firn_sim::terrain::ContactKind;
    #[test]
    fn groomer_turns_continuously_and_repeats_without_frame_state() {
        let mut previous = route(0.);
        for i in 1..=2048 {
            let time = PERIOD * i as f64 / 2048.;
            let (at, front) = route(time);
            let step = at - previous.0;
            assert!((step.length() - SPEED * PERIOD / 2048.).abs() < 0.00001);
            assert!(front.dot(previous.1) > 0.999);
            assert!(step.dot(front) > 0.);
            let again = route(time + PERIOD * 17.);
            assert!(at.distance(again.0) < 1e-10 && front.distance(again.1) < 1e-10);
            previous = (at, front);
        }
    }

    #[test]
    fn night_groomer_stays_on_the_wide_piste_and_takes_its_contacts_with_it() {
        let mut w = World::build(crate::home()).unwrap();
        w.apply_conditions(&firn_sim::weather::presets()[0], &Default::default());
        assert!(w.working_groomer(EAST, NORTH, 100., 0.).is_none());
        w.set_night_shift(true);
        for i in 0..512 {
            let time = PERIOD * i as f64 / 512.;
            let t = w.working_groomer(EAST, NORTH, 100., time).unwrap();
            for x in [-2.5, 0., 2.5] {
                for z in [-4.2, 0., 3.8] {
                    let p = t.point(DVec3::new(x, 0., z));
                    assert!(p.x > 336. && w.groomed(p.x, p.z), "{p:?}");
                    w.obstacles(p.x, p.z, 1., &mut |o| panic!("{o:?}"));
                }
            }
            let p = t.point(DVec3::new(0., 0.58, 3.17));
            let hit = |time| {
                let mut found = false;
                w.contacts(p.x, p.z, 0.01, time, &mut |c| {
                    found |= c.kind == ContactKind::Barrier
                        && c.axis[0].midpoint(c.axis[1]).distance(p) < 0.01
                });
                found
            };
            assert!(hit(time) && !hit(time + PERIOD * 0.5) && hit(time));
        }
        w.set_night_shift(false);
        assert!(w.working_groomer(EAST, NORTH, 100., PERIOD).is_none());
    }
}
