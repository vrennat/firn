//! Wet clothes: the lake soaks them, and on the shore they dry slowly.
use firn_sim::math::smoothstep;
use glam::Vec4;

/// How long cloth takes to soak through under water, s.
const SOAK: f64 = 0.25;
/// How long wet clothes take to dry to a third, s.
const DRY: f64 = 50.;

/// Hips and legs, then chest and arms, 0 to 1.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Wet {
    parts: [f64; 2],
    swimming: bool,
}

impl Wet {
    /// `deep`: how far hips and chest are under water, m, where there is a lake.
    pub fn step(&mut self, deep: Option<[f64; 2]>, swimming: bool, dt: f64) {
        self.swimming = swimming && deep.is_some();
        for (i, wet) in self.parts.iter_mut().enumerate() {
            *wet *= (-dt / DRY).exp();
            if let Some(deep) = deep {
                let under = smoothstep(0., 0.12, deep[i]);
                *wet += (1. - *wet) * (1. - (-dt / SOAK * under).exp());
            }
        }
    }

    /// A new run begins in dry clothes. Whoever is set on the shore out of the lake
    /// keeps the wet ones.
    pub fn new_run(&mut self) {
        if !self.swimming {
            *self = Self::default();
        }
    }

    pub fn shown(&self) -> Vec4 {
        let [low, high] = self.parts.map(|wet| wet as f32);
        Vec4::new(low, high, 0., 0.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clothes_stay_wet_on_the_shore_and_dry_slowly() {
        for fps in [30., 240.] {
            let mut wet = Wet::default();
            for _ in 0..fps as usize {
                wet.step(Some([0.5, 0.3]), true, 1. / fps);
            }
            // The body comes up again and floats before it is brought ashore.
            wet.step(Some([-0.1, -0.1]), true, 1. / fps);
            wet.new_run();
            let on_shore = wet.shown();
            assert!(on_shore.x > 0.9 && on_shore.y > 0.9, "{fps}: {on_shore}");
            for _ in 0..(20. * fps) as usize {
                wet.step(None, false, 1. / fps);
            }
            let later = wet.shown().y / on_shore.y;
            assert!((0.6..0.75).contains(&later), "{fps}: {later}");
            wet.new_run();
            assert_eq!(wet.shown(), Vec4::ZERO);
        }
    }

    #[test]
    fn wading_wets_the_legs_alone() {
        let mut wet = Wet::default();
        for _ in 0..60 {
            wet.step(Some([0.2, -0.3]), true, 1. / 60.);
        }
        let shown = wet.shown();
        assert!(shown.x > 0.9 && shown.y == 0., "{shown}");
    }
}
