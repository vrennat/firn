//! A rigid sled on two skis held at a fixed edge angle (SPEC stage 2).
//!
//! No controller and no balance: if the sled misbehaves, the snow or the ski is
//! at fault, not the skier.

use glam::{DQuat, DVec3};

use super::{Body, ExternalLoad, Ski, SkiShape, SolverTuning, step_body};
use crate::math::{Pose, look_rotation};
use crate::snow::{SnowTiles, SnowTuning, Spray};
use crate::terrain::Terrain;

#[derive(Clone, Debug)]
pub struct Sled {
    pub body: Body,
    pub skis: [Ski; 2],
    pub tiles: SnowTiles,
    pub spray: Spray,
    pub snow: SnowTuning,
    pub solver: SolverTuning,
    edge: f64,
}

impl Sled {
    /// `edge` is in degrees, positive to turn right. The sled starts at
    /// `(x, z)` heading along `heading` with the given speed.
    pub fn new(
        shape: &SkiShape,
        mass: f64,
        edge: f64,
        snow: SnowTuning,
        solver: SolverTuning,
    ) -> Self {
        let roll = DQuat::from_rotation_z(edge.to_radians());
        let ski = |x: f64| {
            Ski::new(
                shape.clone(),
                Pose::new(DVec3::new(x, 0.0, 0.0), roll),
                &solver,
            )
        };
        Self {
            body: Body {
                pose: Pose::IDENTITY,
                velocity: DVec3::ZERO,
                spin: DVec3::ZERO,
                mass,
                inertia: DVec3::new(0.10, 0.12, 0.05) * mass,
                centre: DVec3::new(0.0, 0.25, 0.0),
            },
            skis: [ski(0.35), ski(-0.35)],
            tiles: SnowTiles::default(),
            spray: Spray::default(),
            snow,
            solver,
            edge: edge.to_radians(),
        }
    }

    /// Sets the sled on the snow with its skis just touching.
    pub fn place(&mut self, terrain: &dyn Terrain, x: f64, z: f64, heading: DVec3, speed: f64) {
        let s = terrain.surface(x, z);
        let n = s.normal();
        let forward = (heading - n * heading.dot(n)).normalize();
        self.body.pose = Pose::new(DVec3::new(x, s.height, z), look_rotation(forward, n));
        // Lift until the lowest edges just touch.
        let drop = self.skis[0].shape.edge_drop(self.edge);
        self.body.pose.p += n * drop;
        self.body.velocity = forward * speed;
        self.body.spin = DVec3::ZERO;
        for ski in &mut self.skis {
            ski.settle_snow(&mut self.tiles);
            ski.reset();
        }
    }

    pub fn step(&mut self, terrain: &dyn Terrain, dt: f64) -> usize {
        self.step_with(terrain, &ExternalLoad::default(), dt)
    }

    /// Steps while a tow along the direction of travel holds the speed, so a
    /// turn can settle. The tow has no sideways part.
    pub fn step_towed(&mut self, terrain: &dyn Terrain, speed: f64, dt: f64) -> usize {
        let v = self.body.velocity;
        let load = ExternalLoad {
            force: v.normalize_or_zero() * (speed - v.length()) * self.body.mass * 4.0,
            ..ExternalLoad::default()
        };
        self.step_with(terrain, &load, dt)
    }

    pub fn step_with(&mut self, terrain: &dyn Terrain, load: &ExternalLoad, dt: f64) -> usize {
        let passes = step_body(
            &mut self.body,
            &mut self.skis,
            load,
            terrain,
            &mut self.tiles,
            &mut self.spray,
            &self.snow,
            &self.solver,
            dt,
        );
        self.spray.step(terrain, &mut self.tiles, DVec3::ZERO, dt);
        passes
    }
}
