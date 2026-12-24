//! Isolate the first write to each snow tile from the solver and renderer.
//! cargo run --release -p firn-sim --example solver_tiles

use std::hint::black_box;
use std::time::Instant;

use firn_sim::snow::{CELL, SnowTiles, TILE_CELLS};

fn main() {
    const N: usize = 1024;
    let width = CELL * TILE_CELLS as f64;
    println!("run,phase,tiles,p50_us,p95_us,p99_us,max_us");
    for run in 1..=3 {
        let mut tiles = SnowTiles::new(N);
        // The second traverse evicts the first. Returning to the starting
        // line then exercises restoration from the coarse track archive.
        for (phase, first) in [("empty", 0), ("evict", N), ("restore", 0)] {
            let mut times = Vec::with_capacity(N);
            for i in first..first + N {
                let x = i as f64 * width + 0.1;
                let start = Instant::now();
                tiles.edit(x, 1.0, |cell| cell.packed = 0.1);
                times.push(start.elapsed().as_secs_f64() * 1e6);
            }
            assert_eq!(black_box(&tiles).len(), N);
            times.sort_unstable_by(f64::total_cmp);
            println!(
                "{run},{phase},{N},{:.3},{:.3},{:.3},{:.3}",
                times[N / 2],
                times[N * 95 / 100],
                times[N * 99 / 100],
                times[N - 1]
            );
        }
    }
}
