//! All the terrain rings snap on the same grid. Crossing a coarse boundary
//! therefore asks for a strip of every finer ring in that same frame.
//! Prepare one upcoming strip per frame. The view and the uploads still
//! move on the original grid, even on a turn or a missed prediction.
use super::{COARSE, Hill, LEVELS, Rect, Sheet, around, rows};
use glam::DVec2;

#[derive(Default)]
pub(super) struct Strips {
    ready: [Option<Sheet>; LEVELS],
}

impl Strips {
    pub(super) fn get(&self, level: usize, rect: Rect, datum: f64) -> Option<&Sheet> {
        self.ready[level].as_ref().filter(|s| {
            s.rect.lo == rect.lo && s.rect.hi == rect.hi && s.datum.to_bits() == datum.to_bits()
        })
    }

    pub(super) fn prepare(&mut self, hill: &Hill, here: DVec2, step: DVec2, datum: &[f64; LEVELS]) {
        // Only the wider rings need five terrain samples per texel.
        // Give each of the five coarse rings a frame, plus one for
        // uneven steps. Skip cuts and diagonal jumps.
        let ahead = here + step * (LEVELS - COARSE + 1) as f64;
        for level in (COARSE..LEVELS).rev() {
            let old = around(level, here);
            let next = around(level, ahead);
            if (next.lo - old.lo).abs().element_sum() != 2 {
                continue;
            }
            let mut strip = None;
            next.strips(old, |r| strip = Some(r));
            let Some(rect) = strip else { continue };
            let height = datum[level];
            if self.get(level, rect, height).is_none() {
                let strip = rows(hill, level, rect, height, f64::INFINITY, 0);
                self.ready[level] = Some(Sheet::new(level, rect, height, strip));
                break;
            }
        }
    }
}

#[test]
fn crossing_ten_rings_keeps_the_same_ground_and_materials() {
    let hill = Hill::Fixture(Default::default());
    let datum = [128.; LEVELS];
    for axis in [DVec2::X, -DVec2::X, DVec2::Y, -DVec2::Y] {
        let mut strips = Strips::default();
        let step = axis * 0.0625;
        let after = DVec2::splat(0.025) + step * 0.5;
        for frame in (1..=6).rev() {
            strips.prepare(&hill, after - step * f64::from(frame), step, &datum);
        }
        for (l, &height) in datum.iter().enumerate() {
            let old = around(l, after - step);
            around(l, after).strips(old, |r| {
                let cached = strips.get(l, r, height);
                assert_eq!(cached.is_some(), l >= COARSE);
                if let Some(s) = cached {
                    let direct =
                        Sheet::new(l, r, height, rows(&hill, l, r, height, f64::INFINITY, 0));
                    assert_eq!(s.ground, direct.ground);
                    assert_eq!(s.weights, direct.weights);
                    assert!(strips.get(l, r, height + 1.).is_none());
                    assert!(strips.get(l, old, height).is_none());
                }
            });
        }
    }
}
