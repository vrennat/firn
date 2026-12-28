//! The old log format identifies a seeded Mount Firn by expedition-N.
//! Keep the generator here so those descents replay on their original terrain.

use firn_sim::math::Pcg32;
use firn_world::{Mountain, mountains};
use std::sync::Arc;

pub(super) fn mountain(seed: u32) -> Arc<Mountain> {
    // Reuse Firn's sculpted ridgeline, pistes and jumps. The terrain builder
    // uses the new seed for the relief, snow features and obstacle placement.
    // Add seeded cross-slope rollers and wind lips along the centerlines so
    // carving gate to gate feels lively while straight-tucking gets bucked off.
    let mut m = mountains()[0].as_ref().clone();
    m.seed = u64::from(seed);
    m.id = format!("expedition-{seed}");
    m.name = format!("Expedition {seed}");
    let mut rng = Pcg32::new(u64::from(seed), 0xE571_D107);
    let mut extra = Vec::new();
    for line in 0..m.drops.len() {
        let route: Vec<_> = m.route(line).collect();
        let jump_ats: Vec<usize> = m
            .jumps()
            .iter()
            .filter(|j| j.line == line)
            .map(|j| j.at)
            .collect();
        let mut at = 280 + (rng.next_u32() as usize % 120);
        while at + 160 < route.len() {
            if jump_ats.iter().all(|&ja| at.abs_diff(ja) > 65) {
                let (x, z) = route[at];
                let jitter_x = rng.range(-4.0, 4.0);
                let width = rng.range(26.0, 34.0);
                let length = rng.range(26.0, 34.0);
                let height = rng.range(0.75, 1.15);
                if rng.next_u32() & 1 == 0 {
                    extra.push(firn_world::Stamp::Roller(
                        x + jitter_x,
                        z,
                        width,
                        length,
                        height,
                    ));
                } else {
                    extra.push(firn_world::Stamp::WindLip(
                        x + jitter_x,
                        z,
                        width,
                        length,
                        height * 0.85,
                    ));
                }
            }
            at += 360 + (rng.next_u32() as usize % 130);
        }
    }
    m.stamps.extend(extra);
    Arc::new(m)
}
