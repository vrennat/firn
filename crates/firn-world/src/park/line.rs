//! Walks a skier down a lane and shapes the ground under them as they go, so
//! that every part is built for the speed they really arrive at.

use super::flight::{Flying, Glider, Landing, STEP};
use super::parts::{Jump, Lane, Part, Pipe, Rollers, Turns, Wall};
use firn_sim::math::{G, PI, atan, clamp, cos, fabs, fmax, fmin, lerp, sin, smoothstep, sqrt, tan};
use serde::Deserialize;

/// Numbers that hold for every part.
#[derive(Clone, Debug, Deserialize)]
pub struct Build {
    /// Speed at the top of a lane, m/s.
    pub push: f64,
    /// Friction of a glide over groomed and over natural snow.
    pub friction: [f64; 2],
    /// Height from the top of the hill to the bottom, m.
    pub drop: f64,
    /// Most the ground presses back in a bend on the way to a lip, and anywhere
    /// else, in g on top of standing.
    pub press: [f64; 2],
    /// Slowest and fastest skiers a landing is shaped for, as shares of the
    /// speed of one who just glides.
    pub range: [f64; 2],
    /// Straight run to the lip: seconds, and at least this many metres.
    pub steady: [f64; 2],
    /// Drop just behind a lip, m.
    pub step: f64,
    /// Metres over which the side of a takeoff falls away, per metre of height.
    pub shoulder: f64,
}

/// The ground across the lane at one place.
#[derive(Clone, Copy, Debug)]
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
    from: f64,
    to: f64,
    ease: [f64; 2],
    form: Form,
}

#[derive(Clone, Debug)]
enum Form {
    /// Falls to the left: slope.
    Hip(f64),
    /// Falls away on both sides: slope.
    Spine(f64),
    /// Banked trough: radius across and half width.
    Trough(f64, f64),
    Pipe(Pipe),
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
                    let top = low * low / (2.0 * radius)
                        + crest / radius * (t - t * t / (2.0 * round));
                    top * (1.0 - smoothstep(edge - 0.5 * round, edge + 5.0, u))
                }
                Form::Pipe(pipe) => pipe.across(u),
            }
    }
}

impl Pipe {
    /// Height of the wall `u` metres from the middle.
    fn across(&self, u: f64) -> f64 {
        let steep = self.steep.to_radians();
        let out = fmax(u - 0.5 * self.floor, 0.0);
        let (reach, rise) = (self.bend * sin(steep), self.bend * (1.0 - cos(steep)));
        if out <= reach {
            self.bend - sqrt(self.bend * self.bend - out * out)
        } else {
            fmin_smooth(rise + (out - reach) * tan(steep), self.height, 0.25)
        }
    }
    /// Distance from the middle to the top of the wall, m.
    pub fn half(&self) -> f64 {
        let steep = self.steep.to_radians();
        let rise = self.bend * (1.0 - cos(steep));
        0.5 * self.floor + self.bend * sin(steep) + (self.height - rise) / tan(steep)
    }
}

/// The smaller of two numbers, with the corner rounded over `round`.
fn fmin_smooth(a: f64, b: f64, round: f64) -> f64 {
    let d = a - b;
    0.5 * (a + b - sqrt(d * d + round * round))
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
    pub sort: Sort,
}

#[derive(Clone, Debug)]
pub enum Sort {
    Jump(Planned),
    Rollers,
    Turns { radius: f64 },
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
#[derive(Clone, Debug)]
pub struct Line {
    pub sections: Vec<Section>,
    pub across: Vec<Across>,
    pub features: Vec<Feature>,
    /// Speed of the gliding skier at each section, m/s.
    pub speeds: Vec<f64>,
}

struct Walk<'a> {
    build: &'a Build,
    glider: Glider,
    lane: &'a Lane,
    speed: f64,
    /// Radians above level.
    angle: f64,
    line: Line,
}

impl Line {
    /// `length` is how far down the ground must reach, m.
    pub fn build(lane: &Lane, build: &Build, length: f64) -> Self {
        let mut walk = Walk {
            build,
            glider: Glider::skier(build.friction[usize::from(lane.natural)]),
            lane,
            speed: build.push,
            angle: -2.0_f64.to_radians(),
            line: Self {
                sections: Vec::new(),
                across: Vec::new(),
                features: Vec::new(),
                speeds: Vec::new(),
            },
        };
        walk.push(0.0);
        for part in &lane.parts {
            match part {
                Part::Slope(pitch, length) => walk.slope(-pitch.to_radians(), *length),
                Part::Jump(jump) => walk.jump(jump),
                Part::Rollers(rollers) => walk.rollers(rollers),
                Part::Turns(turns) => walk.turns(turns),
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
    fn z(&self) -> f64 {
        (self.line.sections.len() - 1) as f64 * STEP
    }
    fn height(&self) -> f64 {
        self.line.sections.last().map_or(0.0, |s| s.mid)
    }
    fn push(&mut self, mid: f64) {
        self.line.sections.push(Section {
            mid,
            side: mid,
            half: self.lane.half,
            shift: 0.0,
        });
        self.line.speeds.push(self.speed);
    }
    /// One step on, ending at the given angle.
    fn go(&mut self, angle: f64) {
        let run = STEP / cos(angle);
        let bend = (angle - self.angle) / run;
        self.speed = self.glider.glide(self.speed, angle, bend, run);
        self.angle = angle;
        let height = self.height() + STEP * tan(angle);
        self.push(height);
    }
    /// Turns to a new angle over a distance that keeps the push of the snow
    /// within `press` g.
    fn bend(&mut self, to: f64, press: f64) {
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
    fn straight(&mut self, length: f64) {
        for _ in 0..(length / STEP).round() as usize {
            self.go(self.angle);
        }
    }
    fn slope(&mut self, angle: f64, length: f64) {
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
        let landing = Landing::shape(
            &self.glider,
            speed,
            angle,
            jump.air,
            jump.soft,
            self.build.range,
        );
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
                lerp(0.0, landing.heights[0] - 0.35 * (1.0 - t), smoothstep(0.0, 1.5, x))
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
            form: form(slope.to_radians().tan()),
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
    fn settle(&mut self, from: usize, passes: usize) {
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
        for i in touch..end {
            let next = grade(&self.line.sections, i);
            let run = STEP / cos(next);
            speed = self.glider.glide(speed, next, (next - angle) / run, run);
            angle = next;
            self.line.speeds[i + 1] = speed;
        }
        self.speed = speed;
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
        let steps = (r.count as f64 * wave / STEP).round() as usize;
        for i in 1..=steps {
            let x = i as f64 * STEP;
            // The first trough comes in gently.
            let gentle = smoothstep(0.0, 0.4 * wave, x);
            let rise = tan(base) + gentle * swell * k * sin(k * x);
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
            sort: Sort::Rollers,
        });
    }

    fn turns(&mut self, t: &Turns) {
        self.slope(-t.pitch.to_radians(), 4.0);
        let (start, speed) = (self.z(), self.speed);
        let lean = tan(t.sweep.to_radians());
        let k = 1.0 / (t.radius * lean);
        let swing = lean / k;
        let steps = (t.count as f64 * PI / k / STEP).round() as usize;
        let first = self.line.sections.len();
        for _ in 0..steps {
            self.go(self.angle);
        }
        let length = steps as f64 * STEP;
        for i in 0..steps {
            let x = (i + 1) as f64 * STEP;
            let ends = smoothstep(0.0, 0.5 * PI / k, x)
                * (1.0 - smoothstep(length - 0.5 * PI / k, length, x));
            self.line.sections[first + i].shift = swing * sin(k * x) * ends;
        }
        // At the usual speed the skier rides most of the way up the bank.
        let ride = 0.7 * TROUGH;
        let bank = speed * speed / (t.radius * G);
        self.line.across.push(Across {
            from: start - 14.0,
            to: start + length + 14.0,
            ease: [18.0, 18.0],
            form: Form::Trough(ride / bank, TROUGH),
        });
        self.line.features.push(Feature {
            name: t.name.clone(),
            start,
            at: start,
            end: self.z(),
            speed,
            half: TROUGH,
            sort: Sort::Turns { radius: t.radius },
        });
    }

    fn pipe(&mut self, pipe: &Pipe) {
        self.slope(-pipe.pitch.to_radians(), 6.0);
        let (start, speed) = (self.z(), self.speed);
        self.straight(pipe.length);
        self.line.across.push(Across {
            from: start,
            to: self.z(),
            ease: [22.0, 26.0],
            form: Form::Pipe(pipe.clone()),
        });
        self.line.features.push(Feature {
            name: pipe.name.clone(),
            start,
            at: start + 22.0,
            end: self.z(),
            speed,
            half: pipe.half(),
            sort: Sort::Pipe {
                height: pipe.height,
                half: pipe.half(),
            },
        });
    }

    fn wall(&mut self, wall: &Wall) {
        let first = self.line.sections.len() - 1;
        let (start, speed, slope) = (self.z(), self.speed, self.angle);
        let foot = self.height();
        let height = wall.reach * speed * speed / (2.0 * G);
        // Along the bend, then straight up to the edge.
        let steep = wall.steep.to_radians();
        let mut x = 0.0;
        let mut top = foot;
        while self.height() - foot < height {
            x += STEP;
            let over = wall.bend * (sin(steep) - sin(slope));
            let angle = if x < over {
                firn_sim::math::asin(sin(slope) + x / wall.bend)
            } else {
                steep
            };
            self.go(angle);
            top = self.height();
        }
        let lip = self.line.sections.len() - 1;
        // A deck to stop on, then down the back.
        for i in 1..=(14.0 / STEP) as usize {
            let x = i as f64 * STEP;
            self.speed = 1.0;
            self.push(top - (height + 1.0) * smoothstep(5.0, 14.0, x));
        }
        self.angle = 0.0;
        self.settle(lip + 2, 2);
        let end = self.line.sections.len() - 1;
        // Beside the wall the floor goes straight on.
        let last = self.line.sections[end].mid;
        for i in first..end {
            let t = (i - first) as f64 / (end - first) as f64;
            let s = &mut self.line.sections[i];
            s.side = lerp(foot, last, t);
            s.half = wall.width;
        }
        self.line.features.push(Feature {
            name: wall.name.clone(),
            start,
            at: lip as f64 * STEP,
            end: end as f64 * STEP,
            speed,
            half: wall.width,
            sort: Sort::Wall { height },
        });
    }

    /// Down to the bottom of the hill, and up a bank there to stop on.
    fn finish(&mut self, length: f64) {
        let bank = 60.0;
        let up = 7.0_f64.to_radians();
        let left = fmax(length - bank - self.z(), 1.0);
        let level = atan((-self.build.drop - self.height()) / left);
        let pitch = clamp(level, -14.0_f64.to_radians(), -4.0_f64.to_radians());
        self.slope(pitch, left);
        self.bend(up, self.build.press[1]);
        while self.z() < length {
            self.go(up);
        }
        self.line.sections.truncate((length / STEP) as usize + 1);
        self.line.speeds.truncate(self.line.sections.len());
    }
}

/// Half width of the trough of a banked turn, m.
const TROUGH: f64 = 7.0;

/// A cliff needs no step behind its lip.
fn fmin_step(step: f64, cliff: bool) -> f64 {
    if cliff { 0.0 } else { step }
}
