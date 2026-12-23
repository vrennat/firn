//! Snow: layers, contact mechanics and memory of what skis did to it.

pub mod contact;
pub mod layer;
pub mod marks;
pub mod profile;
pub mod spray;
pub mod surface;
pub mod tiles;

pub use layer::{Grain, Layer, MAX_LAYERS, SnowColumn};
pub use marks::{CORDUROY_SPACING, Marks, SkiMark};
pub use profile::{ContactProfile, SnowPreset, SnowTuning};
pub use spray::{Parcel, Spray, Thrown};
pub use surface::{SURFACE_KINDS, SurfaceDesc, SurfaceKind};
pub use tiles::{CELL, Cell, SnowTiles, TILE_CELLS, Tile, TileKey, TrackLevel, TrackTile};
