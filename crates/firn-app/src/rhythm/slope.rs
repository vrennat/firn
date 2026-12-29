//! A run cut to the track. The same continuous snow underlies the contact
//! solver, the view and the light projected onto the course.
use super::{chart::Chart, player::LEAD};
use firn_sim::{
    grind::{Leg, LipPlan, Plan, Rail, Style},
    input::InputFrame,
    sim::{Sim, Spawn, TICK},
    snow::{ContactProfile, SnowPreset, SurfaceDesc},
    terrain::{Bounds, Obstacle, SurfacePoint, Terrain},
    test_hill::Plane,
};
use glam::DVec3;

pub(super) const PACE: f64 = 36.;
const GRADE: f64 = -0.28;

#[derive(Clone, Copy, Debug)]
struct Knot {
    z: f64,
    y: f64,
    grade: f64,
}

impl Knot {
    fn extend(self, z: f64) -> Self {
        Self {
            y: self.y + self.grade * (z - self.z),
            z,
            ..self
        }
    }

    fn turn(self, z: f64, grade: f64) -> Self {
        Self {
            z,
            y: self.y + 0.5 * (grade + self.grade) * (z - self.z),
            grade,
        }
    }
}

fn sample(knots: &[Knot], z: f64) -> Knot {
    let i = knots.partition_point(|a| a.z <= z);
    if i == 0 || i == knots.len() {
        return knots[i.saturating_sub(1)].extend(z);
    }
    let (a, b) = (knots[i - 1], knots[i]);
    // Cubic Hermite in power form. Derivative is the actual gradient seen
    // by the bases, including the few metres where the lip rolls away.
    let len = b.z - a.z;
    let u = (z - a.z) / len;
    let average = (b.y - a.y) / len;
    let q = 3. * average - 2. * a.grade - b.grade;
    let r = a.grade + b.grade - 2. * average;
    Knot {
        z,
        y: a.y + len * u * (a.grade + u * (q + u * r)),
        grade: a.grade + u * (2. * q + 3. * u * r),
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Flight {
    pub lip: f64,
    pub catch: f64,
    pub size: f64,
}

pub(crate) struct Slope {
    profile: ContactProfile,
    knots: Vec<Knot>,
    rails: Vec<Rail>,
    pub(super) flights: Vec<Flight>,
    end: f64,
}

impl Slope {
    pub(super) fn new(chart: &Chart, duration: f64) -> Self {
        // Choose launches by contrast, so a lift into a loud passage wins
        // over one more onset inside it. Keep enough flat snow to grind.
        let mut candidates = chart
            .accents
            .iter()
            .filter(|a| a.at >= 3. && a.at + 4. < duration)
            .map(|a| {
                let lift = chart.light(a.at + 1.).section - chart.light(a.at - 1.).section;
                let rank = a.strength + 1.7 * lift + 0.3 * chart.light(a.at + 1.).section;
                (a.at, rank)
            })
            .collect::<Vec<_>>();
        candidates.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut takeoffs: Vec<(f64, f64)> = Vec::new();
        for (at, rank) in candidates {
            if takeoffs.iter().all(|&(t, _)| (t - at).abs() >= 12.4) {
                let summit = takeoffs.is_empty();
                let favourite = if summit {
                    1.
                } else {
                    (rank as f64 * 0.27).clamp(0.08, 0.74)
                };
                // At pace, neutral flights measure 3.18 to 5.10 seconds.
                // Match the catch to another accent where possible. A pop
                // or a bad approach can still change when the skis meet it.
                let ideal = at + 3.18 + 1.92 * favourite;
                let distance = |t: f64| (t - ideal).abs();
                let next = chart
                    .accents
                    .iter()
                    .map(|a| a.at)
                    .filter(|&t| {
                        (3.10..5.18).contains(&(t - at))
                            && (summit || t - at < 4.7)
                            && t + 0.6 < duration
                            && distance(t) < 0.70
                    })
                    .min_by(|&a, &b| distance(a).total_cmp(&distance(b)));
                let span = (next.unwrap_or(ideal) - at).min(duration - at - 0.6);
                takeoffs.push((at, ((span - 3.18) / 1.92).clamp(0., 1.)));
            }
        }
        takeoffs.sort_by(|a, b| a.0.total_cmp(&b.0));
        Self::cut(&takeoffs, duration, chart)
    }

    fn cut(takeoffs: &[(f64, f64)], duration: f64, chart: &Chart) -> Self {
        let end = (LEAD + duration) * PACE;
        let mut knots = vec![Knot {
            z: 0.,
            y: 1800.,
            grade: GRADE,
        }];
        let mut flights = Vec::new();
        let mut rails = Vec::new();
        for &(at, size) in takeoffs {
            // The approach costs about 3.5 m to friction and drag.
            let z = (LEAD + at) * PACE - 3.45;
            let from = knots.last().copied().unwrap();
            let start = from.extend(z - 111.);
            Self::bridge(&mut rails, &knots, from.z, start.z, chart);
            let lip = start.turn(z, 0.17 + size * 0.065);
            let edge = lip.turn(z + 1.5, -1.14);
            let distance = 117. + 58. * size;
            let launch = lip.grade + 0.10 + 0.115 * size;
            let fall = 9.81 * distance / (PACE * PACE);
            let catch = Knot {
                z: z + distance,
                y: lip.y + distance * (launch - fall * 0.5),
                grade: -0.445 - 0.115 * size,
            };
            let trough = Knot {
                z: z + distance * 0.52,
                y: catch.y - catch.grade * distance * 0.095,
                grade: -0.14,
            };
            let out = catch.turn(catch.z + 95., GRADE);
            knots.extend([start, lip, edge, trough, catch, out]);
            flights.push(Flight {
                lip: z,
                catch: catch.z,
                size,
            });
        }
        Self::bridge(&mut rails, &knots, knots.last().unwrap().z, end, chart);
        Self {
            knots,
            rails,
            flights,
            end,
            profile: Plane::preset(0., SnowPreset::FirmGroomed).profile,
        }
    }

    fn bridge(rails: &mut Vec<Rail>, knots: &[Knot], from: f64, to: f64, chart: &Chart) {
        // The nose and the first loaded ski are a few metres apart.
        // Reserve a run-up and space to pop off before the next kicker.
        let cues = || chart.accents.iter().map(|a| (a.at + LEAD) * PACE);
        let mut after = from + 30.;
        while let Some(cue) = cues().find(|&z| z > after - 10. && z < to - 23.) {
            if to - after < 68. {
                break;
            }
            let z = (cue - 5.).clamp(after, to - 68.);
            let limit = (to - 28.).min(z + 106.);
            let end = cues()
                .map(|z| z - 1.3)
                .filter(|&x| x > z + 37. && x < limit)
                .next_back()
                .unwrap_or(limit);
            let long = (end - z) * (1. + GRADE * GRADE).sqrt();
            let plan = Plan {
                name: "Prism".into(),
                style: Style::Box,
                width: 2.6,
                height: 0.38,
                legs: vec![Leg {
                    long,
                    ..Leg::default()
                }],
                round: 0.9,
                lip: LipPlan {
                    run: 18.,
                    gap: 0.25,
                    kick: 0.6,
                    half: 1.8,
                    over: 0.04,
                },
            };
            rails.push(Rail::build(
                &plan,
                &|_, z| sample(knots, z).y,
                0.,
                z,
                DVec3::Z,
            ));
            after = end + 92.;
        }
    }

    pub(super) fn ride(self: &std::sync::Arc<Self>) -> crate::ride::Ride {
        let mut ride = crate::ride::Ride::on_hill(
            crate::ride::Hill::Descent(self.clone()),
            Self::spawn(),
            Default::default(),
            Default::default(),
            Default::default(),
        );
        ride.sim_mut().unwrap().falls.landing = 17.;
        ride
    }

    pub(super) fn spawn() -> Spawn {
        Spawn {
            x: 0.,
            z: 0.,
            heading: DVec3::Z,
            speed: PACE * (1. + GRADE * GRADE).sqrt(),
        }
    }

    fn nose(&self, z: f64) -> Option<&Rail> {
        let i = self.rails.partition_point(|r| r.lip().top.z < z - 4.25);
        self.rails.get(i)
    }

    pub(crate) fn drive(&self, sim: &mut Sim, mut input: InputFrame) -> InputFrame {
        // Tailwind moves all four masses equally. It can't rotate the
        // skier, change the snow normal, or prescribe an airborne pose.
        let s = sim.snapshot();
        let v = s.velocity;
        let error = PACE * s.time - s.com.z;
        let loaded = s.skis.iter().any(|ski| ski.load > 20.) && !s.grind.on;
        // The brake checks the run-up. Give the skier a couple of metres
        // of speed control while the tailwind draws them back to tempo.
        let trim = if loaded {
            let effort = input.go() - input.slow();
            input.slow = (input.slow() * 0.17 * 65535.) as u16;
            input.side = (input.side() * 0.18 * 32767.) as i16;
            effort * 1.45
        } else {
            0.
        };
        let acceleration = ((PACE + trim - v.z) * 4. + error.clamp(-6., 6.) * 1.8).clamp(-12., 14.);
        let grade = if loaded || s.grind.on {
            self.surface(s.com.x, s.com.z).dhdz
        } else {
            0.
        };
        let lift = self
            .flights
            .iter()
            .find(|flight| (0.5..11.3).contains(&(s.com.z - flight.lip)))
            .map_or(0., |flight| 12. + 16. * flight.size);
        let tether = if loaded {
            // Steering back onto the line works through the edges. A
            // transverse force here would lever the skier over the skis.
            let weight = self
                .flights
                .iter()
                .find(|f| f.lip > s.com.z - 1.)
                .map_or(1., |f| {
                    0.18 + 0.82 * ((f.lip - s.com.z - 102.) / 36.).clamp(0., 1.)
                });
            let guide = (s.com.x * 0.077 + v.x * 0.142).clamp(-0.94, 0.94);
            // Give both skis time to settle on impact. Just before a rail
            // taper the last metre of input if the nose is in reach.
            let near_box = self
                .nose(s.com.z)
                .is_some_and(|rail| rail.lip().top.z - s.com.z < 39.75 && s.com.x.abs() < 3.);
            let catch = self
                .flights
                .iter()
                .any(|f| (-16. ..28.).contains(&(s.com.z - f.catch)));
            let guide = if near_box {
                (s.com.x * 0.22 + v.x * 0.19).clamp(-0.45, 0.45)
            } else {
                guide
            };
            let steer = input.steer()
                * (0.73 - 0.23 * input.steer().abs())
                * if near_box {
                    0.28
                } else if catch {
                    0.18
                } else {
                    1.
                };
            input.steer = (32767. * weight * (steer + guide).clamp(-0.66, 0.66)).round() as i16;
            0.
        } else if !s.grind.on {
            (-s.com.x * 0.65 - v.x * 1.3).clamp(-4., 4.)
        } else {
            0.
        };
        let dv = TICK * DVec3::new(tether, grade * acceleration + lift, acceleration);
        let skier = &mut sim.skier;
        skier.upper.velocity += dv;
        skier.pelvis.velocity += dv;
        for boot in &mut skier.feet {
            boot.velocity += dv;
        }
        input
    }
}

impl Terrain for Slope {
    fn surface(&self, x: f64, z: f64) -> SurfacePoint {
        let base = sample(&self.knots, z);
        let mut point = SurfacePoint {
            height: base.y,
            dhdx: 0.,
            dhdz: base.grade,
        };
        if x.abs() < 4.
            && let Some(rail) = self.nose(z)
        {
            let lip = rail.lip().snow(x, z);
            point.height += lip.height;
            point.dhdx += lip.dhdx;
            point.dhdz += lip.dhdz;
        }
        point
    }
    fn profile(&self, _: f64, _: f64, out: &mut ContactProfile) {
        out.clone_from(&self.profile);
    }
    fn appearance(&self, _: f64, _: f64) -> SurfaceDesc {
        self.profile.surface
    }
    fn obstacles(&self, _: f64, _: f64, _: f64, _: &mut dyn FnMut(&Obstacle)) {}
    fn bounds(&self) -> Bounds {
        Bounds {
            min_x: -500.,
            max_x: 500.,
            min_z: -200.,
            max_z: self.end + 450.,
        }
    }
    fn rails(&self) -> &[Rail] {
        &self.rails
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rhythm::decode::Song;
    use firn_sim::snapshot::{SimEvent, SkierMode};
    use std::sync::Arc;

    fn accents(seconds: usize, times: &[f64]) -> Chart {
        // Isolated non-musical impulses on a silent bed.
        let mut frames = vec![[0; 2]; 8000 * seconds];
        for &t in times {
            let start = (t * 8000.).round() as usize;
            frames[start..start + 12].fill([24_000; 2]);
        }
        Chart::read(&Song { rate: 8000, frames })
    }

    #[test]
    fn terrain_is_continuous_and_each_gradient_matches_the_snow() {
        let chart = accents(34, &[0.5, 1.3, 2.1, 6., 10.9, 24., 27.5, 31.]);
        let hill = Slope::new(&chart, 34.);
        assert_eq!(hill.flights.len(), 2);
        assert!((hill.flights[0].size - hill.flights[1].size).abs() > 0.2);
        assert!(hill.knots.windows(2).all(|ab| ab[0].z < ab[1].z));
        for point in &hill.knots {
            let h = 0.0001;
            let dy = (hill.height(5., point.z + h) - hill.height(5., point.z - h)) / (2. * h);
            assert!((dy - point.grade).abs() < 0.0001, "{point:?} {dy}");
        }
        for f in &hill.flights {
            assert!(f.lip < f.catch);
            assert!(hill.surface(0., f.catch).dhdz < -0.4);
        }
        assert!(Slope::new(&accents(6, &[]), 6.).rails().is_empty());
    }

    #[test]
    fn neutral_sticks_clear_the_largest_gap_at_the_music_clock() {
        let chart = accents(14, &[0.5, 1.8, 2.6, 6., 11.1]);
        let slope = Arc::new(Slope::new(&chart, 14.));
        let mut ride = slope.ride();
        let mut peak = 0_f64;
        let mut rail = false;
        let mut takeoff = None;
        let mut landing = None;
        for _ in 0..900 {
            let s = ride.advance(1. / 60., InputFrame::default());
            peak = peak.max(s.com.y - slope.height(s.com.x, s.com.z));
            assert_ne!(s.mode, SkierMode::Crashed);
            rail |= s.grind.on;
            for e in s.events {
                match e {
                    SimEvent::Takeoff if s.time - LEAD > 5. => takeoff = Some(s.time - LEAD - 0.12),
                    SimEvent::Landing { .. } if s.time - LEAD > 8. => landing = Some(s.time - LEAD),
                    _ => {}
                }
            }
        }
        assert!(rail && peak > 34., "{rail} {peak}");
        assert!((takeoff.unwrap() - 6.).abs() < 0.08);
        assert!((landing.unwrap() - 11.1).abs() < 0.16);
    }
}
