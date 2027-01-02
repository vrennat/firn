//! The last seconds of a song on the ridge. Most songs fade out, and the
//! lights would go out with them. Instead three waves leave the skis, a crest
//! runs ahead down the valley, and the ridge stays lit behind the results.
use super::{Lights, smooth};
use glam::Vec4;

/// Seconds before the end at which the last glow begins.
const LAST: f32 = 3.2;
/// Each wave starts as the one before it has run out.
const WAVES: [f32; 3] = [2.5, 1.8, 1.1];
/// How long a wave takes, as `percussion` in frost.wgsl draws it.
const RUN: f32 = 0.6;
/// The crest reaches the last crystals in sight as the song ends.
const REACH: f32 = 430.;

/// How strongly the crest lights a place this far down the valley.
fn crest(ahead: f32, left: f32) -> f32 {
    let front = REACH * (1. - left / WAVES[0]);
    let gap = (ahead - front) / 46.;
    smooth(1. - gap.abs()) * smooth(left / 0.3)
}

impl Lights {
    /// `left` is the time to the end of the song, `z` where the skier is.
    pub(super) fn last_glow(&mut self, left: f32, z: f32) {
        if left >= LAST {
            return;
        }
        let rise = smooth((LAST - left) / 2.);
        let rest = 1. - 0.25 * smooth(1. - left / 0.85);
        self.timing.y = self.timing.y.max(rise * rest);
        self.timing.z = self.timing.z.max(0.45 * rise);
        self.counts.w = self.counts.w.max(rise * rest);
        // Ahead of the hits of the song, which still run out.
        for at in WAVES {
            if (at - RUN..=at).contains(&left) {
                self.strokes.rotate_right(1);
                self.strokes[0] = Vec4::new(at - left, 1., 1., 0.);
            }
        }
        for wave in &mut self.waves {
            wave.y = wave.y.max(0.4 * rise);
        }
        self.run(left, z);
    }

    /// The results show a new best: one more wave and one quick crest, and the
    /// ridge brightens with them. `age` is how long the results are up.
    pub(in crate::rhythm) fn new_best(&mut self, age: f32, z: f32) {
        // From behind the skier, so the crest does not start in full light.
        let left = WAVES[0] + 0.3 - 1.7 * age;
        if left <= 0. {
            return;
        }
        let lift = smooth(age / 0.4) * smooth(left / 1.2);
        self.timing.y += (1. - self.timing.y) * lift;
        self.timing.z += (0.8 - self.timing.z).max(0.) * lift;
        self.counts.w += (1. - self.counts.w) * lift;
        // Slower than a drum hit, so it reads as a glow and not as a flash.
        let wave = 0.6 * age;
        if wave <= RUN {
            self.strokes.rotate_right(1);
            self.strokes[0] = Vec4::new(wave, 1., 1., 0.);
        }
        self.run(left, z);
    }

    fn run(&mut self, left: f32, z: f32) {
        for row in &mut self.ridges {
            row.w = row.w.max(crest(row.x - z, left));
        }
        for wave in &mut self.waves {
            let light = crest(wave.x, left);
            wave.y = wave.y.max(light);
            wave.z = wave.z.max(light);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;

    fn at(left: f32) -> Lights {
        let mut lights = Lights::zeroed();
        for (i, row) in lights.ridges.iter_mut().enumerate() {
            row.x = 1000. + i as f32 * 15.;
        }
        lights.last_glow(left, 1000.);
        lights
    }

    #[test]
    fn a_quiet_ending_still_lights_the_ridge_and_leaves_it_lit() {
        assert_eq!(at(LAST).timing.y, 0.);
        assert!(at(1.).timing.y > 0.9 && at(0.).timing.y > 0.7);
        // Nothing is caught halfway when the picture stands still.
        let end = at(0.);
        assert!(end.ridges.iter().all(|row| row.w == 0.));
        assert!(end.strokes.iter().all(|hit| hit.y == 0.));
    }

    #[test]
    fn a_new_best_sends_one_crest_and_leaves_the_ridge_as_it_was() {
        let rest = at(0.);
        let after = |age: f32| {
            let mut lights = at(0.);
            lights.new_best(age, 1000.);
            lights
        };
        let light = |l: &Lights| l.ridges.iter().map(|row| row.w).fold(0., f32::max);
        assert!(light(&after(0.)) == 0. && (after(0.).timing.y - rest.timing.y).abs() < 1e-6);
        assert!(light(&after(0.8)) > 0.7 && after(0.8).timing.y > 0.95);
        assert!(bytemuck::bytes_of(&after(1.7)) == bytemuck::bytes_of(&rest));
        for i in 0..210 {
            let (a, b) = (after(i as f32 / 120.), after((i + 1) as f32 / 120.));
            assert!((a.timing.y - b.timing.y).abs() < 0.03);
        }
    }

    #[test]
    fn a_drum_hit_of_the_song_runs_out_beside_the_waves() {
        let mut lights = Lights::zeroed();
        let hit = Vec4::new(0.2, 0.7, 0.1, 0.8);
        lights.strokes[0] = hit;
        lights.last_glow(2.4, 0.);
        assert!(lights.strokes[0].y == 1. && lights.strokes[1] == hit);
    }

    #[test]
    fn the_crest_runs_ahead_and_nothing_jumps() {
        let place = |left: f32| {
            let rows = at(left).ridges;
            let best = rows.iter().max_by(|a, b| a.w.total_cmp(&b.w)).unwrap();
            best.x
        };
        assert!(place(2.3) < place(1.8) && place(1.8) < place(1.2));
        for i in 0..390 {
            let (a, b) = (at(3.3 - i as f32 / 120.), at(3.3 - (i + 1) as f32 / 120.));
            assert!((a.timing.y - b.timing.y).abs() < 0.03);
            for (a, b) in a.ridges.iter().zip(&b.ridges) {
                assert!((a.w - b.w).abs() < 0.07);
            }
        }
    }
}
