//! Where the edges of lips are, and in a park the good landings below them, so that they
//! can be marked for a skier.
use crate::{Jump, Lip, Mountain, World};

/// One of a pair of flexible markers at a lip, or where the landing of a jump begins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marker {
    pub x: f64,
    pub z: f64,
    /// Level direction away from the skier's path, as (x, z).
    pub out: (f64, f64),
    /// Stands at the edge of a drop, not at a kicker or a landing.
    pub cliff: bool,
}

impl Mountain {
    /// Both edges of every jump beside a line, a pair at a time.
    pub fn markers(&self) -> impl Iterator<Item = Marker> + '_ {
        self.jumps().iter().flat_map(|jump: &Jump| {
            let ((x, z), (dx, dz)) = self.lip(jump);
            [-1., 1.].map(|side| {
                let out = (dz * side, -dx * side);
                let far = jump.width * 1.05;
                Marker {
                    x: x + out.0 * far,
                    z: z + out.1 * far,
                    out,
                    cliff: jump.lip == Lip::Drop,
                }
            })
        })
    }
}

impl World {
    /// The marked edges of every lip and landing, a pair at a time.
    pub fn markers(&self) -> Vec<Marker> {
        let mut all: Vec<_> = self.mountain().markers().collect();
        if let Some(park) = self.park() {
            all.extend(park.markers());
        }
        all
    }
}
