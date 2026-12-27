//! The place a tool works on: the one `PLACE=id` names, or the first.
use firn_world::{Mountain, mountain, mountains};
use std::sync::Arc;

#[allow(dead_code)]
pub fn place() -> &'static Arc<Mountain> {
    match std::env::var("PLACE") {
        Ok(id) => mountain(&id).unwrap_or_else(|| panic!("no place called {id}")),
        Err(_) => &mountains()[0],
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
