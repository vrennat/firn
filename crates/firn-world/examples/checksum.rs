//! Prints a number for every part of the built places, to show that a change
//! left them as they were:
//! `cargo run --release -p firn-world --example checksum [id ...]`.
use firn_sim::{terrain::Terrain, weather::presets};
use firn_world::{World, mountains};

struct Sum(u64);
impl Sum {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
    fn add(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0 ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    fn numbers(&mut self, values: impl IntoIterator<Item = f64>) {
        for v in values {
            self.add(&v.to_bits().to_le_bytes());
        }
    }
}

fn main() {
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    let chosen = mountains()
        .iter()
        .filter(|m| wanted.is_empty() || wanted.contains(&m.id));
    for mountain in chosen {
        let start = std::time::Instant::now();
        let mut w = World::build(mountain).expect("world");
        println!("{} in {:.1} s", mountain.id, start.elapsed().as_secs_f64());
        let bytes = w.to_bytes();
        let posts = |step: usize| (mountain.size / step + 1).pow(2);
        // After the header, and before the file's own checksum.
        let (ground, rest) = bytes[12..bytes.len() - 4].split_at(4 * posts(2));
        let (mask, horizon) = rest.split_at(posts(4));
        for (name, part) in [("ground", ground), ("mask", mask), ("horizon", horizon)] {
            let mut sum = Sum::new();
            sum.add(part);
            println!("  {name} {:016x}", sum.0);
        }
        let mut sum = Sum::new();
        for o in w.trees().iter().chain(w.rocks()) {
            sum.numbers([o.position.x, o.position.y, o.position.z, o.radius, o.height]);
            sum.add(&o.variant.to_le_bytes());
        }
        println!(
            "  trees and rocks {} {} {:016x}",
            w.trees().len(),
            w.rocks().len(),
            sum.0
        );
        for preset in &presets() {
            w.apply_conditions(preset, &Default::default());
            let mut sum = Sum::new();
            for i in 0..1100 {
                for j in 0..1100 {
                    let s = w.surface(i as f64 * 2.91, j as f64 * 2.91);
                    sum.numbers([s.height, s.dhdx, s.dhdz]);
                }
            }
            for d in w.drop_points() {
                sum.numbers(d.position.to_array());
                sum.numbers(d.facing.to_array());
            }
            println!("  snow, {} {:016x}", preset.name, sum.0);
        }
        let heights = w.ground().iter();
        let (low, high) = heights.fold((f32::MAX, f32::MIN), |(a, b), &y| (a.min(y), b.max(y)));
        println!("  heights {low} {high}");
    }
}
