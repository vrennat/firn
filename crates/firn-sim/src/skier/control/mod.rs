//! Balance controller: turns the stick and triggers into muscle targets.
//!
//! The frontal plane is an inverted pendulum on moving feet. With `y` the
//! body's offset to the right of the feet and `z` its height, a body that is not
//! spinning obeys
//!
//! ```text
//! y'' = (g/z)(y - p) + g_right - a_feet
//! ```
//!
//! where `p` is the point between the feet that carries the load. That leaves a
//! skier two handles, and only two: shift load between the feet (`p`, quick but
//! limited by stance) and edge the skis so the feet turn back under the body
//! (`a_feet`, slower and strong). Everything below serves one of them.
//!
//! Signed quantities named `right`, `lean`, `edge` and `turn` are positive to
//! the right.
//!
//! Each step lives in its own module and keeps the memory it alone uses. The steps run
//! in the order of [`Controller::drive`], each takes what it needs from the ones before
//! it, and the top of each says what it decides and what may override it:
//!
//! | Step | Decides |
//! | --- | --- |
//! | [`senses`] | where the body is, which way is up, what the snow is like |
//! | [`sticks`] | what the player asks for |
//! | [`turn`] | how far the skier means to turn |
//! | [`slowing`] | the skid, the wedge, the sideslip and the tuck |
//! | [`length`] | how long the legs should be |
//! | [`push`] | the push from the snow, within its grip |
//! | [`lean`], [`balance`] | the lean for that push, and the load that tips the body there |
//! | [`edge`], [`steering`] | the edge angle of the skis, and where they point |
//! | [`landing`], [`posture`] | help with a fall, and how the body is held |
//! | [`fore`], [`lift`] | the push of both legs together, fore and aft and up |
//! | [`ankles`], [`load`] | the torque on each foot, and its share of the load |
//! | [`hang`] | the legs and skis that carry nothing |

mod ankles;
mod balance;
mod bite;
mod edge;
mod fore;
mod hang;
mod landing;
mod lean;
mod length;
mod lift;
mod load;
mod posture;
mod push;
mod senses;
mod slowing;
mod steering;
mod sticks;
mod turn;

use glam::DVec3;

use self::balance::Balance;
use self::edge::Edging;
use self::fore::Along;
use self::landing::Landing;
use self::lean::Leaning;
use self::lift::{Legs, Lift};
use self::posture::Held;
pub use self::senses::Sense;
use self::slowing::Slowing;
use self::steering::Heading;
use self::turn::Meant;
use super::Skier;
use super::flight::Flight;
use super::steady::Plan;
use super::tricks::Air;
use crate::grind::Grind;
use crate::input::{Buttons, InputFrame};
use crate::math::{G, clamp, exp, fmax, lerp};
use crate::terrain::Terrain;

/// Small positive acceleration for the balance calculation only. The legs
/// can be completely unweighted where a wall rolls over into the deck.
const MIN_SUPPORT: f64 = 0.02 * G;

/// Muscle targets for one tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Drive {
    /// Wanted force on the pelvis from each leg, and torque on each foot, world.
    pub force: [DVec3; 2],
    pub torque: [DVec3; 2],
    /// Torque the pelvis should end up with. The waist passes on the rest.
    pub pelvis: DVec3,
    /// How much the feet have to push against, 0 in the air to 1.
    pub grounded: f64,
    /// What the hidden hand helps with.
    pub plan: Plan,
    /// A pole tip pressed into the snow: where, and the snow's drag on it.
    pub pole: (DVec3, DVec3),
    /// Torque that turns the left foot, and the right one the other way.
    pub parallel: DVec3,
    pub heading: DVec3,
    pub tuck: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Controller {
    pub sense: Sense,
    pub flight: Flight,
    /// Largest share of any joint limit in use last tick, 1 when saturated.
    pub effort: f64,
    senses: senses::Senses,
    sticks: sticks::Sticks,
    turn: turn::Turn,
    pub(super) brakes: slowing::Brakes,
    reach: length::Reach,
    course: push::Course,
    lean: lean::Lean,
    height: balance::Height,
    edges: edge::Edges,
    steering: steering::Steering,
    posture: posture::Posture,
    fore: fore::Fore,
    ankles: ankles::Ankles,
    load: load::Load,
}

/// Share of the way to go in one tick for something that takes about `time`, s.
fn ease(dt: f64, time: f64) -> f64 {
    1.0 - exp(-dt / time)
}

/// What the rest of the game reads.
impl Controller {
    /// True for the first tick of a deliberate push off the snow.
    pub fn began_pop(&self) -> bool {
        self.sticks.pop.begun()
    }

    /// The right stick: 1 draws the knees up, -1 stretches out.
    pub fn draw(&self) -> f64 {
        self.sticks.draw
    }

    /// The right stick to the right.
    pub fn side(&self) -> f64 {
        self.sticks.side
    }

    /// The lean on the front of the skis, -1 to 1.
    pub fn stance(&self) -> f64 {
        self.sticks.stance
    }

    /// Stick after the human reaction limit, -1 to 1.
    pub fn turn(&self) -> f64 {
        self.turn.turn
    }

    /// How far the skis are set in a wedge, 0 to 1.
    pub fn wedge(&self) -> f64 {
        self.brakes.wedge
    }

    /// Wanted lean, rad.
    pub fn lean(&self) -> f64 {
        self.lean.want
    }

    /// Wanted edge angle, rad.
    pub fn edge(&self) -> f64 {
        self.edges.edge
    }

    /// Wanted angle of the skis to the direction of travel, rad.
    pub fn skid(&self) -> f64 {
        self.steering.skid
    }

    /// Push of the snow on the dragged pole, N. Positive on the right hand's.
    pub fn pole(&self) -> f64 {
        self.steering.pole
    }

    /// The flight under way, for tricks.
    pub(crate) fn air(&self) -> Option<Air> {
        (self.flight.air > 0.0).then_some(Air {
            time: self.flight.air,
            left: self.flight.left + self.flight.later,
            up: self.sense.square,
            wall: None,
        })
    }
}

impl Controller {
    /// One tick: from the sticks and the snow to what the muscles should do.
    pub fn drive(
        &mut self,
        s: &Skier,
        input: &InputFrame,
        grind: &Grind,
        terrain: &dyn Terrain,
        dt: f64,
    ) -> Drive {
        let first = self
            .senses
            .step(&mut self.sense, &mut self.flight, s, terrain, dt);
        let f = &self.sense;

        // What the player wants, and what the snow lets them have.
        let asked = self.sticks.step(s, f, input, grind.touching(), dt);
        let skidding = self.brakes.drift;
        let meant = self
            .turn
            .step(s, f, &asked, input.side(), skidding, terrain, dt);
        let slowing = self.brakes.step(s, f, &asked, &meant, dt);
        let length = self.reach.step(s, f, &asked, &slowing, dt);
        let push = push::push(
            &mut self.course,
            s,
            f,
            &asked,
            &meant,
            &slowing,
            &length,
            dt,
        );

        // How the body and the skis get there.
        let loaded = self.load.loaded(f);
        let lean = self.lean.step(s, f, &meant, &slowing, &push, first, dt);
        let balance = self
            .height
            .step(s, f, &length, &push, &lean, loaded, first, dt);
        let edging = self
            .edges
            .step(s, f, &meant, &slowing, &push, &lean, &balance, first, dt);
        let landing = Landing::step(&mut self.flight, s, f, dt);
        let poles = !input.buttons.has(Buttons::NO_POLES);
        let heading = self.steering.step(
            s,
            f,
            &self.flight,
            &asked,
            &meant,
            &slowing,
            &push,
            &lean,
            &edging,
            poles,
            dt,
        );
        let held = self.posture.step(
            s,
            f,
            &self.flight,
            asked.stance,
            self.load.hip,
            &meant,
            &slowing,
            &length,
            &push,
            &lean,
            &edging,
            &heading,
            first,
            dt,
        );

        // Forces and torques of the legs.
        let legs = Legs::of(s);
        let along = self.fore.step(
            s,
            f,
            asked.stance,
            meant.turn,
            &slowing,
            &push,
            &lean,
            &edging,
            &heading,
            &held,
            dt,
        );
        let lift = lift::lift(
            s,
            f,
            &self.flight,
            &landing,
            &legs,
            push.weight,
            asked.legs.pop,
            &lean,
            &balance,
            &edging,
        );
        let mut force =
            f.right * (balance.sideways * lift.up) + f.normal * lift.up + f.heading * along.push;
        force *= (s.upper.mass + s.pelvis.mass) * f.ground();
        let twist = self.ankles.step(
            s,
            f,
            grind,
            &asked,
            meant.turn,
            &slowing,
            &lean,
            &edging,
            &legs,
            heading.steer,
            held.upper + held.pelvis,
            dt,
        );
        let inner = ankles::apart(s, f, lean.now, &slowing.wedge);
        let shared = self.load.step(
            s,
            f,
            asked.pressure,
            &slowing,
            push.pivot,
            &balance,
            &heading,
            &held,
            legs.axis,
            inner,
            loaded,
            force,
            twist.torque,
            dt,
        );
        // Each leg also resists its own foot bouncing, whatever the other does.
        let each = s.tune.leg_each;
        let bounce = clamp(0.5 * (legs.rate[0] - legs.rate[1]) * each, -each, each) * f.ground();
        let mut out = Drive {
            force: [
                shared.force * shared.shares[0] + inner[0] - legs.axis[0] * bounce,
                shared.force * shared.shares[1] + inner[1] + legs.axis[1] * bounce,
            ],
            torque: shared.torque,
            // The pelvis gets the turning it needs and the waist hands the rest to the
            // heavy upper body. The other way round, a small error spins the light
            // pelvis right round.
            pelvis: held.pelvis,
            grounded: f.ground(),
            plan: plan(
                s, f, &meant, &slowing, &lean, &balance, &edging, &landing, &heading, &held,
                &along, &lift,
            ),
            pole: heading.pole,
            parallel: ankles::parallel(s, f, slowing.wedge.toes_in),
            heading: f.heading,
            tuck: slowing.tuck,
        };
        hang::hang(s, f, &length, &held, &legs, &mut out);
        hang::level(s, f, &slowing, &mut out);
        hang::stride(s, f, &mut out);
        unwind(s, f, shared.arm, twist.yaw, legs.axis, &mut out);
        out
    }
}

/// What the hidden hand helps with, so that the body and the skis go where the steps meant
/// them to.
fn plan(
    s: &Skier,
    f: &Sense,
    meant: &Meant,
    slowing: &Slowing,
    lean: &Leaning,
    balance: &Balance,
    edging: &Edging,
    landing: &Landing,
    heading: &Heading,
    held: &Held,
    along: &Along,
    lift: &Lift,
) -> Plan {
    let fore = s.tune.fore_rate * clamp(along.off, -0.25, 0.25);
    // Winding up, or before the body has come up, the skis have to wait for it.
    let waits = fmax(fmax(edging.winding, heading.first_up), 1.0 - heading.follow);
    let across = f.travel.cross(f.normal).normalize_or_zero();
    Plan {
        sway: [balance.sway, lerp(f.offset_rate.y, fore, held.balance)],
        upper: held.upper,
        skid: lerp(heading.skid + heading.point, f.skid, waits),
        yaw_rate: lerp(heading.rate, f.yaw_rate, edging.winding),
        // Below walking speed, holding a stop means standing across
        // the hill, not stepping through another complete turn.
        turn: meant.turn * (1.0 - slowing.meant),
        guide: heading.guide + landing.fall,
        // Square to the path, so that it adds no speed.
        lift: lift.helped + across * (edging.carried * f.ground()),
        brace: lift.brace,
        lean: [lean.led, lean.pace],
    }
}

/// A side force ahead of or behind the body turns it, and so does
/// pressing the boots forward on leaning legs. The legs twist the skis
/// against that, or the skier would slowly wind up.
fn unwind(s: &Skier, f: &Sense, arm: [DVec3; 2], yaw: [f64; 2], axis: [DVec3; 2], out: &mut Drive) {
    let most = s.tune.twist;
    // Everything the legs pass to the body, as a turning force.
    let passed =
        arm[0].cross(out.force[0]) + arm[1].cross(out.force[1]) - out.torque[0] - out.torque[1];
    let winding = (passed.dot(f.normal) - yaw[0] - yaw[1]) * f.ground();
    for i in 0..2 {
        let to = clamp(yaw[i] - 0.5 * winding, -most, most);
        out.torque[i] -= axis[i] * (to - yaw[i]);
    }
}
