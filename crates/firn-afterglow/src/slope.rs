//! A run cut to the track. The same continuous snow underlies the contact
//! solver, the view and the light projected onto the course.
use super::{LEAD, chart::Chart, fork::Fork};
use firn_sim::{
    grind::{Leg, LipPlan, Plan, Rail, Style},
    input::InputFrame,
    sim::{Sim, Spawn, TICK},
    snow::{ContactProfile, SnowPreset, SurfaceDesc},
    terrain::{Bounds, Obstacle, SurfacePoint, Terrain},
    test_hill::Plane,
};
use glam::DVec3;

pub const PACE: f64 = 36.;
const GRADE: f64 = -0.28;
const RUN_IN: f64 = 111.;
// Keep room for a carve and an edge change before a box. A shorter
// flight gives this snow back to the runout.
const RECOVERY: f64 = 125.;

// Measured launch speeds across the three ramp sizes, including air drag.
// The old jump assumed a speed boost. Match the landing to a free glide.
const SHORT: f64 = 1.50;
const LONG: f64 = 2.60;

fn hang(size: f64) -> f64 {
    SHORT + (LONG - SHORT) * size
}

fn gap(size: f64) -> f64 {
    (32.6 - 3. * size) * hang(size)
}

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
pub struct Flight {
    pub lip: f64,
    pub catch: f64,
    pub size: f64,
}

#[derive(Clone, Copy)]
pub struct Bends {
    pub width: f64,
    pub frequency: f64,
}

impl Bends {
    pub fn x(self, z: f64) -> f64 {
        self.width * (1. - (z * self.frequency).cos())
    }
    pub fn tangent(self, z: f64) -> f64 {
        self.width * self.frequency * (z * self.frequency).sin()
    }
}

pub struct Slope {
    swell: super::swell::Swell,
    pub arc: Bends,
    profile: ContactProfile,
    knots: Vec<Knot>,
    rails: Vec<Rail>,
    pub forks: Vec<Fork>,
    pub flights: Vec<Flight>,
    end: f64,
}

impl Slope {
    pub fn new(chart: &mut Chart, duration: f64) -> Self {
        // Choose launches by contrast, so a lift into a loud passage wins
        // over one more onset inside it. Keep enough flat snow to grind.
        let rate = |at: f64, strength: f32| {
            let after = chart.light(at + 1.).section;
            let lift = after - chart.light(at - 1.).section;
            (at, strength + 1.7 * lift + 0.3 * after, lift)
        };
        let mut candidates = chart
            .accents
            .iter()
            .filter(|a| a.at >= 3. && a.at + 4. < duration)
            .map(|a| rate(a.at, a.strength))
            .collect::<Vec<_>>();
        // Prefer a change in instrumentation even at steady volume.
        // Reserve the final passage for a landing, verdict and runout.
        // Keep a local attack if it already plays on this beat.
        const CHANGE: f32 = 0.65;
        for at in chart.changes().filter(|t| *t >= 3. && *t + 5.4 < duration) {
            if let Some((_, rank, _)) = candidates
                .iter_mut()
                .find(|(t, _, _)| (*t - at).abs() <= super::line::WINDOW)
            {
                *rank += CHANGE;
            } else if chart.light(at).presence > 0.5 && chart.light(at + 0.8).presence > 0.5 {
                candidates.push(rate(at, 0.52 + CHANGE));
            }
        }
        candidates.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut takeoffs: Vec<(f64, f64)> = Vec::new();
        // Choose the strongest lifts first, leaving room for boxes.
        // A second pass can fit a transition into a long gap without
        // crowding out the main jump or cutting across its landing.
        for fill in [false, true] {
            for &(at, rank, rise) in &candidates {
                let summit = takeoffs.is_empty();
                if fill && (rank < 0.26 || rise < -0.08) {
                    continue;
                }
                let favourite = if summit {
                    1.
                } else {
                    (rank as f64 * 0.27).clamp(0.08, 0.74)
                };
                // Match the catch to another accent where possible.
                let ideal = at + SHORT + (LONG - SHORT) * favourite;
                let distance = |t: f64| (t - ideal).abs();
                let i = chart.accents.partition_point(|a| a.at < at + SHORT - 0.08);
                let next = chart.accents[i..]
                    .iter()
                    .map(|a| a.at)
                    .take_while(|t| *t < at + LONG + 0.08)
                    .filter(|&t| {
                        (summit || t - at < LONG - 0.25) && t + 0.6 < duration && distance(t) < 0.48
                    })
                    .min_by(|&a, &b| distance(a).total_cmp(&distance(b)));
                let span = (next.unwrap_or(ideal) - at).min(duration - at - 0.6);
                let size = ((span - SHORT) / (LONG - SHORT)).clamp(0., 1.);
                let fits = takeoffs.iter().all(|&(other, height)| {
                    let prior = if other < at { height } else { size };
                    let apart = (other - at).abs();
                    if fill {
                        // Compress each approach and runout by at
                        // most a tenth when fitting an extra transition.
                        apart * PACE - gap(prior) >= (RUN_IN + RECOVERY) * 0.9 + 3.
                    } else {
                        apart >= 12.4
                    }
                });
                if fits {
                    takeoffs.push((at, size));
                }
            }
        }
        takeoffs.sort_by(|a, b| a.0.total_cmp(&b.0));
        for &(at, _) in &takeoffs {
            chart.mark_takeoff(at);
        }
        Self::cut(&takeoffs, duration, chart)
    }

    fn cut(takeoffs: &[(f64, f64)], duration: f64, chart: &Chart) -> Self {
        let end = (LEAD + duration) * PACE;
        // A 30 m sweep in just under seven seconds at cruise. The snow,
        // the rail legs, the steering assist and the lights all share it.
        let arc = Bends {
            width: 15.,
            frequency: 0.013,
        };
        let mut knots = vec![Knot {
            z: 0.,
            y: 1800.,
            grade: GRADE,
        }];
        let mut flights = Vec::new();
        let mut rails = Vec::new();
        for (i, &(at, size)) in takeoffs.iter().enumerate() {
            // The approach costs about 3.5 m to friction and drag.
            let z = (LEAD + at) * PACE - 3.45;
            let from = knots.last().copied().unwrap();
            let start = from.extend((z - RUN_IN).max(from.z + 2.));
            Self::bridge(&mut rails, &knots, from.z, start.z, chart, arc);
            let lip = start.turn(z, 0.12 + size * 0.095);
            let edge = lip.turn(z + 2.4, -0.055);
            let distance = gap(size);
            // A tabletop rolls onto a long down-slope. Slower launches
            // catch the top of it and a strong pop lands further down.
            let catch = Knot {
                z: z + distance,
                y: lip.y + distance * lip.grade - 4.905 * hang(size).powi(2) + 0.4,
                grade: -0.21 - 0.20 * size,
            };
            let deck = catch.extend(z + distance * 0.65);
            // Share a short gap proportionally between the catch
            // and the following incline. Keep both gradients continuous.
            let room = takeoffs.get(i + 1).map_or(1., |&(next, _)| {
                (((next - at) * PACE - distance - 3.) / (RUN_IN + RECOVERY)).clamp(0.9, 1.)
            });
            let out = catch.turn(catch.z + RECOVERY * room, GRADE);
            knots.extend([start, lip, edge, deck, catch, out]);
            flights.push(Flight {
                lip: z,
                catch: catch.z,
                size,
            });
        }
        Self::bridge(&mut rails, &knots, knots.last().unwrap().z, end, chart, arc);
        Self {
            arc,
            swell: super::swell::Swell::new(chart),
            knots,
            forks: rails
                .iter()
                .enumerate()
                .map(|(i, r)| Fork::new(i, r))
                .collect(),
            rails,
            flights,
            end,
            profile: Plane::preset(0., SnowPreset::FirmGroomed).profile,
        }
    }

    fn bridge(
        rails: &mut Vec<Rail>,
        knots: &[Knot],
        from: f64,
        to: f64,
        chart: &Chart,
        arc: Bends,
    ) {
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
                .rfind(|&x| x > z + 37. && x < limit)
                .unwrap_or(limit);
            let tangent = arc.tangent(z);
            let pitch = |t: f64| (GRADE / (1. + t * t).sqrt()).atan().to_degrees();
            let up = |at: f64| pitch(arc.tangent(at)) - pitch(tangent);
            let len = (end - z) / 8.;
            let legs = (0..8)
                .map(|i| {
                    let a = z + len * i as f64;
                    let b = a + len;
                    Leg {
                        long: len
                            * (1. + GRADE * GRADE + arc.tangent((a + b) * 0.5).powi(2)).sqrt(),
                        up: up(a),
                        to: Some(up(b)),
                        turn: (arc.tangent(b).atan() - arc.tangent(a).atan()).to_degrees(),
                    }
                })
                .collect();
            let plan = Plan {
                name: "Prism".into(),
                style: Style::Box,
                width: 2.6,
                height: 0.38,
                legs,
                round: 0.9,
                lip: LipPlan {
                    run: 18.,
                    gap: 0.25,
                    kick: 0.6,
                    half: super::fork::LIP_HALF,
                    over: 0.04,
                },
            };
            rails.push(Rail::build(
                &plan,
                &|_, z| sample(knots, z).y,
                arc.x(z),
                z,
                DVec3::new(tangent, 0., 1.),
            ));
            after = end + 92.;
        }
    }

    /// Match rail recovery and landing reach for this terrain.
    pub fn tune(sim: &mut Sim) {
        sim.falls.landing = 17.;
        // At this pace a short rail bend can briefly unload a ski.
        // Let the rider recover the balance before declaring a loss.
        sim.skier.grind.tune.lost = 0.98;
        // Once the player opens up, allow the existing snow reach to
        // correct a larger rotation error. A held tuck stays demanding.
        let turns = &mut sim.skier.tune.tricks;
        turns.reach[0][1] = 0.90;
        turns.reach[1][1] = 1.35;
    }

    pub fn spawn() -> Spawn {
        Spawn {
            x: 0.,
            z: 0.,
            heading: DVec3::Z,
            speed: PACE * (1. + GRADE * GRADE).sqrt(),
        }
    }

    pub fn fork(&self, z: f64) -> Option<Fork> {
        let i = self.forks.partition_point(|f| f.end + 7. < z);
        self.forks.get(i).copied()
    }

    pub fn nose(&self, z: f64) -> Option<&Rail> {
        let i = self.rails.partition_point(|r| r.lip().top.z < z - 4.25);
        self.rails.get(i)
    }

    pub fn drive(&self, sim: &mut Sim, input: InputFrame) -> InputFrame {
        self.swell.ride(self, sim);
        let s = sim.snapshot();
        if s.mode == firn_sim::snapshot::SkierMode::Crashed {
            return InputFrame::default();
        }
        let loaded = !s.grind.on && s.skis.iter().any(|ski| ski.load > 20.);
        let grade = if loaded {
            self.surface(s.com.x, s.com.z).dhdz
        } else {
            0.
        };

        let skier = &mut sim.skier;
        // Race posture in a glide, lower still in a tuck. Opening a
        // wedge exposes the full standing area again. Gravity, snow and
        // quadratic drag set the speed, including after a brake check.
        skier.tune.drag_area = [0.24 + 0.41 * skier.control.wedge, 0.15];

        // More bite across the path, with the solver's usual roll-in,
        // weight transfer and low-speed turn rate. Never aim at a line.
        skier.tune.steady.bend[0] = 1.1;
        skier.tune.steady.bend[2] = 0.4;

        // A curved box can support a turn under load. Don't pull either
        // ski towards it during the approach or a hop. Only prepare the
        // rail stance for a trajectory over the actual width of the box.
        skier.grind.tune.reach[1] = 0.;
        skier.tune.rail_guide = skier.grind.tune.blend[0];
        skier.grind.tune.pull = if skier.grind.touching() {
            firn_sim::grind::GrindTuning::default().pull
        } else {
            [0.; 2]
        };

        // Short, deliberate throws work off any real lip. The solver
        // reads the player's release and estimates its own time to snow.
        let turns = &mut skier.tune.tricks;
        turns.tap = [0.07, 0.11];
        turns.throw = 0.31;
        turns.torque = [30., 30., turns.torque[2], 15., 0.02];

        if loaded {
            damp_switch_pitch(skier);
        }
        catch_edge(skier, grade);
        input
    }
}

// At course speed the tails bounce on the snow in switch. Resist pitch
// about each ski's own lateral axis, like a damped snow contact. The
// moment fades with that ski's load and never changes the ankle tuning.
fn damp_switch_pitch(skier: &mut firn_sim::skier::Skier) {
    if !skier.tricks.in_switch()
        || skier.grind.mode != firn_sim::grind::Mode::Free
        || skier.ride.on()
    {
        return;
    }
    for (boot, ski) in skier.feet.iter_mut().zip(&skier.skis) {
        let load = ((ski.report.load - 20.) / 180.).clamp(0., 1.);
        if load > 0. {
            let axis = boot.pose.q * DVec3::X;
            let rate = boot.spin.dot(axis);
            let limit = skier.tune.boot_flex;
            // 115 N m s/rad. Do not reverse the pitch rate even on a
            // light boot, or exceed the torque the cuff can transmit.
            let moment = (115. * rate).clamp(-limit, limit);
            let change = TICK * load * moment / boot.inertia.x;
            boot.spin -= axis * change.clamp(-rate.abs(), rate.abs());
        }
    }
}

// In the steep runout a compressed skier can fold over the tips or
// fall off the outside edge before the ordinary stance recovers.
// Only help on loaded snow. Keep full control in flight and on boxes.
fn catch_edge(skier: &mut firn_sim::skier::Skier, grade: f64) {
    let normal = firn_sim::skier::SteadyTuning::default();
    let steep = ((GRADE - grade) / 0.05).clamp(0., 1.);
    skier.tune.steady.body = normal.body;
    if steep == 0. {
        return;
    }
    // Give the existing torso controller room to resist a deep bend.
    // A rotation of the whole skier doesn't flex the waist.
    let bend = skier.upper.pose.up().dot(skier.pelvis.pose.up());
    let brace = ((0.90 - bend) * 6.).clamp(0., 1.);
    skier.tune.steady.body += steep * brace * 840.;

    // Place the skis under the falling body. Anticipate about 100 ms
    // of lateral drift over a metre of stance. The equal reaction on
    // the trunk leaves the velocity of the centre of mass unchanged.
    let sense = &skier.control.sense;
    let lean = sense.lean + 0.1 * sense.offset_rate.x;
    let slip = ((lean.abs() - 0.30) / 0.21).clamp(0., 1.);
    let impulse = sense.right * (TICK * 230. * steep * slip * lean.signum());
    let reaction = impulse / (skier.pelvis.mass + skier.upper.mass);
    skier.upper.velocity -= reaction;
    skier.pelvis.velocity -= reaction;
    for boot in &mut skier.feet {
        boot.velocity += impulse * (0.5 / boot.mass);
    }
}

impl Slope {
    pub fn seek(&self, seconds: f64) {
        self.swell.seek(seconds);
    }

    pub fn wave(&self) -> glam::Vec4 {
        self.swell.current()
    }

    // The clipmap holds only the permanent shape. The frame uniform
    // supplies the changing part for both depth and colour passes.
    pub fn bed(&self, x: f64, z: f64) -> SurfacePoint {
        let base = sample(&self.knots, z);
        let mut point = SurfacePoint {
            height: base.y,
            dhdx: 0.,
            dhdz: base.grade,
        };
        if let Some(rail) = self.nose(z)
            && (z - rail.lip().top.z).abs() < 24.
        {
            let lip = rail.lip().snow(x, z);
            point.height += lip.height;
            point.dhdx += lip.dhdx;
            point.dhdz += lip.dhdz;
        }
        if let Some(fork) = self.fork(z) {
            fork.terrain(self.arc, x, z, &mut point);
        }
        point
    }
}

impl Terrain for Slope {
    fn surface(&self, x: f64, z: f64) -> SurfacePoint {
        let mut point = self.bed(x, z);
        super::swell::displace(&mut point, self.wave(), x, z);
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
    use crate::{Song, assist::Assist};
    use firn_sim::snapshot::Snapshot;
    use firn_sim::{
        input::Buttons,
        snapshot::{SimEvent, SkierMode},
    };

    // A 60 Hz hand over the real contact solver. Sample every tick so a
    // one-tick contact or a landing between display frames cannot disappear.
    struct Rider<'a> {
        hill: &'a Slope,
        sim: Sim,
        hand: Assist,
        frames: u64,
    }

    impl Slope {
        fn ride(&self) -> Rider<'_> {
            let mut sim = Sim::new(self, Self::spawn(), Default::default());
            Self::tune(&mut sim);
            Rider {
                hill: self,
                sim,
                hand: Assist::default(),
                frames: 0,
            }
        }
    }

    impl Rider<'_> {
        fn frame(&mut self, input: InputFrame) -> Snapshot {
            let mut events = Vec::new();
            let start = self.frames * 1000 / 60;
            self.frames += 1;
            for _ in start..self.frames * 1000 / 60 {
                let guided = self.hand.guide(Some(&self.sim), input);
                let sent = self.hill.drive(&mut self.sim, guided);
                self.sim.step(self.hill, &sent);
                events.extend_from_slice(&self.sim.snapshot().events);
            }
            let mut sample = self.sim.snapshot().clone();
            sample.events = events;
            sample
        }
    }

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
    fn the_box_approach_keeps_both_sticks_triggers_and_independent_feet() {
        let hill = Slope::cut(&[], 6., &accents(6, &[1., 2., 3.]));
        let lip = hill.forks[0].lip;
        let mut ride = hill.ride();
        ride.sim.restart(
            &hill,
            Spawn {
                x: hill.arc.x(lip) + 0.8,
                z: lip - 12.,
                ..Slope::spawn()
            },
        );
        for _ in 0..3 {
            ride.frame(InputFrame::default());
        }
        assert!(ride.sim.snapshot().skis.iter().any(|ski| ski.load > 20.));

        let mut assist = Assist::default();
        let input = InputFrame::from_axes(1., -0.7, 1., 1., Buttons::SLIDE)
            .with_body(-1., 0.8)
            .with_feet(-1., 0.6, 0.5);
        for hand in [input, input.mirrored(), InputFrame::default()] {
            let guided = assist.guide(Some(&ride.sim), hand);
            let sim = &mut ride.sim;
            let v = sim.skier.velocity();
            assert_eq!(hill.drive(sim, guided), hand);
            assert_eq!(sim.skier.grind.tune.pull, [0.; 2]);
            assert!(sim.skier.velocity().distance(v) < 1e-10);
        }
    }

    #[test]
    fn a_carve_carries_wide_on_release_and_takes_weight_to_reverse() {
        let hill = Slope::cut(&[], 8., &accents(8, &[]));
        for side in [-1., 1.] {
            let mut ride = hill.ride();
            let mut ski = |turn: f64, frames| {
                let hand = InputFrame::from_axes(side * turn, 0., 0., 0., Buttons::default());
                for _ in 0..frames {
                    ride.frame(hand);
                    assert_ne!(ride.sim.snapshot().mode, SkierMode::Crashed);
                }
                let s = ride.sim.snapshot();
                println!(
                    "t={:.2} x={:.2} z={:.2} vx={:.2}",
                    s.time, s.com.x, s.com.z, s.velocity.x
                );
                (-side * s.com.x, -side * s.velocity.x)
            };
            ski(0., 30);
            let (edge, speed) = ski(1., 150);
            let (free, coast) = ski(0., 60);
            let (_, first) = ski(-1., 6);
            let (_, later) = ski(-1., 90);
            assert!(speed > 8. && free > 25. && free > edge + 5.);
            assert!(first > 0. && later < coast - 4.);
        }
    }

    #[test]
    fn speed_changes_arrival_time_and_neutral_keeps_the_chosen_line() {
        let hill = Slope::cut(&[], 9., &accents(9, &[]));
        let run = |x, vz, go, slow| {
            let mut ride = hill.ride();
            ride.sim.restart(
                &hill,
                Spawn {
                    x,
                    speed: vz * (1. + GRADE * GRADE).sqrt(),
                    ..Slope::spawn()
                },
            );
            let mut arrival = None;
            let mut release = 0.;
            for frame in 0..420 {
                let hand = if frame < 120 {
                    InputFrame::from_axes(0., 0., go, slow, Buttons::default())
                } else {
                    InputFrame::default()
                };
                let s = ride.frame(hand);
                if s.com.z >= 180. {
                    arrival.get_or_insert(s.time);
                }
                assert_ne!(s.mode, SkierMode::Crashed);
                if frame == 119 {
                    release = s.velocity.z;
                }
            }
            let s = ride.sim.snapshot();
            assert!((s.com.x - x).abs() < 1.);
            let offset = arrival.expect("crossed 180 m") - 180. / PACE;
            println!(
                "vz={vz} go={go} brake={slow}: at 2s {release:.2} m/s, 180m {offset:+.3}s, at 7s x={:.2} z={:.2} vz={:.2}",
                s.com.x, s.com.z, s.velocity.z
            );
            (offset, release, s.velocity.z)
        };
        let (late, _, _) = run(-45., 28., 0., 0.);
        let (early, _, _) = run(45., 42., 0., 0.);
        assert!(late > 0.5 && early < -0.4);
        let (glide, _, _) = run(0., PACE, 0., 0.);
        let (tuck, _, _) = run(0., PACE, 1., 0.);
        let (brake, checked, recovered) = run(0., PACE, 0., 1.);
        assert!(tuck < glide - 0.04 && brake > glide + 0.2);
        assert!(checked < PACE - 2. && recovered > checked + 1.);
    }

    #[test]
    fn switch_pitch_damping_only_touches_a_loaded_ski_on_snow() {
        let hill = Slope::new(&mut accents(6, &[]), 6.);
        let mut ride = hill.ride();
        for frame in 1..=180 {
            let buttons = if frame == 60 {
                Buttons::SWITCH
            } else {
                Buttons::default()
            };
            ride.frame(InputFrame {
                buttons,
                ..InputFrame::default()
            });
        }
        let skier = &mut ride.sim.skier;
        assert!(skier.tricks.in_switch());
        skier.tune.boot_damp = [37., 0.32];
        skier.skis[0].report.load = 200.;
        skier.skis[1].report.load = 0.;
        let axis = skier.feet[0].pose.q * DVec3::X;
        for boot in &mut skier.feet {
            boot.spin = boot.pose.q * DVec3::X;
        }
        let free = skier.feet[1].spin;
        skier.grind.mode = firn_sim::grind::Mode::On;
        damp_switch_pitch(skier);
        assert_eq!(skier.feet[0].spin, axis);
        skier.grind.mode = firn_sim::grind::Mode::Free;
        damp_switch_pitch(skier);
        assert!(skier.feet[0].spin.dot(axis) < 1.);
        assert_eq!(skier.feet[1].spin, free);
        assert_eq!(skier.tune.boot_damp, [37., 0.32]);
        skier.tricks = Default::default();
        let before = skier.feet[0].spin;
        damp_switch_pitch(skier);
        assert_eq!(skier.feet[0].spin, before);
        assert_eq!(skier.tune.boot_damp, [37., 0.32]);
    }

    #[test]
    fn recovering_an_edge_preserves_linear_momentum_and_leaves_a_flat_run_alone() {
        let hill = Slope::new(&mut accents(6, &[]), 6.);
        let mut ride = hill.ride();
        let skier = &mut ride.sim.skier;
        let initial = skier.velocity();
        let boot = skier.feet[0].velocity;
        let torso = skier.upper.velocity;
        let right = -DVec3::X;
        skier.control.sense.right = right;
        skier.control.sense.lean = 0.52;
        catch_edge(skier, GRADE);
        assert_eq!(skier.feet[0].velocity, boot);
        assert_eq!(skier.upper.velocity, torso);
        catch_edge(skier, -0.48);
        assert!((skier.feet[0].velocity - boot).dot(right) > 0.);
        assert!((skier.upper.velocity - torso).dot(right) < 0.);
        assert!(skier.velocity().distance(initial) < 1e-10);
        skier.control.sense.lean = -0.52;
        catch_edge(skier, -0.48);
        assert!(skier.feet[0].velocity.distance(boot) < 1e-10);
        assert!(skier.upper.velocity.distance(torso) < 1e-10);
    }

    #[test]
    fn terrain_is_continuous_and_each_gradient_matches_the_snow() {
        let mut chart = accents(34, &[0.5, 1.3, 2.1, 6., 10.9, 24., 27.5, 31.]);
        let hill = Slope::new(&mut chart, 34.);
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
            assert!((hill.surface(0., f.catch).dhdz + 0.21 + 0.20 * f.size).abs() < 1e-9);
        }
        assert!(Slope::new(&mut accents(6, &[]), 6.).rails().is_empty());
    }

    #[test]
    fn the_side_hit_meets_the_snow_with_the_same_slope() {
        let fork = Fork {
            lip: 30.,
            end: 92.,
            side: -1.,
        };
        let arc = Bends {
            width: 11.,
            frequency: 0.012,
        };
        let surface = |x: f64, z: f64| {
            let mut p = SurfacePoint {
                height: 0.,
                dhdx: 0.,
                dhdz: 0.,
            };
            fork.terrain(arc, x, z, &mut p);
            p
        };
        for d in [0., -5., 2.8, 4., 5.9, 7.] {
            for dz in [-12., -6., 1., 8., 13., 24.] {
                let z = fork.lip + dz;
                let x = arc.x(z) + d;
                let p = surface(x, z);
                let h = 1.0e-5;
                let dx = (surface(x + h, z).height - surface(x - h, z).height) / (2. * h);
                let slope = (surface(x, z + h).height - surface(x, z - h).height) / (2. * h);
                assert!((dx - p.dhdx).abs() < 1.0e-5 && (slope - p.dhdz).abs() < 1.0e-5);
                if d <= 2.8 || dz == -12. || dz == 24. {
                    assert!(p.height < 1.0e-10);
                }
                if d > 6. && dz == 8. {
                    assert!(p.height > 1.4);
                }
            }
        }
    }

    #[test]
    fn a_transition_fits_between_main_jumps_without_eating_either_catch() {
        let mut chart = accents(31, &[4., 9.1, 13.9, 17.35, 24.5, 28.]);
        for a in &mut chart.accents {
            a.strength = if a.at == 4. {
                1.
            } else if a.at == 24.5 {
                0.85
            } else {
                0.5
            };
        }
        let hill = Slope::new(&mut chart, 31.);
        assert_eq!(hill.flights.len(), 3);
        assert!(hill.knots.windows(2).all(|ab| ab[0].z < ab[1].z));
        for pair in hill.flights.windows(2) {
            let flat = pair[1].lip - pair[0].catch;
            assert!(flat >= (RUN_IN + RECOVERY) * 0.9 + 3.);
        }
        let middle = hill.flights[1].lip / PACE - LEAD;
        assert!((middle - 13.9).abs() < 0.11);
        assert!(hill.flights[0].size > 0.95);
    }

    #[test]
    fn curved_boxes_stay_under_the_visible_line() {
        // Use the real rail builder on both halves of a sweeping bend.
        let times: Vec<_> = (0..30).map(|i| i as f64 + 0.3).collect();
        let hill = Slope::cut(&[], 30., &accents(30, &times));
        assert!(hill.rails().len() >= 4);
        for rail in hill.rails() {
            for sample in 0..=24 {
                let p = rail.at(rail.length() * sample as f64 / 24.).p;
                let miss = (p.x - hill.arc.x(p.z)).abs();
                assert!(miss < 0.1, "rail is {miss:.3} m off at {p:?}");
                let rise = p.y - super::sample(&hill.knots, p.z).y;
                assert!((rise - 0.38).abs() < 0.08, "height {rise:.3} at {p:?}");
            }
        }
    }

    #[test]
    fn switch_can_unwind_a_carve_on_the_ramp_and_ride_out() {
        let hill = Slope::cut(&[(5., 0.5)], 14., &accents(14, &[]));
        let mut ride = hill.ride();
        let mut touched = false;
        for frame in 0..660 {
            let remaining = hill.flights[0].lip - ride.sim.snapshot().com.z;
            let turn = match remaining {
                52.0..90.0 => -0.8,
                8.0..52.0 => 0.8,
                _ => 0.,
            };
            let buttons = if frame == 60 {
                Buttons::SWITCH
            } else {
                Buttons::default()
            };
            let hand = InputFrame::from_axes(turn, 0., 0., 0., buttons);
            let s = ride.frame(hand);
            assert_ne!(s.mode, SkierMode::Crashed, "frame {frame}");
            if remaining < 40. {
                assert!(ride.sim.skier.tricks.in_switch());
            }
            touched |= remaining < 0.
                && s.events
                    .iter()
                    .any(|e| matches!(e, SimEvent::Landing { .. }));
        }
        assert!(touched);
    }

    #[test]
    fn the_lip_adds_no_impulse_and_a_fresh_spin_turns_in_flight() {
        let hill = Slope::cut(&[(5.5, 1.)], 14., &accents(14, &[]));
        let mut ride = hill.ride();
        let mut assist = Assist::default();
        let mut takeoff = None;
        for _ in 0..10_000 {
            let s = ride.sim.snapshot();
            let hand = if s.mode == SkierMode::Airborne {
                let t = *takeoff.get_or_insert_with(|| {
                    println!(
                        "takeoff event at {:.3}s, position {:?}, velocity {:?}",
                        s.time, s.com, s.velocity
                    );
                    s.time
                });
                if s.time - t > 0.6 {
                    assert!(s.trick.turned[0].abs() > 0.8);
                    return;
                }
                InputFrame::from_axes(1., 0., 0., 0., Buttons::default())
            } else {
                InputFrame::default()
            };
            // Include the first unloaded ticks, before Takeoff is announced.
            let guided = assist.guide(Some(&ride.sim), hand);
            let sim = &mut ride.sim;
            let v = sim.skier.velocity();
            let sent = hill.drive(sim, guided);
            assert_eq!(sim.skier.velocity(), v);
            sim.step(&hill, &sent);
            assert_ne!(sim.snapshot().mode, SkierMode::Crashed);
        }
        panic!("missed the jump");
    }
    // Before cutting the landing to match an unassisted glide, eight of
    // these nine approaches fell on the flat bottom of the gap.
    #[test]
    fn free_glide_lands_across_the_speed_band() {
        let chart = accents(14, &[]);
        for size in [0., 0.5, 1.] {
            let hill = Slope::cut(&[(5., size)], 14., &chart);
            for speed in [30., 36., 41.] {
                let mut rider = hill.ride();
                rider.sim.restart(
                    &hill,
                    Spawn {
                        speed: speed * (1. + GRADE * GRADE).sqrt(),
                        ..Slope::spawn()
                    },
                );
                let mut caught = false;
                for _ in 0..820 {
                    let s = rider.frame(InputFrame::default());
                    assert_ne!(s.mode, SkierMode::Crashed, "{size} at {speed} m/s");
                    for e in s.events {
                        if let SimEvent::Landing { speed: impact } = e
                            && s.com.z > hill.flights[0].lip
                        {
                            assert!(impact < 9., "{impact} on {size} at {speed} m/s");
                            caught = true;
                        }
                    }
                    if s.com.z > hill.flights[0].catch + 58. {
                        break;
                    }
                }
                assert!(caught, "{size} at {speed} m/s skipped the jump");
            }
        }
    }
}
