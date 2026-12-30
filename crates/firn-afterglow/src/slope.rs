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

mod banks;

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
    pub center: f64,
    bypass: [Knot; 3],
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
    banks: banks::Banks,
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
        // The steel and lights follow the same drainage as the banks.
        let arc = Bends {
            width: 7.5,
            frequency: 0.014,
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
            flights.push(Flight::new(start, lip, catch, out, size, i));
        }
        Self::bridge(&mut rails, &knots, knots.last().unwrap().z, end, chart, arc);
        Self {
            arc,
            banks: banks::Banks::new(chart, end, arc),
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
        // A flick released before the takeoff signal (120 ms of air)
        // has to finish in an open posture. Later pushes can stay tucked.
        turns.plan[1][1] = if skier.control.flight.air < 0.12 {
            1.065
        } else {
            firn_sim::skier::TrickTuning::default().plan[1][1]
        };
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
        let i = self.flights.partition_point(|f| f.bypass[2].z < z);
        if let Some(flight) = self.flights.get(i) {
            flight.blend(x, z, &mut point);
        }
        self.banks.apply(self.arc, x, z, &mut point);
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
mod tests;
