//! Made-up songs, to check the chart against something known.
use crate::Song;
use firn_sim::math::Pcg32;
use std::ops::Range;

pub const RATE: u32 = 22050;

#[derive(Clone, Copy)]
enum Drum {
    Kick,
    /// A kick with a skin that rings.
    Tom,
    Snare,
    Clap,
    Rim,
    Hat,
}
use Drum::*;

/// A drum, how hard it is hit, and on which sixteenths of a bar of four beats.
type Part = (Drum, f32, &'static [u32]);

pub struct Made {
    pub name: &'static str,
    parts: &'static [Part],
    /// The sixteenths of two beats where the snare is.
    pub snare: &'static [f64],
    /// The rule has to find it at these beats a minute. Else it may stay dark.
    pub clear: Range<u32>,
}

const fn made(
    name: &'static str,
    clear: Range<u32>,
    snare: &'static [f64],
    parts: &'static [Part],
) -> Made {
    Made {
        name,
        parts,
        snare,
        clear,
    }
}

/// Music is about this fast.
const ANY: Range<u32> = 70..181;
const NONE: Range<u32> = 0..0;

const EIGHTHS: Part = (Hat, 1., &[0, 2, 4, 6, 8, 10, 12, 14]);
const BACK: Part = (Snare, 1., &[4, 12]);
const ONE_THREE: Part = (Kick, 1., &[0, 8]);
const EVERY: Part = (Kick, 1., &[0, 4, 8, 12]);
const LATE: &[u32] = &[5, 13];

/// Songs that try to pass something else off as the snare on two and four.
#[rustfmt::skip]
pub const TRICKY: [Made; 15] = [
    made("plain", ANY, &[4.], &[EIGHTHS, ONE_THREE, BACK]),
    made("soft clap", ANY, &[4.], &[EIGHTHS, ONE_THREE, (Clap, 0.6, &[4, 12])]),
    made("loud hat between the beats", ANY, &[4.], &[EIGHTHS, ONE_THREE, BACK, (Hat, 5., &[2, 6, 10, 14])]),
    made("loud hat on one and three", ANY, &[4.], &[EIGHTHS, ONE_THREE, BACK, (Hat, 5., &[0, 8])]),
    made("pickup before the snare", NONE, &[4.], &[EIGHTHS, ONE_THREE, BACK, (Snare, 0.8, &[3, 11])]),
    made("rim after the snare", NONE, &[4., 5.], &[EIGHTHS, ONE_THREE, BACK, (Rim, 1., LATE)]),
    made("kick off the beat", ANY, &[4.], &[EIGHTHS, (Kick, 1., &[0, 3, 10]), BACK]),
    made("kick on every beat", ANY, &[4.], &[EIGHTHS, EVERY, (Clap, 0.6, &[4, 12])]),
    made("kick on every beat, late clap", NONE, &[5.], &[EIGHTHS, EVERY, (Clap, 1., LATE)]),
    made("half time", NONE, &[0.], &[EIGHTHS, (Kick, 1., &[0]), (Snare, 1., &[8])]),
    made("late snare", NONE, &[5.], &[EIGHTHS, ONE_THREE, (Snare, 1., LATE)]),
    // Nothing but a hat half way from kick to kick.
    made("loud late snare", 80..151, &[5.], &[EIGHTHS, (Hat, 1.5, &[4, 12]), (Tom, 1., &[0, 8]), (Kick, 0.5, &[3, 11]), (Snare, 1., LATE)]),
    made("softer late snare", NONE, &[5.], &[EIGHTHS, (Hat, 1.5, &[4, 12]), (Tom, 1., &[0, 8]), (Kick, 0.5, &[3, 11]), (Snare, 0.6, LATE)]),
    made("no snare, loud hat", NONE, &[], &[EIGHTHS, EVERY, (Hat, 4., &[2, 6, 10, 14])]),
    made("no snare, a rim", NONE, &[], &[EIGHTHS, EVERY, (Rim, 1., LATE)]),
];

impl Made {
    /// Seventy seconds of it, from the first beat at one second.
    pub fn play(&self, beat: f64) -> Song {
        let rate = f64::from(RATE);
        let mut rng = Pcg32::new(1, 1);
        let mut sound = vec![0_f32; 70 * RATE as usize];
        for bar in 0..((67. / beat) as u32 / 4) {
            for &(drum, hard, steps) in self.parts {
                for step in steps {
                    let at = 1. + f64::from(bar * 16 + step) * beat / 4.;
                    let start = (at * rate) as usize;
                    let mut was = [0_f32; 2];
                    for (i, x) in sound[start..]
                        .iter_mut()
                        .take(RATE as usize / 5)
                        .enumerate()
                    {
                        let t = i as f32 / RATE as f32;
                        let noise = rng.range(-1., 1.) as f32;
                        // A hat only hisses: take the low part out, twice.
                        let hiss = 0.41 * (noise - 2. * was[0] + was[1]);
                        was = [noise, was[0]];
                        let noise = if matches!(drum, Hat) { hiss } else { noise };
                        *x += hard * drum.sound(t, noise) * (t * 400.).min(1.);
                    }
                }
            }
        }
        Song {
            rate: RATE,
            frames: sound
                .iter()
                .map(|x| [(x.clamp(-1., 1.) * 30000.) as i16; 2])
                .collect(),
        }
    }
}

impl Drum {
    fn sound(self, t: f32, noise: f32) -> f32 {
        let tone = |hz: f32| (std::f32::consts::TAU * hz * t).sin();
        let fade = |rate: f32| (-t * rate).exp();
        match self {
            Kick => 0.5 * tone(55.) * fade(18.),
            Tom => 0.5 * tone(55.) * fade(18.) + 0.25 * tone(300.) * fade(25.),
            Snare => (0.2 * tone(200.) + 0.25 * noise) * fade(28.),
            Clap => (0.03 * tone(1200.) + 0.25 * noise) * fade(40.),
            Rim => (0.15 * tone(1700.) + 0.12 * noise) * fade(50.),
            Hat => 0.06 * noise * fade(90.),
        }
    }
}
