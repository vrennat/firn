//! Water thrown up by a body that falls into a lake: a crown where it goes in,
//! a short wake while it slides, and the rings that run out from there.
//! The crown and the wake fly as the spray of the skis does. `render/water.wgsl`
//! draws the rings into the surface.

use crate::spray::{Burst, Matter};
use firn_sim::{
    snapshot::{SimEvent, SkierMode, Snapshot},
    snow::{Parcel, Thrown},
};
use glam::{DVec3, Vec4};
use std::f64::consts::TAU;

/// Pieces of each of the two sheets of the crown, all round.
const CROWN: usize = 16;
/// Seconds the rings can be seen.
const RINGS: f64 = 6.;
/// Seconds between two throws of the wake, and the slowest slide that has one, m/s.
const WAKE: (f64, f64) = (0.05, 1.2);

#[derive(Clone, Copy, Debug)]
struct Entry {
    at: DVec3,
    speed: f64,
    time: f64,
    /// When the wake threw last.
    wake: f64,
}

#[derive(Default)]
pub struct Splash(Option<Entry>);

impl Splash {
    pub fn clear(&mut self) {
        self.0 = None;
    }

    /// The water thrown since the last look at the skier.
    pub fn follow(&mut self, s: &Snapshot) -> Vec<Burst> {
        // A replay can jump back to before the splash.
        self.0 = (self.0).filter(|e| (-0.02..RINGS).contains(&(s.time - e.time)));
        let entry = s.events.iter().find_map(|e| match *e {
            SimEvent::WaterEntry {
                position, velocity, ..
            } => Some((position, velocity)),
            _ => None,
        });
        match (entry, &mut self.0) {
            (Some((at, velocity)), None) => {
                self.0 = Some(Entry {
                    at,
                    speed: velocity.length(),
                    time: s.time,
                    wake: s.time,
                });
                crown(at, velocity, s.time)
            }
            (_, Some(e)) if s.mode == SkierMode::Crashed && s.time >= e.wake + WAKE.0 => {
                e.wake = s.time;
                wake(s.com.with_y(e.at.y), s.velocity.with_y(0.), s.time)
            }
            _ => Vec::new(),
        }
    }

    /// The middle of the rings from the eye, their age, s, and the speed of the fall.
    pub fn rings(&self, eye: DVec3, time: f64) -> (Vec4, f32) {
        self.0.map_or((Vec4::ZERO, 0.), |e| {
            let age = (time - e.time).max(0.);
            ((e.at - eye).as_vec3().extend(age as f32), e.speed as f32)
        })
    }
}

fn throw(edge: [DVec3; 2], velocity: DVec3, mass: f64, spread: f64, time: f64) -> Burst {
    Burst {
        time,
        thrown: Thrown {
            parcel: Parcel {
                position: (edge[0] + edge[1]) * 0.5,
                velocity,
                mass,
                density: 1000.,
                age: 0.,
            },
            edge,
            previous_edge: edge,
            span: 0.07,
        },
        spread,
        impact: false,
        fresh: 0.,
        matter: Matter::Lake,
    }
}

/// A sheet of water all round. It leans the way the body came, and a faster body
/// throws more of it, higher.
fn crown(at: DVec3, velocity: DVec3, time: f64) -> Vec<Burst> {
    let speed = velocity.length();
    let along = velocity.with_y(0.);
    let radius = (0.3 + 0.02 * speed).min(0.9);
    let out = (0.6 + 0.11 * speed).min(4.);
    let up = (1.2 + 0.22 * speed).min(7.);
    let mass = (speed / 12.).clamp(0.15, 1.5);
    let on = |i: usize| {
        let a = i as f64 / CROWN as f64 * TAU;
        DVec3::new(a.cos(), 0., a.sin())
    };
    // The outer sheet falls wide. The inner one stands up over the hole.
    let sheets = [(1_f64, 1., 1.), (0.35, 1.35, 0.7)];
    sheets
        .into_iter()
        .flat_map(|sheet| (0..CROWN).map(move |i| (i, sheet)))
        .map(|(i, (wide, high, full))| {
            let way = (on(i) + on(i + 1)).normalize();
            // More goes ahead of the body than back over it.
            let ahead = 1. + 0.35 * way.dot(along.normalize_or_zero());
            let edge =
                [on(i), on(i + 1)].map(|p| at + p * (radius * wide.max(0.6)) + DVec3::Y * 0.03);
            let v = way * (out * wide)
                + DVec3::Y * (up * high * ahead)
                + along.clamp_length_max(18.) * 0.22;
            throw(edge, v, mass * ahead * full, 0.1 * up, time)
        })
        .collect()
}

/// Two low sheets to the sides of a body that slides through the water.
fn wake(at: DVec3, velocity: DVec3, time: f64) -> Vec<Burst> {
    let speed = velocity.length();
    if speed < WAKE.1 {
        return Vec::new();
    }
    let ahead = velocity / speed;
    let left = DVec3::Y.cross(ahead);
    [left, -left]
        .map(|side| {
            let edge = [0.35, -0.35].map(|z| at + side * 0.3 + ahead * z + DVec3::Y * 0.03);
            let v = side * (0.25 * speed).min(2.5)
                + DVec3::Y * (0.5 + 0.16 * speed).min(3.)
                + velocity * 0.35;
            throw(edge, v, (speed / 20.).min(0.8), 0.05 * speed, time)
        })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fall(time: f64, speed: f64, entry: bool) -> Snapshot {
        let velocity = DVec3::new(0., -0.5, 0.8) * speed;
        Snapshot {
            time,
            mode: SkierMode::Crashed,
            velocity,
            events: (entry.then_some(SimEvent::WaterEntry {
                position: DVec3::Y * 1820.,
                velocity,
                depth: 4.,
                flat: 0.5,
            }))
            .into_iter()
            .collect(),
            ..Snapshot::default()
        }
    }

    #[test]
    fn a_faster_fall_throws_more_water_higher_and_only_once() {
        let top = |speed| {
            let mut splash = Splash::default();
            let crown = splash.follow(&fall(1., speed, true));
            assert_eq!(crown.len(), 2 * CROWN);
            // The same moment can be drawn twice.
            assert!(splash.follow(&fall(1., speed, true)).is_empty());
            let parcel = |b: &Burst| b.thrown.parcel;
            let up = (crown.iter().map(|b| parcel(b).velocity.y)).fold(0., f64::max);
            (up, crown.iter().map(|b| parcel(b).mass).sum::<f64>())
        };
        let (slow, fast) = (top(4.), top(20.));
        assert!(fast.0 > 2. * slow.0 && fast.1 > 2. * slow.1);
    }

    #[test]
    fn the_wake_ends_as_the_body_stops_and_a_jump_back_forgets_the_splash() {
        let mut splash = Splash::default();
        assert!(splash.follow(&fall(0.9, 9., false)).is_empty());
        splash.follow(&fall(1., 9., true));
        assert_eq!(splash.follow(&fall(1.1, 9., false)).len(), 2);
        assert!(splash.follow(&fall(1.2, 0.5, false)).is_empty());
        assert_eq!(splash.rings(DVec3::ZERO, 2.).0.w, 1.);
        splash.follow(&fall(0.5, 9., false));
        assert_eq!(splash.rings(DVec3::ZERO, 2.).1, 0.);
    }
}
