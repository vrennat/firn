//! Even frames: how long a frame counts for the game, how often to draw one, and how
//! large to draw it.
//!
//! The game aims for a new picture at every refresh of the screen. If the graphics chip
//! cannot do that at full size, [`Budget`] makes the picture smaller, just as far as it
//! must. Only when the smallest one is still too much, and frames would come now after
//! one refresh and now after two, does [`Pace`] fall back to an even lower rate, and it
//! soon tries the full one again.
//!
//! The screen of a MacBook can fall to half its rate by itself and stay there for as long as
//! the game waits for it. Then the game goes by its own clock for a moment, see [`Pace::now`].

mod prefs;

use crate::settings::Settings as RenderSettings;
pub use prefs::{FrameRate, Prefs};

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
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Goal {
    /// Seconds between two refreshes of the screen.
    pub refresh: f64,
    /// Whether every picture waits for a refresh.
    pub sync: bool,
    pub limit: FrameRate,
}

impl Goal {
    /// VSync can only present a new picture after a whole number of refreshes.
    pub fn period(self) -> f64 {
        let FrameRate::Fps(fps) = self.limit else {
            return self.refresh;
        };
        let period = 1. / f64::from(fps.max(1));
        if self.sync {
            (period / self.refresh).round().max(1.) * self.refresh
        } else {
            period.max(self.refresh)
        }
    }
}

/// How the frame before this one came about.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Frame {
    /// Time from its start to the start of this one, s.
    pub dt: f64,
    /// How much of that the processor was busy, s.
    pub work: f64,
    /// How much of it the game stood still because all pictures were still being drawn or
    /// shown, s. Nothing if the processor was the slow one.
    pub waited: f64,
}

impl Frame {
    /// Whether the chip or the screen set the pace, not the processor.
    fn held_up(self, room: f64) -> bool {
        self.waited > 0.0003 && self.work < 0.97 * room
    }
}

/// When to start the next frame.
///
/// A mix of short and long frames is seen as stutter, more than an even lower rate. In
/// step with the screen the next lower one is every second refresh, then every third.
/// Without VSync there is no such step, and frames just come as they are ready.
pub struct Pace {
    /// Refreshes for each frame beyond those of the goal.
    behind: u32,
    /// Share of late frames over the last second or so.
    late: f64,
    /// Seconds since the rate changed last.
    since: f64,
    /// Seconds at the lower rate before the higher one is tried again.
    patience: f64,
    /// What the chip had to do when the rate fell, see [`Budget::load`], and what that
    /// looks like at the lower rate.
    fell: f32,
    load: f32,
    /// When the next frame is due to start.
    due: f64,
    /// A moment when the screen changed pictures.
    tick: f64,
    /// Time from the start of a frame until its picture is done, evened out, s.
    work: f64,
    /// Whether the screen is one that can get stuck at a lower rate.
    pub sticky: bool,
    /// Frames in a row for which the screen kept a game waiting that was done in time.
    held: u32,
    /// Seconds left for which the game does not wait for the screen, how many it gets the
    /// next time, and how many it has waited for it since.
    loose: f64,
    apart: f64,
    together: f64,
    /// Time from frame to frame meanwhile, evened out, s.
    usual: f64,
    goal: Option<Goal>,
}

/// The share of late frames that is too much.
const TOO_MANY: f64 = 0.12;
/// A new rate gets this long before its late frames count, s. A chip that had little to do
/// runs slower to save power, and takes a moment to get up to speed.
const SETTLE: f64 = 0.6;
/// Seconds before the higher rate is tried again: at first, and at most. Whatever was in
/// the way, such as the volume display of macOS, is often gone after two seconds. A try
/// that fails costs a second of uneven frames and a smaller picture.
const TRY_AGAIN: [f64; 2] = [0.5, 60.0];
/// The most where a try need not wait for the screen: half a second of even frames.
const TRY_SOON: f64 = 10.0;
/// A frame that stands for longer than this is too slow to ski by, s.
const SLOWEST: f64 = 1.0 / 54.0;
/// So many late frames in a row are more than a hitch: in the player's logs of 2026-12-27 it was one
/// of 150 hitches that had three.
const HELD: u32 = 3;
/// Seconds without waiting for the screen: at first, and at most, should it get stuck again
/// within [`HOLDS`] seconds. A chip that ran slower needs about 0.3 to get up to speed.
const APART: [f64; 2] = [0.5, 60.0];
const HOLDS: f64 = 10.0;

impl Default for Pace {
    fn default() -> Self {
        Self {
            behind: 0,
            late: 0.0,
            since: 0.0,
            patience: TRY_AGAIN[0],
            fell: 0.0,
            load: 0.0,
            due: 0.0,
            tick: 0.0,
            work: 0.0,
            sticky: false,
            held: 0,
            loose: 0.0,
            apart: APART[0],
            together: HOLDS,
            usual: 0.0,
            goal: None,
        }
    }
}

impl Pace {
    /// The goal for the next picture, which does not always wait for the screen: at times the
    /// screen of a MacBook holds one picture back and from then on shows each for two
    /// refreshes. A game that waits for it has half as much to do, so the processor and the chip
    /// slow down, and then it cannot be quick enough to get out of that. Without waiting it is
    /// out of it within a few frames.
    pub fn now(&self, goal: Goal) -> Goal {
        Goal {
            sync: goal.sync && self.loose <= 0.0,
            ..goal
        }
    }

    /// Time from one frame to the next, s.
    pub fn room(&self, goal: Goal) -> f64 {
        goal.period() + f64::from(self.behind) * goal.refresh
    }

    /// The overview and loading screen have very different costs from a run.
    /// Retry the requested rate at drop-in, keeping the learned picture size
    /// and the display's timing (including a Mac waiting to rejoin VSync).
    pub fn begin_run(&mut self) {
        self.step(0);
        self.patience = TRY_AGAIN[0];
        self.held = 0;
    }

    /// Takes the frame before the one that begins `now`, and what `budget` knows of it.
    pub fn observe(&mut self, now: f64, frame: Frame, goal: Goal, budget: &Budget) {
        if self.goal != Some(goal) {
            *self = Self {
                goal: Some(goal),
                due: self.due,
                tick: self.tick,
                work: self.work,
                sticky: self.sticky,
                ..Self::default()
            };
        }
        if self.now(goal).sync && frame.waited > 0.0003 {
            self.tick = now;
        }
        let dt = frame.dt;
        // A pause, a menu or a new place says nothing.
        if dt >= 0.1 {
            return;
        }
        let room = self.room(goal);
        let late = f64::from(dt > room + 0.5 * goal.refresh);
        self.since += dt;
        let lighter = budget.since < 0.2 || budget.fading || budget.searching;
        if self.loose > 0.0 {
            self.alone(dt, room, lighter, budget);
            return;
        }
        self.together += dt;
        // Neither a slow processor nor a slow chip gets faster by not waiting.
        let in_time = budget.ms.is_none_or(|ms| f64::from(ms) < 1e3 * room);
        let held = self.behind == 0 && late > 0.0 && frame.held_up(room) && in_time;
        self.held = if held { self.held + 1 } else { 0 };
        if self.held >= HELD && self.sticks(goal) {
            self.let_go(dt);
            return;
        }
        if lighter {
            // The picture just got lighter. How late it was before says nothing now.
            self.late = 0.0;
        } else if self.since > SETTLE {
            self.late += (late - self.late) * dt;
        }
        if self.behind > 0 {
            if self.since < 1.0 {
                // Anything lower yet is not the look of it: the load is gone.
                self.load = budget.load.max(0.75 * self.fell);
            }
            // Out of the woods, there is no need to wait for long.
            let lighter = budget.load < 0.9 * self.load;
            if self.since > self.patience * if lighter { 0.02 } else { 1.0 } {
                self.step(self.behind - 1);
                if self.sticks(goal) {
                    self.let_go(dt);
                }
                return;
            }
        } else if self.since > 10.0 {
            self.patience = TRY_AGAIN[0];
        }
        let slower = room + goal.refresh < SLOWEST;
        if goal.sync && slower && self.late > TOO_MANY {
            self.fall(budget);
        }
    }

    /// Takes the next lower rate, as the chip or the processor is too slow for this one.
    fn fall(&mut self, budget: &Budget) {
        // It did not last: wait longer before the next try.
        if self.since < 6.0 {
            let most = if self.sticky { TRY_SOON } else { TRY_AGAIN[1] };
            self.patience = (self.patience * 2.0).min(most);
        }
        self.fell = budget.load;
        self.step(self.behind + 1);
    }

    /// Whether the screen can be the one that is slow, and there is a rate below this one.
    fn sticks(&self, goal: Goal) -> bool {
        self.sticky && goal.sync && self.room(goal) + goal.refresh < SLOWEST
    }

    /// Stops waiting for the screen for a moment. If that did not help for long the last time,
    /// it takes longer.
    fn let_go(&mut self, dt: f64) {
        self.apart = if self.together < HOLDS {
            (self.apart * 2.0).min(APART[1])
        } else {
            APART[0]
        };
        (self.loose, self.usual, self.held) = (self.apart, dt, 0);
    }

    /// Takes a frame that did not wait for the screen.
    fn alone(&mut self, dt: f64, room: f64, lighter: bool, budget: &Budget) {
        self.loose -= dt;
        // One hitch does not make it slow.
        let dt = dt.min(1.25 * room);
        self.usual += (dt - self.usual) * (dt / 0.1);
        if self.loose > 0.0 {
            return;
        }
        if self.usual < 1.06 * room {
            // In step again.
            (self.late, self.together) = (0.0, 0.0);
        } else if lighter || dt < 1.06 * room {
            // First see what a smaller picture brings, or whether it is over just now.
            self.loose = 0.2;
        } else {
            self.fall(budget);
        }
    }

    fn step(&mut self, behind: u32) {
        self.behind = behind;
        self.late = 0.0;
        self.since = 0.0;
    }

    /// How long to wait at `now` before starting the next frame, which the processor and
    /// the chip will work on for `work` seconds.
    pub fn wait(&mut self, now: f64, goal: Goal, work: f64) -> f64 {
        self.work += (work - self.work) * 0.1;
        let synced = self.now(goal).sync;
        let room = self.room(goal);
        if synced && room < 1.5 * goal.refresh {
            // The screen sets the pace.
            self.due = now;
            return 0.0;
        }
        self.due += room;
        if !synced {
            self.due = self.due.clamp(now, now + room);
            return self.due - now;
        }
        // Start so that the picture is done in the middle between two refreshes. One that
        // is done just as the screen changes is shown now one refresh sooner, now later.
        let refresh = goal.refresh;
        let off = (self.due + self.work - self.tick) / refresh;
        let off = off - off.floor() - 0.5;
        self.due -= off.clamp(-0.03, 0.03) * refresh;
        // Stay in step after a hitch too.
        let behind = ((now - self.due) / refresh).ceil().max(0.0);
        self.due = (self.due + behind * refresh).min(now + room);
        self.due - now
    }
}

/// How the last frames went, for the frame counter and the run log.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Report {
    /// With what it does about the screen just now, see [`Pace::now`].
    pub goal: Goal,
    /// Time since the frame before, and what the processor and the graphics chip worked
    /// on a frame, s. Nothing for the chip while its clock is silent.
    pub frame: f64,
    pub work: [f64; 2],
    /// Time the game stood still until a picture was free to draw into, s.
    pub waited: f64,
    /// Time from one frame to the next that is aimed for now, s.
    pub room: f64,
    /// Size of the picture, as a share of the width of the window.
    pub size: f32,
    /// Who keeps the game from more, or from a sharper picture, see [`Blame`].
    pub held_by: Option<&'static str>,
}

/// Finds out who holds the game up, from how frames went over the last half second. A
/// single one says little: a frame that comes late is made up for by the next.
#[derive(Default)]
pub struct Blame {
    /// Time from frame to frame, how much of it the processor worked and the game stood
    /// still for a picture, and what the chip worked on a frame, s.
    frame: f64,
    cpu: f64,
    waited: f64,
    gpu: f64,
}

impl Blame {
    /// Seconds over which frames are evened out.
    const OVER: f64 = 0.4;

    /// Takes a frame, of which the chip had `gpu` seconds if its clock says so, and tells
    /// who is in the way of more. None if there is nothing to complain about.
    pub fn see(
        &mut self,
        frame: Frame,
        gpu: Option<f64>,
        goal: Goal,
        size: f32,
    ) -> Option<&'static str> {
        // A pause or a new place says nothing.
        let share = if self.frame == 0.0 {
            1.0
        } else {
            1.0 - (-frame.dt.min(0.1) / Self::OVER).exp()
        };
        let known = gpu.is_some();
        for (mean, new) in [
            (&mut self.frame, frame.dt.min(0.25)),
            (&mut self.cpu, frame.work.min(0.25)),
            (&mut self.waited, frame.waited.min(0.25)),
            (&mut self.gpu, gpu.unwrap_or(0.0)),
        ] {
            *mean += (new - *mean) * share;
        }
        let period = goal.period();
        if self.frame < 1.04 * period {
            return (size < 0.99 && known).then_some("graphics chip");
        }
        if self.cpu > 0.9 * period && self.cpu > self.waited {
            return Some("processor");
        }
        // In step with the screen a picture stands for whole refreshes.
        let needs = if goal.sync {
            (self.gpu / goal.refresh).ceil() * goal.refresh
        } else {
            self.gpu
        };
        // A 5 ms draw on a 120 Hz screen rounds up to one refresh even
        // when the window spent 25 ms waiting for a drawable. A capped
        // game can only miss its target on GPU time that exceeds it.
        if known && self.gpu > period && needs > 0.8 * self.frame {
            Some("graphics chip")
        } else if cfg!(target_os = "macos") {
            // Or what macOS lays over the game, such as its volume display.
            Some("screen or macOS")
        } else {
            Some("screen")
        }
    }
}

/// Sizes of the picture, as a share of the width of the screen. Each has an eighth fewer
/// pixels than the one before. The rate comes before a sharp picture (the player,
/// 2026-12-26), so they go down to half of each side.
const SIZES: [f32; 11] = [
    1.0, 0.933, 0.871, 0.812, 0.758, 0.707, 0.66, 0.616, 0.574, 0.536, 0.5,
];
const SMALLEST: f32 = SIZES[SIZES.len() - 1];
/// Share of the work at full size that does not depend on the size: shadows, triangles, and
/// the last pass, which is as large as the window. 0.29 to 0.35 at five places on an M4 Pro
/// and 0.47 among many trees. Rather a little much: with too low a share the higher rate is
/// tried too often, and with one far too high the picture goes back and forth.
const FIXED: f32 = 0.46;
/// Share of the time from one frame to the next that the chip may be busy. The rest is
/// for what no clock sees: the interface, and the hand-over to the screen.
const AIM: f32 = 0.91;
/// Share of the work at the smallest size that shade and light shafts take: 0.19 to
/// 0.34 ms of 3.4 to 5.3 on an M4 Pro. That is as much as one size more, which nobody
/// sees, while the haze against the sun is up to 27 levels of 255. So they are the last to
/// go and the first to come back, and fade over [`FADE`] seconds.
const EFFECTS: f32 = 0.06;
const FADE: f32 = 1.5;
/// Seconds for which the clocks still answer for the size before.
const STALE: f32 = 0.12;
/// Seconds of room before the picture grows by the last size: at first, and at most.
const GROW: [f32; 2] = [1.5, 24.0];
/// The same at first when no clock says how much room there is.
const BLIND: f32 = 2.35;
/// The same before it goes back at once to the size it had before something came up.
const GO_BACK: f32 = 0.35;
/// The same after the rate fell. That may not be for long.
const LINGER: f32 = 3.0;
/// A size that held for this long was the right one, s.
const STANDS: f32 = 8.0;
/// After so many times its patience at one size a little less room will do. A chip with
/// time to spare runs slower to save power, and its clocks make the work look larger than
/// it is.
const HOPE: f32 = 8.0;
/// Seconds without a late frame before others are taken to be gone: at first, and at most.
/// The volume display of macOS stays for about two seconds: this finds it once in between,
/// and then sees it go.
const TRUST: [f32; 2] = [0.9, 24.0];
/// Frames looked at to tell whether the chip is a little too slow, or the screen.
const LAST: u32 = 30;

/// Makes the picture as large as the graphics chip can draw in the time there is. A slow
/// frame for any other reason leaves it alone: a smaller one would not be faster.
///
/// The chip works for others too: other programs, and what macOS lays over the game,
/// such as its volume display. Our own clocks do not see all of that. The rest is taken
/// from how long the game has to wait until a picture is free to draw into.
pub struct Budget {
    /// What the chip needs for a frame of the present size, evened out, ms.
    ms: Option<f32>,
    /// The last three measurements, as if made at this size.
    told: [f32; 3],
    /// What it would need for one of full size, ms.
    load: f32,
    /// What others take from the chip while it has a frame to draw, ms.
    taken: f32,
    /// The last times between two frames, ms.
    times: [f32; 5],
    /// Frames of the size or rate before that are still on their way.
    old: u32,
    /// The last frames after those in step with the screen, a bit for each that came
    /// late, and how many there are.
    late: u32,
    seen: u32,
    /// Seconds without late frames, and how many it takes to believe that others are gone.
    quiet: f32,
    trust: f32,
    /// Seconds for which it was too much, and for which there was room for more.
    heavy: f32,
    light: f32,
    /// Seconds since the size changed, and whether it grew then.
    since: f32,
    grew: bool,
    /// Seconds of room asked for before the picture grows by one size.
    patience: f32,
    /// The size it had before something came up, until that is over or here to stay.
    before: Option<f32>,
    /// The size before this one.
    last: f32,
    /// Time from one frame to the next, ms, and the seconds since that changed.
    room: f32,
    same_rate: f32,
    /// The size before a higher rate was tried.
    tried: Option<f32>,
    /// Whether there is time for shade and light shafts, and whether they are still on
    /// their way out.
    effects: bool,
    fading: bool,
    /// Without a clock only trying tells which size fits. Until the smallest did not, the
    /// rate stays.
    searching: bool,
    /// Whether [`Budget::first_picture`] had its say. It has one in a session.
    begun: bool,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            ms: None,
            told: [0.0; 3],
            load: 0.0,
            taken: 0.0,
            times: [0.0; 5],
            old: 0,
            late: 0,
            seen: 0,
            quiet: 0.0,
            trust: TRUST[0],
            heavy: 0.0,
            light: 0.0,
            since: 1.0,
            grew: false,
            patience: GROW[0],
            before: None,
            last: 1.0,
            room: 0.0,
            same_rate: 0.0,
            tried: None,
            effects: true,
            fading: false,
            searching: false,
            begun: false,
        }
    }
}

/// How much longer or shorter a frame takes at size `to` than at `from`.
fn cost(from: f32, to: f32) -> f32 {
    let [from, to] = [from, to].map(|s| FIXED + (1.0 - FIXED) * s * s);
    to / from
}

/// The middle one of a few numbers: a hitch or two among them do not count.
fn middle<const N: usize>(mut of: [f32; N]) -> f32 {
    of.sort_unstable_by(f32::total_cmp);
    of[N / 2]
}

fn next(than: f32) -> Option<f32> {
    SIZES.into_iter().rev().find(|s| *s > than + 0.01)
}

impl Budget {
    /// The size of the first picture of a session, before anybody has measured one. A
    /// screen with a high rate gets about as many pixels a second as 1080p at 120 Hz.
    /// Every later place starts with the size that was found by then.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn first_picture(&mut self, goal: Goal, [w, h]: [u32; 2], c: &mut RenderSettings) {
        if !c.dynamic || std::mem::replace(&mut self.begun, true) || self.ms.is_some() {
            return;
        }
        // Many a screen of 60 Hz says 60.003.
        if goal.period() > 0.95 / 60. {
            return;
        }
        let pixels = f64::from(w) * f64::from(h);
        let budget = 1920. * 1080. * 120. * goal.period();
        let fits = |&s: &f32| pixels * f64::from(s).powi(2) <= budget;
        c.scale = c
            .scale
            .min(SIZES.into_iter().find(fits).unwrap_or(SMALLEST));
    }

    /// Takes the last frame, a new measurement of what the chip worked on one, if there
    /// is any, and the time there is for a frame, s.
    pub fn adapt(
        &mut self,
        frame: Frame,
        gpu_ms: Option<f32>,
        goal: Goal,
        room: f64,
        c: &mut RenderSettings,
    ) {
        if self.fixed(c) {
            return;
        }
        self.searching = false;
        // A pause or a new place must not count for more than a slow frame.
        let step = (frame.dt as f32).clamp(0.001, 0.05);
        self.since += step;
        self.same_rate += step;
        self.fade(step, c);
        if let Some(new) = gpu_ms
            && self.since > STALE
        {
            self.told.rotate_left(1);
            self.told[2] = new;
            if self.told[0] > 0.0 {
                let new = middle(self.told);
                let last = self.ms.unwrap_or(new);
                self.ms = Some(last + (new - last) * 0.5);
            }
        }
        let Some(ms) = self.ms else { return };
        self.load = ms * cost(c.scale, 1.0);
        let late = frame.dt > room + 0.5 * goal.refresh;
        let held_up = frame.held_up(room);
        let room = room as f32 * 1e3;
        if room != self.room {
            self.change_rate(room, c);
        }
        let in_time = self.others(frame, late, goal.sync, held_up, ms);
        let most = room * AIM - self.taken;
        let much = ms + if in_time { 0.0 } else { self.taken } > room * 0.95;
        self.heavy = (self.heavy + if much { step } else { -step }).max(0.0);
        let most_for_more = if goal.sync && self.taken > 0.0 {
            // Nobody knows how much is free until the others are gone.
            0.0
        } else if self.since > HOPE * self.patience && self.before.is_none() {
            most + 0.05 * room
        } else {
            most
        };
        // The effects come back before the picture grows.
        let all = ms * if self.effects { 1.0 } else { 1.0 + EFFECTS };
        let fits = |s: &f32| all * cost(c.scale, *s) < most_for_more;
        let (to, wait) = match self.before {
            Some(size) => (
                (SIZES.into_iter().filter(|s| *s < size + 0.01)).find(fits),
                GO_BACK,
            ),
            None => {
                // The nearer to the right size, the longer to think about the next step,
                // unless even the full one leaves much room and others take none.
                let easy = self.load < 0.8 * most_for_more && self.trust <= TRUST[0];
                let patience = if easy { GROW[0] } else { self.patience };
                let larger = SIZES.iter().filter(|s| **s > c.scale + 0.01 && fits(s));
                let lacking = (1.0 - c.particles) * 8.0 + f32::from(!self.effects);
                let steps = larger.count() as f32 + lacking;
                let wait = patience / (steps - 2.0).max(1.0);
                (next(c.scale).filter(fits), wait.max(GO_BACK))
            }
        };
        let to = to.filter(|s| *s > c.scale + 0.01);
        let lacks = c.particles < 1.0 || !self.effects;
        self.light = if to.is_some() || c.scale > 0.99 && lacks && all < most {
            self.light + step
        } else {
            self.light.min(0.0)
        };
        if self.heavy >= 0.08 {
            if much {
                self.shrink(most / ms, c);
            }
            self.heavy = 0.0;
        } else if self.light >= wait {
            self.grow(to, c);
        }
        let back = self.before.is_some_and(|size| c.scale > size - 0.01);
        if self.since > if back { 1.5 } else { STANDS } {
            self.before = None;
        }
        if self.since > 100.0 {
            (self.patience, self.trust) = (GROW[0], TRUST[0]);
        }
    }

    /// Leaves out nothing of a picture whose size was chosen. Returns whether it was.
    fn fixed(&mut self, c: &mut RenderSettings) -> bool {
        if !c.dynamic {
            *self = Self {
                begun: self.begun,
                ..Self::default()
            };
            (c.particles, c.effects) = (1.0, 1.0);
        }
        !c.dynamic
    }

    fn change_rate(&mut self, room: f32, c: &mut RenderSettings) {
        let past = std::mem::take(&mut self.same_rate);
        if room < self.room {
            // Look for the size for a higher rate at once.
            self.heavy = 1.0;
            self.tried = (past > LINGER).then_some(c.scale);
        } else if let Some(size) = self.tried.take()
            && past < 2.0
        {
            // That was nothing.
            self.resize(size, c);
        }
        self.room = room;
        self.taken = 0.0;
        self.before = Some(1.0);
        self.light = GO_BACK - LINGER;
        (self.old, self.late, self.seen) = (4, 0, 0);
    }

    /// Finds out what others take from the chip. Returns whether frames come in time all
    /// the same.
    fn others(&mut self, frame: Frame, late: bool, sync: bool, held_up: bool, ms: f32) -> bool {
        let step = frame.dt as f32;
        self.times.rotate_left(1);
        self.times[4] = step * 1e3;
        let all = middle(self.times);
        // One late frame among many is a hitch.
        let often = late && self.late != 0;
        self.quiet = if often { 0.0 } else { self.quiet + step };
        // Frames of the size or rate before tell nothing.
        self.old = self.old.saturating_sub(1);
        let new = self.old == 0;
        // Nor do late ones if the processor was late.
        if new && (held_up || !late) {
            self.late = (self.late << 1 | u32::from(late)) & ((1 << LAST) - 1);
            self.seen = (self.seen + 1).min(LAST);
        }
        let late = self.late.count_ones();
        let again = self.grew && self.since < 1.0;
        let known = again || self.taken > 0.0;
        // One hitch of the chip can hold up two frames in a row.
        let twice = (self.late & !(self.late << 1)).count_ones() >= 2;
        if (late >= 3 || known && twice) && self.seen - late >= 2 {
            // In step with the screen a frame takes one refresh or two, and macOS can make
            // it wait for one even without VSync. So this tells that something was
            // missing, but not how much. If no frame at all comes in time, the screen is
            // slower than it says, or a smaller picture would not help.
            self.taken = (self.taken.max(self.room - ms) + 0.2 * self.room).min(self.room);
            if again {
                let longer = if self.trust > TRUST[0] { 2.0 } else { 1.2 };
                self.trust = (self.trust * longer).min(TRUST[1]);
            }
            (self.late, self.seen, self.heavy) = (0, 0, 1.0);
            return false;
        }
        if sync {
            // Frames in time tell nothing.
            if self.taken > 0.0 && self.quiet > self.trust {
                // Perhaps the others are gone. Only a larger picture can tell.
                self.taken = 0.0;
                if self.light >= 0.0 {
                    self.light = GO_BACK;
                }
            }
            return false;
        }
        let in_step = (all / self.room - 1.0).abs() < 0.04;
        if new {
            let rest = (all - ms).max(0.0);
            self.taken = if held_up && !in_step {
                // It took as long as all the work together.
                self.taken + (rest - self.taken) * 0.2
            } else {
                // The chip had time to spare, or the frame waited for the screen after all.
                let forget = if held_up { 8.0 } else { 0.7 };
                rest.min(self.taken * (1.0 - step.min(0.1) / forget))
            };
        }
        all < 1.04 * self.room
    }

    /// The same while the clock of the chip is silent, or if there is none.
    pub fn adapt_silent(&mut self, frame: Frame, goal: Goal, room: f64, c: &mut RenderSettings) {
        // If the processor was late, no other picture would have come sooner.
        if frame.work < 0.97 * room {
            let slack = if goal.sync {
                0.5 * goal.refresh
            } else {
                0.06 * room
            };
            self.adapt_blind(frame.dt, room + slack, c);
        }
    }

    /// Goes by late frames alone, those that take more than `most` seconds. Browsers, and
    /// some graphics chips, do not say what a frame cost, and a clock can fall silent.
    pub fn adapt_blind(&mut self, dt: f64, most: f64, c: &mut RenderSettings) {
        if self.fixed(c) {
            return;
        }
        // What a clock said before is too old.
        (self.ms, self.told, self.taken) = (None, [0.0; 3], 0.0);
        let step = (dt as f32).clamp(0.001, 0.1);
        self.since += step;
        self.same_rate += step;
        self.fade(step, c);
        // One late frame in twenty is too many.
        let late = if dt > most { step } else { -0.1 * step };
        self.heavy = (self.heavy + late).max(0.0);
        self.light = if self.heavy == 0.0 {
            self.light + step
        } else {
            0.0
        };
        if self.heavy >= 0.11 {
            self.shrink(0.8, c);
        } else if self.light >= self.patience.max(BLIND) {
            if self.grew {
                // The last step held, so the next one may too.
                self.patience = (0.5 * self.patience).max(GROW[0]);
            }
            self.grow(next(c.scale), c);
        }
        if self.since > 100.0 {
            self.patience = GROW[0];
        }
        self.searching = c.scale > SMALLEST + 0.01;
    }

    /// Goes down to the largest size that takes less than `share` of the time now.
    fn shrink(&mut self, share: f32, c: &mut RenderSettings) {
        let from = c.scale;
        let back = self.grew && self.since < 3.0;
        let fits = |s: &f32| {
            let much = cost(from, *s) >= share && !(back && *s <= self.last);
            *s < from - 0.01 && !much
        };
        let to = SIZES.into_iter().find(fits).unwrap_or(SMALLEST);
        if self.since > STANDS {
            // This came out of the blue and may be gone as soon.
            self.before = Some(from);
        } else if self.grew && self.taken <= 0.1 * self.room {
            // The last step up was one too many. Do not go back and forth.
            self.patience = (self.patience * 2.0).min(GROW[1]);
            self.before = None;
        }
        // Without the effects it would be just enough, or nobody knows.
        let close = self.ms.is_none_or(|ms| ms < 1.1 * self.room);
        if to < from {
            self.resize(to, c);
        } else if self.fading {
            // First see what that brings.
        } else if self.effects && close && !c.low {
            (self.effects, self.grew, self.heavy) = (false, false, 0.0);
        } else {
            // Nothing is left but to throw less snow.
            c.particles = (c.particles * 0.75).max(0.25);
            self.heavy = 0.0;
        }
    }

    fn grow(&mut self, to: Option<f32>, c: &mut RenderSettings) {
        self.light = 0.0;
        if self.before.is_some() {
            c.particles = 1.0;
            self.effects = true;
        }
        if c.particles < 1.0 {
            c.particles = (c.particles + 0.125).min(1.0);
        } else if !self.effects {
            (self.effects, self.grew) = (true, true);
        } else if let Some(to) = to {
            self.resize(to, c);
        }
    }

    /// Lets shade and light shafts come and go.
    fn fade(&mut self, step: f32, c: &mut RenderSettings) {
        let (now, step) = (c.effects, step / FADE);
        c.effects = if self.effects {
            (now + step).min(1.0)
        } else {
            (now - step).max(0.0)
        };
        self.fading = !self.effects && c.effects > 0.0;
        if now > 0.0 && c.effects == 0.0 {
            self.expect(1.0 - EFFECTS);
        } else if now == 0.0 && c.effects > 0.0 {
            self.expect(1.0 + EFFECTS);
        }
    }

    fn resize(&mut self, to: f32, c: &mut RenderSettings) {
        (self.grew, self.last) = (to > c.scale, c.scale);
        self.expect(cost(c.scale, to));
        c.scale = to;
    }

    /// Starts over with a frame that takes `share` of what it did.
    fn expect(&mut self, share: f32) {
        self.ms = self.ms.map(|ms| ms * share);
        self.told = self.told.map(|ms| ms * share);
        (self.heavy, self.light, self.since) = (0.0, 0.0, 0.0);
        (self.old, self.late, self.seen, self.quiet) = (4, 0, 0, 0.0);
    }
}

/// Everything that decides when the window draws a frame and how large.
#[derive(Default)]
pub struct Pacing {
    pub clock: Clock,
    pub budget: Budget,
    #[cfg(not(target_arch = "wasm32"))]
    pub pace: Pace,
    #[cfg(not(target_arch = "wasm32"))]
    blame: Blame,
    /// Seconds between two refreshes of the screen.
    #[cfg(not(target_arch = "wasm32"))]
    pub refresh: f64,
    /// What the processor and the graphics chip worked on the last frame, s.
    #[cfg(not(target_arch = "wasm32"))]
    pub work: [f64; 2],
    /// When this frame wanted to begin, and when it had waited for its turn.
    #[cfg(not(target_arch = "wasm32"))]
    asked: f64,
    #[cfg(not(target_arch = "wasm32"))]
    pub slept: f64,
}

#[cfg(not(target_arch = "wasm32"))]
impl Pacing {
    /// For a screen with `refresh` seconds between two pictures.
    pub fn new(refresh: f64) -> Self {
        Self {
            refresh,
            ..Self::default()
        }
    }

    /// Sleeps until it is time for the frame that wants to begin at `asked`. Says for how
    /// long.
    pub fn wait(&mut self, asked: f64, goal: Goal) -> f64 {
        self.asked = asked;
        let wait = self.pace.wait(asked, goal, self.work.iter().sum());
        if wait > 0.0 {
            std::thread::sleep(std::time::Duration::from_secs_f64(wait));
        }
        wait
    }

    /// Fits the size of the picture to how the last frame went. That one began `real`
    /// seconds before this one, which got its picture at `time`.
    pub fn fit(
        &mut self,
        time: f64,
        real: f64,
        wanted: Goal,
        timer: Option<&crate::timing::Timer>,
        cfg: &mut RenderSettings,
    ) -> Report {
        let goal = self.pace.now(wanted);
        let room = self.pace.room(goal);
        let waited = time - self.slept;
        let frame = Frame {
            dt: real,
            work: real - waited - (self.slept - self.asked),
            waited,
        };
        let clock = timer.filter(|t| !t.silent());
        if let Some(timer) = clock {
            // The clock answers every few frames.
            let ms = timer.take_span_ms();
            self.budget.adapt(frame, ms, goal, room, cfg);
            if let Some(ms) = ms {
                self.work[1] = f64::from(ms) * 1e-3;
            }
        } else {
            self.budget.adapt_silent(frame, goal, room, cfg);
        }
        let gpu = clock.map(|_| self.work[1]);
        self.pace.observe(time, frame, wanted, &self.budget);
        Report {
            goal,
            frame: real,
            work: [self.work[0], gpu.unwrap_or(0.0)],
            waited,
            room,
            size: cfg.scale,
            held_by: self.blame.see(frame, gpu, goal, cfg.scale),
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

    /// A processor, a graphics chip and a screen that work side by side as they do on a
    /// Mac: three pictures go round, the chip draws one after the other, and its clock
    /// answers every sixth frame, as it nearly always did in the player's logs, a frame off now
    /// and then.
    struct Machine {
        goal: Goal,
        /// Seconds between two refreshes, whatever the screen says.
        refresh: f64,
        cpu: f64,
        /// What other programs take from the chip first in every refresh, ms.
        others: f64,
        /// Whether macOS makes frames wait for the screen, asked or not.
        forced: bool,
        /// Whether the clock of the chip says nothing.
        silent: bool,
        /// See [`STAYS`].
        stays: f64,
        /// What the far shadow map takes in the frames that draw it, ms.
        far: f64,
        /// The screen of a MacBook, see [`Screen`].
        macbook: Option<Screen>,
        pace: Pace,
        budget: Budget,
        c: RenderSettings,
        now: f64,
        /// When the chip was done with the last two frames, and when they were shown.
        done: [f64; 2],
        shown: [f64; 2],
        began: f64,
        work: f64,
        frame: usize,
    }

    /// What the screen of a MacBook does in step with the game, from 15 of the player's runs with
    /// VSync, 2026-12-27. Now and then it holds one picture back, whatever the game does, and
    /// after 1 of 8 of those (20 of 155) every picture stands for two refreshes. The processor
    /// and the chip then have less to do and slow down, from 2.3 and 5.1 ms to 5.4 and 8.0 at
    /// half size, and 176 of 191 tries at the full rate failed. The others had both done within
    /// about one refresh. Without VSync the full rate was back at once (148 pictures held back).
    #[derive(Default)]
    struct Screen {
        /// Whether it holds back the next picture, and whether each stands for two refreshes.
        hold: bool,
        half: bool,
        /// Pictures in a row that came in time without waiting for it.
        quick: u32,
        /// How far the processor and the chip have slowed down, 0 to 1.
        slow: f64,
    }

    /// How a stretch of frames went.
    #[derive(Debug)]
    struct Went {
        rate: f64,
        /// Pictures that stood more than 3 ms longer or shorter than the one before, and
        /// those that stood for half a refresh longer than wanted.
        uneven: usize,
        late: usize,
        longest_ms: f64,
        sizes: usize,
        size: f32,
    }

    /// Share of the work of a frame at full size that a smaller picture does not spare, on
    /// a chip that is slow with triangles. An M4 Pro spares more, see [`FIXED`].
    const STAYS: f64 = 0.5;

    impl Machine {
        fn new(hz: f64, sync: bool, limit: FrameRate) -> Self {
            Self {
                goal: Goal {
                    refresh: 1.0 / hz,
                    sync,
                    limit,
                },
                refresh: 1.0 / hz,
                cpu: 0.003,
                others: 0.0,
                forced: false,
                silent: false,
                stays: STAYS,
                far: 0.0,
                macbook: None,
                pace: Pace::default(),
                budget: Budget::default(),
                c: RenderSettings::default(),
                now: 0.0,
                done: [0.0; 2],
                shown: [0.0; 2],
                began: 0.0,
                work: 0.0,
                frame: 0,
            }
        }

        /// When the chip is done with `work` seconds begun `at` this time.
        fn draw(&self, mut at: f64, mut work: f64) -> f64 {
            loop {
                let start = (at / self.refresh).floor() * self.refresh;
                at = at.max(start + self.others * 1e-3);
                let left = start + self.refresh - at;
                if work <= left {
                    return at + work;
                }
                work -= left;
                at += left + 1e-12;
            }
        }

        /// Plays for some seconds. `full` is what the chip needs at full size, ms.
        fn play(&mut self, seconds: f64, full: f64) -> Went {
            let end = self.now + seconds;
            let (mut times, mut sizes) = (Vec::new(), 0);
            while self.now < end {
                self.frame += 1;
                let slept = self.pace.wait(self.now, self.goal, self.work);
                self.now += slept;
                // The next picture is free once the one before the last has gone.
                let goal = self.pace.now(self.goal);
                let sync = goal.sync || self.forced;
                let free = if sync { self.shown[0] } else { self.done[0] };
                let waited = (free - self.now).max(0.0);
                self.now += waited;
                let dt = self.now - self.began;
                self.began = self.now;
                let frame = Frame {
                    dt,
                    work: dt - waited - slept,
                    waited,
                };
                let size = f64::from(self.c.scale).powi(2);
                let ms =
                    full * (self.stays + (1.0 - self.stays) * size) + 0.35 * wobble(self.frame);
                let ms = ms * if self.c.effects > 0.0 { 1.0 } else { 0.95 };
                let far = self.frame.is_multiple_of(crate::render::SHARE as usize);
                let ms = ms + if far { self.far } else { 0.0 };
                let slow = self.macbook.as_ref().map_or(0.0, |m| m.slow);
                let (cpu, ms) = (self.cpu * (1.0 + 1.3 * slow), ms * (1.0 + 0.6 * slow));
                let room = self.pace.room(self.goal);
                let before = self.c.scale;
                let told = (self.frame - self.frame / 400).is_multiple_of(6);
                let told = told.then_some(ms as f32);
                if self.silent {
                    (self.budget).adapt_silent(frame, goal, room, &mut self.c);
                } else {
                    (self.budget).adapt(frame, told, goal, room, &mut self.c);
                }
                sizes += usize::from(before != self.c.scale);
                (self.pace).observe(self.began, frame, self.goal, &self.budget);
                self.now += cpu;
                let done = self.draw(self.now.max(self.done[1]), ms * 1e-3);
                self.work = cpu + ms * 1e-3;
                self.done = [self.done[1], done];
                let mut shown = done;
                let refresh = self.refresh;
                if sync {
                    shown = ((done / refresh).ceil() * refresh).max(self.shown[1] + refresh);
                }
                if let Some(m) = &mut self.macbook {
                    if sync {
                        m.half = (m.half || m.hold) && self.work > refresh;
                        let stands = if m.half || m.hold { 2.0 } else { 1.0 };
                        shown = shown.max(self.shown[1] + stands * refresh);
                        (m.hold, m.quick) = (false, 0);
                    } else {
                        let quick = shown - self.shown[1] < 1.3 * refresh;
                        m.quick = if quick { m.quick + 1 } else { 0 };
                        m.half &= m.quick < 4;
                    }
                    let idle = dt > 1.5 * refresh && ms < 800.0 * dt;
                    m.slow += (f64::from(idle) - m.slow) * (dt / 0.2).min(1.0);
                }
                times.push(shown - self.shown[1]);
                self.shown = [self.shown[1], shown];
            }
            let uneven = |w: &&[f64]| (w[0] - w[1]).abs() > 0.003;
            let most = self.goal.period() + 0.5 * self.goal.refresh;
            Went {
                rate: times.len() as f64 / times.iter().sum::<f64>(),
                uneven: times.windows(2).filter(uneven).count(),
                late: times.iter().filter(|t| **t > most).count(),
                longest_ms: 1e3 * times.iter().copied().fold(0.0, f64::max),
                sizes,
                size: self.c.scale,
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_first_picture_does_not_fill_the_queue_while_waiting_for_the_clock() {
        let mut cold = Machine::new(120., false, FrameRate::Display);
        let mut warm = Machine::new(120., false, FrameRate::Display);
        let screen = [3024, 1964];
        (warm.budget).first_picture(warm.goal, screen, &mut warm.c);
        let before = cold.play(0.5, 11.5);
        let after = warm.play(0.5, 11.5);
        println!("first half second {before:?} -> {after:?}");
        assert!(after.rate > before.rate && after.rate > 110.);
        // What was found by then stays for the next place.
        warm.play(4., 5.);
        let found = warm.c.scale;
        assert!(found > 0.9);
        (warm.budget).first_picture(warm.goal, screen, &mut warm.c);
        assert_eq!(warm.c.scale, found);
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn only_a_fast_large_screen_begins_with_a_smaller_picture_and_only_once() {
        let first = |hz: f64, screen, dynamic| {
            let goal = Goal {
                refresh: 1. / hz,
                sync: true,
                limit: FrameRate::Display,
            };
            let mut c = RenderSettings {
                dynamic,
                scale: 1.,
                ..Default::default()
            };
            let mut budget = Budget::default();
            budget.first_picture(goal, screen, &mut c);
            let first = c.scale;
            // The clock of this chip says nothing, and it grew by trying.
            c.scale = 1.;
            budget.adapt_blind(1. / hz, 0.02, &mut c);
            budget.first_picture(goal, screen, &mut c);
            assert_eq!(c.scale, 1., "again at {hz} Hz");
            first
        };
        let [laptop, tv] = [[3024, 1964], [3840, 2160]];
        assert!(first(120., laptop, true) < 0.6);
        assert_eq!(first(120., laptop, false), 1.);
        assert_eq!(first(120., [1920, 1080], true), 1.);
        for hz in [59.94, 60., 60.003, 61.] {
            assert_eq!(first(hz, tv, true), 1., "{hz} Hz");
        }
        assert!(first(75., tv, true) < 0.9);
    }

    // The mountain overview draws the whole place and can take multiple
    // refreshes on the CPU even when a downhill frame fits in one.
    #[test]
    fn a_drop_does_not_inherit_the_frame_rate_of_the_overview() {
        let mut pc = Machine::new(240., true, FrameRate::Display);
        pc.cpu = 0.009;
        let overview = pc.play(4.65, 1.4);
        assert!(pc.pace.room(pc.goal) > pc.goal.refresh, "{overview:?}");
        pc.cpu = 0.0015;
        pc.pace.begin_run();
        let first = pc.play(0.5, 1.9);
        eprintln!("overview {overview:?}, first half second of skiing {first:?}");
        assert!(first.rate > 225., "{first:?}");
        // A genuinely busy descent can still settle to a lower rate.
        pc.cpu = 0.007;
        let _ = pc.play(3., 1.9);
        assert!(pc.pace.room(pc.goal) > pc.goal.refresh);
    }

    /// The usual 12.4 ms of the player's logs on a 120 Hz screen. The first pacing stood at
    /// 60 here for good.
    #[test]
    fn a_macbook_reaches_120_in_step_with_its_screen() {
        for limit in [FrameRate::Display, FrameRate::Fps(240)] {
            for full in [11.5, 12.4] {
                let mut mac = Machine::new(120.0, true, limit);
                let first = mac.play(2.0, full);
                assert!(first.rate > 105.0, "takes too long to get there: {first:?}");
                let went = mac.play(60.0, full);
                assert!(went.rate > 119.5 && went.uneven < 8, "{full}: {went:?}");
                assert!(went.size >= 0.5 && went.sizes < 6, "{full}: {went:?}");
            }
        }
    }

    /// Half size and no shade is what the player's M2 Max came to with 7.3 ms at that size. By
    /// what an M4 Pro saves since it should have 5 to 6 there, more or less with every turn
    /// of the way.
    #[test]
    fn a_macbook_with_less_to_do_gets_shade_and_a_larger_picture() {
        for (at_half, least) in [(5.2, 0.65), (5.7, 0.6), (6.2, 0.55)] {
            let mut mac = Machine::new(120.0, false, FrameRate::Display);
            mac.stays = 0.35;
            let full = |at_half: f64| at_half / (0.35 + 0.65 * 0.25);
            let before = mac.play(20.0, full(8.1));
            assert!(
                before.size == SMALLEST && mac.c.effects == 0.0,
                "{before:?}"
            );
            mac.play(10.0, full(at_half));
            let (mut sizes, mut late, mut small) = (0, 0, 1.0_f32);
            for i in 0..240 {
                let swing = 1.0 + 0.06 * (f64::from(i) * 0.3).sin();
                let went = mac.play(0.25, full(at_half * swing));
                (sizes, late) = (sizes + went.sizes, late + went.late);
                small = small.min(went.size);
            }
            let case = format!("{at_half} ms: from {small}, {sizes} sizes, {late} late");
            assert!(small > least && mac.c.effects == 1.0, "{case}");
            assert!(sizes < 26 && late == 0, "{case}");
        }
    }

    /// A chip with the same to do in every frame needs no other size, but now and then it tries
    /// one. Many more such tries fail, 53 in place of 38 here, if [`FIXED`] is far above what
    /// stays, and 108 if the clock sees the far shadow map in all of its answers or in none.
    #[test]
    fn a_steady_load_keeps_its_picture() {
        let mut sizes = 0;
        for i in 0..40 {
            let mut mac = Machine::new(120.0, false, FrameRate::Display);
            (mac.stays, mac.far, mac.frame) = (0.35, 0.6, 41 * i);
            let full = (5.0 + 0.03 * i as f64) / (0.35 + 0.65 * 0.25);
            mac.play(20.0, full);
            let went = mac.play(60.0, full);
            assert!(went.late == 0 && went.size > 0.6, "{i}: {went:?}");
            sizes += went.sizes;
        }
        assert!(sizes < 46, "{sizes} changes in 40 minutes");
    }

    /// Work of the chip at full size, ms, and where it should end up: frames a second,
    /// and the range of sizes.
    #[test]
    fn every_machine_finds_its_place_and_stays_there() {
        let table = [
            (120.0, 5.0, 120.0, 1.0..1.01),
            (120.0, 7.0, 120.0, 1.0..1.01),
            (120.0, 9.0, 120.0, 0.76..0.95),
            (120.0, 10.5, 120.0, 0.6..0.75),
            (120.0, 12.0, 120.0, 0.5..0.56),
            (120.0, 16.0, 60.0, 0.85..1.01),
            (120.0, 20.0, 60.0, 0.68..0.9),
            (60.0, 7.0, 60.0, 1.0..1.01),
            (60.0, 12.0, 60.0, 1.0..1.01),
            (60.0, 20.0, 60.0, 0.68..0.9),
            (60.0, 25.0, 60.0, 0.5..0.56),
            (144.0, 20.0, 72.0, 0.5..0.6),
            // Back from each try at 240 it takes one size less than fits, as this chip spares
            // less than `FIXED` says.
            (240.0, 11.0, 120.0, 0.57..0.9),
        ];
        for (hz, full, rate, size) in table {
            let mut machine = Machine::new(hz, true, FrameRate::Display);
            machine.play(30.0, full);
            let went = machine.play(60.0, full);
            let case = format!("{full} ms at {hz} Hz: {went:?}");
            // It may try the higher rate again now and then.
            assert!((went.rate / rate - 1.0).abs() < 0.03, "{case}");
            assert!(size.contains(&went.size), "{case}");
            let tries = went.uneven as f64 / hz;
            assert!(tries < 1.2 && went.sizes < 9, "{case}");
        }
    }

    /// Something lies over the game for two seconds, as the volume display of macOS
    /// does, and takes 3 ms of the chip in every refresh.
    #[test]
    fn the_frame_rate_recovers_within_a_second_of_an_overlay() {
        for sync in [true, false] {
            let limit = FrameRate::Display;
            for forced in [false, true] {
                for full in [7.0, 7.8] {
                    let mut mac = Machine::new(120.0, sync, limit);
                    let before = mac.play(30.0, full).size;
                    (mac.others, mac.forced) = (3.0, forced);
                    let during = mac.play(2.0, full);
                    (mac.others, mac.forced) = (0.0, false);
                    let case = format!("{full} ms, sync {sync}, forced {forced}: {during:?}");
                    assert!(during.rate > 113.0 && during.late < 13, "{case}");
                    // Down, back too soon, down again, and one more where this chip spares
                    // less than `FIXED` says.
                    assert!(during.longest_ms < 17.0 && during.sizes < 5, "{case}");
                    mac.play(1.0, full);
                    let after = mac.play(3.0, full);
                    assert!(after.late == 0 && after.rate > 119., "{case} {after:?}");
                    if sync {
                        assert_eq!(after.sizes, 0, "{case} {after:?}");
                    } else {
                        // At a clocked cap Auto can still be stepping back up.
                        let steady = mac.play(3.0, full);
                        assert!(
                            after.sizes <= 2 && steady.sizes == 0 && steady.late == 0,
                            "{case} {after:?} {steady:?}"
                        );
                    }
                    assert!(after.size > before - 0.08, "{case} {after:?}");
                }
            }
        }
        // More than the smallest picture can make up for. The rate falls, but not for long.
        let mut mac = Machine::new(120.0, true, FrameRate::Display);
        mac.play(30.0, 9.0);
        mac.others = 6.0;
        mac.play(2.0, 9.0);
        mac.others = 0.0;
        mac.play(1.5, 9.0);
        let after = mac.play(3.0, 9.0);
        assert!(after.rate > 119.0, "{after:?}");
    }

    /// A chip with time to spare, one picture that the screen held back, and it stood at 60 for
    /// up to 323 s.
    #[test]
    fn a_picture_held_back_by_the_screen_does_not_halve_the_rate() {
        let (mut slow, mut stuck) = (0, 0);
        for i in 0..60 {
            let at_half = [4.6, 5.1, 5.9][i % 3];
            let mut mac = Machine::new(120.0, true, FrameRate::Display);
            (mac.cpu, mac.stays) = (0.0023, 0.35);
            (mac.macbook, mac.pace.sticky) = (Some(Screen::default()), true);
            let full = at_half / (0.35 + 0.65 * 0.25);
            let before = mac.play(20.0 + 0.013 * i as f64, full);
            assert!(before.rate > 119.0, "{before:?}");
            mac.macbook.as_mut().unwrap().hold = true;
            let first = mac.play(1.0, full);
            let after = mac.play(60.0, full);
            if first.rate < 100.0 || after.rate < 119.0 {
                println!(
                    "{at_half} ms: {:.0}, then {:.0} a second",
                    first.rate, after.rate
                );
            }
            slow += usize::from(first.rate < 100.0);
            stuck += usize::from(after.rate < 119.0);
        }
        println!("of 60 pictures held back {slow} cost a second, {stuck} a minute");
        assert_eq!((slow, stuck), (0, 0));
    }

    #[test]
    fn a_busy_moment_does_not_pin_the_lower_rate() {
        // It may end just as the full rate is tried again, or was a moment ago.
        for part in 0..160 {
            let mut mac = Machine::new(120.0, true, FrameRate::Display);
            if part >= 80 {
                (mac.macbook, mac.pace.sticky) = (Some(Screen::default()), true);
            }
            let part = part % 80;
            mac.play(10.0, 10.0);
            let busy = mac.play(10.0 + 0.25 * f64::from(part), 26.0);
            assert!(busy.rate < 75.0, "{busy:?}");
            // Out of the woods.
            mac.play(2.0, 10.0);
            let after = mac.play(3.0, 10.0);
            assert!(after.rate > 119.0, "{part}: {after:?}");
            let after = mac.play(20.0, 10.0);
            assert!(after.rate > 119.0 && after.size > 0.65, "{after:?}");
        }
    }

    /// Something on every machine takes long now and then.
    #[test]
    fn a_hitch_now_and_then_does_not_keep_the_picture_small() {
        for sync in [true, false] {
            let limit = FrameRate::Display;
            let mut mac = Machine::new(120.0, sync, limit);
            let heavy = mac.play(20.0, 20.0);
            assert!(heavy.size < 1.0, "{heavy:?}");
            for _ in 0..25 {
                mac.play(0.6, 5.0);
                mac.play(0.001, 28.0);
            }
            assert_eq!((mac.c.scale, mac.c.particles), (1.0, 1.0), "sync {sync}");
        }
    }

    /// At 13 ms the smallest size alone would leave it at 60.
    #[test]
    fn shade_and_shafts_make_the_last_bit_of_room() {
        let mut mac = Machine::new(120.0, true, FrameRate::Display);
        mac.play(20.0, 13.0);
        let went = mac.play(60.0, 13.0);
        assert!(went.rate > 119.5 && went.uneven < 8, "{went:?}");
        assert_eq!((mac.c.effects, mac.c.particles), (0.0, 1.0));
        // They fade in and out, and are the first to come back.
        let mut last = mac.c.effects;
        while mac.c.scale == SIZES[SIZES.len() - 1] {
            mac.play(0.001, 5.0);
            assert!((mac.c.effects - last).abs() < 0.04);
            last = mac.c.effects;
            assert!(mac.now < 100.0, "never grows again");
        }
        assert!(last > 0.0, "{last}");
        mac.play(20.0, 5.0);
        assert_eq!((mac.c.effects, mac.c.scale), (1.0, 1.0));
    }

    /// A clock can be far off once, and the first frames of a place take long.
    #[test]
    fn one_slow_frame_does_not_shrink_the_picture() {
        for sync in [true, false] {
            let limit = FrameRate::Display;
            let mut mac = Machine::new(120.0, sync, limit);
            for odd in [0, 300, 900] {
                for i in 0..600 {
                    let gpu_ms = i % 5 == 0;
                    let gpu_ms = gpu_ms.then_some(if i == odd { 63.0 } else { 7.0 });
                    let frame = Frame {
                        dt: if i == odd { 0.063 } else { 1.0 / 120.0 },
                        work: 0.003,
                        waited: 0.004,
                    };
                    let room = mac.goal.period();
                    (mac.budget).adapt(frame, gpu_ms, mac.goal, room, &mut mac.c);
                    assert_eq!(mac.c.scale, 1.0, "{sync} {odd} {i}");
                }
            }
        }
    }

    /// A smaller picture would not help there.
    #[test]
    fn a_slow_processor_does_not_shrink_the_picture() {
        for sync in [true, false] {
            let limit = FrameRate::Display;
            let mut mac = Machine::new(120.0, sync, limit);
            mac.play(5.0, 7.0);
            mac.cpu = 0.0105;
            let busy = mac.play(20.0, 7.0);
            assert!(busy.size == 1.0 && busy.sizes == 0, "{busy:?}");
            assert!(busy.rate > 57.0, "{busy:?}");
            mac.cpu = 0.003;
            mac.play(61.0, 7.0);
            let after = mac.play(10.0, 7.0);
            assert!(after.rate > 119.0 && after.size == 1.0, "{after:?}");
        }
    }

    /// A MacBook that saves power shows 60 pictures a second and still speaks of 120. No
    /// size of the picture would change that.
    #[test]
    fn a_screen_slower_than_it_says_leaves_the_picture_alone() {
        // At 9 ms the full rate is tried three times, there and back.
        for (full, most) in [(5.0, 0), (9.0, 6)] {
            let mut mac = Machine::new(120.0, true, FrameRate::Display);
            mac.refresh = 1.0 / 60.0;
            mac.play(30.0, full);
            let went = mac.play(60.0, full);
            assert!(
                (went.rate - 60.0).abs() < 0.5 && went.uneven < 4,
                "{went:?}"
            );
            assert!(went.sizes <= most && went.size == 1.0, "{full}: {went:?}");
        }
    }

    /// The view keeps changing, and so does the work.
    #[test]
    fn the_size_does_not_pump() {
        for sync in [true, false] {
            let limit = FrameRate::Display;
            for (middle, swing) in [(8.0, 1.0), (9.0, 1.5), (10.0, 2.0)] {
                let mut mac = Machine::new(120.0, sync, limit);
                mac.play(10.0, middle);
                let (mut sizes, mut late) = (0, 0);
                for i in 0..240 {
                    let went = mac.play(0.25, middle + swing * (f64::from(i) * 0.3).sin());
                    (sizes, late) = (sizes + went.sizes, late + went.late);
                }
                // In a minute with 12 swings.
                let case = format!("{middle} ms, sync {sync}: {sizes} sizes, {late} late");
                assert!(sizes < 26 && late < 70, "{case}");
            }
        }
    }

    #[test]
    fn the_limit_and_vsync_do_what_they_say() {
        let run = |hz, sync, limit, full| {
            let mut machine = Machine::new(hz, sync, limit);
            machine.play(12.0, full);
            machine.play(20.0, full)
        };
        // Sixty is even on a fast screen, with room for the whole picture. In step with
        // the screen no picture may be done just as the screen changes.
        for sync in [true, false] {
            for full in [9.0, 12.4, 13.6, 15.0] {
                let went = run(120.0, sync, FrameRate::Fps(60), full);
                let case = format!("{full} ms, sync {sync}: {went:?}");
                assert!((went.rate - 60.0).abs() < 0.5 && went.uneven < 4, "{case}");
                assert_eq!(went.size, 1.0, "{case}");
            }
        }
        for (hz, limit, expected) in [
            (120., 240, 120.),
            (240., 120, 120.),
            (240., 90, 90.),
            (60., 30, 30.),
        ] {
            let went = run(hz, false, FrameRate::Fps(limit), 4.);
            assert!((went.rate - expected).abs() < 1., "{went:?}");
        }
        for sync in [true, false] {
            let went = run(240., sync, FrameRate::Fps(80), 4.);
            assert!((went.rate - 80.).abs() < 1., "{went:?}");
        }
    }

    /// So slow that every frame looks like a pause.
    #[test]
    fn a_very_slow_machine_shrinks_the_picture_too() {
        let mut machine = Machine::new(60.0, true, FrameRate::Display);
        machine.play(3.0, 130.0);
        assert_eq!(machine.c.scale, SMALLEST);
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
            budget.adapt_blind(0.025, 0.0185, &mut c);
        }
        // The effects go before the snow.
        assert!(c.scale < 0.7 && c.effects < 0.5 && c.particles == 1.0);
        for _ in 0..60 {
            budget.adapt_blind(0.025, 0.0185, &mut c);
        }
        assert!(c.effects == 0.0 && c.particles < 0.8);
        let mut chosen = RenderSettings {
            dynamic: false,
            ..c
        };
        for _ in 0..5000 {
            budget.adapt_blind(0.016, 0.0185, &mut c);
        }
        assert_eq!((c.scale, c.effects, c.particles), (1.0, 1.0, 1.0));
        budget.adapt_blind(0.025, 0.0185, &mut chosen);
        assert_eq!((chosen.effects, chosen.particles), (1.0, 1.0));
    }

    /// The effects take a while to come back, and the way may get steep meanwhile.
    #[test]
    fn the_picture_shrinks_while_the_effects_come_back() {
        let mut mac = Machine::new(120.0, true, FrameRate::Display);
        mac.play(20.0, 13.0);
        while mac.c.scale < 1.0 {
            mac.play(0.001, 5.0);
            assert!(mac.now < 100.0, "never grows again");
        }
        mac.c.effects = 0.1;
        mac.play(0.4, 10.5);
        assert!(mac.c.effects < 1.0 && mac.c.scale < 0.8, "{}", mac.c.scale);
    }

    /// On the player's M2 Max the clock stopped at 6.75 ms, and the picture stayed at half
    /// size for minutes.
    #[test]
    fn a_silent_clock_does_not_keep_the_picture_small() {
        for (sync, limit) in [(true, FrameRate::Display), (false, FrameRate::Display)] {
            let mut mac = Machine::new(120.0, sync, limit);
            let heavy = mac.play(20.0, 13.0);
            assert!(heavy.size < 0.55, "{heavy:?}");
            mac.silent = true;
            mac.play(40.0, 7.0);
            assert_eq!((mac.c.scale, mac.c.effects), (1.0, 1.0), "sync {sync}");
            // It cannot know what fits and has to try now and then.
            mac.play(30.0, 10.5);
            let went = mac.play(60.0, 10.5);
            assert!(
                went.rate > 117.0 && went.sizes < 26,
                "sync {sync}: {went:?}"
            );
            assert!(went.size > 0.5, "sync {sync}: {went:?}");
            // A smaller picture does not help a slow processor.
            mac.play(80.0, 5.0);
            mac.cpu = 0.0105;
            let went = mac.play(10.0, 5.0);
            assert_eq!((went.sizes, went.size), (0, 1.0), "sync {sync}");
            // It speaks again.
            (mac.cpu, mac.silent) = (0.003, false);
            mac.play(61.0, 10.5);
            let went = mac.play(20.0, 10.5);
            assert!(went.rate > 119.0 && went.sizes < 5, "sync {sync}: {went:?}");
            // It comes and goes.
            mac.play(20.0, 14.0);
            assert_eq!(mac.c.scale, SMALLEST);
            for _ in 0..16 {
                mac.play(1.3, 5.0);
                mac.silent = true;
                mac.play(0.3, 5.0);
                mac.silent = false;
            }
            assert_eq!((mac.c.scale, mac.c.effects), (1.0, 1.0), "sync {sync}");
        }
    }

    #[test]
    fn a_short_draw_does_not_get_the_blame_for_a_long_screen_wait() {
        let refresh = 1. / 120.;
        let usual = Frame {
            dt: refresh,
            work: 0.0038,
            waited: 0.001,
        };
        // Two spikes alongside volume changes on Taiga. The first is
        // mostly display wait. The second also has a nearly full GPU.
        for (sync, dt, work, waited, gpu) in [
            (true, 0.03252, 0.00470, 0.02585, 0.00515),
            (true, 0.01903, 0.00144, 0.01446, 0.00769),
            (false, 0.01903, 0.00144, 0.01446, 0.00769),
        ] {
            let goal = Goal {
                refresh,
                sync,
                limit: FrameRate::Display,
            };
            let mut blame = Blame::default();
            for _ in 0..240 {
                assert_eq!(blame.see(usual, Some(gpu), goal, 1.), None);
            }
            let who = blame.see(Frame { dt, work, waited }, Some(gpu), goal, 1.);
            assert!(
                who.is_some_and(|name| name.starts_with("screen")),
                "{who:?} at {dt}"
            );
        }
        // A 60 Hz cap on a 120 Hz screen allows two full refreshes.
        let capped = Goal {
            refresh,
            sync: true,
            limit: FrameRate::Fps(60),
        };
        let wait = Frame {
            dt: 0.019,
            work: 0.002,
            waited: 0.016,
        };
        assert!(
            Blame::default()
                .see(wait, Some(0.013), capped, 1.)
                .is_some_and(|name| name.starts_with("screen"))
        );
        // The chip can also take longer than the display period.
        let free = Goal {
            refresh,
            sync: false,
            limit: FrameRate::Display,
        };
        let fast = Frame {
            dt: 0.009,
            work: 0.003,
            waited: 0.002,
        };
        assert_eq!(
            Blame::default().see(fast, Some(0.0088), free, 1.),
            Some("graphics chip")
        );
    }

    #[test]
    fn who_holds_the_game_up_is_named_and_does_not_flicker() {
        let goal = |sync| Goal {
            refresh: 1.0 / 120.0,
            sync,
            limit: FrameRate::Display,
        };
        // Time from frame to frame, what the processor worked and what was waited, ms.
        let see = |frames: &[[f64; 3]], gpu: Option<f64>, sync| {
            let mut blame = Blame::default();
            let mut said = vec![];
            for i in 0..200 {
                let [dt, work, waited] = frames[i % frames.len()].map(|ms| ms * 1e-3);
                let frame = Frame { dt, work, waited };
                let gpu = gpu.map(|ms| ms * 1e-3);
                said.push(blame.see(frame, gpu, goal(sync), 0.5));
            }
            assert!(said[40..].iter().all(|w| *w == said[40]), "{said:?}");
            said[40].unwrap_or("nobody")
        };
        // The volume display of macOS, from the player's log of 2026-12-26.
        let volume = [[24.4, 2.3, 22.1], [6.0, 5.8, 0.0], [44.7, 3.5, 41.2]];
        for sync in [false, true] {
            assert!(see(&volume, Some(6.75), sync).starts_with("screen"));
            assert!(see(&volume, None, sync).starts_with("screen"));
        }
        assert_eq!(see(&[[11.9, 3.0, 8.0]], Some(11.7), false), "graphics chip");
        assert_eq!(see(&[[16.7, 3.0, 13.0]], Some(9.0), true), "graphics chip");
        assert_eq!(see(&[[13.0, 12.9, 0.0]], Some(6.0), false), "processor");
        // In time, but only with a smaller picture.
        assert_eq!(see(&[[8.3, 3.0, 5.0]], Some(7.5), true), "graphics chip");
        assert_eq!(see(&[[8.3, 3.0, 5.0]], None, true), "nobody");
    }
}
