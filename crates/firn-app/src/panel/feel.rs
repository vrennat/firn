//! Temporary solo overrides for private playtests. Keep the recorded tuning,
//! advanced edits, and the terrain's own adjustments intact between ticks.
use firn_sim::skier::SkierTuning;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Feel {
    carve: u16,
    slide: u16,
    snap: u16,
    air: u16,
    ridge: u16,
}

impl Default for Feel {
    fn default() -> Self {
        Self {
            carve: 100,
            slide: 100,
            snap: 100,
            air: 100,
            ridge: 100,
        }
    }
}

pub(crate) struct Original {
    turn: f64,
    slide: f64,
    snap: f64,
    speed: f64,
    strength: f64,
    edge: f64,
}

impl Original {
    pub(crate) fn restore(self, t: &mut SkierTuning) {
        t.turn_rate = self.turn;
        t.slide_amount = self.slide;
        t.tricks.reach_hard[0] = self.snap;
        t.pop.speed = self.speed;
        t.pop.strength = self.strength;
        t.edge_rate = self.edge;
    }
}

impl Feel {
    pub(crate) fn apply(self, t: &mut SkierTuning, ridge: bool) -> Original {
        let original = Original {
            turn: t.turn_rate,
            slide: t.slide_amount,
            snap: t.tricks.reach_hard[0],
            speed: t.pop.speed,
            strength: t.pop.strength,
            edge: t.edge_rate,
        };
        let scale = |value: u16| f64::from(value) / 100.;
        t.turn_rate *= scale(self.carve);
        t.slide_amount *= scale(self.slide);
        // Limit the last correction, never divide by a zero reach distance.
        t.tricks.reach_hard[0] *= scale(self.snap);
        t.pop.strength *= scale(self.air);
        t.pop.speed *= scale(self.air);
        if ridge {
            t.edge_rate *= scale(self.ridge);
            t.turn_rate *= scale(self.ridge);
        }
        original
    }

    pub(crate) fn report(self) -> String {
        format!(
            "Firn {} | Carve response {}% | Slide amount {}% | Spin snap {}% | Air time (pop) {}% | Afterglow handling {}%",
            *crate::version::SCREEN_LABEL,
            self.carve,
            self.slide,
            self.snap,
            self.air,
            self.ridge
        )
    }

    pub(crate) fn value(&mut self, control: Adjustment) -> &mut u16 {
        match control {
            Adjustment::Carve => &mut self.carve,
            Adjustment::Slide => &mut self.slide,
            Adjustment::Snap => &mut self.snap,
            Adjustment::Pop => &mut self.air,
            Adjustment::Ridge => &mut self.ridge,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Adjustment {
    Carve,
    Slide,
    Snap,
    Pop,
    Ridge,
}

impl Adjustment {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Carve => "Carve response",
            Self::Slide => "Slide amount",
            Self::Snap => "Spin snap",
            Self::Pop => "Air time",
            Self::Ridge => "Afterglow handling",
        }
    }

    pub(crate) fn help(self) -> &'static str {
        match self {
            Self::Carve => "Raise this for quicker turns when you put weight on a ski.",
            Self::Slide => "Advanced. How far the right stick swings the skis across your line.",
            Self::Snap => {
                "Lower this to reduce the last turn toward a landing. Zero removes that correction."
            }
            Self::Pop => {
                "Raise this for a stronger jump and more time in the air. Gravity stays the same."
            }
            Self::Ridge => "Change how quickly the skis edge and turn on an Afterglow descent.",
        }
    }

    pub(crate) fn range(self) -> (f32, f32) {
        match self {
            Self::Carve | Self::Ridge => (0.5, 1.5),
            Self::Slide => (0., 1.5),
            Self::Snap => (0., 1.5),
            Self::Pop => (0.7, 1.3),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ride::Ride;
    use firn_sim::{input::InputFrame, test_hill::Lane};

    #[test]
    fn private_feel_scales_the_existing_tune_and_restores_it_exactly() {
        let mut t = SkierTuning {
            turn_rate: 7.5,
            ..Default::default()
        };
        let base = t.clone();
        let feel = Feel {
            carve: 120,
            slide: 75,
            snap: 0,
            air: 110,
            ridge: 50,
        };
        for ridge in [false, true] {
            let old = feel.apply(&mut t, ridge);
            assert_eq!(t.turn_rate, if ridge { 4.5 } else { 9.0 });
            assert_eq!(t.slide_amount, base.slide_amount * 0.75);
            assert_eq!(t.edge_rate, base.edge_rate * if ridge { 0.5 } else { 1. });
            assert_eq!(t.tricks.reach_hard[0], 0.);
            assert_eq!(t.tricks.reach_hard[1], base.tricks.reach_hard[1]);
            assert!(t.pop.speed > base.pop.speed && t.pop.strength > base.pop.strength);
            old.restore(&mut t);
            assert_eq!(t, base);
        }
        let text = feel.report();
        for value in [
            "Carve response 120%",
            "Slide amount 75%",
            "Spin snap 0%",
            "Air time (pop) 110%",
            "Afterglow handling 50%",
        ] {
            assert!(text.contains(value));
        }
    }

    #[test]
    fn private_feel_changes_live_turns_but_leaves_recorded_inputs_repeatable() {
        let drive = |carve, recording| {
            let mut ride = Ride::real_test_hill(
                Lane::Groomed,
                Default::default(),
                Default::default(),
                Default::default(),
            );
            if recording {
                ride.start_recording(None);
            }
            for _ in 0..20 {
                ride.advance(0.025, InputFrame::default());
            }
            let start = ride.start().0;
            ride.feel.carve = carve;
            let input = InputFrame::from_axes(0.8, 0., 0., 0., Default::default());
            for _ in 0..6 {
                ride.advance(0.025, input);
            }
            assert_eq!(ride.start().0, start);
            assert_eq!(
                ride.sim().unwrap().skier.tune.turn_rate,
                SkierTuning::default().turn_rate
            );
            ride.snapshot().clone()
        };
        assert_ne!(drive(50, false), drive(150, false));
        assert_eq!(drive(50, true), drive(150, true));
    }
}
