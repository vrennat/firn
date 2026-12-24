//! The place a tool works on: the one `PLACE=id` names, or the first.
use firn_world::{Mountain, mountain, mountains};
use std::sync::Arc;

pub fn place() -> &'static Arc<Mountain> {
    match std::env::var("PLACE") {
        Ok(id) => mountain(&id).unwrap_or_else(|| panic!("no place called {id}")),
        Err(_) => &mountains()[0],
    }
}
