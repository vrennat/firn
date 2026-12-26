//! Even frames: how long a frame counts for the game, how often to draw one, and how
//! large to draw it.
//!
//! The game aims for a new picture at every refresh of the screen. If the graphics chip
//! cannot do that at full size, [`Budget`] makes the picture smaller, just as far as it
//! must. Only when the smallest one is still too much, and frames would come now after
//! one refresh and now after two, does [`Pace`] fall back to an even lower rate, and it
//! tries the full one again within seconds.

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

/// What the player wants, and the screen it is for.
#[cfg(any(not(target_arch = "wasm32"), test))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Goal {
    /// Seconds between two refreshes of the screen.
    pub refresh: f64,
    /// Whether every picture waits for a refresh.
    pub sync: bool,
    pub limit: crate::settings::FrameRate,
}

#[cfg(any(not(target_arch = "wasm32"), test))]
impl Goal {
    /// Refreshes of the screen for each frame, if the machine keeps up.
    fn every(self) -> u32 {
        match self.limit {
            crate::settings::FrameRate::Sixty => {
                (1.0 / 60.0 / self.refresh).round().max(1.0) as u32
            }
            _ => 1,
        }
    }

    /// Seconds from one frame to the next to aim for.
    pub fn period(self) -> f64 {
        let sixty = self.limit == crate::settings::FrameRate::Sixty;
        if sixty && !self.sync {
            1.0 / 60.0
        } else {
            f64::from(self.every()) * self.refresh
        }
    }
}

/// When to start the next frame.
///
/// A mix of short and long frames is seen as stutter, more than an even lower rate. In
/// step with the screen the next lower one is every second refresh, then every third.
/// Without VSync there is no such step, and frames just come as they are ready.
#[cfg(any(not(target_arch = "wasm32"), test))]
pub struct Pace {
    /// Refreshes for each frame beyond those of the goal.
    behind: u32,
    /// Share of late frames over the last second or so.
    late: f64,
    /// Seconds since the rate changed last.
    since: f64,
    /// Seconds at the lower rate before the higher one is tried again.
    patience: f64,
    due: f64,
    goal: Option<Goal>,
}

/// The share of late frames that is too much.
#[cfg(any(not(target_arch = "wasm32"), test))]
const TOO_MANY: f64 = 0.12;
/// The picture gets this long to find its size before a rate is given up, s.
#[cfg(any(not(target_arch = "wasm32"), test))]
const SETTLE: f64 = 0.7;
/// Seconds before the higher rate is tried again: at first, and at most.
#[cfg(any(not(target_arch = "wasm32"), test))]
const TRY_AGAIN: [f64; 2] = [3.0, 30.0];
/// The same if by all that is known the machine cannot do it. A try costs a second of
/// uneven frames.
#[cfg(any(not(target_arch = "wasm32"), test))]
const HOPELESS: f64 = 120.0;
/// A frame that stands for longer than this is too slow to ski by, s.
#[cfg(any(not(target_arch = "wasm32"), test))]
const SLOWEST: f64 = 1.0 / 54.0;

#[cfg(any(not(target_arch = "wasm32"), test))]
impl Default for Pace {
    fn default() -> Self {
        Self {
            behind: 0,
            late: 0.0,
            since: 0.0,
            patience: TRY_AGAIN[0],
            due: 0.0,
            goal: None,
        }
    }
}

#[cfg(any(not(target_arch = "wasm32"), test))]
impl Pace {
    /// Time from one frame to the next, s.
    pub fn room(&self, goal: Goal) -> f64 {
        goal.period() + f64::from(self.behind) * goal.refresh
    }

    /// Whether frames come late now.
    pub fn is_late(&self) -> bool {
        self.late > TOO_MANY
    }

    /// Takes when this frame began and the time since the one before. `fits` tells
    /// whether the machine has a chance in the given time, with the picture as small as
    /// it may get.
    pub fn observe(&mut self, now: f64, dt: f64, goal: Goal, fits: impl Fn(f64) -> bool) {
        if self.goal != Some(goal) {
            *self = Self {
                goal: Some(goal),
                due: self.due,
                ..Self::default()
            };
        }
        // A pause, a menu or a new place says nothing.
        if dt >= 0.1 {
            return;
        }
        let room = self.room(goal);
        let late = f64::from(dt > room + 0.5 * goal.refresh);
        self.late += (late - self.late) * dt.min(1.0);
        self.since += dt;
        if self.behind > 0 {
            let up = room - goal.refresh;
            let wait = if fits(up) { self.patience } else { HOPELESS };
            if self.since > wait {
                self.step(self.behind - 1);
            }
        } else if self.since > 10.0 {
            self.patience = TRY_AGAIN[0];
        }
        if goal.sync && self.since > SETTLE && self.is_late() && room + goal.refresh < SLOWEST {
            // It did not last: wait longer before the next try.
            if self.since < 10.0 {
                self.patience = (self.patience * 2.0).min(TRY_AGAIN[1]);
            }
            self.step(self.behind + 1);
            // Late frames wait for the screen, so this is when it changed pictures.
            self.due = now;
        }
    }

    fn step(&mut self, behind: u32) {
        self.behind = behind;
        self.late = 0.0;
        self.since = 0.0;
    }

    /// How long to wait at `now` before starting the next frame.
    pub fn wait(&mut self, now: f64, goal: Goal) -> f64 {
        let free = goal.limit == crate::settings::FrameRate::Unlimited || goal.sync;
        let room = self.room(goal);
        if free && room < 1.5 * goal.refresh {
            // The screen, or nothing, sets the pace.
            self.due = now;
            return 0.0;
        }
        if !goal.sync {
            self.due = (self.due + room).clamp(now, now + room);
            return self.due - now;
        }
        // Wake a little early. The screen does the last bit of waiting. Stay in step with
        // it after a hitch too: a picture that is done just as the screen changes is
        // shown now one refresh sooner, now one later.
        let early = goal.refresh * 0.3;
        self.due += room;
        let behind = ((now + early - self.due) / goal.refresh).ceil().max(0.0);
        self.due = (self.due + behind * goal.refresh).min(now + early + room);
        self.due - early - now
    }
}

/// How the last frames went, for the frame counter and the run log.
#[cfg(any(not(target_arch = "wasm32"), test))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Report {
    pub goal: Goal,
    /// Time since the frame before, and what the processor and the graphics chip worked
    /// on a frame, s.
    pub frame: f64,
    pub work: [f64; 2],
    /// Time from one frame to the next that is aimed for now, s.
    pub room: f64,
    /// Size of the picture, as a share of the width of the window.
    pub size: f32,
}

#[cfg(any(not(target_arch = "wasm32"), test))]
impl Report {
    /// Who keeps the game from more, or a sharper picture, at `fps` frames a second.
    /// None if there is nothing to complain about.
    pub fn held_by(&self, fps: f32) -> Option<&'static str> {
        let served = f64::from(fps) * self.goal.period() > 0.97 && self.size > 0.99;
        let [cpu, gpu] = self.work;
        match () {
            () if served => None,
            // The screen itself may be slower than it says, as while saving power.
            () if cpu.max(gpu) < 0.8 * self.goal.period() && self.size > 0.99 => Some("screen"),
            () if cpu > gpu => Some("processor"),
            () => Some("graphics chip"),
        }
    }
}

/// Sizes of the picture, as a share of the width of the screen. Each has about an eighth
/// fewer pixels than the one before.
const SIZES: [f32; 9] = [1.0, 0.935, 0.875, 0.82, 0.765, 0.715, 0.67, 0.615, 0.5625];
/// The smallest at 100 frames a second and more. A sharper picture is worth nothing if
/// the rate cannot be held, but a soft one at half the rate is worth less still.
const SMALLEST_FAST: f32 = 0.67;
/// Share of the work that does not depend on the size: shadows, triangles, spray, and
/// the last pass, which is as large as the window. The Sawtooth took 11.4 ms at full
/// size and 9.1 ms at 67%, on an M4 Pro with 3024 by 1964 pixels, which makes 0.63.
/// This is a little hopeful: if it does not fit, the picture shrinks once more.
const FIXED: f32 = 0.5;
/// Share of the time from one frame to the next that the chip may work.
const AIM: f32 = 0.91;

/// Makes the picture as large as the graphics chip can draw in the time there is. A slow
/// frame for any other reason leaves it alone: a smaller one would not be faster.
pub struct Budget {
    /// What the chip needs, evened out, ms. None until it is known for this size.
    ms: Option<f32>,
    /// The last one known, and its size.
    known: Option<(f32, f32)>,
    /// Seconds for which it was too much, and for which there was room for more.
    heavy: f32,
    light: f32,
    /// Seconds since the size changed.
    since: f32,
    /// Seconds of room asked for before the picture grows.
    patience: f32,
    /// The last change made it larger.
    grew: bool,
}

/// Seconds of room before the picture grows: at first, and at most.
const GROW: [f32; 2] = [1.5, 24.0];

impl Default for Budget {
    fn default() -> Self {
        Self {
            ms: None,
            known: None,
            heavy: 0.0,
            light: 0.0,
            since: 1.0,
            patience: GROW[0],
            grew: false,
        }
    }
}

fn smallest(room: f64) -> f32 {
    if room < 0.0101 {
        SMALLEST_FAST
    } else {
        SIZES[SIZES.len() - 1]
    }
}

/// How much longer or shorter a frame takes at size `to` than at `from`.
fn cost(from: f32, to: f32) -> f32 {
    FIXED + (1.0 - FIXED) * (to / from).powi(2)
}

impl Budget {
    /// `gpu_ms` is a new measurement, or None where there is no clock. `room` is the
    /// time from one frame to the next, s, and `late` whether frames miss it.
    pub fn adapt(
        &mut self,
        dt: f64,
        gpu_ms: Option<f32>,
        room: f64,
        late: bool,
        c: &mut RenderSettings,
    ) {
        if !c.dynamic {
            return;
        }
        let step = (dt as f32).clamp(0.001, 0.1);
        self.since += step;
        let Some(ms) = gpu_ms else {
            // Browsers do not say what a frame cost. Go by late frames.
            self.heavy = if dt > 0.0185 {
                self.heavy + step
            } else {
                (self.heavy - step).max(0.0)
            };
            let calm = self.heavy == 0.0;
            self.light = if calm { self.light + step } else { 0.0 };
            if self.heavy >= 0.11 {
                self.shrink(0.8, SIZES[SIZES.len() - 1], c);
            } else if self.light >= 2.35 {
                self.grow(c);
            }
            return;
        };
        // Clocks of the size before still arrive for a few frames.
        if self.since < 0.12 {
            return;
        }
        let ms = self.ms.map_or(ms, |last| last + (ms - last) * 0.4);
        self.ms = Some(ms);
        self.known = Some((ms, c.scale));
        let room_ms = room as f32 * 1e3;
        // The rest is for what the clock does not see: the interface, and the hand-over
        // to the screen.
        let most = room_ms * if late { 0.85 } else { 0.95 };
        self.heavy = if ms > most {
            self.heavy + step
        } else {
            (self.heavy - step).max(0.0)
        };
        let larger = SIZES.iter().rev().find(|&&s| s > c.scale + 0.01);
        let then = ms * larger.map_or(1.0, |&s| cost(c.scale, s));
        self.light = if then < room_ms * AIM && !late {
            self.light + step
        } else {
            0.0
        };
        if self.heavy >= 0.08 {
            self.shrink(room_ms * AIM / ms, smallest(room), c);
        } else if self.light >= self.patience {
            self.grow(c);
        }
        if self.since > 20.0 {
            self.patience = GROW[0];
        }
    }

    /// Whether the chip has a chance to draw a frame in `room` seconds, going by what
    /// it needed last. `scale` is the size now. A little on the hopeful side.
    #[cfg(any(not(target_arch = "wasm32"), test))]
    pub fn fits(&self, room: f64, scale: f32) -> bool {
        let to = smallest(room).min(scale);
        (self.known).is_none_or(|(ms, size)| ms * cost(size, to) * 0.95 < room as f32 * 1e3)
    }

    /// Goes down to the largest size that takes no more than `share` of the time now.
    fn shrink(&mut self, share: f32, smallest: f32, c: &mut RenderSettings) {
        let from = c.scale;
        let fits = |s: &&f32| **s < from - 0.01 && (cost(from, **s) <= share || **s <= smallest);
        let to = SIZES
            .iter()
            .find(fits)
            .copied()
            .unwrap_or(from)
            .max(smallest.min(from));
        if to < from {
            c.scale = to;
        } else {
            // Nothing is left but to throw less snow.
            c.particles = (c.particles * 0.75).max(0.25);
        }
        // The last step up was one too many. Do not go back and forth.
        self.patience = if self.grew && self.since < 6.0 {
            (self.patience * 2.0).min(GROW[1])
        } else {
            GROW[0]
        };
        self.changed(false);
    }

    fn grow(&mut self, c: &mut RenderSettings) {
        if c.particles < 1.0 {
            c.particles = (c.particles + 0.125).min(1.0);
            self.light = 0.0;
        } else if let Some(&s) = SIZES.iter().rev().find(|&&s| s > c.scale + 0.01) {
            c.scale = s;
            self.changed(true);
        }
    }

    fn changed(&mut self, grew: bool) {
        *self = Self {
            known: self.known,
            patience: self.patience,
            since: 0.0,
            grew,
            ..Self::default()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::FrameRate;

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

    /// A processor, a graphics chip and a screen that work side by side as they do on a
    /// Mac: three pictures go round, the chip draws one after the other, and its clock
    /// answers every few frames.
    struct Machine {
        goal: Goal,
        cpu: f64,
        pace: Pace,
        budget: Budget,
        c: RenderSettings,
        now: f64,
        /// When the chip was done with the last two frames, and when they were shown.
        done: [f64; 2],
        shown: [f64; 2],
        began: f64,
        frame: usize,
    }

    /// How a stretch of frames went.
    #[derive(Debug)]
    struct Went {
        rate: f64,
        /// Pictures that stood more than 3 ms longer or shorter than the one before.
        uneven: usize,
        sizes: usize,
        size: f32,
    }

    impl Machine {
        fn new(hz: f64, sync: bool, limit: FrameRate) -> Self {
            Self {
                goal: Goal {
                    refresh: 1.0 / hz,
                    sync,
                    limit,
                },
                cpu: 0.003,
                pace: Pace::default(),
                budget: Budget::default(),
                c: RenderSettings::default(),
                now: 0.0,
                done: [0.0; 2],
                shown: [0.0; 2],
                began: 0.0,
                frame: 0,
            }
        }

        /// Plays for some seconds. `full` is what the chip needs at full size, ms.
        fn play(&mut self, seconds: f64, full: f64) -> Went {
            let end = self.now + seconds;
            let (mut times, mut sizes) = (Vec::new(), 0);
            while self.now < end {
                self.frame += 1;
                self.now += self.pace.wait(self.now, self.goal);
                // The next picture is free once the one before the last has gone.
                let free = if self.goal.sync {
                    self.shown
                } else {
                    self.done
                };
                self.now = self.now.max(free[0]);
                let dt = self.now - self.began;
                self.began = self.now;
                let share = f64::from(FIXED) * 0.9;
                let size = f64::from(self.c.scale).powi(2);
                let ms = full * (share + (1.0 - share) * size) + 0.35 * wobble(self.frame);
                let room = self.pace.room(self.goal);
                let before = self.c.scale;
                let told = self.frame.is_multiple_of(5).then_some(ms as f32);
                if let Some(ms) = told {
                    let late = self.pace.is_late();
                    (self.budget).adapt(5.0 * dt, Some(ms), room, late, &mut self.c);
                }
                sizes += usize::from(before != self.c.scale);
                let (budget, scale, cpu) = (&self.budget, self.c.scale, self.cpu);
                let fits = |room| cpu < 0.9 * room && budget.fits(room, scale);
                self.pace.observe(self.began, dt, self.goal, fits);
                self.now += self.cpu;
                let done = self.now.max(self.done[1]) + ms * 1e-3;
                self.done = [self.done[1], done];
                let mut shown = done;
                if self.goal.sync {
                    let refresh = self.goal.refresh;
                    shown = ((done / refresh).ceil() * refresh).max(self.shown[1] + refresh);
                }
                times.push(shown - self.shown[1]);
                self.shown = [self.shown[1], shown];
            }
            let uneven = |w: &&[f64]| (w[0] - w[1]).abs() > 0.003;
            Went {
                rate: times.len() as f64 / times.iter().sum::<f64>(),
                uneven: times.windows(2).filter(uneven).count(),
                sizes,
                size: self.c.scale,
            }
        }
    }

    /// A 120 Hz screen and a chip that needs 11.5 ms at full size. The pacing before
    /// this one stood at 60 here for good. The player's logs have 12.4 ms from before the
    /// far pines and far ground were cut down. That is still too much to hold 120 with
    /// the share of fixed work assumed here, so it takes both, the pacing and the cuts.
    #[test]
    fn a_macbook_reaches_120_in_step_with_its_screen() {
        for limit in [FrameRate::Display, FrameRate::Unlimited] {
            let mut mac = Machine::new(120.0, true, limit);
            let first = mac.play(2.0, 11.5);
            assert!(first.rate > 105.0, "takes too long to get there: {first:?}");
            let went = mac.play(60.0, 11.5);
            assert!(went.rate > 119.5 && went.uneven < 8, "{went:?}");
            assert!(went.size >= 0.67 && went.sizes < 6, "{went:?}");
        }
    }

    /// Work of the chip at full size, ms, and where it should end up: frames a second,
    /// and the range of sizes.
    #[test]
    fn every_machine_finds_its_place_and_stays_there() {
        let table = [
            (120.0, 5.0, 120.0, 1.0..1.01),
            (120.0, 7.0, 120.0, 1.0..1.01),
            (120.0, 9.0, 120.0, 0.76..0.95),
            (120.0, 10.5, 120.0, 0.66..0.8),
            (120.0, 14.0, 60.0, 0.9..1.01),
            (120.0, 20.0, 60.0, 0.68..0.9),
            (60.0, 7.0, 60.0, 1.0..1.01),
            (60.0, 12.0, 60.0, 1.0..1.01),
            (60.0, 20.0, 60.0, 0.68..0.9),
            (60.0, 25.0, 60.0, 0.56..0.6),
            (144.0, 20.0, 72.0, 0.56..0.7),
            (240.0, 10.0, 120.0, 0.7..0.9),
        ];
        for (hz, full, rate, size) in table {
            let mut machine = Machine::new(hz, true, FrameRate::Display);
            machine.play(12.0, full);
            let went = machine.play(60.0, full);
            let case = format!("{full} ms at {hz} Hz: {went:?}");
            // It may try the higher rate again now and then.
            assert!((went.rate / rate - 1.0).abs() < 0.03, "{case}");
            assert!(size.contains(&went.size), "{case}");
            assert!(went.uneven < 90 && went.sizes < 14, "{case}");
        }
    }

    #[test]
    fn a_busy_moment_does_not_pin_the_lower_rate() {
        let mut mac = Machine::new(120.0, true, FrameRate::Display);
        mac.play(10.0, 10.0);
        let busy = mac.play(20.0, 26.0);
        assert!(busy.rate < 75.0, "{busy:?}");
        // Whoever was in the way has gone.
        mac.play(6.0, 10.0);
        let after = mac.play(10.0, 10.0);
        assert!(after.rate > 119.0 && after.size > 0.7, "{after:?}");
        // The same if the processor was busy, and the picture stays as it is then.
        mac.cpu = 0.011;
        mac.play(5.0, 7.0);
        let busy = mac.play(10.0, 7.0);
        assert!(
            (busy.rate - 60.0).abs() < 6.0 && busy.size > 0.8,
            "{busy:?}"
        );
        mac.cpu = 0.003;
        mac.play(31.0, 7.0);
        let after = mac.play(10.0, 7.0);
        assert!(after.rate > 119.0 && after.size == 1.0, "{after:?}");
    }

    #[test]
    fn the_limit_and_vsync_do_what_they_say() {
        let run = |hz, sync, limit, full| {
            let mut machine = Machine::new(hz, sync, limit);
            machine.play(12.0, full);
            machine.play(20.0, full)
        };
        // Sixty is even on a fast screen, with room for the whole picture.
        for sync in [true, false] {
            let went = run(120.0, sync, FrameRate::Sixty, 12.4);
            assert!(
                (went.rate - 60.0).abs() < 0.5 && went.uneven < 4,
                "{went:?}"
            );
            assert_eq!(went.size, 1.0);
        }
        // Without VSync it does not draw more than the screen can show, if so asked...
        let went = run(120.0, false, FrameRate::Display, 4.0);
        assert!((went.rate - 120.0).abs() < 1.0, "{went:?}");
        // ...or as much as it can, at full size once the screen is served...
        let went = run(120.0, false, FrameRate::Unlimited, 6.0);
        assert!(went.rate > 150.0 && went.size == 1.0, "{went:?}");
        // ...and never falls to half the rate.
        let went = run(120.0, false, FrameRate::Unlimited, 14.5);
        assert!((90.0..119.0).contains(&went.rate), "{went:?}");
        let went = run(120.0, false, FrameRate::Unlimited, 10.5);
        assert!(went.rate > 119.0, "{went:?}");
    }

    #[test]
    fn a_size_the_player_chose_stays() {
        let mut mac = Machine::new(120.0, true, FrameRate::Display);
        (mac.c.dynamic, mac.c.scale) = (false, 0.85);
        let went = mac.play(20.0, 20.0);
        assert!(went.sizes == 0 && went.size == 0.85, "{went:?}");
    }

    #[test]
    fn without_a_clock_late_frames_shrink_the_picture() {
        let mut c = RenderSettings::default();
        let mut budget = Budget::default();
        for _ in 0..60 {
            budget.adapt(0.025, None, 1.0 / 60.0, false, &mut c);
        }
        assert!(c.scale < 0.7 && c.particles < 0.8);
        for _ in 0..5000 {
            budget.adapt(0.016, None, 1.0 / 60.0, false, &mut c);
        }
        assert_eq!(c.scale, 1.0);
    }
}
