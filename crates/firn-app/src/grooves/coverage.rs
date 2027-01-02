//! One bit per scroll step of a line map. We only skip filtering where the
//! whole footprint is clear, including the bilinear taps across a wrap.
use super::{InstanceData, N, STEP};
use glam::{IVec2, Vec2, Vec4Swizzles};

const SIDE: usize = (N / STEP) as usize;
const FULL: u64 = (1 << SIDE) - 1;

pub(super) struct Coverage([u64; SIDE]);

impl Coverage {
    pub(super) fn empty() -> Self {
        Self([0; SIDE])
    }

    pub(super) fn clear(&mut self, axis: usize, start: i32, count: i32) {
        debug_assert_eq!(start % STEP, 0);
        debug_assert_eq!(count % STEP, 0);
        let first = (start / STEP).rem_euclid(SIDE as i32) as usize;
        for i in first..first + (count / STEP) as usize {
            let index = i % SIDE;
            if axis == 0 {
                for row in &mut self.0 {
                    *row &= !(1 << index);
                }
            } else {
                self.0[index] = 0;
            }
        }
    }

    pub(super) fn add(&mut self, stamps: &[InstanceData]) {
        for [path, across, ..] in stamps {
            // Bound the quad in grooves.wgsl, including its 60 cm end fade.
            // A quad spanning a wrap is submitted once for each piece.
            let side = across.w;
            let radius = path.zw().abs() * 0.5 + Vec2::splat(2. * across.z + 1.);
            let low = (path.xy() - radius / side) * SIDE as f32;
            let high = (path.xy() + radius / side) * SIDE as f32;
            let lo = low
                .floor()
                .as_ivec2()
                .clamp(IVec2::ZERO, IVec2::splat(SIDE as i32));
            let hi = high
                .floor()
                .as_ivec2()
                .clamp(IVec2::ZERO, IVec2::splat(SIDE as i32 - 1));
            let mask = ((1u64 << (hi.x + 1)) - 1) & (FULL << lo.x);
            for z in lo.y..=hi.y {
                self.0[z as usize] |= mask;
            }
        }
    }

    pub(super) fn padded(&self) -> [[u32; 4]; SIDE / 2] {
        // Expand after clearing, so a stripe cleared this frame still sees
        // the neighbouring stamps. Keep the same periodicity as the map.
        let row = |i: usize| {
            let bits = self.0[(i + SIDE - 1) % SIDE] | self.0[i] | self.0[(i + 1) % SIDE];
            let wide =
                bits | (bits << 1) | (bits >> 1) | (bits >> (SIDE - 1)) | (bits << (SIDE - 1));
            [wide as u32, ((wide & FULL) >> 32) as u32]
        };
        std::array::from_fn(|i| {
            let [a, b] = row(i * 2);
            let [c, d] = row(i * 2 + 1);
            [a, b, c, d]
        })
    }
}

#[test]
fn clearing_the_wrap_keeps_the_filter_margin() {
    use glam::Vec4;
    let mut map = Coverage::empty();
    let test = |m: &Coverage, x: usize, y: usize| {
        m.padded()[y / 2][2 * (y % 2) + x / 32] & (1 << (x % 32)) != 0
    };
    let mut stamp = [Vec4::ZERO; 5];
    stamp[0] = Vec4::new(0., 0., 0.4, 0.);
    stamp[1] = Vec4::new(0., 1., 0.08, 76.8);
    map.add(&[stamp]);
    assert!(test(&map, 47, 47));
    assert!(!test(&map, 32, 0));
    map.clear(0, -STEP, STEP);
    assert!(test(&map, 47, 0));
    map.clear(1, 0, STEP);
    assert!(!test(&map, 0, 0));
}
