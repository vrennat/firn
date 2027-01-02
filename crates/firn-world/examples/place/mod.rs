//! Where the tools in this folder ski.
use firn_sim::sim::Spawn;
use firn_world::{HOME, Mountain, World, mountain};
use glam::DVec3;
use std::sync::Arc;

#[allow(dead_code)]
pub fn home() -> &'static Arc<Mountain> {
    mountain(HOME).expect("the home mountain")
}

/// The way into the superpipe, just above its first wall, at a speed in m/s.
#[allow(dead_code)]
pub fn spillway(world: &World, speed: f64) -> Spawn {
    let m = world.mountain();
    let line = m.drops.iter().position(|d| d.name == "Spillway");
    let way: Vec<_> = m.route(line.expect("the pipe")).skip(60).take(10).collect();
    let ((x, z), (ax, az)) = (way[0], way[9]);
    Spawn {
        x,
        z,
        heading: DVec3::new(ax - x, 0.0, az - z).normalize(),
        speed,
    }
}

/// Advances `at` to the nearest point within the next 60 samples and aims 45 ahead.
#[allow(dead_code)]
pub fn aim_ahead(path: &[(f64, f64)], at: &mut usize, x: f64, z: f64) -> (f64, f64) {
    let far = |k: usize| (path[k].0 - x).hypot(path[k].1 - z);
    *at = (*at..(*at + 60).min(path.len()))
        .min_by(|a, b| far(*a).total_cmp(&far(*b)))
        .unwrap_or(*at);
    path[(*at + 45).min(path.len() - 1)]
}
