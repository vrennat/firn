//! The same song gets a different hill on each ride. The music still says
//! where a jump may go. The seed picks among those places and shapes the
//! snow around them.
use super::Bends;
use firn_sim::math::Pcg32;

pub(super) struct Variety {
    pub arc: Bends,
    /// Which of the two hip positions comes first, 0 or 1.
    pub hips: usize,
    /// Which side of the first box has the side hit, 0 or 1.
    pub hits: usize,
    pub rails: Pcg32,
    pub rolls: Pcg32,
}

/// Each part draws from its own stream, so a change to one leaves the others.
fn stream(seed: u32, part: u64) -> Pcg32 {
    Pcg32::new(seed.into(), part)
}

impl Variety {
    pub fn new(seed: u32) -> Self {
        let mut bends = stream(seed, 1);
        // Rails, gates and turns are tuned for a curve about this tight.
        // A longer bend may swing wider for the same turn. Some valleys run
        // almost straight, some swing 26 m from side to side.
        let frequency = bends.range(0.0105, 0.0148);
        let width = (0.00147 / (frequency * frequency)).min(13.) * bends.range(0.3, 1.);
        let mut sides = stream(seed, 2);
        let mut coin = || (sides.next_u32() >> 31) as usize;
        Self {
            arc: Bends {
                width: if coin() == 0 { width } else { -width },
                frequency,
            },
            hips: coin(),
            hits: coin(),
            rails: stream(seed, 3),
            rolls: stream(seed, 4),
        }
    }

    /// Reorders launches of similar strength and varies their height.
    pub fn launches(seed: u32) -> impl FnMut() -> [f64; 2] {
        let mut draw = stream(seed, 5);
        move || [draw.range(-0.2, 0.2), draw.range(-0.15, 0.15)]
    }

    /// Seconds to the next jump past the last strong beat, and its height.
    pub fn onwards(seed: u32) -> impl FnMut() -> [f64; 2] {
        let mut draw = stream(seed, 6);
        move || [draw.range(10., 14.5), draw.unit()]
    }
}
