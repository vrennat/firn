//! Headless snow, ski and skier simulation.
//!
//! No rendering, no operating system, no clock, no threads. See `SPEC.md`
//! sections 5 to 9.
//!
//! # Conventions
//!
//! - SI units. Snow temperature is in °C.
//! - World axes: `+Y` up, `+X` east, `+Z` south.
//! - Body axes follow glTF: `+Z` forward, `+Y` up, `+X` to the body's left.
//! - Index 0 is the left leg, foot or ski. Index 1 is the right.
//! - Steering input is positive to the right.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;
#[cfg(test)]
extern crate std;

pub mod air;
pub mod crash;
pub mod demo;
pub mod grind;
pub mod heap;
pub mod input;
pub mod math;
pub mod pilot;
pub mod sim;
pub mod ski;
pub mod skier;
pub mod snapshot;
pub mod snow;
pub mod terrain;
pub mod test_hill;
pub mod transition;
pub mod trials;
pub mod walls;
mod way;
pub mod weather;

pub use glam;
