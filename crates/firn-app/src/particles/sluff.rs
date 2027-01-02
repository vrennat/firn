//! Ski cuts throw short rolls. A full release follows the three simulated
//! heads, including the cuts and deposits reconstructed on replay.
use firn_sim::{
    math::smoothstep,
    snapshot::{SkierMode, Snapshot},
    snow::{FINGERS, SLUFF, SkiMark, Sluff, SurfaceKind},
    terrain::Terrain,
};
use glam::{DVec3, Vec3Swizzles, Vec4};
use std::collections::VecDeque;

// One patch per interval. Even the last cut in an interval settles
// before its slot is needed again. Use print time, never frame count.
const INTERVAL: f32 = 0.16;
pub(super) const ROLLS: usize = 6;
// Full releases and the visual wake share the same GPU storage.
const _: () = assert!(ROLLS == 6 && FINGERS == 3);

/// Follow the actual path around obstacles. Keep the last few metres of
/// the runnel, including the wider spacing between fan deposits.
#[derive(Default)]
struct Ribbon {
    cuts: VecDeque<DVec3>,
    depth: f32,
}

impl Ribbon {
    fn push(&mut self, mark: &SkiMark) {
        if mark.slip == 0. {
            self.cuts.clear();
            self.depth = 0.;
            return;
        }
        if self.cuts.is_empty() {
            self.depth = mark.depth[0].max(0.);
        }
        // Cuts are at least 12 cm apart. Leave room for the six spills.
        if self.cuts.len() == 64 {
            self.cuts.pop_front();
        }
        self.cuts.push_back(mark.position);
    }

    fn bend(&self, head: DVec3, reach: f64) -> Vec4 {
        let mut last = DVec3::ZERO;
        let mut middle = DVec3::ZERO;
        let mut distance = 0.;
        let length = self
            .cuts
            .front()
            .map_or(0., |p| p.distance(head))
            .min(reach);
        for &cut in self.cuts.iter().rev() {
            let next = cut - head;
            let d = next.length();
            if d <= distance {
                continue;
            }
            let at = |t| last.lerp(next, (t - distance) / (d - distance));
            if distance <= length * 0.5 && d >= length * 0.5 {
                middle = at(length * 0.5);
            }
            if d >= length {
                last = at(length);
                break;
            }
            last = next;
            distance = d;
        }
        (middle.xz().as_vec2(), last.xz().as_vec2()).into()
    }
}

const LIFE: f32 = INTERVAL * (ROLLS - 1) as f32;

#[derive(Default)]
pub(super) struct Wake {
    rolls: [Option<Roll>; ROLLS],
    ribbons: [Ribbon; FINGERS],
    time: f32,
}

struct Roll {
    start: f32,
    position: DVec3,
    velocity: DVec3,
    load: f32,
    face: f64,
}

impl Wake {
    /// Three heads, the torso gap, then three pairs of offsets and
    /// the release depths. All offsets are relative to the moving head.
    pub(super) fn release<'a>(
        &mut self,
        slide: &Sluff,
        s: &Snapshot,
        eye: DVec3,
        marks: impl Iterator<Item = (&'a SkiMark, f32)>,
    ) -> [[Vec4; 2]; ROLLS] {
        if (s.time as f32) < self.time {
            self.ribbons = Default::default();
        }
        self.time = s.time as f32;
        self.rolls = Default::default();
        for (mark, _) in marks {
            if let Some(i) = mark.ski.checked_sub(SLUFF)
                && let Some(ribbon) = self.ribbons.get_mut(usize::from(i))
            {
                ribbon.push(mark);
            }
        }
        let mut banks = [[Vec4::ZERO; 2]; ROLLS];
        for (i, f) in slide.fingers.iter().enumerate() {
            banks[i] = [
                (f.position - eye).as_vec3().extend(f.mass as f32),
                f.velocity.as_vec3().extend(-f.settled()),
            ];
            let ribbon = &self.ribbons[i];
            let load = (ribbon.depth / 0.07).clamp(0., 1.);
            let path = banks[FINGERS + 1..].as_flattened_mut();
            path[i] = ribbon.bend(f.position, 2. + 4. * f64::from(load));
            path[FINGERS][i] = load;
        }
        if s.mode == SkierMode::Crashed {
            banks[FINGERS] = [
                (s.pelvis.p - eye).as_vec3().extend(0.),
                (s.upper.p - eye).as_vec3().extend(1.),
            ];
        }
        banks
    }

    pub(super) fn fronts<'a>(
        &mut self,
        hill: &dyn Terrain,
        eye: DVec3,
        time: f64,
        marks: impl Iterator<Item = (&'a SkiMark, f32)>,
    ) -> [[Vec4; 2]; ROLLS] {
        self.ribbons = Default::default();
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
            let slot = &mut self.rolls[interval % ROLLS];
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
            if m.ski > 1 {
                continue;
            }
            let speed = f64::from(m.slip.abs());
            let loaded = smoothstep(1000., 6000., m.pressure.into());
            let cut = smoothstep(1.5, 8., speed);
            // A straight run can lift a ribbon of snow with very
            // little slip. Both edges must be cutting into the bed.
            let buried = smoothstep(0.018, 0.075, m.depth[0].min(m.depth[1]).into())
                * smoothstep(1000., 3800., m.pressure.into());
            let impact = smoothstep(9000., 20000., m.pressure.into())
                * smoothstep(0.004, 0.025, depth.into());
            let bite = (loaded * cut).max(impact).max(buried);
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
        use SurfaceKind::{Crust, Hoar, Powder, WindPack};
        let n = hill.surface(p.x, p.z).normal();
        // Fade in from 30 to 39 degrees. A broken crust sheds a thinner
        // skin than fresh snow. Ice, groomers and slush stay quiet.
        let steep = 1. - smoothstep(0.777, 0.866, n.y);
        // Wind pack starts to shed at 40 degrees, reaching full strength
        // at 48. The denser, bonded layer stays in place.
        let face = 1. - smoothstep(0.669, 0.766, n.y);
        let mut load = 0.;
        if steep > 0. {
            let snow = hill.appearance(p.x, p.z);
            let skin = face * (1. - smoothstep(320., 400., snow.density.into()));
            let loose = snow.weight(Powder)
                + snow.weight(Hoar)
                + 0.58 * snow.weight(Crust)
                + 0.72 * skin as f32 * snow.weight(WindPack);
            let dry = 1. - smoothstep(0., 0.12, snow.wetness.into());
            let cover = smoothstep(0.02, 0.08, snow.depth.into());
            load = 3.2 * loose * (dry * cover * steep * bite) as f32;
        }
        let down = (-DVec3::Y).reject_from(n).normalize_or_zero();
        Self {
            start,
            position: p,
            velocity: down * (2. + 2. * steep + 2. * bite + 4. * face),
            load,
            face,
        }
    }

    fn at(&self, eye: DVec3, now: f32) -> [Vec4; 2] {
        let age = now - self.start;
        let life = 2. * INTERVAL + (LIFE - 2. * INTERVAL) * self.face as f32;
        if !self.load.is_finite() || self.load < 0.06 || !(0.0..life).contains(&age) {
            return [Vec4::ZERO; 2];
        }
        // Constant braking over a short runout. The existing front and
        // roller shaders sample the actual bed under every vertex.
        let t = f64::from(age / life);
        let p = self.position + self.velocity * (f64::from(age) * (1. - 0.5 * t));
        // A downhill telephoto shot still resolves the cut from across the face.
        let range = 1. + 4.5 * self.face;
        let near = 1.
            - smoothstep(
                18. * 18.,
                28. * 28.,
                p.distance_squared(eye) / (range * range),
            );
        let height = near * smoothstep(0., 0.032, age.into()) * (1. - smoothstep(0.26, 1., t));
        // loadScale in particles.wgsl takes the cube root of this value.
        let load = self.load * (height * height * height) as f32;
        [
            (p - eye).as_vec3().extend(load),
            // A shallow roll starts at one and
            // gains up to one more for the spray on a steep face.
            (self.velocity * (1. - t))
                .as_vec3()
                .extend(1. + self.face as f32),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trails::PrintTimes;
    use firn_sim::{
        snow::{BODY, SLUFF, SnowPreset::*},
        test_hill::Plane,
    };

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
    fn a_release_draws_the_moving_heads_and_reserves_the_torso_gap() {
        let eye = DVec3::new(100., 10., 40.);
        let mut s = Snapshot {
            mode: SkierMode::Crashed,
            ..Default::default()
        };
        s.pelvis.p = eye + DVec3::Z * 4.;
        s.upper.p = s.pelvis.p + DVec3::X * 0.5;
        let mut flow = Sluff::default();
        let f = &mut flow.fingers[1];
        f.position = eye + DVec3::Z * 7.;
        f.velocity = DVec3::Z * 5.;
        f.mass = 8.;
        let banks = Wake::default().release(&flow, &s, eye, std::iter::empty());
        assert_eq!(banks[1][0], Vec4::new(0., 0., 7., 8.));
        assert_eq!(banks[1][1], Vec4::new(0., 0., 5., 0.));
        assert_eq!(banks[FINGERS][0], Vec4::new(0., 0., 4., 0.));
        assert_eq!(banks[FINGERS][1], Vec4::new(0.5, 0., 4., 1.));
        s.mode = SkierMode::Skiing;
        assert_eq!(
            Wake::default().release(&flow, &s, eye, std::iter::empty())[FINGERS],
            [Vec4::ZERO; 2]
        );
    }

    #[test]
    fn a_ribbon_follows_the_cuts_around_a_bend_on_a_seek() {
        let mark = |x, z| SkiMark {
            ski: SLUFF + 2,
            position: DVec3::new(x, 0., z),
            depth: [0.07; 2],
            slip: 5.,
            ..Default::default()
        };
        let marks = [mark(0., -7.), mark(0., -5.), mark(1.8, -2.4), mark(0., 0.)];
        let s = Snapshot::default();
        let mut live = Wake::default();
        let mut flow = Sluff::default();
        flow.fingers[2].mass = 4.;
        for m in &marks {
            flow.fingers[2].position = m.position;
            live.release(&flow, &s, DVec3::ZERO, [(m, 0.)].into_iter());
        }
        let data = live.release(&flow, &s, DVec3::ZERO, std::iter::empty());
        let seek = |marks: &[SkiMark]| {
            Wake::default().release(&flow, &s, DVec3::ZERO, marks.iter().map(|m| (m, 0.)))
        };
        assert_eq!(data, seek(&marks));
        assert_eq!(data[5][0], Vec4::new(1.8, -2.4, 0., -6.));
        assert_eq!(data[5][1].z, 1.);
        let mut lighter = marks;
        lighter[0].depth = [0.035; 2];
        let small = seek(&lighter);
        assert_eq!(small[5][1].z, 0.5);
        assert!(small[5][0].w > data[5][0].w);
        let stop = SkiMark {
            slip: 0.,
            depth: [-0.003; 2],
            ..marks[3]
        };
        let cleared = live.release(&flow, &s, DVec3::ZERO, [(&stop, 0.)].into_iter());
        assert_eq!(cleared[5], [Vec4::ZERO; 2]);
    }

    #[test]
    fn only_skis_can_start_a_short_roll() {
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
        assert_eq!(load(45., ColdPowder, slide), 0.);
        assert!(load(36., Crust, cut()) < load(36., ColdPowder, cut()));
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
        assert_eq!(load(12., ColdPowder, cut()), 0.);
        for preset in [Ice, FirmGroomed, Slush] {
            assert_eq!(load(40., preset, cut()), 0.);
        }
    }

    #[test]
    fn deep_running_skis_shed_a_skin_visible_from_downhill() {
        let trail = SkiMark {
            along: DVec3::Z,
            length: 0.051,
            pressure: 4000.,
            depth: [0.126, 0.089],
            slip: 1.5,
            ..Default::default()
        };
        let slope = Plane::preset(51., WindPacked);
        let eye = DVec3::new(5., -54., 66.);
        let roll = |hill: &Plane, mark, eye| {
            Wake::default().fronts(hill, eye, 0.06, [(&mark, 0.)].into_iter())[0]
        };
        let near = roll(&slope, trail, DVec3::ZERO);
        let far = roll(&slope, trail, eye);
        assert!(near[0].w > 0.6 && near[1].z > 0., "{near:?}");
        assert!(far[0].w > 0.6 && far[1].w == 2., "{far:?}");
        assert_eq!(roll(&slope, trail, eye * 2.)[0].w, 0.);
        for preset in [SoftGroomed, FirmGroomed, Hardpack, Ice, Slush] {
            assert_eq!(
                front(&Plane::preset(51., preset), trail, 0.06),
                [Vec4::ZERO; 2]
            );
        }
        assert_eq!(
            front(&Plane::preset(30., WindPacked), trail, 0.06),
            [Vec4::ZERO; 2]
        );
        let mut bonded = slope.clone();
        bonded.profile.surface.density = 405.;
        let mut wet = slope.clone();
        wet.profile.surface.wetness = 0.2;
        let mut thin = slope.clone();
        thin.profile.surface.depth = 0.01;
        for hill in [bonded, wet, thin] {
            assert_eq!(front(&hill, trail, 0.06), [Vec4::ZERO; 2]);
        }
        for mark in [
            SkiMark {
                pressure: 0.,
                ..trail
            },
            SkiMark {
                depth: [0.004; 2],
                ..trail
            },
            SkiMark {
                depth: [0.12, -0.002],
                ..trail
            },
            SkiMark {
                ski: SLUFF,
                ..trail
            },
        ] {
            assert_eq!(front(&slope, mark, 0.06), [Vec4::ZERO; 2]);
        }
    }

    #[test]
    fn steep_rolls_survive_a_seek_across_the_ring_then_settle() {
        let hill = Plane::preset(51., WindPacked);
        let eye = DVec3::new(5., -54., 66.);
        let marks = [cut(); 9];
        let mut times = PrintTimes::default();
        let mut live = Wake::default();
        for (i, m) in marks.iter().enumerate() {
            let t = i as f64 * 0.16 + 0.01;
            times.push(t);
            live.fronts(&hill, eye, t, [(m, t as f32)].into_iter());
        }
        let still = live.fronts(&hill, eye, 1.35, std::iter::empty());
        assert_eq!(still.iter().filter(|f| f[0].w > 0.).count(), 5);
        assert_eq!(
            still,
            Wake::default().fronts(&hill, eye, 1.35, times.timed(&marks))
        );
        assert_eq!(
            live.fronts(&hill, eye, 2.1, std::iter::empty()),
            [[Vec4::ZERO; 2]; ROLLS]
        );
    }

    #[test]
    fn shader_reserves_the_same_number_of_rolls_after_branch_snow() {
        assert!(include_str!("../particles.wgsl").contains(&format!("const ROLLS = {ROLLS}u;")));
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
            [[Vec4::ZERO; 2]; ROLLS]
        );
    }
}
