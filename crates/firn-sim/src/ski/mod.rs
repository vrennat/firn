//! Skis: shape, bending, and the solve that balances them against the snow
//! (SPEC section 7).

pub mod beam;
mod displacement;
pub use displacement::launch;
pub mod shape;
pub mod sled;
pub mod solver;

pub use shape::{SkiPreset, SkiShape};
pub use sled::Sled;
pub use solver::{
    Body, ExternalLoad, Ski, SkiReport, SolverTuning, TracePoint, free_flight, step_body,
};
