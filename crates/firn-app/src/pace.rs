//! Even frames: how long a frame counts for the game, when to draw every
//! second refresh of the screen, and when to draw a smaller picture.

use crate::settings::Settings as RenderSettings;

/// Frames looked at to tell the usual frame time from a hitch.
const USUAL: usize = 8;
/// A step this much off the usual one is a real change, not a late clock.
const HITCH: f64 = 0.35;

/// Evens out the clock. The time between two pictures on the screen is steady,
/// but the program wakes up now a little early, now a little late. Moving the
/// skier by that uneven time makes the snow shiver at speed.
#[derive(Default)]
pub struct Clock {
    recent: [f64; USUAL],
    at: usize,
    /// Real time not yet passed on, s.
    owed: f64,
}

impl Clock {
    /// The time to move the game by after `real` seconds. Adds up to real time.
    pub fn step(&mut self, real: f64) -> f64 {
        self.recent[self.at] = real;
        self.at = (self.at + 1) % USUAL;
        let mut sorted = self.recent;
        sorted.sort_by(f64::total_cmp);
        let middle = sorted[USUAL / 2];
        let near = |t: f64| (t - middle).abs() <= HITCH * middle;
        if !near(real) {
            return real;
        }
        // The mean, not the middle one: a screen can go early, late, early,
        // late, and then the middle one jumps between the two.
        let (sum, n) = (sorted.iter().filter(|&&t| near(t)))
            .fold((0.0, 0.0), |(sum, n), t| (sum + t, n + 1.0));
        let usual = sum / n;
        self.owed += real - usual;
        let part = self.owed * 0.1;
        self.owed -= part;
        (usual + part).max(0.0)
    }
}

/// Draws every refresh of the screen, or every second one when the machine
/// cannot keep up. A mix of the two is seen as stutter, more than a steady 60.
#[cfg(any(not(target_arch = "wasm32"), test))]
pub struct Pace {
    half: bool,
    late: f64,
    calm: f64,
    /// Seconds of calm asked for before trying every refresh again.
    patience: f64,
    due: f64,
}

/// How much of its time the graphics chip still needs for the smallest picture
/// that is shown at the full rate.
#[cfg(any(not(target_arch = "wasm32"), test))]
const SHRUNK: f64 = 0.75;
/// The share of late frames, over about a second, that is too much.
#[cfg(any(not(target_arch = "wasm32"), test))]
const TOO_MANY: f64 = 0.12;
#[cfg(any(not(target_arch = "wasm32"), test))]
const FIRST_TRY: f64 = 4.0;

#[cfg(any(not(target_arch = "wasm32"), test))]
impl Default for Pace {
    fn default() -> Self {
        Self {
            half: false,
            late: 0.0,
            calm: 0.0,
            patience: FIRST_TRY,
            due: 0.0,
        }
    }
}

#[cfg(any(not(target_arch = "wasm32"), test))]
impl Pace {
    /// Time from one frame to the next, s.
    pub fn room(&self, refresh: f64) -> f64 {
        if self.half { 2.0 * refresh } else { refresh }
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Forces half refresh on a high-refresh screen (e.g. 60 Hz on a 120 Hz panel).
    pub fn force_sixty(&mut self, refresh: f64) {
        self.half = refresh <= 0.0101;
        self.late = 0.0;
        self.calm = 0.0;
    }

    /// Takes the time since the last frame, what the processor and the graphics
    /// chip worked on it, and the time between two refreshes.
    pub fn observe(&mut self, dt: f64, [cpu, gpu]: [f64; 2], refresh: f64) {
        // Below 100 Hz, half would be too slow to ski by.
        if refresh > 0.0101 || dt > 0.25 {
            self.half &= refresh <= 0.0101;
            return;
        }
        let share = (dt / 1.0).min(1.0);
        if self.half {
            let room = cpu.max(gpu * SHRUNK) < refresh * 0.88;
            self.calm = if room { self.calm + dt } else { 0.0 };
            if self.calm > self.patience {
                *self = Self {
                    patience: self.patience,
                    ..Self::default()
                };
            }
            return;
        }
        let late = f64::from(dt > refresh * 1.5);
        self.late += (late - self.late) * share;
        self.calm += dt;
        // Give dynamic resolution ~0.35 s to settle before dropping to half rate.
        if self.calm > 0.35 && self.late > TOO_MANY {
            // It did not last: wait longer before the next try, capped at 8 s so
            // transient background load never pins a 120 Hz run at 60 fps.
            self.patience = if self.calm < 8.0 {
                (self.patience * 1.5).min(8.0)
            } else {
                FIRST_TRY
            };
            self.half = true;
            self.calm = 0.0;
        }
    }

    /// How long to wait at `now` before starting the next frame.
    pub fn wait(&mut self, now: f64, refresh: f64) -> f64 {
        if !self.half {
            self.due = now;
            return 0.0;
        }
        // Wake a little early. The screen itself does the last bit of waiting.
        self.due = (self.due + 2.0 * refresh).clamp(now, now + 2.0 * refresh);
        let wait = (self.due - now - refresh * 0.3).max(0.0);
        if wait == 0.0 {
            self.due = now;
        }
        wait
    }
}

/// Shrinks the picture when the graphics chip cannot draw it in the time there
/// is, and makes it full size again when it can. A slow frame for any other
/// reason leaves it alone: a smaller picture would not make that faster.
#[derive(Default)]
pub struct Budget {
    heavy: f32,
    light: f32,
    late: f32,
}

const SMALLEST: f32 = 0.5625;

/// What the graphics chip may take for a frame, what to aim for (ms), and how
/// small the picture may get for it.
fn limits(room: f64) -> (f32, f32, f32) {
    let ms = room as f32 * 1e3;
    if room < 0.0101 {
        // A slightly softer picture is worth 120 frames a second, a soft one
        // is not. `Pace` goes to an even 60 then.
        (ms * 0.97, ms * 0.86, 0.8)
    } else {
        (ms.min(16.7) * 0.87, ms.min(16.7) * 0.69, SMALLEST)
    }
}

impl Budget {
    /// `gpu_ms` is a new measurement, or None where there is no clock. `room`
    /// is the time from one frame to the next, s.
    pub fn adapt(&mut self, dt: f64, gpu_ms: Option<f32>, room: f64, c: &mut RenderSettings) {
        if !c.dynamic || c.era {
            return;
        }
        let step = (dt as f32).clamp(0.001, 0.1);
        let Some(ms) = gpu_ms else {
            // Browsers do not say what a frame cost. Go by late frames.
            self.late = if dt > 0.0185 {
                self.late + step
            } else {
                (self.late - step).max(0.0)
            };
            if self.late >= 0.11 {
                c.scale = (c.scale * 0.9).max(SMALLEST.min(c.scale));
                c.particles = (c.particles * 0.75).max(0.25);
                *self = Self::default();
            } else {
                self.light = if self.late == 0.0 {
                    self.light + step
                } else {
                    0.0
                };
                self.grow(2.35, c);
            }
            return;
        };
        let (most, aim, smallest) = limits(room);
        self.heavy = if ms > most {
            self.heavy + step
        } else {
            (self.heavy - step).max(0.0)
        };
        self.light = if ms < aim { self.light + step } else { 0.0 };
        if self.heavy >= 0.048 {
            let fit = (aim / ms).sqrt().clamp(0.8, 0.95);
            c.scale = (c.scale * fit).max(smallest.min(c.scale));
            c.particles = (c.particles * 0.75).max(0.25);
            *self = Self::default();
        }
        self.grow(0.62, c);
    }

    fn grow(&mut self, after: f32, c: &mut RenderSettings) {
        if self.light >= after {
            c.scale = (c.scale + 0.03125).min(1.0);
            c.particles = (c.particles + 0.0625).min(1.0);
            self.light = 0.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A repeatable wobble from -1 to 1.
    fn wobble(i: usize) -> f64 {
        (i as f64 * 78.233).sin()
    }

    #[test]
    fn the_clock_is_even_and_loses_no_time() {
        for hz in [57.4, 60.0, 120.0] {
            let mut clock = Clock::default();
            let (mut real, mut game, mut rough) = (0.0, 0.0, 0.0_f64);
            let mut last = 0.0;
            for i in 0..4000 {
                let dt = 1.0 / hz + 0.0008 * (wobble(i + 1) - wobble(i));
                let step = clock.step(dt);
                real += dt;
                game += step;
                if i > 20 {
                    rough = rough.max((step - last).abs());
                }
                last = step;
                assert!((real - game).abs() < 0.012, "{hz}: {real} {game}");
            }
            assert!(rough < 0.0006, "{hz} Hz: {rough}");
        }
    }

    #[test]
    fn a_hitch_is_passed_on_whole() {
        let mut clock = Clock::default();
        for _ in 0..50 {
            clock.step(0.0083);
        }
        assert_eq!(clock.step(0.041), 0.041);
        assert!((clock.step(0.0083) - 0.0083).abs() < 1e-4);
    }

    /// Runs the pace against a screen: frames that need `work` seconds show at
    /// the next refresh. Returns the times between pictures.
    fn screen(
        pace: &mut Pace,
        refresh: f64,
        frames: usize,
        work: impl Fn(usize) -> f64,
    ) -> Vec<f64> {
        let (mut now, mut shown, mut out) = (0.0, 0.0, Vec::new());
        for i in 0..frames {
            now += pace.wait(now, refresh);
            let done = now + work(i);
            let next = ((done / refresh).ceil() * refresh).max(shown + refresh);
            pace.observe(next - shown, [work(i), 0.0], refresh);
            out.push(next - shown);
            (now, shown) = (next, next);
        }
        out
    }

    fn uneven(times: &[f64]) -> usize {
        times
            .windows(2)
            .filter(|w| (w[0] - w[1]).abs() > 0.003)
            .count()
    }

    #[test]
    fn a_machine_that_misses_every_third_refresh_goes_to_an_even_half() {
        let refresh = 1.0 / 120.0;
        let work = |i: usize| if i.is_multiple_of(3) { 0.0095 } else { 0.0075 };
        let mut pace = Pace::default();
        let times = screen(&mut pace, refresh, 3000, work);
        assert!(uneven(&times[..60]) > 10, "the machine is not slow enough");
        assert!(pace.half);
        assert!(uneven(&times[300..]) <= 24, "{}", uneven(&times[300..]));
        // Room again: every refresh, after a while.
        let times = screen(&mut pace, refresh, 9000, |_| 0.005);
        assert!(!pace.half);
        assert_eq!(uneven(&times[8000..]), 0);
    }

    #[test]
    fn a_fast_machine_and_a_60_hz_screen_are_left_alone() {
        for (hz, work) in [(120.0, 0.006), (60.0, 0.012), (60.0, 0.02)] {
            let mut pace = Pace::default();
            screen(&mut pace, 1.0 / hz, 1000, |i| work + 0.0004 * wobble(i));
            assert!(!pace.half, "{hz} Hz with {work} s of work");
        }
    }

    #[test]
    fn only_a_busy_graphics_chip_shrinks_the_picture() {
        let mut c = RenderSettings::default();
        let mut budget = Budget::default();
        for _ in 0..600 {
            budget.adapt(0.030, Some(8.0), 1.0 / 60.0, &mut c);
        }
        assert_eq!(c.scale, 1.0, "the processor was late, not the picture");
        // A chip that needs 20 ms at full size settles where it needs less
        // than a frame, and does not swing up and down.
        let mut scales = Vec::new();
        for _ in 0..3000 {
            let ms = 2.0 + 18.0 * c.scale * c.scale;
            budget.adapt(0.0167, Some(ms), 1.0 / 60.0, &mut c);
            scales.push(c.scale);
        }
        let last = &scales[2000..];
        let (lo, hi) = last
            .iter()
            .fold((1.0_f32, 0.0_f32), |(a, b), &s| (a.min(s), b.max(s)));
        assert!(2.0 + 18.0 * hi * hi < 16.0, "{lo} to {hi}");
        assert!(hi - lo < 0.06 && lo > 0.6, "{lo} to {hi}");
        for _ in 0..4000 {
            budget.adapt(0.0167, Some(6.0), 1.0 / 60.0, &mut c);
        }
        assert_eq!(c.scale, 1.0);
    }

    /// Both together on a 120 Hz screen: graphics times at full size, ms.
    #[test]
    fn a_little_too_much_shrinks_the_picture_and_far_too_much_halves_the_rate() {
        let refresh = 1.0 / 120.0;
        for (full, half) in [(7.0, false), (9.5, false), (14.0, true)] {
            let (mut pace, mut budget) = (Pace::default(), Budget::default());
            let mut c = RenderSettings::default();
            let mut late = 0;
            for i in 0..4000 {
                let ms = 1.2 + (full - 1.2) * c.scale * c.scale;
                let room = pace.room(refresh);
                let dt = (f64::from(ms) * 1e-3 / room).ceil() * room;
                pace.observe(dt, [0.003, f64::from(ms) * 1e-3], refresh);
                budget.adapt(dt, Some(ms), pace.room(refresh), &mut c);
                late += usize::from(i > 200 && dt > room * 1.5);
            }
            assert_eq!(pace.half, half, "{full} ms at size {}", c.scale);
            assert_eq!(late, 0, "{full} ms");
            let size = if full < 8.0 { 1.0..1.01 } else { 0.8..0.95 };
            assert!(size.contains(&c.scale), "{full} ms: size {}", c.scale);
        }
    }

    #[test]
    fn without_a_clock_late_frames_shrink_the_picture() {
        let mut c = RenderSettings::default();
        let mut budget = Budget::default();
        for _ in 0..60 {
            budget.adapt(0.025, None, 1.0 / 60.0, &mut c);
        }
        assert!(c.scale < 0.7 && c.particles < 0.8);
        for _ in 0..5000 {
            budget.adapt(0.016, None, 1.0 / 60.0, &mut c);
        }
        assert_eq!(c.scale, 1.0);
    }
}
