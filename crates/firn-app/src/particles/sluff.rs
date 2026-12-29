//! Small rolls off a cut edge or a dragging limb. These are the moving
//! skin of the existing track. They neither dig another trench nor pull
//! on the skier as a full powder release would.
use firn_sim::{
    math::smoothstep,
    snow::{BODY, FINGERS, SLUFF, SkiMark, SurfaceKind},
    terrain::Terrain,
};
use glam::{DVec3, Vec4};

// One patch per interval. Even the last cut in an interval settles
// before its slot is needed again. Use print time, never frame count.
const INTERVAL: f32 = 0.16;
const LIFE: f32 = INTERVAL * (FINGERS - 1) as f32;

#[derive(Default)]
pub(super) struct Wake {
    rolls: [Option<Roll>; FINGERS],
    time: f32,
}

struct Roll {
    start: f32,
    position: DVec3,
    velocity: DVec3,
    load: f32,
}

impl Wake {
    pub(super) fn fronts<'a>(
        &mut self,
        hill: &dyn Terrain,
        eye: DVec3,
        time: f64,
        marks: impl Iterator<Item = (&'a SkiMark, f32)>,
    ) -> [[Vec4; 2]; FINGERS] {
        let now = time as f32;
        if now < self.time {
            self.rolls = Default::default();
        }
        self.time = now;
        for (m, start) in marks {
            // A seek must also see the first cut of the oldest interval,
            // even if that cut has already settled.
            if now - start >= LIFE + INTERVAL {
                continue;
            }
            let interval = (start / INTERVAL) as usize;
            let slot = &mut self.rolls[interval % FINGERS];
            if slot
                .as_ref()
                .is_some_and(|r| (r.start / INTERVAL) as usize == interval)
            {
                continue;
            }
            let depth = m.depth[0].max(m.depth[1]);
            if !depth.is_finite() || depth <= 0. {
                continue;
            }
            // A ski reports cross-edge speed and pressure. A body mark
            // reports actual slide speed but has no pressure channel.
            let speed = f64::from(m.slip.abs());
            let bite = match m.ski {
                0 | 1 => {
                    let loaded = smoothstep(1000., 6000., m.pressure.into());
                    let cut = smoothstep(1.5, 8., speed);
                    let impact = smoothstep(9000., 20000., m.pressure.into())
                        * smoothstep(0.004, 0.025, depth.into());
                    (loaded * cut).max(impact)
                }
                BODY..SLUFF => smoothstep(2., 14., speed),
                _ => continue,
            };
            if !bite.is_finite() || bite < 0.12 {
                continue;
            }
            // Keep even an empty result to bound terrain queries on ice.
            *slot = Some(Roll::release(hill, m.position, start, bite));
        }
        self.rolls
            .each_ref()
            .map(|slot| slot.as_ref().map_or([Vec4::ZERO; 2], |r| r.at(eye, now)))
    }
}

impl Roll {
    fn release(hill: &dyn Terrain, p: DVec3, start: f32, bite: f64) -> Self {
        use SurfaceKind::{Crust, Hoar, Powder};
        let n = hill.surface(p.x, p.z).normal();
        // Fade in from 30 to 39 degrees. A broken crust sheds a thinner
        // skin than fresh snow. Ice, groomers and slush stay quiet.
        let steep = 1. - smoothstep(0.777, 0.866, n.y);
        let mut load = 0.;
        if steep > 0. {
            let snow = hill.appearance(p.x, p.z);
            let loose = snow.weight(Powder) + snow.weight(Hoar) + 0.58 * snow.weight(Crust);
            let dry = 1. - smoothstep(0., 0.12, snow.wetness.into());
            let cover = smoothstep(0.02, 0.08, snow.depth.into());
            load = 3.2 * loose * (dry * cover * steep * bite) as f32;
        }
        let down = (-DVec3::Y).reject_from(n).normalize_or_zero();
        Self {
            start,
            position: p,
            velocity: down * (2. + 2. * steep + 2. * bite),
            load,
        }
    }

    fn at(&self, eye: DVec3, now: f32) -> [Vec4; 2] {
        let age = now - self.start;
        if !self.load.is_finite() || self.load < 0.06 || !(0.0..LIFE).contains(&age) {
            return [Vec4::ZERO; 2];
        }
        // Constant braking over a short runout. The existing front and
        // roller shaders sample the actual bed under every vertex.
        let t = f64::from(age / LIFE);
        let p = self.position + self.velocity * (f64::from(age) * (1. - 0.5 * t));
        let near = 1. - smoothstep(18. * 18., 28. * 28., p.distance_squared(eye));
        let height = near * smoothstep(0., 0.10, t) * (1. - smoothstep(0.26, 1., t));
        // loadScale in particles.wgsl takes the cube root of this value.
        let load = self.load * (height * height * height) as f32;
        [
            (p - eye).as_vec3().extend(load),
            // The last component marks a shallow roll for both the bank
            // and its rolling grains. A full release leaves it at zero.
            (self.velocity * (1. - t)).as_vec3().extend(1.),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trails::PrintTimes;
    use firn_sim::{snow::SnowPreset::*, test_hill::Plane};

    fn cut() -> SkiMark {
        SkiMark {
            along: DVec3::X,
            pressure: 7000.,
            slip: -8.,
            depth: [0.003, 0.],
            ..Default::default()
        }
    }

    fn front(hill: &Plane, mark: SkiMark, time: f64) -> [Vec4; 2] {
        Wake::default().fronts(hill, DVec3::ZERO, time, [(&mark, 0.)].into_iter())[0]
    }

    #[test]
    fn a_crosshill_cut_runs_down_the_bed_then_settles() {
        let hill = Plane::preset(38., Crust);
        let [early, fast] = front(&hill, cut(), 0.06);
        let [late, slow] = front(&hill, cut(), 0.22);
        assert!(early.w > late.w && late.w > 0.);
        assert!(late.z > early.z && early.z > 0. && late.x == 0.);
        assert!((late.y as f64 - hill.height(0., late.z.into())).abs() < 1e-5);
        assert!(fast.z > slow.z && slow.z > 0.);
        assert_eq!((fast.w, slow.w), (1., 1.));
        assert_eq!(front(&hill, cut(), 0.4), [Vec4::ZERO; 2]);
    }

    #[test]
    fn steep_dry_snow_responds_to_load_and_slide_speed() {
        let load = |slope, preset, m| front(&Plane::preset(slope, preset), m, 0.06)[0].w;
        let slide = SkiMark {
            ski: BODY,
            pressure: 0.,
            slip: 20.,
            ..cut()
        };
        let landing = SkiMark {
            slip: 0.,
            pressure: 22000.,
            depth: [0.03; 2],
            ..cut()
        };
        let crust = load(36., Crust, slide);
        assert!(crust > 0. && crust < load(36., ColdPowder, slide));
        assert!(crust > load(36., Crust, SkiMark { slip: 8., ..slide }));
        assert!(load(36., Crust, landing) > 0.);
        assert_eq!(load(36., Crust, SkiMark { slip: 0.1, ..cut() }), 0.);
        let unloaded = SkiMark {
            pressure: 0.,
            ..cut()
        };
        let runnel = SkiMark {
            ski: SLUFF,
            ..slide
        };
        assert_eq!(load(36., Crust, unloaded), 0.);
        assert_eq!(load(36., Crust, runnel), 0.);
        assert_eq!(load(12., ColdPowder, slide), 0.);
        for preset in [Ice, FirmGroomed, Slush] {
            assert_eq!(load(40., preset, slide), 0.);
        }
    }

    #[test]
    fn seeking_and_drawing_in_steps_select_the_same_cuts() {
        let hill = Plane::preset(39., Crust);
        let eye = DVec3::ZERO;
        let marks = [cut(); 4];
        let mut times = PrintTimes::default();
        let mut live = Wake::default();
        for (m, t) in marks.iter().zip([0., 0.14, 0.18, 0.33]) {
            times.push(t);
            live.fronts(&hill, eye, t, [(m, t as f32)].into_iter());
        }
        let still = live.fronts(&hill, eye, 0.4, std::iter::empty());
        assert_eq!(still[0], [Vec4::ZERO; 2]);
        assert!(still[1][0].w > 0. && still[2][0].w > 0.);
        assert_eq!(
            still,
            Wake::default().fronts(&hill, eye, 0.4, times.timed(&marks))
        );
        assert_eq!(still, live.fronts(&hill, eye, 0.4, std::iter::empty()));
        assert_eq!(
            live.fronts(&hill, eye, 0.2, std::iter::empty()),
            [[Vec4::ZERO; 2]; FINGERS]
        );
    }
}
