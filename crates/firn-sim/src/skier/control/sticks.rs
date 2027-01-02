//! Reading the thumbs and fingers: what the player asks for, before the snow or the
//! balance has a say. A rail or a curved wall takes the steering stick over. A tuck, a
//! brake and a pop are only wishes here. `slowing`, `length` and `force` decide what
//! comes of them.

use super::{Sense, ease};
use crate::input::{Buttons, InputFrame};
use crate::math::{fabs, fmax, fmin, lerp, smoothstep};
use crate::skier::flight::Held;
use crate::skier::pop::{Legs, Pop};
use crate::skier::{Skier, SkierTuning};

/// With a separate pivot gesture, the thumb controls how far the skis
/// swing across the path. The brake trigger sets the edge. This is
/// a request to the balance controller, so a loaded ski still has to
/// come flat before it can turn, and deep snow still limits the swing.
pub(super) struct Slide {
    pub turn: f64,
    pub brake: f64,
    pub sweep: f64,
    pub edge: f64,
    pub slash: f64,
}

impl Slide {
    fn read(input: &InputFrame, free: bool, f: &Sense, t: &SkierTuning) -> Self {
        let steer = input.steer();
        let slow = input.slow();
        let aim = (input.slide() * t.slide_amount).clamp(-1., 1.);
        if !free || aim == 0.0 {
            return Self {
                turn: steer,
                brake: slow,
                sweep: 0.,
                edge: 1.,
                slash: 1.,
            };
        }
        // Blend through the first third of the stick so a small check
        // during a hard carve need not point the skis straight ahead first.
        let sweep = smoothstep(0., 0.32, fabs(aim));
        // The steering thumb can still trim the line with the tails out.
        // Turning into the slide no longer sets the edge as well.
        let turn = lerp(steer, (aim + 0.22 * steer).clamp(-1., 1.), sweep);
        let release = fmin(sweep, fabs(aim) / fmax(0.01, fabs(turn)));
        // Keep a little edge even in a loose slide. Applying the full
        // pressure before the skis have turned would lock them in the
        // original carve. Measure progress against the shorter arc in powder.
        let reach = lerp(1., t.slash, fmax(f.deep, f.soft));
        let angle = fmax(0.18, t.skid[1] * fabs(aim) * reach);
        let across = smoothstep(0.10, 0.70, f.skid * aim.signum() / angle);
        Self {
            turn,
            brake: fmax(slow, release),
            sweep,
            edge: lerp(1., 0.26 + 0.74 * slow * across, sweep),
            slash: lerp(1., 0.74 + 0.26 * slow, sweep),
        }
    }
}

/// What the sticks and triggers ask for in this tick.
pub(super) struct Asked {
    /// Where to steer, -1 to 1, to the right of the way the boots point.
    pub stick: f64,
    pub slide: Slide,
    /// The sticks steer the skis: no rail, curved wall or pivot does.
    pub free: bool,
    /// 1 with both feet planted for moving weight between them, 0 in the air, on a
    /// rail and while skating.
    pub footing: f64,
    /// Extra share of support on the right foot, as far as the footing goes.
    pub pressure: f64,
    pub legs: Legs,
    /// Lean on the front of the skis, -1 to 1.
    pub stance: f64,
    pub tuck: f64,
    /// How hard to brake.
    pub slow: f64,
}

impl Asked {
    /// Crouching for a jump or pushing off for one, 0 to 1. The skier needs two
    /// planted edges for that, even when winding across the fall line.
    pub fn setting_jump(&self) -> f64 {
        fmax(self.legs.crouch, self.legs.pop)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Sticks {
    /// The right stick: 1 draws the knees up, -1 stretches out, and to the right.
    /// In the air only the drawn skier looks at it.
    pub draw: f64,
    pub side: f64,
    pub stance: f64,
    pub pop: Pop,
    foot_pressure: f64,
    held: Held,
}

impl Sticks {
    pub fn step(&mut self, s: &Skier, f: &Sense, input: &InputFrame, rail: bool, dt: f64) -> Asked {
        let t = &s.tune;
        let ground = f.ground();
        // Ski edges and lean live in the boot frame. Heading corrections,
        // skid and the stick belong to the direction of travel.
        let direction = s.tricks.direction();
        let free = s.ride.stick.is_none() && !rail && !s.tricks.pivoting();
        let slide = Slide::read(input, free, f, t);
        let stick = s.ride.stick.unwrap_or(slide.turn * direction);
        // Pressure transfers through the hips. Ease it at the solver clock so
        // replays need only the inputs.
        let footing = if free {
            ground * (1.0 - s.skate.share)
        } else {
            0.0
        };
        let pressure = if input.buttons.has(Buttons::LOAD) {
            0.
        } else {
            input.pressure()
        };
        self.foot_pressure += (0.18 * pressure - self.foot_pressure) * (dt / 0.075).min(1.);
        let legs = self.pop.step(&t.pop, input.body(), ground >= 0.5, dt);
        let tuck = if input.buttons.has(Buttons::TUCK) {
            fmax(input.go(), -input.body())
        } else {
            input.go()
        };
        let slow = self.held.step(
            &t.flight,
            slide.brake,
            (ground >= 0.5).then_some(f.speed * direction),
            dt,
        );
        self.stance += (input.stance() - self.stance) * ease(dt, 0.08);
        self.draw = -input.body();
        self.side = input.side();
        Asked {
            stick,
            slide,
            free,
            footing,
            pressure: self.foot_pressure * footing,
            legs,
            stance: self.stance,
            tuck,
            slow,
        }
    }
}
