//! Where to face after a restart.

use glam::DVec3;

use crate::math::{fmax, fmin};
use crate::sim::Spawn;
use crate::terrain::Terrain;

/// Room wanted ahead, and to each side of the line, m.
const AHEAD: f64 = 30.0;
const BESIDE: f64 = 1.5;
/// The furthest to turn away from the old line, in steps of 10 degrees.
const TURNS: i32 = 7;

/// How far the way from `at` along `heading` is free, m, up to `AHEAD`.
fn free(terrain: &dyn Terrain, at: Spawn, heading: DVec3) -> f64 {
    let mut room = AHEAD;
    let middle = heading * (0.5 * AHEAD);
    let (x, z) = (at.x + middle.x, at.z + middle.z);
    terrain.obstacles(x, z, 0.5 * AHEAD + BESIDE, &mut |o| {
        let to = DVec3::new(o.position.x - at.x, 0.0, o.position.z - at.z);
        let ahead = to.dot(heading);
        let beside = (to - heading * ahead).length();
        if ahead > -o.radius && beside < o.radius + BESIDE {
            room = fmin(room, fmax(ahead - o.radius, 0.0));
        }
    });
    room
}

/// The same spot, turned as little as it takes to have open snow ahead. Whoever
/// restarts after running into a tree does not want to face that tree again.
pub(crate) fn clear(terrain: &dyn Terrain, at: Spawn) -> Spawn {
    let mut best = (0.0, at.heading);
    for turn in (0..=TURNS).flat_map(|i| [i, -i]) {
        let angle = (f64::from(turn) * 10.0).to_radians();
        let heading = glam::DQuat::from_rotation_y(angle) * at.heading;
        let room = free(terrain, at, heading);
        if room > best.0 {
            best = (room, heading);
        }
        if room >= AHEAD {
            break;
        }
    }
    Spawn {
        heading: best.1,
        ..at
    }
}
