//! Built worlds as files, little-endian. Only the expensive static inputs are in
//! them. Placement and land maps are made again, and weather is applied apart.
use crate::mountain::Ground;
use crate::park::Park;
use crate::{Mountain, Mountainside, World, maps, sample::Sample, snow};
use std::sync::Arc;

/// Name of the format, then the `Mountain::key` of what the world was built from.
const NAME: &[u8; 4] = b"FIRN";
const HEAD: usize = 12;

fn checksum(data: &[u8]) -> u32 {
    data.iter()
        .fold(2166136261, |h, &b| (h ^ b as u32).wrapping_mul(16777619))
}

/// Whether a file that starts like this holds the present world of `mountain`.
pub fn is_current(mountain: &Mountain, head: &[u8]) -> bool {
    head.starts_with(&header(mountain))
}
fn header(mountain: &Mountain) -> [u8; HEAD] {
    let mut head = [0; HEAD];
    head[..4].copy_from_slice(NAME);
    head[4..].copy_from_slice(&mountain.key.to_le_bytes());
    head
}

fn parse_raw(
    mountain: &Arc<Mountain>,
    bytes: &[u8],
) -> Result<(Mountainside, Vec<maps::Horizon>), String> {
    if !is_current(mountain, bytes) {
        return Err("not made from this mountain by this build".into());
    }
    let mut side = Mountainside {
        mountain: mountain.clone(),
        ground: vec![],
        mask: vec![],
        park: None,
    };
    let ground = 4 * side.n() * side.n();
    let mask = side.m() * side.m();
    let rays = 16 * maps::horizon_posts(mountain.size).pow(2);
    if bytes.len() != HEAD + ground + mask + rays + 4 {
        return Err("invalid world size".into());
    }
    let (body, end) = bytes.split_at(bytes.len() - 4);
    if checksum(body).to_le_bytes() != end {
        return Err("world checksum mismatch".into());
    }
    let (ground, rest) = body[HEAD..].split_at(ground);
    side.ground = (ground.as_chunks::<4>().0.iter())
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    if side.ground.iter().any(|y| !(-500.0..9000.).contains(y)) {
        return Err("invalid ground".into());
    }
    let (mask, rays) = rest.split_at(mask);
    if mask.iter().any(|&b| b > 31) {
        return Err("invalid mask".into());
    }
    side.mask = mask.to_vec();
    if let Ground::Lanes(plan) = &mountain.ground {
        let park = Park::build(plan, mountain.size, mountain.heights, mountain.seed);
        side.park = Some(Box::new(park));
    }
    Ok((side, rays.as_chunks::<16>().0.to_vec()))
}

/// Incremental decoder for a built world so single-threaded targets (like `wasm32`)
/// can assemble derived maps and obstacle placement across frames without freezing.
pub struct WorldDecode {
    stage: DecodeStage,
}

enum DecodeStage {
    Parsed {
        side: Box<Mountainside>,
        horizon: Vec<maps::Horizon>,
    },
    Derived {
        world: Box<World>,
    },
    Done,
}

impl WorldDecode {
    /// Progress fraction in `0.0..=1.0`.
    pub fn progress(&self) -> f32 {
        match self.stage {
            DecodeStage::Parsed { .. } => 0.35,
            DecodeStage::Derived { .. } => 0.70,
            DecodeStage::Done => 1.0,
        }
    }

    /// Advances one assembly stage. Returns `Some(world)` on the final stage.
    pub fn step(&mut self) -> Option<World> {
        let current = std::mem::replace(&mut self.stage, DecodeStage::Done);
        match current {
            DecodeStage::Parsed { side, horizon } => {
                self.stage = DecodeStage::Derived {
                    world: Box::new(World::bare(*side, horizon)),
                };
                None
            }
            DecodeStage::Derived { mut world } => {
                world.furnish();
                Some(*world)
            }
            DecodeStage::Done => None,
        }
    }
}

impl World {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend(header(self.mountain()));
        for &y in self.ground() {
            bytes.extend(y.to_le_bytes())
        }
        bytes.extend(&self.side.mask);
        bytes.extend(self.horizon.as_flattened());
        bytes.extend(checksum(&bytes).to_le_bytes());
        bytes
    }
    /// Reads a world back, unless its mountain or the builder changed since.
    pub fn from_bytes(mountain: &Arc<Mountain>, bytes: &[u8]) -> Result<Self, String> {
        let (side, horizon) = parse_raw(mountain, bytes)?;
        Ok(Self::assemble(side, horizon))
    }
    /// Validates and parses a built world, returning an incremental [`WorldDecode`]
    /// that derives land maps and obstacle placement in separate frames.
    pub fn begin_from_bytes(mountain: &Arc<Mountain>, bytes: &[u8]) -> Result<WorldDecode, String> {
        let (side, horizon) = parse_raw(mountain, bytes)?;
        Ok(WorldDecode {
            stage: DecodeStage::Parsed {
                side: Box::new(side),
                horizon,
            },
        })
    }

    /// The ground with its land maps, still without trees, rocks and drops.
    pub(crate) fn bare(side: Mountainside, horizon: Vec<maps::Horizon>) -> Self {
        Self {
            grid: (side.ground.iter())
                .map(|&y| Sample { y, amplitude: 0. })
                .collect(),
            land: maps::derive(&side),
            snow: snow::Snow::bare(side.m(), &Default::default()),
            side,
            horizon,
            placement: Default::default(),
            props: Default::default(),
            drops: vec![],
            rails: Default::default(),
            finishes: vec![],
        }
    }
}
