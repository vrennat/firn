//! Little-endian v1. Cache only the expensive static inputs. Regenerate
//! placement and land maps, and apply weather independently of the seed.
use crate::{M, Mountainside, N, World, maps, sample::Sample, snow};
use std::io::Read;
/// Name, layout version and a hash of what the mountain is made from, so that a
/// saved copy of an older mountain is built again. Raise the version when the
/// layout or the generator's code changes.
const MAGIC: &[u8; 8] = &magic(4);

const fn magic(version: u8) -> [u8; 8] {
    let mut hash = 0x811c_9dc5_u32;
    let sources = [crate::MOUNTAIN.as_bytes(), crate::TARGETS.as_bytes()];
    let mut i = 0;
    while i < sources.len() {
        let mut k = 0;
        while k < sources[i].len() {
            hash = (hash ^ sources[i][k] as u32).wrapping_mul(0x0100_0193);
            k += 1;
        }
        i += 1;
    }
    let [a, b, c, _] = hash.to_le_bytes();
    [b'F', b'I', b'R', b'N', version, a, b, c]
}
const PAYLOAD: usize = 4 * N * N + M * M + maps::H * maps::H * 16;

fn checksum(data: &[u8]) -> u32 {
    data.iter()
        .fold(2166136261, |h, &b| (h ^ b as u32).wrapping_mul(16777619))
}
fn take<const K: usize>(input: &mut &[u8]) -> Result<[u8; K], String> {
    let mut out = [0; K];
    input
        .read_exact(&mut out)
        .map_err(|_| "short world cache")?;
    Ok(out)
}
fn parse_raw(bytes: &[u8]) -> Result<(Mountainside, Vec<maps::Horizon>), String> {
    if !(PAYLOAD + 20..=PAYLOAD + 1024).contains(&bytes.len()) || !bytes.starts_with(MAGIC) {
        return Err("invalid world size or version".into());
    }
    let (body, mut end) = bytes.split_at(bytes.len() - 4);
    if checksum(body) != u32::from_le_bytes(take(&mut end)?) {
        return Err("world checksum mismatch".into());
    }
    let mut src = &body[8..];
    let seed = u64::from_le_bytes(take(&mut src)?);
    let mut drops: [(String, f64, f64); 6] = Default::default();
    for drop in &mut drops {
        let len = take::<1>(&mut src)?[0] as usize;
        if !(1..=128).contains(&len) {
            return Err("invalid drop name length".into());
        }
        let name =
            std::str::from_utf8(src.get(..len).ok_or("short name")?).map_err(|_| "invalid name")?;
        src = &src[len..];
        let x = f64::from_le_bytes(take(&mut src)?);
        let z = f64::from_le_bytes(take(&mut src)?);
        if !(0.0..3200.).contains(&x) || !(0.0..3200.).contains(&z) {
            return Err("drop outside world".into());
        }
        *drop = (name.into(), x, z);
    }
    if src.len() != PAYLOAD {
        return Err("invalid payload length".into());
    }
    let mut ground = Vec::with_capacity(N * N);
    for _ in 0..N * N {
        let y = f32::from_le_bytes(take(&mut src)?);
        if !(-500.0..9000.).contains(&y) {
            return Err("invalid ground".into());
        }
        ground.push(y)
    }
    let (m, rays) = src.split_at(M * M);
    if m.iter().any(|&b| b > 15) {
        return Err("invalid mask".into());
    }
    let horizon = rays.as_chunks::<16>().0.to_vec();
    Ok((
        Mountainside {
            ground,
            mask: m.to_vec(),
            drops,
            seed,
        },
        horizon,
    ))
}

/// Incremental decoder for `world.bin` so single-threaded targets (like `wasm32`)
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
                let grid = side
                    .ground
                    .iter()
                    .map(|&y| Sample { y, amplitude: 0. })
                    .collect();
                let land = maps::derive(&side);
                let world = World {
                    grid,
                    land,
                    side: *side,
                    horizon,
                    placement: Default::default(),
                    snow: snow::Snow::bare(),
                    drops: vec![],
                };
                self.stage = DecodeStage::Derived {
                    world: Box::new(world),
                };
                None
            }
            DecodeStage::Derived { mut world } => {
                world.placement = maps::Placement::build(&world);
                world.update_drops();
                Some(*world)
            }
            DecodeStage::Done => None,
        }
    }
}

impl World {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(PAYLOAD + 1024);
        bytes.extend(MAGIC);
        bytes.extend(self.seed().to_le_bytes());
        for (name, x, z) in &self.side.drops {
            bytes.push(name.len() as u8);
            bytes.extend(name.as_bytes());
            bytes.extend(x.to_le_bytes());
            bytes.extend(z.to_le_bytes());
        }
        for &y in self.ground() {
            bytes.extend(y.to_le_bytes())
        }
        bytes.extend(&self.side.mask);
        bytes.extend(self.horizon.as_flattened());
        bytes.extend(checksum(&bytes).to_le_bytes());
        bytes
    }
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        let (side, horizon) = parse_raw(bytes)?;
        Ok(Self::assemble(side, horizon))
    }
    /// Validates and parses `world.bin`, returning an incremental [`WorldDecode`]
    /// that derives land maps and obstacle placement in separate frames.
    pub fn begin_from_bytes(bytes: &[u8]) -> Result<WorldDecode, String> {
        let (side, horizon) = parse_raw(bytes)?;
        Ok(WorldDecode {
            stage: DecodeStage::Parsed {
                side: Box::new(side),
                horizon,
            },
        })
    }
}
