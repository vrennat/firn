//! Follow the selected line until the player takes the controls.
use super::Camera;
use firn_sim::{input::InputFrame, terrain::Terrain};
use firn_world::World;
use glam::{DQuat, DVec2, DVec3};
use std::sync::Arc;

#[derive(Clone, Copy, Default, PartialEq)]
enum Flight {
    #[default]
    Free,
    Playing,
    Paused,
}

#[derive(Clone, Default)]
pub(super) struct Scout {
    line: Arc<[DVec3]>,
    mode: Flight,
    elapsed: f64,
    velocity: DVec3,
}

impl Scout {
    // Sample the same metre-spaced line as the map. Blend through corners
    // and over jump transitions so the camera doesn't pitch with every lip.
    fn point(&self, at: f64) -> DVec3 {
        let last = self.line.len() - 1;
        let i = at.floor() as usize;
        let sample = |i: usize| {
            let mut sum = DVec3::ZERO;
            for k in -16_isize..=16 {
                sum += self.line[i.saturating_add_signed(k).min(last)] * (17 - k.abs()) as f64;
            }
            sum / (17. * 17.)
        };
        sample(i).lerp(sample(i + 1), at.fract())
    }

    fn preview(&mut self, dt: f64, speed: f64, terrain: &dyn Terrain) -> (DVec3, DVec3) {
        let length = (self.line.len() - 1) as f64;
        let travel = length - (0.4 * length).min(32.);
        // Evaluate the distance from elapsed time, including both ramps.
        // Approaching the finish, keep the last stretch in front of the lens.
        let cruise = travel / speed;
        let ramp = 0.75_f64.min(cruise);
        let duration = cruise + ramp;
        self.elapsed = (self.elapsed + dt).min(duration);
        let at = if self.elapsed < ramp {
            0.5 * speed * self.elapsed.powi(2) / ramp
        } else if self.elapsed > cruise {
            travel - 0.5 * speed * (duration - self.elapsed).powi(2) / ramp
        } else {
            speed * (self.elapsed - ramp * 0.5)
        };
        let mut eye = self.point(at) + DVec3::Y * 18.;
        eye.y = eye.y.max(terrain.height(eye.x, eye.z) + 8.);
        let target = self.point((at + 42.).min(length)) + DVec3::Y * 1.5;
        if self.elapsed >= duration {
            self.mode = Flight::Free;
        }
        (eye, (target - eye).normalize_or(DVec3::Z))
    }
}

impl Camera {
    pub(crate) fn scout_run(&mut self, world: &World, index: usize) {
        if self.reduced_motion {
            return;
        }
        let drop = &world.drop_points()[index];
        let mut line = vec![drop.position];
        line.extend(
            world
                .mountain()
                .route(index)
                .map(|(x, z)| DVec3::new(x, world.height(x, z), z)),
        );
        if line.len() > 32 {
            self.scout.line = line.into();
            self.scout.mode = Flight::Playing;
        }
    }

    pub(crate) fn flyover_action(&self) -> Option<&'static str> {
        (!self.scout.line.is_empty() && !self.reduced_motion).then_some(match self.scout.mode {
            Flight::Free => "Flyover",
            Flight::Playing => "Pause",
            Flight::Paused => "Resume",
        })
    }

    pub(crate) fn toggle_flyover(&mut self) {
        if self.flyover_action().is_none() {
            return;
        }
        let scout = &mut self.scout;
        scout.mode = match scout.mode {
            Flight::Playing => Flight::Paused,
            Flight::Paused => Flight::Playing,
            Flight::Free => {
                scout.elapsed = 0.;
                scout.velocity = DVec3::ZERO;
                Flight::Playing
            }
        };
    }

    pub(super) fn fly(
        &mut self,
        terrain: &dyn Terrain,
        dt: f64,
        input: InputFrame,
        look: DVec2,
    ) -> (DVec3, DVec3) {
        let stick = DVec3::new(-input.steer(), input.go() - input.slow(), input.stance());
        if stick != DVec3::ZERO || look != DVec2::ZERO || self.reduced_motion {
            self.scout.mode = Flight::Free;
        }
        match self.scout.mode {
            Flight::Playing => {
                let (eye, facing) = self.scout.preview(dt, self.cfg.flight_speed, terrain);
                self.angles = DVec2::new(facing.x.atan2(facing.z), facing.y.asin());
                return (eye, facing);
            }
            Flight::Paused => return (self.free, self.way),
            Flight::Free => {}
        }
        // Forward flies level, independent of where the player is looking.
        // Integrate the eased velocity so a tap travels as far at any cadence.
        self.angles += DVec2::new(-look.x, look.y) * dt * 1.9;
        self.angles.y = self.angles.y.clamp(-1.47, 1.47);
        let target = DQuat::from_rotation_y(self.angles.x)
            * stick.clamp_length_max(1.)
            * self.cfg.flight_speed;
        let difference = self.scout.velocity - target;
        let decay = (-18. * dt).exp();
        let mut eye = self.free + target * dt + difference * ((1. - decay) / 18.);
        self.scout.velocity = target + difference * decay;
        let floor = terrain.height(eye.x, eye.z) + 1.5;
        if eye.y < floor {
            eye.y = floor;
            self.scout.velocity.y = self.scout.velocity.y.max(0.);
        }
        (eye, self.facing() * DVec3::Z)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flying_the_run_stays_above_the_snow_and_stops_before_the_finish() {
        let world = World::build(firn_world::mountain("alderhorn").unwrap()).unwrap();
        let mut cam = Camera::default();
        let mut count = 0;
        for (index, drop) in world.drop_points().iter().enumerate() {
            cam.snap_scout_to(drop.position, drop.facing);
            cam.scout_run(&world, index);
            let samples = cam.scout.line.len();
            if samples == 0 {
                continue;
            }
            let end = cam.scout.line[samples - 1];
            let speed = cam.cfg.flight_speed;
            let limit = (samples as f64 / speed * 30.).ceil() as usize + 30;
            let (mut eye, mut aim) = cam.scout.preview(0., speed, &world);
            let mut largest = (0_f64, 0_f64);
            for _ in 0..limit {
                let (p, f) = cam.scout.preview(1. / 30., speed, &world);
                largest.0 = largest.0.max(p.distance(eye));
                largest.1 = largest.1.max(aim.angle_between(f).to_degrees());
                assert!(p.y >= world.height(p.x, p.z) + 7.99);
                assert!(f.is_normalized());
                (eye, aim) = (p, f);
                if cam.scout.mode == Flight::Free {
                    break;
                }
            }
            assert!(cam.scout.mode == Flight::Free);
            assert!(aim.dot(end - eye) > 0.);
            assert!(
                largest.0 < 2.5 && largest.1 < 3.,
                "route {index}, step in metres and degrees {largest:?}"
            );
            count += 1;
        }
        assert_eq!(count, world.drop_points().len());
    }

    #[test]
    fn scout_manual_flight_is_level_at_full_diagonal_input_and_steady_across_frame_rates() {
        let world = World::build(firn_world::mountain("alderhorn").unwrap()).unwrap();
        let mut cam = Camera::default();
        let drop = &world.drop_points()[0];
        let start = drop.position + DVec3::Y * 200.;
        let mut displacements = Vec::new();
        for fps in [30, 60, 240] {
            cam.snap_scout_to(start, drop.facing);
            let start = cam.free;
            let dt = 1. / f64::from(fps);
            for _ in 0..fps {
                let input = InputFrame::from_axes(1., 1., 0., 0., Default::default());
                let (eye, _) = cam.fly(&world, dt, input, DVec2::NEG_Y);
                cam.free = eye;
            }
            let travel = cam.free - start;
            assert_eq!(travel.y, 0.);
            assert!((0.90..1.).contains(&(travel.length() / cam.cfg.flight_speed)));
            displacements.push(travel);
        }
        for pair in displacements.windows(2) {
            assert!(pair[0].distance(pair[1]) < 1e-8);
        }
    }
}
