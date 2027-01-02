//! Map the sticks and triggers into the skier's balance and trick inputs. Keep
//! gestures here, upstream of the 1 kHz recording.
//!
//! In Advanced the right thumb swings the skis into a slide on snow.
use firn_sim::{
    math::smoothstep,
    skier::{Pop, PopTuning, TrickTuning},
};
use glam::DVec2;

/// All axes after the player's deadzone. Same signs as InputFrame.
#[derive(Clone, Copy, Default)]
pub(super) struct Axes {
    pub turn: f64,
    pub stance: f64,
    pub go: f64,
    pub brake: f64,
    pub body: DVec2,
    /// The sideways part of `body` points the skis across the path.
    pub slide: bool,
}

// On a circular stick the per-axis deadzone leaves a full diagonal
// barely above the trick threshold. Give the weaker axis a little more
// travel near a firm diagonal, leaving trim and single-axis throws alone.
fn trick_stick(stick: DVec2) -> DVec2 {
    let axes = stick.abs();
    let high = axes.max_element();
    let low = axes.min_element();
    if high <= 0.6 || low <= 0.52 * high {
        return stick;
    }
    let amount = smoothstep(0.76, 0.91, stick.length()) * smoothstep(0.52, 0.69, low / high);
    let target = (0.84 * high).max(0.63).min(high);
    stick.signum() * axes.lerp(axes.max(DVec2::splat(target)), amount)
}

pub(super) fn classic(aloft: bool, left: DVec2, right: DVec2, [lt, rt]: [f64; 2]) -> Axes {
    let left = if aloft { trick_stick(left) } else { left };
    Axes {
        turn: left.x,
        stance: left.y,
        go: rt,
        brake: lt,
        body: right,
        ..Axes::default()
    }
}

/// The right stick swings the skis, unless it is busy with a pop or a grab.
#[derive(Clone, Copy, Default)]
struct Swing {
    /// Time left in which the thumb may still be on its way to or from a pop, s.
    upright: f64,
    /// Held over from a grab or a look around. It has to come back to the middle first.
    held: bool,
}

impl Swing {
    /// Stick travel at which a slide begins.
    const START: f64 = 0.3;
    /// The same around a crouch or a pop, where a thumb seldom moves straight.
    const CROOKED: f64 = 0.6;

    /// How far the skis should swing, -1 to 1. More sideways than up or down, and the
    /// further the more.
    fn read(&mut self, stick: DVec2, aloft: bool, looking: bool, dt: f64) -> f64 {
        let pop = PopTuning::default();
        self.upright = if stick.y.abs() > pop.stick[0] {
            pop.flick[1]
        } else {
            (self.upright - dt).max(0.)
        };
        self.held = aloft || looking || self.held && stick.x.abs() > 0.1;
        if self.held {
            return 0.;
        }
        let start = if self.upright > 0. {
            Self::CROOKED
        } else {
            Self::START
        };
        let start = start.max(stick.y.abs());
        let far = ((stick.x.abs() - start) / (1. - start).max(0.01)).clamp(0., 1.);
        stick.x.signum() * far * (0.6 + 0.4 * far)
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Advanced {
    entering: f64,
    launch: DVec2,
    preload: Pop,
    popped: f64,
    swing: Swing,
}

impl Advanced {
    #[allow(clippy::too_many_arguments)]
    pub fn map(
        &mut self,
        aloft: bool,
        mut left: DVec2,
        right: DVec2,
        [lt, rt]: [f64; 2],
        stop: bool,
        looking: bool,
        dt: f64,
    ) -> Axes {
        let mut axes = Axes {
            go: rt,
            brake: if stop {
                1.
            } else if aloft {
                0.
            } else {
                lt
            },
            body: right,
            ..Default::default()
        };
        // A ski can brush the lip again for one sample. Keep the flick
        // window across light contact, even if the first lift was brief.
        let dt = dt.clamp(0., 0.05);
        let trick = TrickTuning::default();
        self.preload
            .step(&PopTuning::default(), right.y, !aloft, dt);
        self.popped = if self.preload.begun() {
            trick.wound
        } else {
            (self.popped - dt).max(0.)
        };
        let swing = self.swing.read(right, aloft, looking, dt);
        if aloft {
            // Carrying an edge over a lip isn't a windup. A fresh push on
            // either axis still works, even reversing between samples.
            for i in 0..2 {
                if self.launch[i].abs() < 0.17
                    || left[i].abs() < 0.17
                    || left[i] * self.launch[i] < 0.
                {
                    self.launch[i] = 0.;
                } else {
                    left[i] = 0.;
                }
            }
            [axes.turn, axes.stance] = trick_stick(left).to_array();
            self.entering = 0.;
            return axes;
        }

        [axes.turn, axes.stance] = left.to_array();
        axes.body.x = swing;
        axes.slide = swing != 0.;
        if stop {
            // In a turn, let the skis pivot out of the carve before
            // biting again. A brake from straight keeps the ordinary wedge
            // and hard stop. Hold the entry direction until release.
            let sweep = left.x * smoothstep(0.12, 0.36, self.entering * left.x);
            if sweep.abs() > swing.abs() {
                axes.body.x = sweep;
                axes.slide = true;
            }
            self.launch = DVec2::ZERO;
            return axes;
        }

        self.entering = left.x;
        // A turn carried across the lip is not a fresh spin request.
        self.launch = DVec2::ZERO;
        if lt > 0.1 {
            self.launch = left;
            // The solver can leave the snow before the next pad sample.
            // Keep a braking turn below the windup and grab thresholds
            // during a pop.
            if self.popped > 0. {
                let limit = trick.push[0] - 0.01;
                axes.turn = axes.turn.clamp(-limit, limit);
                axes.stance = axes.stance.clamp(-limit, limit);
            }
        }
        axes
    }
}
