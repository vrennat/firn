//! Skis every jump of the mountain four ways, gliding and in a tuck, without and with a
//! pop, and tells how hard it came down: `cargo run --release -p firn-world --example jumps`.
//! `WEATHER` picks a preset, `SKI=carver` other skis and `BAD=1` prints only the jumps that
//! somebody does not stand.
//!
//! Each way shows the speed at the lip, m/s, the time in the air, s, how far that carries,
//! m, the speed straight into the snow, m/s, and its share of what a skier stands, in
//! percent. `FELL` is a crash.

use firn_sim::ski::SkiPreset;
use firn_sim::weather::presets;
use firn_world::leaps::{Told, WAYS, leap, leaps};
use firn_world::{rehearsal, share};

fn main() {
    let set = |name: &str| std::env::var(name).ok();
    let weather: usize = set("WEATHER").and_then(|w| w.parse().ok()).unwrap_or(1);
    let ski = match set("SKI").as_deref() {
        Some("carver") => SkiPreset::Carver,
        Some("powder") => SkiPreset::Powder,
        _ => SkiPreset::AllMountain,
    };
    let bad = set("BAD").is_some();
    let world = rehearsal::world(&presets()[weather]);
    let jumps = leaps(&world);
    let told: Vec<[Told; 4]> = share(&jumps, |jump| {
        WAYS.map(|way| leap(&world, jump, jump.from, way, ski))
    });
    println!(
        "{:37} {}",
        presets()[weather].name,
        ["glide", "tuck", "glide and pop", "tuck and pop"]
            .map(|w| format!("| {w:33}"))
            .concat()
    );
    let mut fell = [0; 4];
    let mut tight = [0; 4];
    for (jump, told) in jumps.iter().zip(&told) {
        for (k, t) in told.iter().enumerate() {
            fell[k] += usize::from(t.fell);
            tight[k] += usize::from(!t.fell && t.share > 0.85);
        }
        if !bad || told.iter().any(|t| t.fell || t.share > 0.85) {
            println!(
                "  {:2} {:32} {}",
                jump.line + 1,
                jump.name,
                told.map(|t| format!("| {}", one(&t))).concat()
            );
        }
    }
    println!(
        "{} jumps. Fell {fell:?}, stood with less than 15 % to spare {tight:?}",
        jumps.len()
    );
}

fn one(t: &Told) -> String {
    format!(
        "{:4.1} {:4.2} s {:3.0} m {:4.1} {:3.0} % {}",
        t.speed,
        t.air,
        t.far,
        t.into,
        100.0 * t.share,
        if t.fell { "FELL " } else { "     " }
    )
}
