//! Vertex layouts shared by mesh generators and the renderer.

use bytemuck::{Pod, Zeroable};

/// Most bones a skinned mesh may use.
pub const MAX_BONES: usize = 96;

/// Metres that the largest value of [`SkinVertex::edge`] stands for.
pub const EDGE_RANGE: f32 = 0.25;

/// Vertex of the skier. What it is made of and its colours come from the
/// material in `slot`, so that a new colour needs no new mesh.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct SkinVertex {
    pub position: [f32; 3],
    /// Unit normal, then how open the spot is to the light around it, 0 to 1.
    pub normal: [i16; 4],
    /// Metres around and along the piece of clothing.
    pub cloth: [f32; 2],
    /// Signed distance into the second colour, into the trim, and from the
    /// nearest seam, in [`EDGE_RANGE`]; then how much the cloth creases, 0 to 1.
    pub edge: [i16; 4],
    /// Material, snow adhesion (0 to 255), hidden under a worn lens, ski (1 or 2).
    pub slot: [u8; 4],
    pub joints: [u8; 4],
    /// Sums to 255.
    pub weights: [u8; 4],
}

/// Bind-pose mesh. Bone matrices given to the renderer map bind pose to a
/// camera-independent frame around `origin` (see `SkinPose`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkinMesh {
    pub vertices: Vec<SkinVertex>,
    pub indices: Vec<u32>,
}

/// Bone matrices for one frame. World position = `origin + (m * bind_position)`.
/// The origin is f64 so nothing jitters kilometres from the world centre.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkinPose {
    pub origin: glam::DVec3,
    pub bones: Vec<glam::Mat4>,
    /// Fade only released equipment during retrieval, 0 when fully visible.
    pub retrieving: [f32; 2],
    /// Snow stuck to clothing, 0 to 1.
    pub snow_cling: f32,
    /// How much of it reached the whole body in a fall, also 0 to 1.
    pub packed_snow: f32,
}

/// Vertex of trees, rocks and other rigid props.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct PropVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    /// Linear RGB. Alpha is how readily snow lies here.
    pub color: [f32; 4],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PropMesh {
    pub vertices: Vec<PropVertex>,
    pub indices: Vec<u32>,
}
