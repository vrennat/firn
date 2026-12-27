//! Walks a skier down a lane and shapes the ground under them as they go, so
//! that every part is built for the speed they really arrive at.

use super::flight::{Crowd, Flying, Glider, Landing, STEP, impact};
use super::parts::{Garden, Hits, Jump, Lane, Part, Pipe, Rollers, Spot, Sweep, Turns};
use crate::rails::Placed;
use firn_sim::math::{
    G, PI, asin, atan, clamp, cos, fabs, fmax, fmin, lerp, pow, sin, smoothstep, sqrt, tan,
};
use serde::Deserialize;

/// Numbers that hold for every part.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Build {
    /// Where the lanes start, m down the hill, and the speed there, m/s.
    pub start: f64,
    pub push: f64,
    /// Friction of a glide over groomed and over natural snow.
    pub friction: [f64; 2],
    /// Most the ground presses back in a bend on the way to a lip, and anywhere
    /// else, in g on top of standing.
    pub press: [f64; 2],
    /// Slowest skier a landing is made for, as a share of the speed of one who
    /// just glides. The fastest tucks and pops.
    pub slow: f64,
    /// Whoever tucks lands as hard as from this many times the height that one
    /// who glides does.
    pub late: f64,
    /// Straight run to the lip: seconds, and at least this many metres.
    pub steady: [f64; 2],
    /// Drop just behind a lip, m.
    pub step: f64,
    /// Metres over which the side of a takeoff falls away, per metre of height.
    pub shoulder: f64,
}

/// The ground across the lane at one place.
#[derive(Clone, Copy, Debug, Default)]
pub struct Section {
    /// Height of the middle, and of the floor beside a takeoff, m.
    pub mid: f64,
    pub side: f64,
    /// Half width at the height of the middle, m.
    pub half: f64,
    /// Sideways shift of the middle, + to the skier's left, m.
    pub shift: f64,
}

/// A shape across the lane over some of its length.
#[derive(Clone, Debug)]
pub struct Across {
    /// Where it starts and ends, m, and how gently.
    pub(super) from: f64,
    pub(super) to: f64,
    pub(super) ease: [f64; 2],
    pub(super) form: Form,
}

#[derive(Clone, Debug)]
pub(super) enum Form {
    /// Falls to the left: slope.
    Hip(f64),
    /// Falls away on both sides: slope.
    Spine(f64),
    /// Banked trough: radius across and half width.
    Trough(f64, f64),
    Pipe(Pipe),
    Kick(Kick),
}

/// A small kicker on top of the slope.
#[derive(Clone, Debug)]
pub(super) struct Kick {
    /// Metres down the lane, and left of the middle.
    pub lip: f64,
    pub side: f64,
    pub half: f64,
    /// Slope of the lip over that of the ground, metres it bends up over, and
    /// metres it is straight.
    pub slope: f64,
    pub ramp: f64,
    pub straight: f64,
}

impl Kick {
    fn top(&self) -> f64 {
        self.slope * (0.5 * self.ramp + self.straight)
    }
    fn height(&self, along: f64, side: f64) -> f64 {
        let past = along - self.lip;
        let bent = fmin(past + self.straight, 0.0) / self.ramp + 1.0;
        let rise = if past > 0.0 {
            self.top() * (1.0 - smoothstep(0.0, 1.5 + 1.2 * self.top(), past))
        } else if bent > 0.0 {
            let bend = self.ramp * (bent.powi(3) - 0.5 * bent.powi(4));
            self.slope * (bend + fmax(past + self.straight, 0.0))
        } else {
            return 0.0;
        };
        let fade = fmax(1.3 * rise, 0.8);
        rise * (1.0 - smoothstep(self.half, self.half + fade, fabs(side - self.side)))
    }
}

impl Across {
    /// Height it adds `side` metres left of the middle.
    pub fn height(&self, along: f64, side: f64, half: f64) -> f64 {
        let [first, last] = self.ease;
        let share = smoothstep(self.from, self.from + first, along)
            * (1.0 - smoothstep(self.to - last, self.to, along));
        if share <= 0.0 {
            return 0.0;
        }
        let u = fabs(side);
        // Grows evenly, then levels out toward the edge of the floor.
        let level = |x: f64, edge: f64| {
            let start = 0.55 * edge;
            if x <= start {
                x
            } else {
                let t = clamp((x - start) / (edge - start), 0.0, 1.0);
                start + (edge - start) * (t - 0.5 * t * t)
            }
        };
        share
            * match &self.form {
                Form::Hip(slope) => -slope * level(u, half) * side.signum(),
                Form::Spine(slope) => {
                    let round = 1.6;
                    -slope * (sqrt(level(u, half).powi(2) + round * round) - round)
                }
                Form::Trough(radius, edge) => {
                    // Up the bank, over its rounded top and down the back.
                    let round = 1.6;
                    let crest = edge - round;
                    let low = fmin(u, crest);
                    let t = clamp(u - crest, 0.0, round);
                    let top =
                        low * low / (2.0 * radius) + crest / radius * (t - t * t / (2.0 * round));
                    top * (1.0 - smoothstep(edge - 0.5 * round, edge + 5.0, u))
                }
                Form::Pipe(pipe) => pipe.across(u),
                Form::Kick(kick) => kick.height(along, side),
            }
    }
}

/// What a skier does at a part, for one who only glides.
#[derive(Clone, Debug)]
pub struct Feature {
    pub name: String,
    /// Metres down the lane: where the shape begins, its lip or main entrance,
    /// and where plain slope takes over again.
    pub start: f64,
    pub at: f64,
    pub end: f64,
    /// Speed there, m/s, and half the width of the lip, m.
    pub speed: f64,
    pub half: f64,
    /// How far left of the middle it is, m.
    pub side: f64,
    pub sort: Sort,
}

#[derive(Clone, Debug)]
pub enum Sort {
    Jump(Planned),
    Rollers,
    Turns { radius: f64 },
    Hit { height: f64, air: f64 },
    Garden,
    Pipe { height: f64, half: f64 },
    Wall { height: f64 },
}

/// A jump as built.
#[derive(Clone, Copy, Debug)]
pub struct Planned {
    /// Radians above level at the lip.
    pub angle: f64,
    pub air: f64,
    /// Horizontal distance from the lip to the sweet spot, and the height lost, m.
    pub distance: f64,
    pub drop: f64,
    /// First and last landing, m from the lip.
    pub landing: [f64; 2],
    pub soft: f64,
    /// Height of the lip over the floor beside it, m.
    pub rise: f64,
    pub cliff: bool,
}

/// A finished lane, 0 m high at the top.
#[derive(Clone, Debug, Default)]
pub struct Line {
    pub sections: Vec<Section>,
    pub across: Vec<Across>,
    pub features: Vec<Feature>,
    /// Speed of the gliding skier at each section, m/s, and how far left of the
    /// middle the way down goes there, m.
    pub speeds: Vec<f64>,
    pub ways: Vec<f64>,
    /// Speed of one in a tuck, see [`Walk::fast`].
    pub fasts: Vec<f64>,
    pub(crate) rails: Vec<Placed>,
}

/// The skier on the way down, and the lane so far.
pub(super) struct Walk<'a> {
    pub build: &'a Build,
    /// One who only glides, and one in a tuck.
    pub gliders: [Glider; 2],
    pub lane: &'a Lane,
    pub speed: f64,
    /// Of the one who tucks from the start or from the last landing on. They stand up
    /// where there is much to `steer`, and on rails, and come out of there faster than one
    /// who only glides.
    pub fast: f64,
    pub steer: bool,
    /// Radians above level.
    pub angle: f64,
    /// Current lateral shift of the line from the lane's axis, + left, m.
    pub shift: f64,
    pub line: Line,
}

impl Line {
    /// Reaches `length` metres down a hill whose middle is `height` metres above
    /// the sea.
    pub fn build(lane: &Lane, build: &Build, length: f64, height: f64) -> Self {
        let friction = build.friction[usize::from(lane.natural)];
        let mut walk = Walk {
            build,
            gliders: [false, true].map(|tuck| Glider::skier(friction, height, tuck)),
            lane,
            speed: build.push,
            fast: build.push,
            steer: false,
            angle: -2.0_f64.to_radians(),
            shift: 0.0,
            line: Self::default(),
        };
        // A shelf along the top joins the lanes.
        let shelf = (build.start / STEP) as usize;
        for i in 0..=shelf {
            walk.push(-((i as f64) * STEP) * tan(-walk.angle));
        }
        for part in &lane.parts {
            walk.steer = matches!(
                part,
                Part::Turns(_) | Part::Sweep(_) | Part::Hits(_) | Part::Pipe(_) | Part::Garden(_)
            );
            match part {
                Part::Slope(pitch, length) => walk.slope(-pitch.to_radians(), *length),
                Part::Jump(jump) => walk.jump(jump),
                Part::Rollers(rollers) => walk.rollers(rollers),
                Part::Turns(turns) => walk.turns(turns),
                Part::Sweep(sweep) => walk.sweep(sweep),
                Part::Hits(hits) => walk.hits(hits),
                Part::Garden(garden) => walk.garden(garden),
                Part::Pipe(pipe) => walk.pipe(pipe),
                Part::Wall(wall) => walk.wall(wall),
            }
        }
        walk.finish(length);
        walk.line
    }

    /// Where the part after `z` metres begins.
    pub fn along(&self, z: f64) -> (usize, f64) {
        let u = clamp(z / STEP, 0.0, (self.sections.len() - 2) as f64);
        (u as usize, u - (u as usize) as f64)
    }

    /// Height `side` metres left of the lane's axis and `z` metres down it.
    pub fn height(&self, z: f64, side: f64, half: f64, shoulder: f64) -> f64 {
        let (i, t) = self.along(z);
        let (a, b) = (&self.sections[i], &self.sections[i + 1]);
        let mix = |f: fn(&Section) -> f64| lerp(f(a), f(b), t);
        let (mid, floor) = (mix(|s| s.mid), mix(|s| s.side));
        let u = side - mix(|s| s.shift);
        let edge = mix(|s| s.half);
        let fade = fmax(shoulder * fabs(mid - floor), 1.2);
        let hold = 1.0 - smoothstep(edge, edge + fade, fabs(u));
        let across: f64 = self.across.iter().map(|a| a.height(z, u, half)).sum();
        lerp(floor, mid, hold) + across
    }
}

impl Walk<'_> {
    pub(super) fn z(&self) -> f64 {
        (self.line.sections.len() - 1) as f64 * STEP
    }
    pub(super) fn height(&self) -> f64 {
        self.line.sections.last().map_or(0.0, |s| s.mid)
    }
    pub(super) fn push(&mut self, mid: f64) {
        self.line.sections.push(Section {
            mid,
            side: mid,
            half: self.lane.half,
            shift: self.shift,
        });
        self.line.speeds.push(self.speed);
        self.line.fasts.push(self.fast);
        self.line.ways.push(0.0);
    }
    /// One step on, ending at the given angle.
    pub(super) fn go(&mut self, angle: f64) {
        self.swerve(angle, 0.0, 0.0);
    }
    /// One step on for a skier who points `off` the fall line, as a slope, and
    /// turns by `curve` radians a metre.
    fn swerve(&mut self, angle: f64, off: f64, curve: f64) {
        let run = STEP * sqrt(1.0 + off * off) / cos(angle);
        // A turn presses on the snow as well.
        let square = self.speed * self.speed;
        let side = square * curve / G;
        let press = (sqrt(1.0 + side * side) - 1.0) * G / square;
        let bend = (angle - self.angle) / run + press;
        let along = asin(sin(angle) / sqrt(1.0 + off * off));
        let [glide, tuck] = self.gliders;
        self.speed = glide.glide(self.speed, along, bend, run);
        let low = if self.steer { glide } else { tuck };
        self.fast = low.glide(self.fast, along, bend, run);
        self.angle = angle;
        let height = self.height() + STEP * tan(angle);
        self.push(height);
    }
    /// Turns to a new angle over a distance that keeps the push of the snow
    /// within `press` g.
    pub(super) fn bend(&mut self, to: f64, press: f64) {
        let from = self.angle;
        let turn = fabs(to - from);
        // The curve is half as sharp again in the middle.
        let speed = fmax(self.speed, 6.0);
        let length = fmax(1.5 * turn * speed * speed / (press * G), 6.0 * turn);
        let steps = (length * cos(0.5 * (from + to)) / STEP).ceil() as usize;
        for i in 1..=steps {
            let t = i as f64 / steps as f64;
            self.go(lerp(from, to, smoothstep(0.0, 1.0, t)));
        }
    }
    pub(super) fn straight(&mut self, length: f64) {
        for _ in 0..(length / STEP).round() as usize {
            self.go(self.angle);
        }
    }
    pub(super) fn slope(&mut self, angle: f64, length: f64) {
        let start = self.z();
        self.bend(angle, self.build.press[1]);
        let left = length - (self.z() - start);
        self.straight(fmax(left, 0.0));
    }

    fn jump(&mut self, jump: &Jump) {
        let start = self.line.sections.len() - 1;
        let slope = self.angle;
        let angle = jump.lip.to_radians();
        let usual = self.build.press[usize::from(jump.cliff)];
        let press = jump.press.unwrap_or(usual);
        self.bend(angle, press);
        let [time, least] = self.build.steady;
        self.straight(fmax(time * self.speed, least));
        let (lip, top, speed) = (self.line.sections.len() - 1, self.height(), self.speed);
        let crowd = Crowd {
            gliders: self.gliders,
            speeds: [speed, self.fast],
        };
        let soft = [jump.soft, self.build.late * jump.soft];
        let landing = Landing::shape(&crowd, angle, jump.air, soft, self.build.slow);
        // From the lip to the first landing.
        let knuckle = landing.from as f64 * STEP;
        let step = fmin_step(self.build.step, jump.cliff);
        for i in 1..landing.from {
            let x = i as f64 * STEP;
            let t = x / knuckle;
            let line = landing.heights[0] * t - step * (1.0 - t);
            let behind = smoothstep(0.0, 1.0, x);
            let sunk = jump.hollow * sin(PI * t).powi(2);
            self.speed = speed;
            let deck = if jump.cliff {
                // Straight down, then out along the foot of the rock.
                lerp(
                    0.0,
                    landing.heights[0] - 0.35 * (1.0 - t),
                    smoothstep(0.0, 1.5, x),
                )
            } else {
                line * behind - sunk
            };
            self.push(top + deck);
        }
        for height in &landing.heights {
            self.push(top + height);
        }
        self.settle(lip + 6, 3);
        // Down the landing from the sweet spot.
        let end = self.line.sections.len() - 1;
        self.leave(&landing.sweet, lip, end);

        let first = lip + landing.from;
        let join = if jump.cliff { end } else { first };
        self.widen(jump, start, slope, lip, first, join);
        let z = |i: usize| i as f64 * STEP;
        let share = |slope: f64, form: fn(f64) -> Form| Across {
            from: z(lip) + 0.4 * knuckle,
            to: z(end) + 24.0,
            ease: [fmax(0.6 * knuckle, 3.0), 30.0],
            form: form(tan(slope.to_radians())),
        };
        if jump.hip != 0.0 {
            self.line.across.push(share(jump.hip, Form::Hip));
        }
        if jump.spine != 0.0 {
            self.line.across.push(share(jump.spine, Form::Spine));
        }
        let floor = self.line.sections[lip].side;
        self.line.features.push(Feature {
            name: jump.name.clone(),
            start: z(start),
            at: z(lip),
            end: z(end),
            speed,
            half: jump.width,
            side: 0.0,
            sort: Sort::Jump(Planned {
                angle,
                air: jump.air,
                distance: landing.sweet.at[0],
                drop: -landing.sweet.at[1],
                landing: [knuckle, z(end - lip)],
                soft: jump.soft,
                rise: top - floor,
                cliff: jump.cliff,
            }),
        });
    }

    /// Rounds the ground from section `from` on, but keeps both ends.
    pub(super) fn settle(&mut self, from: usize, passes: usize) {
        let end = self.line.sections.len() - 1;
        for _ in 0..passes {
            let mut last = self.line.sections[from - 1].mid;
            for i in from..end {
                let [now, next] = [i, i + 1].map(|k| self.line.sections[k].mid);
                self.line.sections[i].mid = 0.25 * (last + next) + 0.5 * now;
                self.line.sections[i].side = self.line.sections[i].mid;
                last = now;
            }
        }
    }

    /// Speed and angle from touchdown to the end of a landing.
    fn leave(&mut self, sweet: &Flying, lip: usize, end: usize) {
        let touch = (lip + (sweet.at[0] / STEP) as usize).min(end - 1);
        let grade = |s: &[Section], i: usize| atan((s[i + 1].mid - s[i].mid) / STEP);
        let mut angle = grade(&self.line.sections, touch);
        // The part of the speed into the snow is lost.
        let mut speed = sweet.speed() * cos(angle - sweet.angle());
        let mut fast = speed;
        let [glide, tuck] = self.gliders;
        for i in touch..end {
            let next = grade(&self.line.sections, i);
            let run = STEP / cos(next);
            let bend = (next - angle) / run;
            speed = glide.glide(speed, next, bend, run);
            fast = tuck.glide(fast, next, bend, run);
            angle = next;
            self.line.speeds[i + 1] = speed;
            self.line.fasts[i + 1] = fast;
        }
        (self.speed, self.fast) = (speed, fast);
        self.angle = angle;
    }

    /// Narrows the takeoff to its lip and runs the floor past it on both sides.
    fn widen(
        &mut self,
        jump: &Jump,
        start: usize,
        slope: f64,
        lip: usize,
        first: usize,
        join: usize,
    ) {
        let s = &mut self.line.sections;
        let (a, b) = (s[start].mid, s[join].mid);
        let length = (join - start) as f64 * STEP;
        let to = (s[(join + 1).min(s.len() - 1)].mid - s[join - 1].mid)
            / (((join + 1).min(s.len() - 1) + 1 - join) as f64 * STEP);
        let from = tan(slope);
        for i in start..join {
            let t = (i - start) as f64 / (join - start) as f64;
            let (t2, t3) = (t * t, t * t * t);
            s[i].side = (2.0 * t3 - 3.0 * t2 + 1.0) * a
                + (t3 - 2.0 * t2 + t) * length * from
                + (3.0 * t2 - 2.0 * t3) * b
                + (t3 - t2) * length * to;
        }
        let wide = self.lane.half;
        for i in start..join {
            s[i].half = if i <= lip {
                jump.width
            } else {
                let t = (i - lip) as f64 / (first - lip) as f64;
                lerp(jump.width, wide, smoothstep(0.0, 1.0, t))
            };
        }
    }

    fn rollers(&mut self, r: &Rollers) {
        self.slope(-r.pitch.to_radians(), 4.0);
        let (start, speed) = (self.z(), self.speed);
        let base = self.angle;
        let wave = speed * r.beat;
        let k = 2.0 * PI / wave;
        let swell = r.lift * G * cos(base) / (speed * k).powi(2);
        let total = r.count as f64 * wave;
        let steps = (total / STEP).round() as usize;
        for i in 1..=steps {
            let x = i as f64 * STEP;
            // The first trough comes in gently; optional `build` scales crests progressively.
            let gentle = smoothstep(0.0, 0.4 * wave, x);
            let ramp = 1.0 + r.build * (x / fmax(total, 1.0) - 0.5);
            let rise = tan(base) + gentle * ramp * swell * k * sin(k * x);
            self.go(atan(rise));
        }
        self.bend(base, self.build.press[1]);
        self.line.features.push(Feature {
            name: r.name.clone(),
            start,
            at: start + 0.5 * wave,
            end: self.z(),
            speed,
            half: self.lane.half,
            side: 0.0,
            sort: Sort::Rollers,
        });
    }

    fn turns(&mut self, t: &Turns) {
        self.slope(-t.pitch.to_radians(), 4.0);
        let (start, speed) = (self.z(), self.speed);
        let lean = tan(t.sweep.to_radians());
        // The radius at which the skier rides at the angle asked for.
        let bank = tan(t.bank.to_radians());
        let radius = speed * speed / (G * bank);
        let k = 1.0 / (radius * lean);
        let swing = lean / k;
        let sign = if t.mirror { -1.0 } else { 1.0 };
        let trough = t.wide.unwrap_or(TROUGH);
        let steps = (t.count as f64 * PI / k / STEP).round() as usize;
        let first = self.line.sections.len();
        for i in 0..steps {
            let x = k * i as f64 * STEP;
            self.swerve(self.angle, lean * cos(x), fabs(sin(x)) / radius);
        }
        let length = steps as f64 * STEP;
        for i in 0..steps {
            let x = (i + 1) as f64 * STEP;
            let ends = smoothstep(0.0, 0.5 * PI / k, x)
                * (1.0 - smoothstep(length - 0.5 * PI / k, length, x));
            self.line.sections[first + i].shift = self.shift + sign * swing * sin(k * x) * ends;
        }
        // At the usual speed the skier rides most of the way up the bank.
        let ride = 0.7 * trough;
        self.line.across.push(Across {
            from: start - 14.0,
            to: start + length + 14.0,
            ease: [18.0, 18.0],
            form: Form::Trough(ride / bank, trough),
        });
        self.line.features.push(Feature {
            name: t.name.clone(),
            start,
            at: start,
            end: self.z(),
            speed,
            half: trough,
            side: 0.0,
            sort: Sort::Turns { radius },
        });
    }

    fn sweep(&mut self, s: &Sweep) {
        self.slope(-s.pitch.to_radians(), 4.0);
        let (start, speed) = (self.z(), self.speed);
        let from_shift = self.shift;
        let delta = s.to - from_shift;
        let length = s.length;
        let bank = tan(s.bank.to_radians());
        let trough = s.wide.unwrap_or(8.0);
        let steps = (length / STEP).round().max(4.0) as usize;
        let first = self.line.sections.len();
        for i in 0..steps {
            let t = (i as f64 + 0.5) / steps as f64;
            let dt = 1.0 - t;
            // Quintic ease: zero slope and zero curvature at both ends.
            let slope = (delta / length) * 30.0 * t * t * dt * dt;
            let d2 = (delta / (length * length)) * 60.0 * t * dt * (1.0 - 2.0 * t);
            let curve = fabs(d2) / pow(1.0 + slope * slope, 1.5);
            self.swerve(self.angle, fabs(slope), curve);
        }
        for i in 0..steps {
            let t = (i + 1) as f64 / steps as f64;
            let q = t * t * t * (t * (6.0 * t - 15.0) + 10.0);
            self.line.sections[first + i].shift = from_shift + delta * q;
        }
        self.shift = s.to;
        let actual_len = steps as f64 * STEP;
        let ride = 0.7 * trough;
        self.line.across.push(Across {
            from: start - 12.0,
            to: start + actual_len + 12.0,
            ease: [16.0, 16.0],
            form: Form::Trough(ride / bank, trough),
        });
        let radius = (length * length) / fmax(5.7735 * fabs(delta), 0.5);
        self.line.features.push(Feature {
            name: s.name.clone(),
            start,
            at: start,
            end: self.z(),
            speed,
            half: trough,
            side: 0.0,
            sort: Sort::Turns { radius },
        });
    }

    fn hits(&mut self, h: &Hits) {
        self.slope(-h.pitch.to_radians(), 4.0);
        let (start, speed) = (self.z(), self.speed);
        let first = self.line.sections.len();
        let apart = speed * h.beat;
        let steps = ((h.count as f64 + 0.5) * apart / STEP).round() as usize;
        let k = PI / apart;
        for i in 0..steps {
            let x = k * (i as f64 * STEP - 0.8 * apart);
            let (off, curve) = (h.side * k * sin(x), h.side * k * k * cos(x));
            self.swerve(self.angle, fabs(off), fabs(curve));
            // What a landing takes, a little below each lip.
            let hop = (self.z() - start) / apart - 1.0;
            let landed = hop >= 0.0 && hop.fract() * apart < STEP && hop < h.count as f64;
            if landed {
                for speed in [&mut self.speed, &mut self.fast] {
                    let into = fmin(impact(h.soft) / *speed, 0.6);
                    *speed *= sqrt(1.0 - into * into);
                }
            }
        }
        let straight = |speed: f64| 0.1 * speed;
        for i in 0..steps {
            let x = (i + 1) as f64 * STEP;
            let ends = smoothstep(0.0, 0.7 * apart, x)
                * (1.0 - smoothstep(-0.6 * apart, 0.0, x - steps as f64 * STEP));
            self.line.ways[first + i] = h.side * cos(k * (x - 0.8 * apart)) * ends;
        }
        for i in 0..h.count {
            let lip = start + (0.8 + i as f64) * apart;
            let side = if i % 2 == 0 { h.side } else { -h.side };
            let speed = self.line.speeds[(lip / STEP) as usize];
            let shape = |angle: f64| {
                let ramp = 1.5 * angle * speed * speed / (self.build.press[0] * G);
                (ramp, tan(angle) * (0.5 * ramp + straight(speed)))
            };
            // A skier comes down as hard as from the top of the hop.
            let hop = |angle: f64| (speed * sin(angle)).powi(2) / (2.0 * G);
            let (mut low, mut angle) = (0.0, 0.7);
            for _ in 0..30 {
                let middle = 0.5 * (low + angle);
                if hop(middle) + shape(middle).1 < h.soft {
                    low = middle;
                } else {
                    angle = middle;
                }
            }
            let ramp = shape(angle).0;
            let air = (speed * sin(angle) + impact(h.soft)) / (G * cos(self.angle));
            let kick = Kick {
                lip,
                side,
                half: h.width,
                slope: tan(angle),
                ramp,
                straight: straight(speed),
            };
            self.line.features.push(Feature {
                name: format!("{} {}", h.name, i + 1),
                start: lip - ramp - straight(speed),
                at: lip,
                end: lip + 1.3 * air * speed,
                speed,
                half: h.width,
                side,
                sort: Sort::Hit {
                    height: kick.top(),
                    air,
                },
            });
            self.line.across.push(Across {
                from: lip - ramp - speed,
                to: lip + speed,
                ease: [1.0, 1.0],
                form: Form::Kick(kick),
            });
        }
        // The gully: its sides rise to where the hits stand and on to the edge.
        let edge = self.lane.half - 2.0;
        self.line.across.push(Across {
            from: start - 12.0,
            to: self.z() + 16.0,
            ease: [20.0, 24.0],
            form: Form::Trough(h.side / tan(10.0_f64.to_radians()), edge),
        });
    }

    fn garden(&mut self, garden: &Garden) {
        self.slope(-garden.pitch.to_radians(), 4.0);
        let start = self.z();
        self.straight(garden.length);
        self.line
            .rails
            .extend(garden.rails.iter().map(|spot| Placed {
                at: (self.lane.x + self.shift + spot.side, start + spot.at),
                turn: spot.turn,
                rail: spot.rail.clone(),
            }));
        // Rails side by side are one row.
        let mut rows: Vec<f64> = garden.rails.iter().map(|r| r.at).collect();
        rows.sort_by(f64::total_cmp);
        rows.dedup();
        for at in rows {
            let row = garden.rails.iter().filter(|r| r.at == at);
            let names: Vec<_> = row.clone().map(|r| r.rail.name.as_str()).collect();
            let at = start + at;
            self.line.features.push(Feature {
                name: names.join(", "),
                start: at - row.clone().map(|r| r.rail.lip.run).fold(0.0, fmax),
                at,
                end: at + row.map(|r: &Spot| r.rail.length()).fold(0.0, fmax),
                speed: self.line.speeds[(at / STEP) as usize],
                half: self.lane.half,
                side: 0.0,
                sort: Sort::Garden,
            });
        }
    }

    /// The last `left` metres: plain slope, and from its foot on a `bank`.
    fn foot(&mut self, left: f64, bank: f64) {
        let end = self.z() + left;
        if bank < left {
            let level = atan((-self.lane.drop - self.height()) / (left - bank));
            let pitch = clamp(level, -14.0_f64.to_radians(), -4.0_f64.to_radians());
            self.slope(pitch, left - bank);
        }
        self.bend(BANK, self.build.press[1]);
        while self.z() < end {
            self.go(BANK);
        }
    }

    /// Down to the foot of the hill and up a bank there. The bank is as long as it takes
    /// to stop somebody who came in a tuck and lets the skis run after the last part, or
    /// as there is room for.
    fn finish(&mut self, length: f64) {
        let first = self.line.sections.len();
        let from_shift = self.shift;
        let left = length - self.z();
        self.steer = true;
        let stops = |bank: f64| {
            let line = Line::default();
            let mut walk = Walk { line, ..*self };
            walk.push(self.height());
            walk.foot(left, bank);
            let still = walk.line.fasts.iter().position(|v| *v < 1.0);
            still.is_some_and(|i| i as f64 * STEP < left - 20.0)
        };
        let banks = (12..).map(|i| 5.0 * f64::from(i));
        let bank = banks.take_while(|b| *b < left).find(|b| stops(*b));
        self.foot(left, bank.unwrap_or(left));
        self.line.sections.truncate((length / STEP) as usize + 1);
        self.line.speeds.truncate(self.line.sections.len());
        self.line.fasts.truncate(self.line.sections.len());
        self.line.ways.truncate(self.line.sections.len());
        if from_shift != 0.0 {
            let tail = self.line.sections.len().saturating_sub(first);
            let ease_steps = tail.min((60.0 / STEP) as usize).max(1);
            for i in 0..tail {
                let t = clamp(i as f64 / ease_steps as f64, 0.0, 1.0);
                self.line.sections[first + i].shift = from_shift * (1.0 - smoothstep(0.0, 1.0, t));
            }
            self.shift = 0.0;
        }
    }
}

/// How steeply the bank at the foot of the hill rises: 9 degrees.
const BANK: f64 = 0.157;

/// Half width of the trough of a banked turn, m.
const TROUGH: f64 = 7.0;

/// A cliff needs no step behind its lip.
fn fmin_step(step: f64, cliff: bool) -> f64 {
    if cliff { 0.0 } else { step }
}
