//! Where the edges of lips are, so that they can be marked for a skier.
use crate::{Jump, Lip, Mountain};

/// One of a pair of flexible markers at a lip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marker {
    pub x: f64,
    pub z: f64,
    /// Level direction away from the skier's path, as (x, z).
    pub out: (f64, f64),
    /// Stands at the edge of a drop, not at a kicker.
    pub cliff: bool,
    /// A long run-in needs a taller pair of pennants.
    pub tall: bool,
}

impl Mountain {
    /// Both edges of each jump, followed by one pole at each practice slide.
    pub fn markers(&self) -> impl Iterator<Item = Marker> + '_ {
        let lips = self.jumps().iter().flat_map(|jump: &Jump| {
            let ((x, z), (dx, dz)) = self.lip(jump);
            [-1., 1.].map(|side| {
                let out = (dz * side, -dx * side);
                let far = jump.width * 1.05;
                Marker {
                    x: x + out.0 * far,
                    z: z + out.1 * far,
                    out,
                    cliff: jump.lip == Lip::Drop,
                    tall: self.id == "horseshoe" && self.drops[jump.line].freestyle,
                }
            })
        });
        // The practice slides face east. A single short pole on the
        // left of each entrance keeps the gaps open to pass through.
        let slides = self
            .rails
            .iter()
            .filter(|r| {
                self.id == "horseshoe" && (2244. ..=2276.).contains(&r.at.1) && r.at.0 < 500.
            })
            .map(|r| Marker {
                x: r.at.0,
                z: r.at.1 - 2.3,
                out: (0., -1.),
                cliff: false,
                tall: false,
            });
        lips.chain(slides)
    }
}
