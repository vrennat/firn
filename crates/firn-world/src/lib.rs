//! Firn's southern face. Positions are metres from the NW corner, heights ASL.
#![forbid(unsafe_code)]
pub use firn_sim;
mod generate;
mod sample;
pub mod stats;
#[cfg(feature="fit")]
pub mod real;
pub use generate::{Mountain,Relief,Stamp};
pub const N:usize=1601;
pub const M:usize=801;
pub const DEFAULT_SEED:u64=27;
pub struct Mountainside{
    ground:Vec<f32>,
    mask:Vec<u8>,
    seed:u64,
    drops:[(String,f64,f64);6],
}
impl Mountainside{
    pub fn statistics(&self)->stats::Stats{stats::measure(&self.ground,N)}
}
