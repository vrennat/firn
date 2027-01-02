//! Slowing down: a stop on skis swung sideways, a wedge, or a sideslip, and the tuck
//! that is the opposite of all three. It decides how far the skis are swung and how
//! wide the wedge is.
//!
//! Soft snow cuts the swing down to a slash here. `drift` then reaches nearly
//! everything after it: `push` gives up the carve for it, `lean` waits with it, `edge`
//! flattens the skis for it and `steering` swings them. `length` bends the legs for a
//! wedge or a brace.

use super::sticks::Asked;
use super::turn::Meant;
use super::{Sense, ease};
use crate::math::{asin, fabs, fmax, fmin, lerp, sin, smoothstep, sqrt};
use crate::skier::Skier;

/// How the skier slows down now.
pub(super) struct Slowing {
    /// The trigger, for a sideslip: a wedge and a stop that stands on its edges must not
    /// let go of the slope.
    pub slip: f64,
    /// How much the brake shortens the legs, 0 to 1.
    pub bend: f64,
    /// How far the skis are being swung sideways on purpose, 0 to 1, and how far as
    /// deep snow lets them.
    pub meant: f64,
    pub drift: f64,
    /// How much of the stop still waits for the body to come up.
    pub coming_up: f64,
    /// How far the skis have already swung into the turn, rad.
    pub skid_into: f64,
    /// How hard the legs brace on skis that stand sideways, and that on firm snow.
    pub bracing: f64,
    pub hard_skid: f64,
    pub wedge: Wedge,
    pub tuck: f64,
}

/// Skis with the leading ends together.
pub(super) struct Wedge {
    /// How much of one, 0 to 1.
    pub share: f64,
    /// How far each ski turns in, rad.
    pub toes_in: f64,
    /// Width between the feet at full wedge, m.
    pub span: f64,
    /// How far the ankles roll in, 0 to 1.
    pub roll: f64,
}

/// How far the skis swing.
struct Swing {
    drift: f64,
    coming_up: f64,
    skid_into: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::skier) struct Brakes {
    /// How far the skis are being swung sideways on purpose, 0 to 1.
    pub drift: f64,
    /// How far the skis are set in a wedge, 0 to 1.
    pub wedge: f64,
    /// The left trigger is held, and it means a side stop rather than a wedge.
    braking: bool,
    pub sideways: bool,
    /// The same as a smooth share, 0 to 1.
    aside: f64,
    /// 0 while the poles push, back to 1 soon after.
    glide: f64,
}

impl Brakes {
    pub(super) fn step(
        &mut self,
        s: &Skier,
        f: &Sense,
        asked: &Asked,
        meant: &Meant,
        dt: f64,
    ) -> Slowing {
        let t = &s.tune;
        let standing = meant.standing;
        let swing = self.swing(s, f, asked, meant, dt);
        let bend = asked.slow * (1.0 - standing);
        let wedge = self.wedge(s, f, bend, dt);
        // Stay low across the slope. Standing all the way up on skidding
        // edges leaves no travel to take up bumps under the outside boot.
        let bracing =
            self.drift * (1.0 - standing) * smoothstep(0.6, 1.2, t.skid[1] * fabs(meant.turn));
        Slowing {
            // A wedge holds its line. It must not let go of the slope.
            slip: bend * (1.0 - wedge.share),
            bend,
            meant: self.drift,
            drift: swing.drift,
            coming_up: swing.coming_up,
            skid_into: swing.skid_into,
            bracing,
            // In deep snow absorb the load with the legs, but keep the
            // slower lean and edge changes of a powder turn.
            hard_skid: bracing * (1.0 - f.mired()),
            wedge,
            tuck: self.tuck(s, f, asked, meant, dt),
        }
    }

    /// The stop on skis swung sideways.
    fn swing(&mut self, s: &Skier, f: &Sense, asked: &Asked, meant: &Meant, dt: f64) -> Swing {
        let t = &s.tune;
        let (stick, slide, flex) = (asked.stick, &asked.slide, asked.slow);
        let extend = asked.legs.extend;
        let direction = s.tricks.direction();
        // The stick already sets the pivot angle. Let part-travel LT
        // free the skis at ordinary steering angles as well as full lock.
        // One way to stop at a time. A thumb that is not quite steady must not
        // trade a wedge for a side stop and back.
        let [keep, start, change] = t.sideways;
        let bent = fabs(stick);
        self.sideways = flex > 0.02
            && (slide.sweep > 0.0
                || match self.braking {
                    false => bent > start || fabs(f.skid) > 0.4,
                    true if self.sideways => bent > keep || fabs(f.skid) > 0.3,
                    true => bent > change,
                });
        self.braking = flex > 0.02;
        let to = f64::from(u8::from(self.sideways || !self.braking));
        self.aside += (to - self.aside) * ease(dt, 0.08);
        let pivoting = fmax(slide.sweep, smoothstep(0.0, 0.5, bent)) * self.aside;
        let stopping = flex * pivoting;
        let switch_stop = direction < 0.0
            && asked.free
            && slide.sweep == 0.0
            && slide.brake > 0.0
            && stick * meant.turn > 0.0;
        // Skis swung sideways under a body that leans far over leave it nothing
        // to stand on. Come up first, then swing them.
        let [free, stuck] = t.swing_from;
        let drift = stopping * (1.0 - smoothstep(free, stuck, fabs(f.lean)));
        let skid_into = f.skid * meant.turn.signum() * direction;
        let swung = smoothstep(0.15, 0.45, skid_into);
        // Soft snow grabs skis that swing sideways, and throws the skier. There
        // a hard stop is a slash across the hill instead.
        let mired = f.mired();
        let swung = fmax(swung, fmax(mired, meant.across));
        let kept = fmin(self.drift, swung * pivoting);
        // Hold LT for a stop, or extend onto the same skid with RT.
        // Releasing the triggers lets the edges hook back up.
        let holding = fmin(kept, fmax(stopping, extend));
        self.drift = fmax(drift, lerp(kept, holding, ease(dt, 0.22)));
        // In powder, straightening the skis too early lets the path turn
        // past them. In switch keep the slash until the feet can step round.
        let speed = f.travel.length();
        let reach = smoothstep(1.0, 3.0, speed);
        let reach = if switch_stop {
            lerp(
                reach,
                smoothstep(0.0, fmax(t.steady.slow[0], 0.1), speed),
                stopping,
            )
        } else {
            reach
        };
        let slash = t.slash * reach * slide.slash;
        Swing {
            drift: self.drift * lerp(1.0, slash, mired) * (1.0 - meant.standing),
            coming_up: fmax(stopping - self.drift, 0.0),
            skid_into,
        }
    }

    /// The left trigger alone, with the skis pointed down the hill, is a
    /// wedge. Across the hill it still lets them slip.
    fn wedge(&mut self, s: &Skier, f: &Sense, flex: f64, dt: f64) -> Wedge {
        let t = &s.tune;
        let (h, right) = (f.heading, f.right);
        let direction = s.tricks.direction();
        let level = sqrt(h.y * h.y + right.y * right.y);
        let downhill = smoothstep(0.45, 0.8, (0.05 - h.y * direction) / fmax(level, 0.05));
        // At walking pace the ankles can move sideways faster than the
        // skier travels. Keep a committed wedge through that brief skid.
        // Turning across the hill or asking for a side stop still releases it.
        let keep =
            smoothstep(0.2, 0.6, self.wedge) * (1.0 - smoothstep(0.8, 1.8, f.travel.length()));
        let slip = smoothstep(0.3, 0.6, fabs(f.skid));
        let straight = (1.0 - self.aside) * (1.0 - slip * (1.0 - keep));
        let to = flex * downhill * straight * f.ground();
        self.wedge += (to - self.wedge) * ease(dt, 0.12);
        let wedge = self.wedge;
        let [turned_in, roll] = t.wedge_soft.map(|share| lerp(1.0, share, f.soft));
        // In switch the heels close instead. Keep the inside edges loaded.
        let full_angle = t.wedge[0] * turned_in * direction;
        // Use the width of the leading end, including in switch.
        let shape = &s.skis[0].shape;
        let shovel = 0.5 * shape.length + direction * shape.setback;
        let wide = if direction > 0. {
            shape.wide_tip
        } else {
            -shape.wide_tail
        };
        let room = t.wedge[2].max(2. * shape.half_width(wide) + shape.thickness(wide));
        // Wide tips need a shallower angle for the same leg span.
        let span = 2. * shovel * sin(fabs(full_angle)) + t.wedge[2];
        Wedge {
            share: wedge,
            toes_in: direction * asin(((span - room) / (2. * shovel)).clamp(0., 1.)) * wedge,
            span,
            roll: roll * wedge,
        }
    }

    fn tuck(&mut self, s: &Skier, f: &Sense, asked: &Asked, meant: &Meant, dt: f64) -> f64 {
        let t = &s.tune;
        // Measure the pitch along the skis so traversing a steep face
        // still leaves room to skate. A stroke always takes priority.
        let downhill = smoothstep(0.12, 0.34, -f.heading.y);
        let fast = smoothstep(
            t.tuck_from[0],
            t.tuck_from[1],
            f.speed + t.descent_tuck * downhill,
        );
        // Nobody tucks and pushes with the poles at once.
        self.glide = if s.poling {
            0.0
        } else {
            fmin(self.glide + dt / 0.4, 1.0)
        };
        // A bend folds up whoever goes into it crouched, so they stand up for it.
        let open = f64::from(u8::from(!s.ride.on()));
        // Keep the hands in and the hips low through a clean turn. Open
        // back up to skid, brace against a compression or leave the snow.
        let carry = t.carve_tuck
            * f.ground()
            * (1.0 - self.drift)
            * (1.0 - smoothstep(0.08, 0.32, fabs(f.skid)))
            * meant.open
            * f64::from(!meant.bends);
        asked.tuck
            * open
            * (1.0 - fabs(asked.stick) * (1.0 - carry))
            * fast
            * (1.0 - asked.slow)
            * self.glide
    }
}
