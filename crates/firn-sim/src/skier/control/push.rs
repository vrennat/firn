//! The push the turn needs from the snow, and how much of it the snow can give.
//! Carving asks for the arc of the sidecut and a skid for a brake. Holding the line
//! across the slope comes on top of either. Then the grip, a traverse, a turn down the
//! hill and buried sidewalls each cut or replace the sum, in that order.
//!
//! What comes out sets the lean (`lean`), and nothing after it asks for more push. The
//! lean may still trust the snow for less.

use glam::DVec3;

use super::MIN_SUPPORT;
use super::Sense;
use super::bite::Bite;
use super::length::Length;
use super::slowing::Slowing;
use super::sticks::Asked;
use super::turn::Meant;
use crate::math::{G, atan2, clamp, cos, fabs, fmax, fmin, lerp, smoothstep};
use crate::skier::Skier;

/// Sideways pushes are per kilogram, to the right.
pub(super) struct Push {
    /// Push of the slope on a skier who stands on it, per kilogram.
    pub weight: f64,
    pub bite: Bite,
    /// Push that turns the skier and holds them across the slope, and that without
    /// what the slope alone needs.
    pub push: f64,
    pub turn: f64,
    /// What the slope alone needs.
    pub line: f64,
    /// The stick once stance and long legs have deepened it, -1 to 1, and the edge
    /// angle it means, rad.
    pub intent: f64,
    pub stick_edge: f64,
    /// Push of the arc that the sidecut makes by itself.
    pub natural: f64,
    /// How far the sidewalls push against the snow, 0 to 1.
    pub buried: f64,
    /// Skis meant to swing sideways that are not there yet, 0 to 1.
    pub pivot: f64,
    /// Skis that trail the path, 0 to 1.
    pub lagging: f64,
    /// How much the stick is centred, 0 to 1.
    pub steady: f64,
    /// How fast the skis slip down the slope, m/s.
    pub slipping: f64,
}

/// What the edges can hold.
struct Hold {
    weight: f64,
    /// Grip felt for a moment is no reason to lean further.
    safe: Bite,
    reserve: f64,
    /// The most push to ask for.
    cap: f64,
    /// The steepest edge for the stick to ask for, rad.
    most_edge: f64,
}

impl Hold {
    /// What an edge holds with some grip in hand.
    fn at(&self, edge: f64) -> f64 {
        self.weight * self.safe.at(edge) / self.reserve
    }
}

/// The push for the turn alone.
struct Carve {
    push: f64,
    pivot: f64,
    lagging: f64,
}

/// The push for the slope alone.
struct Line {
    push: f64,
    steady: f64,
    slipping: f64,
}

pub(super) fn push(
    course: &mut Course,
    s: &Skier,
    f: &Sense,
    asked: &Asked,
    meant: &Meant,
    slowing: &Slowing,
    length: &Length,
    dt: f64,
) -> Push {
    let t = &s.tune;
    let (turn, drift) = (meant.turn, slowing.drift);
    let gn = fmax(G * s.tricks.upright(f.normal) + s.ride.press, MIN_SUPPORT);
    // A buried ski pushes against snow even with the base flat. Leave
    // room for balance corrections. Pivots keep their own pressure plan.
    let buried = f.buried * (1.0 - drift);
    let mut hold = Hold {
        weight: gn,
        safe: Bite::new(t, fmin(f.grip, 1.0), f.deep),
        reserve: t.grip_reserve,
        cap: 0.0,
        most_edge: lerp(t.most_edge, clamp(t.bank_edge, 0.0, t.most_edge), buried),
    };
    // Back off the force ceiling with the grip. Driving a ski ever
    // steeper to make up for ice eventually tips the whole skier.
    hold.cap = fmin(
        t.most_side * (1.0 + meant.harder) * gn * fmin(1.0, f.grip),
        hold.at(t.most_edge),
    );
    let intent = commit(s, asked, turn, slowing, length);
    let set_edge = asked.slide.edge;
    let stick_edge = fabs(intent) * hold.most_edge * set_edge;
    let bite = Bite::new(t, f.grip, f.deep);
    let natural = f.speed * f.speed / s.skis[0].shape.radius;
    let carve = carve(
        s, f, &hold, bite, turn, slowing, natural, stick_edge, buried,
    );
    let line = line(course, s, f, &hold, meant, slowing, dt);
    // The stick asks for a change of direction on top of holding the
    // traverse. Only their sum needs to fit within the available grip.
    let stopping_grip = fmin(hold.at(t.most_edge), t.brake_side * gn * fmin(f.grip, 1.));
    let most = lerp(hold.cap, stopping_grip, slowing.hard_skid);
    let push = clamp(carve.push + line.push, -most, most);
    // Turning down the hill, gravity may bend the path more than asked, but
    // skis left on their old edges still steer the other way. With the stick
    // clearly over, cross to the new edges and let them turn the skis.
    let over = turn.signum();
    let push = lerp(
        push,
        over * fmax(push * over, 0.0),
        smoothstep(t.cross[0], t.cross[1], fabs(turn)) * (1.0 - drift),
    );
    // Limit the extra turn on buried skis without taking away any
    // of the grip needed to hold a traverse.
    let budget = fmin(hold.at(hold.most_edge), hold.cap);
    let limit = fmax(budget, fabs(line.push));
    let bank = clamp(line.push + intent * budget * set_edge, -limit, limit);
    let push = lerp(push, bank, buried);
    Push {
        weight: gn,
        bite,
        push,
        turn: push - line.push,
        line: line.push,
        intent,
        stick_edge,
        natural,
        buried,
        pivot: carve.pivot,
        lagging: carve.lagging,
        steady: line.steady,
        slipping: line.slipping,
    }
}

/// Pressing the shovels or standing on the outside leg commits
/// more edge to the same turn. Weight back makes a longer arc.
/// Taper at both ends so stance alone cannot steer and full stick
/// still means full commitment. A deliberate pivot keeps its angle.
fn commit(s: &Skier, asked: &Asked, turn: f64, slowing: &Slowing, length: &Length) -> f64 {
    let [_, rest, high] = s.tune.leg;
    let pressure = length.extension / fmax(high - rest, 0.01);
    let [tips, legs] = s.tune.commitment;
    let bias = clamp(tips * asked.stance + legs * pressure, -1.0, 1.0);
    turn * (1.0 + (1.0 - fabs(turn)) * bias * (1.0 - slowing.meant))
}

fn carve(
    s: &Skier,
    f: &Sense,
    hold: &Hold,
    bite: Bite,
    turn: f64,
    slowing: &Slowing,
    natural: f64,
    stick_edge: f64,
    buried: f64,
) -> Carve {
    let t = &s.tune;
    let (gn, drift) = (hold.weight, slowing.drift);
    let v2 = f.speed * f.speed;
    let radius = s.skis[0].shape.radius;
    let carve = v2 / (radius * fmax(cos(stick_edge), 0.2));
    // Skis already sideways brake instead, as hard as they are edged. Ease
    // off near the end, or the body falls when the push stops.
    let sideways = f.side_speed * turn.signum();
    let brake =
        fmin(hold.at(stick_edge), t.brake_side * gn) * clamp(-sideways / t.brake_fade, 0.0, 1.0);
    // When even the widest arc the sidecut can make would exceed the
    // available grip, the ski drifts. Let it use its full measured bite
    // at the requested angle. There is no arc to save grip for then.
    let wide = smoothstep(0.7 * gn, 1.4 * gn, natural) * (1.0 - buried) * (1.0 - drift);
    let grip = lerp(hold.at(stick_edge), gn * bite.at(stick_edge), wide);
    let carve = fmin(fmax(carve, brake), grip);
    // Skis being swung sideways push back only a little until they are
    // there. Leaning in for more would edge them, and they would carve
    // straight on.
    let angle = fmin(1.0, fmax(0.25, t.skid[1] * drift * fabs(turn)));
    let turned = smoothstep(0.25, 0.80, slowing.skid_into / angle);
    let pivot = drift * (1.0 - turned);
    let carve = lerp(carve, fmin(t.pivot_push * gn, carve), pivot);
    // Skis that lag behind the path need some push left to steer them with.
    // Letting go of the slope any faster would leave them sliding sideways.
    // A deliberate sideslip has no turn to catch up with. In particular,
    // signum(0.0) would treat it as a right turn on only one traverse.
    // In switch the turn is reversed in boot space, so go by the skid into it:
    // letting go of an edge that already skids the right way would start the
    // pivot over and over through a held stop.
    let lagging =
        smoothstep(t.lag[0], t.lag[1], -slowing.skid_into) * smoothstep(0.0, 0.1, fabs(turn));
    Carve {
        push: turn.signum() * carve * (1.0 - lagging),
        pivot,
        lagging,
    }
}

/// With the stick centred the skis hold the line across the slope, and the left
/// trigger sets how fast they slip down it. Aiming for a speed keeps the body near the
/// lean it needs to stop again.
fn line(
    course: &mut Course,
    s: &Skier,
    f: &Sense,
    hold: &Hold,
    meant: &Meant,
    slowing: &Slowing,
    dt: f64,
) -> Line {
    let t = &s.tune;
    let (flex, cap) = (slowing.slip, hold.cap);
    let g_right = f.pull_right();
    let steady = 1.0 - smoothstep(0.1, 0.5, fabs(meant.turn));
    let uphill = -g_right.signum() * smoothstep(0.3, 1.5, fabs(g_right));
    // An edged ski wants to carve uphill, so to go straight it points a
    // little above its path. That is drift, not slipping.
    let slid = -f.side_speed * uphill;
    let creep = t.creep[0] + t.creep[1] * fabs(f.speed);
    let slipping = slid - clamp(slid, -creep, creep);
    let [firmness, slowest, fastest] = t.slip;
    let catch = clamp(
        firmness * (slipping - flex * t.slip_speed),
        -slowest * fabs(g_right),
        fastest,
    );
    let let_go = flex * (1.0 - steady) * (1.0 - meant.plant);
    let line = clamp(
        -g_right * (1.0 - let_go) + uphill * catch * steady,
        -cap,
        cap,
    );
    let back = course.keep(s, f, meant.turn, dt);
    let line = clamp(line + back * s.tricks.direction() * (1.0 - flex), -cap, cap);
    Line {
        push: line * (1.0 - s.ride.gives),
        steady,
        slipping,
    }
}

/// The line to stay on while the stick is centred.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Course {
    line: DVec3,
    /// How long the stick has been centred, s.
    centred: f64,
}

impl Default for Course {
    /// A run that has not turned yet has its line from the start.
    fn default() -> Self {
        Self {
            line: DVec3::ZERO,
            centred: 1.0,
        }
    }
}

impl Course {
    /// Sideways push, per kilogram, that brings the path back to the line the
    /// skier was on when the stick was let go. Without it nothing opposes a
    /// small error in the push: it bends the path, gravity then pulls harder
    /// across the skis, and holding against that bends it further.
    fn keep(&mut self, s: &Skier, f: &Sense, turn: f64, dt: f64) -> f64 {
        let path = f.travel;
        let speed = path.length();
        let across = path.cross(f.normal);
        if fabs(turn) > 0.03 {
            self.centred = 0.0;
        } else {
            self.centred += dt;
        }
        // Coming out of a turn, the new line is where the path straightens.
        let settled = smoothstep(0.3, 1.0, self.centred);
        if settled < 1.0 || self.line.length_squared() < 0.5 || speed < 1.5 {
            // The first steps of a skater go to the sides more than ahead.
            self.line = if s.skate.share > 0.0 && speed < 1.5 {
                f.heading
            } else {
                path.normalize_or(f.heading)
            };
        }
        let moving = smoothstep(1.5, 4.0, speed);
        let along = self.line - f.normal * self.line.dot(f.normal);
        let along = along.normalize_or(f.heading);
        let off = atan2(along.dot(across), along.dot(path));
        let bending = f.acceleration.dot(across) / fmax(across.length_squared(), 1.0);
        let steady = 1.0 - smoothstep(0.0, 0.1, fabs(turn));
        let [pull, ahead, most] = s.tune.course;
        let back = speed * pull * (clamp(off, -0.4, 0.4) - ahead * bending);
        // The jolt of a landing must not throw the body over.
        clamp(back, -most * G, most * G) * moving * steady
    }
}
