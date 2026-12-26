//! A kinematic stand-in for the simulation. It moves a skier through linked
//! turns and marks the snow, so drawing, animation and sound can be built and
//! tested on their own. It is not physics.

use alloc::vec::Vec;

use glam::{DQuat, DVec3};

use crate::math::{PI, Pose, TAU, clamp, cos, look_rotation, sin};
use crate::snapshot::{SKI_NODES, SimEvent, SkiNode, SkierMode, Snapshot};
use crate::snow::{ContactProfile, Marks, Parcel, SkiMark, SnowTiles, Spray, SurfaceKind, Thrown};
use crate::terrain::Terrain;

pub const TICK: f64 = 1.0e-3;
const PERIOD: f64 = 3.2;

#[derive(Clone, Debug)]
pub struct DemoSim {
    pub tiles: SnowTiles,
    pub spray: Spray,
    pub marks: Marks,
    edges: [[DVec3; 2]; 2],
    snapshot: Snapshot,
    start: DVec3,
    speed: f64,
    travelled: f64,
    profile: ContactProfile,
    last_right: bool,
}

impl DemoSim {
    pub fn new(x: f64, z: f64, speed: f64) -> Self {
        Self {
            tiles: SnowTiles::default(),
            spray: Spray::default(),
            marks: Marks::default(),
            edges: [[DVec3::ZERO; 2]; 2],
            snapshot: Snapshot::default(),
            start: DVec3::new(x, 0.0, z),
            speed,
            travelled: 0.0,
            profile: ContactProfile::default(),
            last_right: false,
        }
    }

    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    /// Advances one millisecond.
    pub fn step(&mut self, terrain: &dyn Terrain) {
        let t = self.snapshot.time + TICK;
        self.travelled += self.speed * TICK;
        let phase = t * TAU / PERIOD;
        let heading = 0.7 * sin(phase);
        // Positive curvature turns right, which is toward -X when facing +Z.
        let turn = -cos(phase);
        let x = self.start.x + self.speed * PERIOD / TAU * 0.67 * (1.0 - cos(phase));
        let z = self.start.z + self.travelled * 0.85;
        let ground = terrain.surface(x, z);
        terrain.profile(x, z, &mut self.profile);
        let soft = 1.0 - f64::from(self.profile.surface.hardness);
        let sink = 0.22 * clamp(soft - 0.4, 0.0, 1.0) + 0.003;

        let n = ground.normal();
        let flat = DVec3::new(sin(heading), 0.0, cos(heading));
        let forward = (flat - n * flat.dot(n)).normalize();
        let edge = turn * 0.85;
        let base = Pose::new(
            DVec3::new(x, ground.height - sink, z),
            look_rotation(forward, n),
        );
        // Right turn: the right edge goes down, a positive roll about forward.
        let tilt = DQuat::from_rotation_z(edge);
        let body = DQuat::from_rotation_z(edge * 0.8);

        let mut s = Snapshot {
            tick: self.snapshot.tick + 1,
            time: t,
            mode: SkierMode::Skiing,
            velocity: forward * self.speed,
            events: Vec::new(),
            ..Snapshot::default()
        };
        let lean = base.q * body;
        s.pelvis = Pose::new(base.p + lean * DVec3::new(0.0, 0.88, -0.10), lean);
        s.upper = Pose::new(
            base.p + lean * DVec3::new(0.0, 1.28, 0.06),
            base.q * DQuat::from_rotation_z(edge * 0.35) * DQuat::from_rotation_x(0.35),
        );
        s.com = base.p + lean * DVec3::new(0.0, 1.0, 0.0);
        for i in 0..2 {
            let side = if i == 0 { 1.0 } else { -1.0 };
            let foot = base.p + base.q * DVec3::new(side * 0.17, 0.0, 0.0);
            let y = terrain.height(foot.x, foot.z) - sink;
            let pose = Pose::new(DVec3::new(foot.x, y, foot.z), base.q * tilt);
            s.boots[i] = Pose::new(pose.point(DVec3::new(0.0, 0.14, -0.03)), pose.q);
            let ski = &mut s.skis[i];
            ski.pose = pose;
            ski.attached = true;
            for (j, node) in ski.nodes.iter_mut().enumerate() {
                let u = j as f64 / (SKI_NODES - 1) as f64 * 2.0 - 1.0;
                let tip = if u > 0.8 { (u - 0.8) * 0.6 } else { 0.0 };
                *node = SkiNode {
                    s: u * 0.88,
                    height: 0.05 * turn.abs() * u * u + tip,
                    twist: 0.0,
                };
            }
            ski.edge_angle = edge;
            ski.load = 430.0 * (1.0 + turn.abs());
            ski.side_force = -turn * 400.0;
            ski.slip_speed = 0.6 * turn;
            ski.slip_angle = 0.04 * turn;
            ski.sinkage = sink;
            ski.grip_used = 0.6 * turn.abs();
            ski.spray_rate = 6.0 * turn * turn;
            ski.surface = self.profile.surface.dominant();
            ski.hardness = f64::from(self.profile.surface.hardness);
            self.mark(&pose, sink, edge, turn, i);
        }
        s.control.edge_target = edge;
        s.control.leg_extension = [0.6 + 0.3 * turn, 0.6 - 0.3 * turn];
        s.control.effort = 0.3 * turn.abs();
        let right = turn > 0.0;
        if right != self.last_right {
            self.last_right = right;
            s.events.push(SimEvent::EdgeChange { right });
        }
        self.spray.step(terrain, &mut self.tiles, DVec3::ZERO, TICK);
        self.snapshot = s;
    }

    fn mark(&mut self, pose: &Pose, sink: f64, edge: f64, turn: f64, ski: usize) {
        let powder = self.profile.surface.weight(SurfaceKind::Powder) > 0.5;
        // One 2 cm slice as the tail leaves it.
        let step = self.speed * TICK / 0.02;
        let at = self.snapshot.tick as f64 * step;
        if at - crate::math::floor(at) < step {
            let drop = 0.05 * sin(edge);
            self.marks.push(SkiMark {
                weather: 0.,
                position: pose.point(DVec3::new(0.0, 0.0, -0.6)),
                along: pose.forward(),
                across: pose.left(),
                half_width: 0.05,
                length: 0.02,
                depth: [(sink - drop) as f32, (sink + drop) as f32],
                slip: (0.6 * turn) as f32,
                pressure: 6.0e4,
                hardness: self.profile.surface.hardness,
                ski: ski as u8,
            });
        }
        let half = if powder { 0.06 } else { 0.03 };
        for i in -4..=4 {
            let along = f64::from(i) * 0.05;
            for j in -2..=2 {
                let p = pose.point(DVec3::new(half * f64::from(j) * 0.5, 0.0, along));
                self.tiles.edit(p.x, p.z, |c| {
                    c.packed = c.packed.max(sink as f32);
                    c.scraped = c.scraped.max((turn.abs() * 0.7) as f32);
                });
            }
        }
        if self.snapshot.tick % 8 == ski as u64 * 4 && turn.abs() > 0.25 {
            let out = -edge.signum();
            let k = f64::from((self.snapshot.tick / 8 % 7) as u32) / 7.0;
            let edge_line = [
                pose.point(DVec3::new(0.05 * -out, 0.0, 0.5)),
                pose.point(DVec3::new(0.05 * -out, 0.0, -0.5)),
            ];
            let previous_edge = if self.edges[ski][0] == DVec3::ZERO {
                edge_line
            } else {
                self.edges[ski]
            };
            self.edges[ski] = edge_line;
            let parcel = Parcel {
                position: pose.point(DVec3::new(0.05 * -out, 0.02, 0.4 * k)),
                velocity: pose.forward() * self.speed * 0.6
                    + pose.left() * out * (2.0 + 3.0 * k)
                    + DVec3::Y * (1.5 + 2.0 * k) * (PI / 3.0),
                mass: 0.02 * turn.abs(),
                density: f64::from(self.profile.surface.density),
                age: 0.0,
            };
            self.spray.throw(Thrown {
                parcel,
                edge: edge_line,
                previous_edge,
                span: 8.0 * TICK,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_hill::{Lane, TestHill};

    #[test]
    fn demo_runs_and_marks_snow() {
        let hill = TestHill::default();
        let mut sim = DemoSim::new(Lane::Powder.centre() - 5.0, 40.0, 12.0);
        for _ in 0..6000 {
            sim.step(&hill);
        }
        assert!(!sim.spray.drain_new().is_empty());
        assert!(sim.tiles.len() > 5);
        let s = sim.snapshot();
        assert!(s.com.is_finite());
        let under = s.skis[0].pose.p;
        assert!(sim.tiles.cell(under.x, under.z).packed > 0.05);
    }
}
