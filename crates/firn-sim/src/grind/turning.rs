//! Which way the skis lie on a rail, and the stick that turns them.
//!
//! A light nudge turns the skis partway across a box. On a narrow top two skis fit
//! only across it. A full tap goes on to the next stance. A strong hold turns
//! the skis at an even rate until the stick is let go, and then they run out
//! into the first stance they can still stop in.

use super::GrindTuning;
use crate::math::{PI, TAU, clamp, cos, fabs, fmax, fmin, lerp, sin, smoothstep, sqrt};

/// From one stance to the next, rad.
const QUARTER: f64 = 0.5 * PI;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Turning {
    /// Tips off the way along the rail, + to the left, rad and rad/s. It counts on
    /// past a whole turn.
    pub yaw: f64,
    pub rate: f64,
    /// The stance they turn to, and the last one straight along the rail, rad.
    goal: f64,
    from: f64,
    /// Side the stick is over to, + left, how far, 0 to 1, and for how long, s.
    push: f64,
    far: f64,
    held: f64,
    /// It was over before the skis touched the rail or came over so soon after that nobody
    /// can have seen the rail do anything yet. So it may only have steered. It is not even
    /// far over now.
    pub early: bool,
    vague: bool,
    /// Seconds for which a push still counts as such a one.
    soon: f64,
    /// A wide top with room for a diagonal stance.
    diagonal: bool,
    /// The stick has been held and turns the skis, and what it did still goes on.
    running: bool,
    spun: bool,
    /// A turn went on over the end into the air, and was let go there.
    pub carries: bool,
    pub caught: bool,
    /// It was let go so late that it comes into line only with the snow.
    trails: bool,
    /// How far the body stays behind the skis to look along the rail, as a share of
    /// all it can, and how that changes, 1/s.
    pub lag: [f64; 2],
}

/// The first stance to `side` that is at least so far round, rad.
fn stance(narrow: bool, least: f64, side: f64) -> f64 {
    let k = least / QUARTER;
    let k = if narrow {
        2.0 * libm::ceil(0.5 * (k - 1.0)) + 1.0
    } else {
        libm::ceil(k)
    };
    side * k * QUARTER
}

impl Turning {
    /// Takes the skis over as they are, turning at `rate`.
    pub fn take(&mut self, yaw: f64, rate: f64, switch: bool, t: &GrindTuning, narrow: bool) {
        *self = Self {
            yaw,
            rate,
            ..Self::default()
        };
        self.goal = PI * libm::round(yaw / PI);
        self.from = self.goal;
        if fabs(rate) > 1.0 {
            // A spin that comes in goes on into a stance.
            self.from = if switch { PI } else { 0.0 };
            self.spun = true;
            self.run_out(t, narrow, rate.signum());
        }
    }

    /// Stands straight for a new rail.
    pub fn ready(&mut self) {
        self.diagonal = false;
        self.goal = self.straight(self.goal);
        self.from = self.goal;
        (self.push, self.running, self.spun) = (0.0, false, false);
        (self.carries, self.caught, self.trails) = (false, false, false);
    }

    /// Hold the line on wide tops. On a narrow rail, approach steering picks
    /// which side to face. Remember the hold so it isn't a tap at first contact.
    pub fn approach(&mut self, t: &GrindTuning, stick: f64, narrow: bool) {
        let [press, release] = t.press;
        self.vague = fabs(stick) < t.hold[1];
        if fabs(stick) < release || stick * self.push < 0.0 {
            self.push = 0.0;
        }
        if self.push == 0.0 && fabs(stick) > press {
            (self.push, self.early) = (stick.signum(), true);
            if narrow {
                self.goal = self.from + self.push * QUARTER;
            }
        }
    }

    /// Two skis do not fit side by side on a tube, so they go across it. A skier who comes
    /// in to the left of it, `side` metres, turns the back to that.
    pub fn lie_across(&mut self, side: f64) {
        if self.goal == self.from {
            self.goal += if side > 0.0 { -QUARTER } else { QUARTER };
        }
    }

    /// The skis are down on the rail. A skier who `popped` onto it does not steer any more.
    pub fn touch(&mut self, t: &GrindTuning, popped: bool, diagonal: bool) {
        self.diagonal = diagonal;
        self.soon = if popped { 0.0 } else { t.planned };
        if self.early {
            self.held = 0.0;
        }
    }

    /// Reads the stick, + left.
    pub fn read(&mut self, t: &GrindTuning, stick: f64, narrow: bool, dt: f64) {
        let [press, release] = t.press;
        let far = fabs(stick);
        if self.push != 0.0 && (far < release || stick * self.push < 0.0) {
            if self.running {
                self.run_out(t, narrow, self.push);
            }
            (self.push, self.running) = (0.0, false);
        }
        if self.push == 0.0 && far > press {
            self.push = stick.signum();
            (self.held, self.early, self.trails) = (0.0, self.soon > 0.0, false);
            self.goal = if self.diagonal && self.goal == self.from {
                self.from + self.push * QUARTER * 0.5
            } else if self.early {
                self.from + self.push * QUARTER
            } else {
                stance(narrow, self.goal * self.push + 0.1, self.push)
            };
        }
        self.soon = fmax(self.soon - dt, 0.0);
        if self.push != 0.0 {
            let [tap, clear, meant] = t.hold;
            // A fresh push from straight on a box can stop on the
            // diagonal. Follow its peak so easing off doesn't undo it.
            let arc = self.push * (self.goal - self.from);
            if self.diagonal && arc > 0. && arc < QUARTER {
                let asked = QUARTER * lerp(0.5, 1., smoothstep(0.45, 0.75, far));
                self.goal = self.from + self.push * fmax(arc, asked);
            }
            self.far = clamp((far - press) / (0.95 - press), 0.0, 1.0);
            self.vague = far < clear;
            self.held = if self.vague && (self.early || self.diagonal) {
                0.0
            } else {
                self.held + dt
            };
            self.running |= self.held > if self.early { meant } else { tap };
            self.spun |= self.running;
        } else if fabs(self.goal - self.yaw) < 0.1 && fabs(self.rate) < 0.5 {
            self.spun = false;
            if fabs(sin(self.goal)) < 0.5 {
                self.from = self.goal;
            }
        }
    }

    /// The side the stick is over to, + left, 0 for none. An early one that is not far over
    /// may only have steered.
    pub fn side(&self) -> f64 {
        if self.early && self.vague {
            0.0
        } else {
            self.push
        }
    }

    /// On into the first stance to `side` that they can stop in, never back.
    fn run_out(&mut self, t: &GrindTuning, narrow: bool, side: f64) {
        let stop = 0.5 * self.rate * self.rate / t.swing[1];
        let least = fmax(self.yaw * side + stop - 0.05, self.goal * side - 0.05);
        self.goal = stance(narrow, least, side);
    }

    /// Straight along the rail for skis that lie at `yaw`, the nearer way round. From
    /// across that is the way they last stood.
    fn straight(&self, yaw: f64) -> f64 {
        let near = PI * libm::round(yaw / PI);
        if fabs(yaw - near) < 0.5 * QUARTER {
            near
        } else {
            self.from + TAU * libm::round((yaw - self.from) / TAU)
        }
    }

    /// A turn that was let go has no time left to run out into its stance and come into
    /// line from there, with `until` seconds to the snow behind the rail, or had none
    /// before.
    pub fn late(&self, t: &GrindTuning, until: f64) -> bool {
        let far = fabs(self.goal - self.yaw) + QUARTER * fabs(sin(self.goal));
        let late = fabs(self.rate) > 2.0 && far > t.swing[2] * (until - 0.1);
        self.spun && !self.running && (late || self.trails)
    }

    /// Such a turn comes into line only as the skis come down on the snow, `until` seconds
    /// from now. In line before that they would slip off a narrow rail.
    pub fn trail(&mut self, t: &GrindTuning, until: f64) {
        if !self.trails {
            self.goal = self.in_line(t, until, t.trails * until);
            self.trails = true;
        }
    }

    /// In line for skis that turn and have `time` seconds left: onward by `least` rad or
    /// more, or the nearer way if they would come far too short of that.
    fn in_line(&self, t: &GrindTuning, time: f64, least: f64) -> f64 {
        let side = if self.rate < 0.0 { -1.0 } else { 1.0 };
        let on = side * PI * libm::ceil((self.yaw * side + least) / PI - 0.05);
        if fabs(on - self.yaw) < t.swing[2] * time + 0.5 {
            on
        } else {
            PI * libm::round(self.yaw / PI)
        }
    }

    /// The end is near, or a pop to the side: straight, unless the stick still turns
    /// them. A turn that runs out does so onward if the `time` to the snow allows. A stick
    /// that came over just now may already steer for the snow behind the rail.
    pub fn unwind(&mut self, t: &GrindTuning, time: f64) {
        if self.running {
            return;
        }
        self.held = 0.0;
        self.trails = false;
        self.goal = if self.spun && fabs(self.rate) > 2.0 {
            self.in_line(t, time, 0.0)
        } else {
            // A tap that came too late has a goal far from where the skis can stop.
            self.straight(self.yaw + 0.05 * self.rate)
        };
    }

    /// Off the rail. `whole` is a skier who still stands. Tells whether they face
    /// backward from here.
    pub fn leave(&mut self, whole: bool) -> bool {
        // Without the stick a turn still runs out into line on the way down.
        self.carries = whole && self.running && fabs(self.rate) > 1.0;
        (self.push, self.running) = (0.0, false);
        self.goal = self.straight(self.goal);
        // A turn in the air counts from the way they last stood.
        cos(if self.carries { self.from } else { self.goal }) < 0.0
    }

    /// The stick is let go in the air with `time` seconds left to the snow. As on the rail
    /// the turn runs out, but into line.
    pub fn line_up(&mut self, t: &GrindTuning, time: f64) {
        self.goal = self.in_line(t, time, 0.0);
        self.caught = true;
    }

    /// The pace of a held turn, `until` seconds before the skis come down, on the snow behind
    /// the rail or `across` a narrow one. Over the last turn before it goes a little quicker
    /// or slower, so that they do so in line, or across.
    fn pace(&self, t: &GrindTuning, until: f64, across: bool) -> f64 {
        let even = self.push * t.swing[2] * lerp(t.gentle, 1.0, self.far);
        let far = even * fmax(until, 0.02);
        if fabs(far) > t.rounds[0] {
            return even;
        }
        // Of the half turns before and after that, the one it can come closer to, and of two
        // that it can reach the one for which the pace changes less.
        let [_, least, most, slow] = t.rounds;
        let (lie, least) = if across {
            (QUARTER, slow)
        } else {
            (0.0, least)
        };
        let near = libm::floor((self.yaw + far - lie) / PI);
        let [(a, less), (b, more)] = [near, near + 1.0].map(|k| {
            let go = PI * k + lie - self.yaw;
            let share = clamp(go / far, least, most);
            (fabs(share * far - go) + 0.01 * fabs(share - 1.0), share)
        });
        even * if a < b { less } else { more }
    }

    /// Moves the skis on, `straight` as long as the tails are over the lip. They come down
    /// `until` seconds from now, `across` a narrow rail or on the snow.
    pub fn step(&mut self, t: &GrindTuning, straight: bool, until: f64, across: bool, dt: f64) {
        if !self.carries {
            let [close, hard, most] = t.swing;
            let to = if straight {
                self.straight(self.goal)
            } else {
                self.goal
            };
            let go = to - self.yaw;
            let want = if self.running {
                self.pace(t, until, across)
            } else {
                let stop = sqrt(1.6 * hard * fabs(go));
                let most = if self.trails && until.is_finite() {
                    fabs(go) / fmax(until, 0.02)
                } else {
                    most
                };
                fmin(fmin(close * fabs(go), stop), most) * go.signum()
            };
            self.rate += clamp(want - self.rate, -hard * dt, hard * dt);
        }
        self.yaw += self.rate * dt;
        // Skis across leave the shoulders open to the end of the rail. In a long turn
        // those go round with the skis, or they would have to wait and catch up twice
        // in each.
        let to = if self.running || self.carries {
            0.0
        } else {
            sin(self.goal)
        };
        let w = t.opens;
        let [lag, rate] = self.lag;
        let rate = rate + (w * w * (to - lag) - 2.0 * w * rate) * dt;
        self.lag = [lag + rate * dt, rate];
    }

    /// About to swing past straight, where a narrow rail has room for neither ski.
    pub fn passes(&self) -> bool {
        let go = self.goal - self.yaw;
        let side = if self.running { self.push } else { go.signum() };
        let round = self.yaw * side / PI;
        let ahead = PI * (libm::ceil(round) - round);
        (self.running || fabs(go) > ahead + 0.3) && (0.3..1.7).contains(&ahead)
    }

    /// How light the skis are for that, 0 to 1.
    pub fn light(&self) -> f64 {
        fabs(cos(self.yaw)) * fmin(fabs(self.rate) / 4.0, 1.0)
    }
}
