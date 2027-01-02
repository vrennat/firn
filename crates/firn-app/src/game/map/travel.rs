//! Ground track for the small map. Camera and ski orientation can both
//! turn independently of the direction of travel.
use firn_sim::snapshot::{SkierMode, Snapshot};
use glam::DVec2;

#[derive(Default)]
pub(crate) struct Travel {
    bearing: Option<DVec2>,
    ahead: f64,
}

impl Travel {
    pub fn forward(&self, snap: &Snapshot) -> DVec2 {
        self.bearing.unwrap_or_else(|| {
            let f = snap.pelvis.forward();
            DVec2::new(f.x, f.z).normalize_or(DVec2::Y)
        })
    }

    pub fn ahead(&self) -> f64 {
        self.ahead.max(250.)
    }

    pub(in crate::game) fn update(&mut self, snap: &Snapshot, dt: f64) {
        let v = DVec2::new(snap.velocity.x, snap.velocity.z);
        let speed = v.length();
        let moving = snap.mode == SkierMode::Skiing && !snap.trick.on && speed >= 1.5;
        let target = (speed * 13.).clamp(250., 600.);
        if self.bearing.is_none() {
            self.bearing = Some(if moving {
                v / speed
            } else {
                self.forward(snap)
            });
            self.ahead = if moving { target } else { 250. };
        }
        if snap.mode != SkierMode::Skiing || snap.trick.on {
            return;
        }
        self.ahead += (target - self.ahead) * (1. - (-dt / 2.).exp());
        if moving {
            // Take the shorter arc, even when crossing north.
            let forward = self.forward(snap);
            let turn = forward.perp_dot(v).atan2(forward.dot(v));
            self.bearing =
                Some(DVec2::from_angle(turn * (1. - (-dt / 0.85).exp())).rotate(forward));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec3;

    #[test]
    fn travel_holds_in_a_spin_in_flight_and_at_walking_speed() {
        let mut travel = Travel::default();
        let mut snap = Snapshot {
            velocity: DVec3::Z * 22.,
            ..Default::default()
        };
        travel.update(&snap, 0.016);
        assert_eq!(travel.forward(&snap), DVec2::Y);
        assert_eq!(travel.ahead(), 286.);
        snap.velocity = DVec3::X * 40.;
        snap.mode = SkierMode::Airborne;
        travel.update(&snap, 1.);
        snap.mode = SkierMode::Skiing;
        snap.trick.on = true;
        travel.update(&snap, 1.);
        assert_eq!(travel.ahead(), 286.);
        snap.trick.on = false;
        snap.velocity = DVec3::X;
        travel.update(&snap, 1.);
        assert_eq!(travel.forward(&snap), DVec2::Y);
    }

    #[test]
    fn turns_and_lookahead_ease_at_the_same_rate_across_displays() {
        let steer = |fps| {
            let mut travel = Travel::default();
            let mut snap = Snapshot {
                velocity: DVec3::Z * 5.,
                ..Default::default()
            };
            travel.update(&snap, 0.);
            assert_eq!(travel.ahead(), 250.);
            snap.velocity = DVec3::X * 60.;
            for _ in 0..fps {
                travel.update(&snap, 1. / fps as f64);
            }
            let direction = travel.forward(&snap);
            assert!((0.4..0.6).contains(&direction.y));
            assert!((375. ..410.).contains(&travel.ahead()));
            for _ in 0..fps * 30 {
                travel.update(&snap, 1. / fps as f64);
            }
            assert!((599.9..=600.).contains(&travel.ahead()));
            direction
        };
        assert!(steer(30).distance(steer(144)) < 1e-10);
    }
}
