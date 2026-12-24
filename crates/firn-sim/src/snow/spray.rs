//! Thrown snow with mass (SPEC section 6.7). The particles on screen are
//! spawned from these and carry no mass.

use alloc::vec::Vec;

use glam::DVec3;
use serde::{Deserialize, Serialize};

use super::tiles::SnowTiles;
use crate::math::{G, cbrt, exp};
use crate::terrain::Terrain;

pub const MAX_PARCELS: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Parcel {
    pub position: DVec3,
    pub velocity: DVec3,
    /// kg
    pub mass: f64,
    /// Density of the snow it came from. Powder hangs in the air, ice chips drop.
    pub density: f64,
    pub age: f64,
}

/// A parcel at the moment it leaves the ski, for drawing. The snow really comes
/// off along a line and over a short time, so a drawn sheet of spray should
/// spread its particles over both. `parcel.mass` sets how much snow to draw.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Thrown {
    pub parcel: Parcel,
    /// The edge the snow comes off, end to end, now.
    pub edge: [DVec3; 2],
    /// The same edge when the previous parcel left, so the sheet has no gaps.
    pub previous_edge: [DVec3; 2],
    /// Seconds between the two.
    pub span: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Spray {
    pub parcels: Vec<Parcel>,
    /// Parcels thrown since the last [`Spray::drain_new`], for drawing.
    new: Vec<Thrown>,
    /// End of the tick that produced each throw, relative to the last drain.
    #[serde(default)]
    released: Vec<f64>,
    #[serde(default)]
    elapsed: f64,
}

impl Spray {
    /// Adds a parcel. When full, the snow joins the nearest-in-age parcel so no
    /// mass is lost.
    pub fn throw(&mut self, thrown: Thrown) {
        let parcel = thrown.parcel;
        if parcel.mass <= 0.0 {
            return;
        }
        if self.new.len() < 4096 {
            self.new.push(thrown);
        }
        if self.parcels.len() < MAX_PARCELS {
            self.parcels.push(parcel);
        } else if let Some(last) = self.parcels.last_mut() {
            let total = last.mass + parcel.mass;
            last.position = (last.position * last.mass + parcel.position * parcel.mass) / total;
            last.velocity = (last.velocity * last.mass + parcel.velocity * parcel.mass) / total;
            last.mass = total;
        }
    }

    pub fn step(&mut self, terrain: &dyn Terrain, tiles: &mut SnowTiles, wind: DVec3, dt: f64) {
        self.elapsed += dt;
        self.released.resize(self.new.len(), self.elapsed);
        let mut i = 0;
        while i < self.parcels.len() {
            let p = &mut self.parcels[i];
            // Light, small parcels lose speed to the air sooner.
            let tau = 0.12 + 0.9 * (p.density / 500.0).min(1.0);
            p.velocity = wind + (p.velocity - wind) * exp(-dt / tau);
            p.velocity.y -= G * dt;
            p.position += p.velocity * dt;
            p.age += dt;
            let ground = terrain.height(p.position.x, p.position.z);
            if p.position.y <= ground || p.age > 6.0 {
                let landed = self.parcels.swap_remove(i);
                let radius = 0.10 + 0.25 * cbrt(landed.mass / 100.0) + 0.10 * landed.age;
                tiles.deposit(
                    landed.position.x,
                    landed.position.z,
                    landed.mass,
                    radius,
                    200.0,
                );
            } else {
                i += 1;
            }
        }
    }

    pub fn airborne_mass(&self) -> f64 {
        self.parcels.iter().map(|p| p.mass).sum()
    }

    pub fn drain_new(&mut self) -> Vec<Thrown> {
        self.elapsed = 0.;
        self.released.clear();
        core::mem::take(&mut self.new)
    }

    /// Drain for drawing, preserving simultaneous releases even when a
    /// rendering frame spans several batches. `now` is the last physics tick.
    pub fn drain_timed(&mut self, now: f64) -> impl ExactSizeIterator<Item = (f64, Thrown)> {
        let elapsed = core::mem::take(&mut self.elapsed);
        self.released.resize(self.new.len(), elapsed);
        self.released
            .drain(..)
            .zip(self.new.drain(..))
            .map(move |(at, shot)| (now - (elapsed - at), shot))
    }
}
