//! On a rail the stick asks for angular speed. Release checks the
//! rotation where it comes to rest. Only a landing needs a heading.
use super::GrindTuning;
use crate::math::{PI, TAU, clamp, cos, fabs, fmax, fmin, sin, smoothstep, sqrt};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Turning {
    pub yaw: f64,
    pub rate: f64,
    from: f64,
    goal: Option<f64>,
    stick: f64,
    over: f64,
    approach: f64,
    supported: f64,
    pub carries: bool,
    pub caught: bool,
    pub lag: [f64; 2],
}

impl Turning {
    pub fn take(&mut self, yaw: f64, rate: f64, switch: bool) {
        *self = Self {
            yaw,
            rate,
            from: if switch { PI.copysign(yaw) } else { 0. },
            // Line up a shallow entry. A ski crossing the rail at a sharp angle
            // has no purchase to turn along it.
            goal: (rate == 0. && fabs(sin(yaw)) < 0.35).then(|| PI * libm::round(yaw / PI)),
            ..Self::default()
        };
    }

    pub fn entry(&mut self, stick: f64) {
        self.approach = stick;
    }

    // A continuing approach turn may only mean to line up. Let it
    // lean into the rail before it becomes a sustained turn.
    pub fn on_rail(&mut self, stick: f64, loaded: bool, angle: f64, dt: f64) {
        // A brush at the lip can come well before the skier settles onto the rail.
        if loaded {
            self.supported += dt;
        }
        let time = self.supported;
        if self.approach != 0. && (self.approach * stick <= 0. || fabs(stick) < 0.15) {
            self.approach = 0.;
            // A last correction on the approach is over. Centre the skis
            // unless a new turn took over on the rail.
            if time < 0.3 {
                self.goal = Some(self.from);
            }
        }
        if self.approach != 0. && time < 0.3 {
            self.stick = 0.;
            self.goal = Some(self.from + stick * angle * smoothstep(0., 0.2, time));
        } else {
            self.approach = 0.;
            self.read(stick);
            self.over += dt * smoothstep(0.75, 1., fabs(stick));
        }
    }

    pub fn read(&mut self, stick: f64) {
        if stick * self.stick <= 0. || fabs(stick) < 0.75 {
            self.over = 0.;
        }
        self.stick = stick;
        if fabs(stick) > 0.15 {
            self.goal = None;
        }
    }

    pub fn settling(&self, elapsed: f64) -> bool {
        self.supported < 0.16 && elapsed - self.supported > 0.03
    }

    /// A transfer to one ski takes a settled, straight slide. Leave
    /// both feet free through a turn, including the check on release.
    pub fn resting(&self) -> bool {
        self.supported >= 0.16
            && self.approach == 0.
            && self.stick == 0.
            && fabs(self.rate) < 0.3
            && fabs(sin(self.yaw)) < 0.1
    }

    pub fn side(&self) -> f64 {
        if fabs(self.stick) > 0.35 {
            self.stick.signum()
        } else {
            0.
        }
    }

    /// A short push is only a turn. It takes a longer hold to
    /// cross a wide deck than to step off a tube.
    pub fn drift(&self, narrow: bool) -> f64 {
        let start = if narrow { 0.25 } else { 0.56 };
        self.stick.signum() * smoothstep(start, start + 0.18, self.over)
    }

    fn straight(&self) -> f64 {
        let yaw = self.yaw + 0.05 * self.rate;
        let near = PI * libm::round(yaw / PI);
        if fabs(yaw - near) < 1.3 {
            near
        } else {
            self.from + TAU * libm::round((yaw - self.from) / TAU)
        }
    }

    pub fn unwind(&mut self) {
        if self.goal.is_none() && fabs(self.stick) < 0.15 {
            self.goal = Some(self.straight());
        }
    }

    pub fn leave(&mut self, whole: bool) -> bool {
        self.carries = whole && fabs(self.stick) > 0.15 && fabs(self.rate) > 1.;
        self.stick = 0.;
        self.over = 0.;
        self.unwind();
        cos(if self.carries {
            self.from
        } else {
            self.goal.unwrap_or(self.yaw)
        }) < 0.
    }

    pub fn line_up(&mut self, t: &GrindTuning, time: f64) {
        let side = self.rate.signum();
        let on = side * PI * libm::ceil(self.yaw * side / PI - 0.05);
        self.goal = Some(if fabs(on - self.yaw) < t.swing[2] * time + 0.5 {
            on
        } else {
            self.straight()
        });
        self.caught = true;
    }

    // Only a held turn needs pacing for the landing. Keep the angle
    // free while sliding and aim along the travel direction on snow.
    fn pace(&self, rate: f64, until: f64) -> f64 {
        let far = rate * fmax(until, 0.02);
        if fabs(self.stick) < 0.65 || !until.is_finite() || until > 0.65 || fabs(far) > 7. {
            return rate;
        }
        let near = libm::floor((self.yaw + far) / PI);
        let [(a, less), (b, more)] = [near, near + 1.].map(|k| {
            let go = PI * k - self.yaw;
            let share = clamp(go / far, 0.65, 1.25);
            (fabs(share * far - go) + 0.01 * fabs(share - 1.), share)
        });
        rate * if a < b { less } else { more }
    }

    pub fn step(&mut self, t: &GrindTuning, until: f64, dt: f64) {
        let [close, hard, most] = t.swing;
        let want = if let Some(goal) = self.goal {
            let go = goal - self.yaw;
            let stop = sqrt(1.6 * hard * fabs(go));
            fmin(fmin(close * fabs(go), stop), most) * go.signum()
        } else {
            let amount = fmax(fabs(self.stick) - 0.15, 0.) / 0.85;
            let rate = self.stick.signum()
                * most
                * (0.82 + 0.18 * smoothstep(0.83, 1., fabs(self.stick)))
                * amount;
            self.pace(rate, until)
        };
        if !self.carries {
            self.rate += clamp(want - self.rate, -hard * dt, hard * dt);
        }
        self.yaw += self.rate * dt;
        if fabs(sin(self.yaw)) < 0.4 && fabs(self.rate) < 0.3 {
            self.from = PI * libm::round(self.yaw / PI);
        }
        let to = sin(self.yaw) * (1. - smoothstep(1., 5., fabs(self.rate)));
        let w = t.opens;
        let [lag, rate] = self.lag;
        let rate = rate + (w * w * (to - lag) - 2. * w * rate) * dt;
        self.lag = [lag + rate * dt, rate];
    }
}
