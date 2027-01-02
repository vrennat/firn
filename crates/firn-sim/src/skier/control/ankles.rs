//! What each ankle does: roll its ski to the edge angle, twist it to the heading, and
//! keep the two skis side by side. The wedge, the strides of a skater, the split of the
//! ankles and the inside edges of a glide all add to the common angle here, and none of
//! them reaches the balance. `load` presses the boots fore and aft on top.

use glam::DVec3;

use super::Sense;
use super::edge::Edging;
use super::lean::Leaning;
use super::lift::Legs;
use super::slowing::{Slowing, Wedge};
use super::sticks::Asked;
use crate::grind::{Grind, Mode};
use crate::math::{asin, atan2, clamp, fabs, fmax, fmin, lerp, sin, smoothstep};
use crate::skier::Skier;

/// Splay left alone in the air and in a wedge, rad. In the air the legs bring back
/// a ski that was knocked aside, and a firm pull on it from the other one swings
/// it further. Deep snow presses a wedge together, and skis that are held at its
/// full angle there cross their tips.
const LOOSE: f64 = 0.2;

pub(super) struct Twist {
    /// Torque on each foot, world.
    pub torque: [DVec3; 2],
    /// How much of it turns the ski about the leg, N·m.
    pub yaw: [f64; 2],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Ankles {
    /// Lasting correction to each ski's edge angle, rad.
    brace: [f64; 2],
}

impl Ankles {
    /// `steer` is the torque of the legs on the skis and `body` the one that turns the
    /// body, which the skis brace.
    pub fn step(
        &mut self,
        s: &Skier,
        f: &Sense,
        grind: &Grind,
        asked: &Asked,
        turn: f64,
        slowing: &Slowing,
        lean: &Leaning,
        edging: &Edging,
        legs: &Legs,
        steer: f64,
        body: DVec3,
        dt: f64,
    ) -> Twist {
        let t = &s.tune;
        let (n, h, right) = (f.normal, f.heading, f.right);
        let trick = s.tricks.spin();
        let lines = legs.line.map(|leg| atan2(leg.dot(right), leg.dot(n)));
        let (common, inside) = pair(s, grind, asked, turn, slowing, lean, edging.edge, lines);
        let mut torque = [DVec3::ZERO; 2];
        let mut yaws = [0.0; 2];
        for i in 0..2 {
            let foot = &s.feet[i];
            let step = &s.skate.steps[i];
            // The boot follows the leg to within the knee's sideways play.
            let line = lines[i];
            let inside = inside + step.roll;
            let to = clamp(
                common + if i == 0 { inside } else { -inside },
                line - t.knee_angulation,
                line + t.knee_angulation,
            );
            let own = trick.map_or(foot.spin, |(spin, _)| foot.spin - spin);
            let roll_rate = own.dot(h);
            // Snow under a loaded edge keeps rolling the ski, so lean on the
            // ankle until it sits where it should.
            let miss = to - f.edge[i];
            self.brace[i] = clamp(
                self.brace[i] + t.edge_trim[0] * miss * dt,
                -t.edge_trim[1],
                t.edge_trim[1],
            ) * f.contact[i];
            let roll = t.edge_servo[0] * (miss + self.brace[i]) - t.edge_servo[1] * roll_rate;
            let toe = asin(clamp(foot.pose.forward().dot(right), -1.0, 1.0));
            let toes_in = slowing.wedge.toes_in - step.toe;
            let toe = toe - if i == 0 { toes_in } else { -toes_in };
            // Each ski is damped on its own so that they stay parallel.
            let apart = -foot.spin.dot(n) - f.yaw_rate;
            let apart = apart
                + if i == 0 {
                    step.toe_rate
                } else {
                    -step.toe_rate
                };
            let yaw = steer - t.yaw_servo[1] * apart - 200.0 * toe;
            // The body's own turning is braced against the skis.
            let yaw = yaw + 0.5 * body.dot(n);
            yaws[i] = clamp(yaw, -t.twist, t.twist);
            torque[i] = foot.pose.forward() * roll - legs.axis[i] * yaws[i];
        }
        Twist { torque, yaw: yaws }
    }
}

/// The edge angle for both skis, and how far each rolls in from it, rad.
fn pair(
    s: &Skier,
    grind: &Grind,
    asked: &Asked,
    turn: f64,
    slowing: &Slowing,
    lean: &Leaning,
    edge: f64,
    lines: [f64; 2],
) -> (f64, f64) {
    let t = &s.tune;
    let drift = slowing.drift;
    let [inside, until] = t.glide_edge;
    let inside = inside * (1.0 - smoothstep(0.0, until, fabs(edge))) * (1.0 - drift);
    // Passing through flat is different from settling into a glide.
    // Keep the skis rolling together until pressure has crossed, then
    // let the stable inside edges return if the skier stays straight.
    let changing =
        smoothstep(0.0, 0.16, lean.recent) * smoothstep(0.04, 0.3, fabs(turn)) * (1.0 - drift);
    // Lining up with a box may steer against a lean as well. It
    // needs the grip of the inside edges to lift the trailing foot.
    let together = if grind.mode == Mode::Free {
        t.parallel_transfer * changing * asked.footing * (1.0 - asked.setting_jump())
    } else {
        0.
    };
    let inside = inside * (1.0 - together);
    let inside = inside + t.wedge[1] * slowing.wedge.roll;
    // The hips sometimes cross before the ankles. Clamping each
    // boot alone then tips just one ski onto its new edge. Roll the
    // pair through the range both knees can reach, leaving the
    // individual ankle, skate and wedge requests intact.
    let reach = t.knee_angulation;
    let lo = fmax(lines[0], lines[1]) - reach;
    let hi = fmin(lines[0], lines[1]) + reach;
    let flat = 1. - smoothstep(until, 2. * until, fabs(edge));
    let common = if lo <= hi {
        lerp(edge, clamp(edge, lo, hi), together * flat)
    } else {
        edge
    };
    (common, inside)
}

/// Torque that turns the left foot, and the right one the other way.
///
/// Two skis do not stay parallel by themselves. At rest an edged ski turns
/// about its tip or tail harder than a leg can twist. In a hard turn the
/// lighter inside ski turns less and points across the other, which looks as
/// if it came off the snow. The hidden hand turns both back toward each
/// other, which moves nobody.
pub(super) fn parallel(s: &Skier, f: &Sense, toes_in: f64) -> DVec3 {
    let n = f.normal;
    let ahead_of = s.feet.each_ref().map(|foot| foot.pose.forward());
    let splay = atan2(
        ahead_of[1].cross(ahead_of[0]).dot(n),
        ahead_of[1].dot(ahead_of[0]),
    ) + 2.0 * toes_in
        - (s.skate.steps[0].toe + s.skate.steps[1].toe);
    let [firm, damped, room, most] = s.tune.parallel;
    let room = lerp(fmax(room, LOOSE), room, f.ground());
    let room = lerp(room, fmax(room, LOOSE), smoothstep(0.0, 0.1, fabs(toes_in)));
    let astray = splay - clamp(splay, -room, room);
    let closing = (s.feet[0].spin - s.feet[1].spin).dot(n)
        - (s.skate.steps[0].toe_rate + s.skate.steps[1].toe_rate);
    // Damping comes in with the pull, so that it never lets go at once.
    let damped = damped * smoothstep(0.0, fmax(room, 1e-3), fabs(astray));
    n * clamp(-firm * astray - damped * closing, -most, most)
}

/// Holds the feet apart and level with each other. The force on the body from each leg:
/// opposite to the push on each foot.
pub(super) fn apart(s: &Skier, f: &Sense, lean: f64, wedge: &Wedge) -> [DVec3; 2] {
    let t = &s.tune;
    let (h, right, left) = (f.heading, f.right, -f.right);
    let gap = s.ankle(0) - s.ankle(1);
    let gap_rate = s.feet[0].velocity_at(s.ankle(0)) - s.feet[1].velocity_at(s.ankle(1));
    let [ks, cs] = t.stance_servo;
    let width = lerp(t.stance_width[0], t.stance_width[1], f.deep);
    // Interpolate the full stance once. Scaling the angle too
    // draws the heels together before the skis have straightened.
    // The feet can slide together faster than a loaded edge releases.
    // Let the boots lead on entry and the tips lead on release.
    let spread = wedge.share * (1. + 0.25 * (1. - wedge.share));
    let width = lerp(width, wedge.span, spread);
    let [step, other] = s.skate.steps;
    let width = width + (step.at.x + other.at.x);
    let gap_rate =
        gap_rate - left * (step.speed.x + other.speed.x) - h * (other.speed.y - step.speed.y);
    let gap = gap - h * (other.at.y - step.at.y);
    let apart = ks * (width - gap.dot(left)) - cs * (gap_rate.dot(left));
    // The inside ski leads a little.
    let wanted = -0.12 * sin(lean);
    let lead = ks * (wanted - gap.dot(h)) - cs * (gap_rate.dot(h) + f.yaw_rate * gap.dot(right));
    let most = lerp(200.0, t.wedge[3], fmax(wedge.share, s.skate.share));
    let brace = left * clamp(apart, -most, most) + h * clamp(lead, -200.0, 200.0);
    [-brace, brace]
}
