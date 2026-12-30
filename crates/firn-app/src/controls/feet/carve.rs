//! Left stick picks the line. The left trigger puts weight into that turn
//! without asking the skier to slow down. The right thumb is free to pop.

use super::{Axes, trick_stick};
use firn_sim::{
    math::smoothstep,
    skier::{Pop, PopTuning, TrickTuning},
};
use glam::DVec2;

#[derive(Clone, Copy, Default)]
pub(super) struct Carve {
    entering: f64,
    launch: DVec2,
    preload: Pop,
    popped: f64,
}

impl Carve {
    pub fn map(
        &mut self,
        aloft: bool,
        mut left: DVec2,
        right: DVec2,
        [lt, rt]: [f64; 2],
        stop: bool,
        dt: f64,
    ) -> Axes {
        let mut axes = Axes {
            go: rt,
            brake: f64::from(stop),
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
        if stop {
            // In a loaded turn, let the skis pivot out of the carve before
            // biting again. A brake from straight keeps the ordinary wedge
            // and hard stop. Hold the entry direction until release.
            let sweep = smoothstep(0.12, 0.36, self.entering * left.x);
            if sweep > 0. {
                axes.body.x = left.x * sweep;
                axes.slide = true;
            }
            self.launch = DVec2::ZERO;
            return axes;
        }

        self.entering = left.x;
        let lean = lt * left.x;
        // Give small turns some bite before the hips have moved far enough
        // to deepen the arc.
        axes.turn += 0.4 * lean * (1. - left.x.abs());
        axes.pressure = -0.55 * lean;
        let mut reach = 1.;
        self.launch = DVec2::ZERO;
        if lt > 0.1 {
            self.launch = left;
            // The solver can leave the snow before the next pad sample.
            // Keep a loaded carve below the windup and grab thresholds
            // during a pop. The player's own reach still works in full.
            if self.popped > 0. {
                let limit = trick.push[0] - 0.01;
                axes.turn = axes.turn.clamp(-limit, limit);
                axes.stance = axes.stance.clamp(-limit, limit);
                reach = trick.grab.stick[0] - 0.01;
            }
        }
        axes.body.x += lean * (reach - right.x.abs()).max(0.);
        axes
    }
}
