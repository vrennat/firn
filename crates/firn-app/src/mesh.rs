//! Vertex layouts shared by mesh generators and the renderer.

use bytemuck::{Pod, Zeroable};

/// Most bones a skinned mesh may use.
pub const MAX_BONES: usize = 96;

/// Vertex of the skier. `material` packs shading: x gloss 0..1, y metal 0..1,
/// z snow-cling mask 0..1 (how readily snow sticks), w glow/unused.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct SkinVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    /// Linear RGB, alpha unused.
    pub color: [f32; 4],
    pub material: [f32; 4],
    pub joints: [u16; 4],
    /// Sums to 1.
    pub weights: [f32; 4],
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
    /// Snow stuck to clothing, 0 to 1.
    pub snow_cling: f32,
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
