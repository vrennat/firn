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

impl SkinMesh {
    pub fn add(&mut self, other: &Self) {
        let base = self.vertices.len() as u32;
        self.vertices.extend_from_slice(&other.vertices);
        self.indices.extend(other.indices.iter().map(|i| i + base));
    }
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
    /// Loose powder thrown high enough to reach the jacket, 0 to 1.
    pub high_spray: f32,
    /// How much of it reached the whole body in a fall, also 0 to 1.
    pub packed_snow: f32,
    /// Snow pressed into the left, right, front and back of the hips and chest.
    pub contact_snow: [glam::Vec4; 2],
    /// The same on head, arms and legs, by bone.
    pub limb_snow: crate::character::dusted::Coat,
    /// How wet the clothes are on the legs and above the hips, 0 to 1.
    pub wet: glam::Vec4,
    /// The wind in the clothes.
    pub cloth: crate::character::cloth::Blown,
}

/// Explicit PBR material class for rigid props and scenery.
#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PropMat {
    /// Painted metal, plastic, cloth, flags, plaster, plain tint.
    #[default]
    Plain = 0,
    /// PBR array layer 0: furrowed conifer / birch bark.
    Bark = 1,
    /// PBR array layer 1: alpine planks / weathered timber.
    Timber = 2,
    /// PBR array layer 2: fractured alpine granite / cliff stone.
    Stone = 3,
    /// PBR array layer 3: coursed building stone masonry.
    Masonry = 4,
    /// PBR array layer 4: glacial ice / serac / icefall.
    Ice = 5,
    /// PBR array layer 5: brushed / weathered steel & rust.
    Metal = 6,
    /// PBR array layer 6: alpine shingles / roof.
    Roof = 7,
    /// PBR array layer 7: organic snow pillow / cap.
    Snow = 8,
    /// Alpha-tested foliage cards (`meta[3]` selects card layer 0..3).
    Foliage = 9,
    /// Architectural glass with 3D parallax interior room mapping.
    Window = 10,
    /// Tinted gondola glazing. Only uphill cars have passengers.
    CabinGlass = 11,
}

impl PropMat {
    /// Infers a reasonable PBR material for legacy colour-only vertices.
    pub fn infer(color: [f32; 4]) -> Self {
        let [r, g, b, a] = color;
        if a < -0.5 {
            return Self::Plain;
        }
        if a >= 2.35 {
            return Self::Metal;
        }
        if a >= 0.85 && r > 0.7 && g > 0.8 && b > 0.85 {
            return Self::Snow;
        }
        if b > r * 1.55 && g > (r * 1.22).max(0.2) && a < 0.6 {
            return Self::Ice;
        }
        if r > b * 1.55 && g > r * 0.3 && r > 0.08 && a < 0.6 {
            return Self::Timber;
        }
        if r.max(g).max(b) < 0.48 && b >= r * 0.9 && (0. ..0.6).contains(&a) {
            return Self::Stone;
        }
        Self::Plain
    }
}

/// The same mesh with corners that are alike in every way kept once, so that the chip
/// works each of them out once.
pub fn weld<V: Pod>(vertices: &[V], indices: &[u32]) -> (Vec<V>, Vec<u32>) {
    let mut places = std::collections::HashMap::new();
    let mut kept = vec![];
    let indices = indices.iter().map(|i| {
        let vertex = &vertices[*i as usize];
        *places.entry(bytemuck::bytes_of(vertex)).or_insert_with(|| {
            kept.push(*vertex);
            kept.len() as u32 - 1
        })
    });
    let indices = indices.collect();
    (kept, indices)
}

/// Vertex of trees, rocks and other rigid props.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct PropVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    /// Linear RGB. Alpha: snow affinity (0..1), emissive (<0), or metal shine (>=2).
    pub color: [f32; 4],
    /// Authored UVs (0,0 falls back to seamless world triplanar projection for solid PBR mats).
    pub uv: [f32; 2],
    /// `[ao (0..1), flex weight (0..1) or packed bough hinge, mat_id (PropMat as f32), extra (roughness or foliage layer)]`.
    pub meta: [f32; 4],
}

impl PropVertex {
    #[inline]
    pub fn new(
        position: [f32; 3],
        normal: [f32; 3],
        color: [f32; 4],
        uv: [f32; 2],
        ao: f32,
        flex: f32,
        mat: PropMat,
        extra: f32,
    ) -> Self {
        Self {
            position,
            normal,
            color,
            uv,
            meta: [ao, flex, mat as u8 as f32, extra],
        }
    }

    #[inline]
    pub fn simple(position: [f32; 3], normal: [f32; 3], color: [f32; 4]) -> Self {
        Self::new(
            position,
            normal,
            color,
            [0., 0.],
            1.0,
            0.0,
            PropMat::infer(color),
            0.0,
        )
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PropMesh {
    pub vertices: Vec<PropVertex>,
    pub indices: Vec<u32>,
}
