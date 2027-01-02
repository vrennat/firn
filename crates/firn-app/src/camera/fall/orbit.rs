//! The stick sets a rate around the body. Let go to keep that view through
//! the next part of the tumble, then ease back to the automatic camera.
use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct Orbit {
    pub angles: DVec2,
    rate: DVec2,
    hold: f64,
}

const HIGH: f64 = 1.48;

impl Orbit {
    pub fn new(angles: DVec2) -> Self {
        Self {
            angles,
            rate: DVec2::ZERO,
            hold: 0.,
        }
    }

    pub fn step(&mut self, dt: f64, stick: DVec2, home: DVec2) {
        let speed = if stick.length_squared() > 1e-6 {
            self.hold = 0.95;
            stick * DVec2::new(1.48, 1.05)
        } else if self.hold > 0. {
            self.hold -= dt;
            DVec2::ZERO
        } else {
            let off = home - self.angles;
            DVec2::new(wrap_angle(off.x), off.y).clamp_length_max(0.85) * 1.2
        };
        // Integrate the same exponential at 30 and 120 Hz.
        let time = if self.hold > 0. { 0.115 } else { 0.24 };
        let change = (speed - self.rate) * (1. - (-dt / time).exp());
        self.angles += speed * dt - change * time;
        self.rate += change;
        self.angles.x = wrap_angle(self.angles.x);
        self.angles.y = self.angles.y.clamp(-1.05, HIGH);
    }

    // Lift the arm around the same circle, not vertically away from the
    // body. Check the whole line of sight, including the lip of a hollow.
    pub fn above_snow(
        &mut self,
        terrain: &dyn Terrain,
        at: DVec3,
        eye: DVec3,
        floor: f64,
    ) -> DVec3 {
        let clear = |eye: DVec3| {
            (1..=8).rev().all(|i| {
                let u = f64::from(i) / 8.;
                let p = at.lerp(eye, u);
                p.y >= terrain.height(p.x, p.z) + 0.16 + (floor - 0.16) * u
            })
        };
        if clear(eye) {
            return eye;
        }
        let offset = eye - at;
        let along = offset.with_y(0.).normalize_or(DVec3::Z);
        let radius = offset.length();
        let place = |a: f64| at + (along * a.cos() + DVec3::Y * a.sin()) * radius;
        let (mut low, mut high) = (self.angles.y, HIGH);
        for _ in 0..10 {
            let mid = (low + high) * 0.5;
            if clear(place(mid)) {
                high = mid;
            } else {
                low = mid;
            }
        }
        self.angles.y = high;
        self.rate.y = self.rate.y.max(0.);
        place(high)
    }
}

#[test]
fn full_orbit_coasts_holds_then_returns_without_shortening_the_arm() {
    let ground = firn_sim::crash::trial::cases()[0].ground();
    let at = DVec3::Y * (ground.height(0., 0.) + 0.55);
    let home = DVec2::new(0., 0.4);
    for hz in [30, 120] {
        let mut camera = Orbit::new(home);
        let dt = 1. / f64::from(hz);
        let mut turn = 0.;
        for frame in 0..5 * hz {
            let last = camera.angles.x;
            camera.step(dt, DVec2::new(1., -0.3), home);
            let yaw = camera.angles.x;
            let a = camera.angles.y;
            let eye =
                at + (DVec3::new(-yaw.sin(), 0., -yaw.cos()) * a.cos() + DVec3::Y * a.sin()) * 5.;
            let eye = camera.above_snow(&ground, at, eye, 1.1);
            assert!(eye.y >= ground.height(eye.x, eye.z) + 1.099);
            assert!((eye.distance(at) - 5.).abs() < 1e-8);
            let moved = wrap_angle(yaw - last);
            if frame == 0 {
                assert!(moved < 0.25 * dt);
            }
            assert!((0.0..=1.49 * dt).contains(&moved));
            turn += moved;
        }
        assert!(turn > std::f64::consts::TAU);
        for _ in 0..2 * hz {
            camera.step(dt, DVec2::Y, home);
        }
        assert!(camera.angles.y > 1.45);
        let stopped = camera.angles;
        for _ in 0..hz * 3 / 4 {
            camera.step(dt, DVec2::ZERO, home);
        }
        assert!(camera.angles.distance(stopped) < 0.001);
        for _ in 0..5 * hz {
            camera.step(dt, DVec2::ZERO, home);
        }
        assert!(camera.angles.distance(home) < 0.01);
    }
}
