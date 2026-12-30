//! A run cut to the track. The same continuous snow underlies the contact
//! solver, the view and the light projected onto the course.
use super::{assist::FULL_EDGE, chart::Chart, fork::Fork, player::LEAD};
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
const RUN_IN: f64 = 111.;
// Keep room for a carve and an edge change before a box. A shorter
// flight gives this snow back to the runout.
const RECOVERY: f64 = 125.;
pub(super) const THROW: f64 = 0.31;

// At course speed the snow and drag put the skis down within a fraction
// of a beat of these times. Size zero still has room for one rotation.
const SHORT: f64 = 2.25;
const LONG: f64 = 3.60;
const PUSH: f64 = 0.10;

fn gap(size: f64) -> f64 {
    83. + 48. * size
}

// Only the brief extension off the lip. Leave the rest of the arc,
// including the whole descent, to gravity, drag and the skier.
fn kick(size: f64) -> f64 {
    18. + 17. * size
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
pub(super) struct Flight {
    pub lip: f64,
    pub catch: f64,
    pub size: f64,
}

#[derive(Clone, Copy)]
pub(super) struct Bends {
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
    fn bend(self, z: f64) -> f64 {
        self.width * self.frequency.powi(2) * (z * self.frequency).cos()
    }
}

pub(crate) struct Slope {
    pub(super) arc: Bends,
    profile: ContactProfile,
    knots: Vec<Knot>,
    rails: Vec<Rail>,
    pub(super) forks: Vec<Fork>,
    pub(super) flights: Vec<Flight>,
    end: f64,
    pub(super) turns: Vec<f64>,
}

impl Slope {
    pub(super) fn new(chart: &mut Chart, duration: f64) -> Self {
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
            let edge = lip.turn(z + 1.5, -1.14);
            let distance = gap(size);
            // Aim the backside along a ballistic trajectory at cruise.
            // This only cuts the snow. A pop or a deep carve can still
            // change the speed and the actual point of first contact.
            let launch = lip.grade + kick(size) * PUSH / PACE;
            let fall = 9.81 * distance / (PACE * PACE);
            let catch = Knot {
                z: z + distance,
                y: lip.y + distance * (launch - fall * 0.5),
                grade: -0.36 - 0.10 * size,
            };
            let trough = Knot {
                z: z + distance * 0.52,
                y: catch.y - catch.grade * distance * 0.095,
                grade: -0.14,
            };
            // Share a short gap proportionally between the catch
            // and the following incline. Keep both gradients continuous.
            let room = takeoffs.get(i + 1).map_or(1., |&(next, _)| {
                (((next - at) * PACE - distance - 3.) / (RUN_IN + RECOVERY)).clamp(0.9, 1.)
            });
            let out = catch.turn(catch.z + RECOVERY * room, GRADE);
            knots.extend([start, lip, edge, trough, catch, out]);
            flights.push(Flight {
                lip: z,
                catch: catch.z,
                size,
            });
        }
        Self::bridge(&mut rails, &knots, knots.last().unwrap().z, end, chart, arc);
        Self {
            arc,
            knots,
            forks: rails
                .iter()
                .enumerate()
                .map(|(i, r)| Fork::new(i, r))
                .collect(),
            rails,
            flights,
            turns: Vec::new(),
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

    pub(super) fn ride(self: &std::sync::Arc<Self>) -> crate::ride::Ride {
        let mut ride = crate::ride::Ride::on_hill(
            crate::ride::Hill::Descent(self.clone()),
            Self::spawn(),
            Default::default(),
            Default::default(),
            Default::default(),
        );
        let sim = ride.sim_mut().unwrap();
        sim.falls.landing = 17.;
        // At this pace a short rail bend can briefly unload a ski.
        // Let the rider recover the balance before declaring a loss.
        sim.skier.grind.tune.lost = 0.98;
        // Once the player opens up, allow the existing snow reach to
        // correct a larger rotation error. A held tuck stays demanding.
        let turns = &mut sim.skier.tune.tricks;
        turns.reach[0][1] = 0.90;
        turns.reach[1][1] = 1.35;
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

    pub(super) fn fork(&self, z: f64) -> Option<Fork> {
        let i = self.forks.partition_point(|f| f.end + 7. < z);
        self.forks.get(i).copied()
    }

    pub(super) fn nose(&self, z: f64) -> Option<&Rail> {
        let i = self.rails.partition_point(|r| r.lip().top.z < z - 4.25);
        self.rails.get(i)
    }

    /// Turn response ramps up over the approach and eases out past the
    /// last post. Only times are available here. The skier chooses a side.
    fn slalom(&self, time: f64) -> (f64, f64) {
        let i = self.turns.partition_point(|&at| at < time);
        let lead = self
            .turns
            .get(i)
            .map_or(0., |at| ((time - at + 1.16) / 0.32).clamp(0., 1.));
        let after = i.checked_sub(1).map_or(10., |j| time - self.turns[j]);
        // Ease out of the traverse, then settle the skis before a box.
        let input = lead.max(((0.33 - after) / 0.25).clamp(0., 1.));
        let support = lead.max(((1.60 - after) / 0.48).clamp(0., 1.));
        (input, support)
    }

    pub(crate) fn drive(&self, sim: &mut Sim, mut input: InputFrame) -> InputFrame {
        // Tailwind moves all four masses equally. It can't rotate the
        // skier, change the snow normal, or prescribe an airborne pose.
        let s = sim.snapshot();
        if s.mode == firn_sim::snapshot::SkierMode::Crashed {
            return InputFrame::default();
        }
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
        let jump = self
            .flights
            .iter()
            .find(|f| (f.lip - 2. ..f.catch + 14.).contains(&s.com.z));
        let dx = s.com.x - self.arc.x(s.com.z);
        let fork = self.fork(s.com.z).filter(|f| f.lip - s.com.z < 21.);
        let lift = jump
            .filter(|flight| (0.5..0.5 + PACE * PUSH).contains(&(s.com.z - flight.lip)))
            .map_or_else(
                || fork.map_or(0., |f| f.lift(s.com.z, dx)),
                |flight| kick(flight.size),
            );
        // A tucked grab keeps the legs drawn in. On the largest jumps
        // it needs an earlier cue than an ungrabbed flick.
        let warning = if s.trick.grab.is_some() {
            0.20 + jump.map_or(0., |f| 0.36 * (f.size - 0.55).max(0.))
        } else {
            0.20
        };
        let side = v.x - v.z * self.arc.tangent(s.com.z);
        // Matching the arc at speed needs lateral acceleration x″(z)·v_z².
        let bend = self.arc.bend(s.com.z) * v.z * v.z;
        let bank = bend * 0.095;
        let tether = if loaded {
            let (sweep, support) = self.slalom(s.time);
            // A little more purchase at light pressure, with room to
            // tighten the turn all the way to the end of stick travel.
            let edge = (input.steer() / FULL_EDGE).clamp(-1., 1.);
            let push = edge * (1.5 - 0.5 * edge.abs());
            let leaving = (push.abs() * 3.).min(1.);
            // Holding the outside line bypasses the gates. Pulling
            // across a held edge here can fold both legs on the run-in.
            let staying = ((-dx * push.signum() - 3.1) / 1.45).clamp(0., 1.) * leaving;
            let run_in = self
                .flights
                .iter()
                .find(|f| f.lip >= s.com.z - 2.)
                .map_or(0., |f| ((37. - (f.lip - s.com.z)) / 14.).clamp(0., 1.));
            let support = (support - (support - sweep) * leaving * (1. - run_in)) * (1. - staying);
            let sweep = sweep * (1. - staying);
            // Steer a traverse through the opening. Ease the outward
            // speed past the inner pole, leaving the full return edge
            // available. Releasing a tap should only gently drift back.
            let outward = ((-dx * push.signum() - super::slalom::INNER) / 1.55).clamp(0., 1.);
            let gate_speed = (-push * sweep * (10.5 - 7.5 * outward) - dx * 0.9).clamp(-9.8, 9.8);
            let open_speed = (-9.6 * push - dx * 0.38).clamp((-8.2 - dx) * 3.6, (8.2 - dx) * 3.6);
            let free = 1. - support.max(sweep);
            let banked = (push.abs() * 4.).max((dx.abs() - 0.8) * 1.3).clamp(0., 1.);
            // Set both skis for a square takeoff. Carry a wide line
            // over the lip without accelerating into the shoulder.
            let speed = gate_speed * support + open_speed * free * (1. - run_in);
            let speed = fork.map_or(speed, |f| f.divide(s.com.z, dx, side, speed));
            let mix = if fork.is_some() {
                1.
            } else {
                support + free * banked
            };
            let across = ((speed - side) * (8. + 5. * support)).clamp(-42., 42.);
            let weight = self
                .flights
                .iter()
                .find(|f| f.lip > s.com.z - 1.)
                .map_or(1., |f| {
                    0.18 + 0.82 * ((f.lip - s.com.z - 102.) / 36.).clamp(0., 1.)
                });
            let guide = (dx * 0.077 + side * 0.142 - bank).clamp(-0.94, 0.94);
            // Give both skis time to settle on impact. Only soften the
            // approach once the fork starts guiding the skis past the nose.
            let near_box = fork.is_some_and(|f| f.lip - s.com.z > -4.25 && dx.abs() < 3.);
            let catch = self
                .flights
                .iter()
                .any(|f| (-16. ..28.).contains(&(s.com.z - f.catch)));
            let guide = if near_box {
                (dx * 0.22 + side * 0.19 - bank).clamp(-0.45, 0.45)
            } else {
                guide
            };
            let shoulder = ((-dx * push.signum() - 6.) / 2.).clamp(0., 1.);
            let steer = input.steer()
                * (1. - shoulder * 0.87)
                * (0.73 - 0.23 * input.steer().abs())
                * if near_box {
                    0.28
                } else if catch {
                    0.18
                } else {
                    1.
                };
            // The traverse already follows the bend. Feeding its lateral
            // velocity back through the stick can put the skis onto the
            // opposite edge even while the player is holding the turn.
            let hand = if near_box || catch {
                0.
            } else {
                leaving * (1. - shoulder) * (1. - run_in)
            };
            let aim = steer + guide * (1. - 0.8 * mix) * (1. - hand);
            input.steer = (32767.
                * (weight * aim + sweep * steer * (1. - weight)).clamp(-0.66, 0.66))
            .round() as i16;
            mix * (across + bend)
        } else if jump.is_some() {
            (bend - dx * 0.65 - side * 1.3).clamp(-6., 6.)
        } else if !s.grind.on {
            (bend - dx * 0.36 - side * 1.65).clamp(-7., 7.)
        } else {
            0.
        };
        // A compressed stance coming out of a hard traverse can bottom
        // out on the curved run-in. Ease that load with the same updraft
        // only while the skis are planted on the rising part of the lip.
        let cushion = if loaded && grade > 0. {
            let gap = s.com.y - self.height(s.com.x, s.com.z);
            ((0.64 - gap) * 38.).clamp(0., 6.) * (grade / 0.08).min(1.)
        } else {
            0.
        };
        let dv = TICK * DVec3::new(tether, grade * acceleration + lift + cushion, acceleration);
        let jumping = jump.filter(|_| !loaded && !s.grind.on);
        let spread = release(
            s.trick.turned[1],
            s.trick.rate[1],
            sim.skier.control.flight.left,
            input.stance().abs() < 0.18,
            jumping.map(|f| f.size),
        );
        if loaded && s.mode == firn_sim::snapshot::SkierMode::Skiing {
            damp_switch_pitch(&mut sim.skier);
        }
        let skier = &mut sim.skier;
        catch_edge(skier, if loaded { grade } else { 0. });
        wind_up(&mut skier.tune.tricks, jumping.is_some());
        skier.tune.tricks.thumb = warning;
        skier.tune.tricks.opens[1] = spread;
        skier.upper.velocity += dv;
        skier.pelvis.velocity += dv;
        for boot in &mut skier.feet {
            boot.velocity += dv;
        }
        input
    }
}

// A fresh flick has already passed the gesture filter. Spend less of the
// jump deciding whether it is a trick and more of it carrying momentum.
// Only change how the skier throws, never a pose or the landing tolerance.
fn wind_up(turns: &mut firn_sim::skier::TrickTuning, jumping: bool) {
    let stock = firn_sim::skier::TrickTuning::default();
    if jumping {
        turns.tap = [0.07, 0.11];
        turns.plan[0][2] = 7.;
        turns.plan[1][2] = 5.25;
        turns.plan[2][2] = 4.8;
        turns.throw = THROW;
        turns.torque = [30., 30., stock.torque[2], 15., 0.02];
    } else {
        turns.tap = stock.tap;
        turns.plan = stock.plan;
        turns.throw = stock.throw;
        turns.torque = stock.torque;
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

/// How far to spread on release, as a multiplier of inertia. Use
/// the skier's actual angular speed and the solver's time to snow.
/// Coming up short calls for staying compact. A fast backflip needs
/// room to slow down after the skis pass overhead. Give the rider
/// normal inertia again once committed to a second rotation.
fn release(angle: f64, rate: f64, left: f64, released: bool, size: Option<f64>) -> f64 {
    use std::f64::consts::TAU;
    let back = -angle / TAU;
    let single = ((1.35 - back.abs()) / 0.20).clamp(0., 1.);
    // Keep the release cue stable while the stick is held.
    if !released || single == 0. {
        return 1.20 + 0.27 * single;
    }
    // A flick can now open before the cue. Keep the knees drawn in
    // on a short jump. Stretch earlier on a long backflip and ease
    // the extra extension away before a second rotation.
    let early = size.map_or(0., |size| {
        let first = ((1. - back.abs()) / 0.3).clamp(0., 1.);
        let extend = 0.8 * (2. * size - 1.).max(0.) * (back / 0.10).clamp(0., 1.);
        let compact = 0.28 * (1. - size / 0.4).max(0.);
        first * (extend - compact)
    });
    if back <= 0.20 {
        return (1.20 + 0.27 * single + early).max(1.);
    }
    let end = back - rate / TAU * left;
    // The inverted skier slows briefly even on a good arc. Leave a
    // band for that slowdown before drawing the knees back in. Spread
    // through the inversion so the skis can still reach for the slope.
    let fast = ((end - 0.90) / 0.14).clamp(0., 1.);
    let slow = ((0.84 - end) / 0.12).clamp(0., 1.);
    let open = ((back - 0.42) / 0.18).clamp(0., 1.);
    let compact = ((back - 0.20) / 0.28).clamp(0., 1.);
    (1.20 + (0.27 + 0.47 * fast * open - 0.22 * slow * compact) * single + early).max(1.)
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

impl Terrain for Slope {
    fn surface(&self, x: f64, z: f64) -> SurfacePoint {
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
    fn leading_a_gate_keeps_taps_holds_and_reversals_distinct() {
        use crate::rhythm::assist::Assist;
        use firn_sim::input::Buttons;

        let mut hill = Slope::new(&mut accents(4, &[]), 4.);
        hill.turns = vec![2., 2.8];
        let hill = Arc::new(hill);
        // Start from the same glide 750 ms before the post. Measure
        // across the actual bend, positive to the player's right.
        let trace = |edge: f64, frames: usize| {
            let mut ride = hill.ride();
            let mut assist = Assist::default();
            let mut offsets = [0.; 3];
            for frame in 0..672 {
                let x = match frame {
                    0..300 => 0.,
                    300..480 if frame < 300 + frames => edge,
                    480.. if frames == 180 => -edge,
                    _ => 0.,
                };
                let input = InputFrame::from_axes(x, 0., 0., 0., Buttons::default());
                ride.advance_driven(1. / 240., |r| assist.guide(&hill, r, input), |_| {});
                let s = ride.snapshot();
                assert_ne!(s.mode, SkierMode::Crashed);
                if let Some(i) = [420, 480, 672].iter().position(|&f| f == frame + 1) {
                    offsets[i] = hill.arc.x(s.com.z) - s.com.x;
                }
            }
            offsets
        };
        let neutral = trace(0., 0);
        for side in [-1., 1.] {
            let tap = trace(0.75 * side, 24);
            let light = trace(0.305 * side, 180);
            let hard = trace(0.94 * side, 180);
            println!("{side}: neutral {neutral:?}, tap {tap:?}, light {light:?}, hard {hard:?}");
            assert!((tap[0] - neutral[0]) * side > 0.3);
            assert!((light[1] - neutral[1]) * side > 1.25);
            assert!((hard[1] - light[1]) * side > 0.35);
            assert!(hard[2] * side < -1.25);
        }
    }

    #[test]
    fn a_light_edge_can_pass_either_side_of_a_box() {
        use crate::rhythm::assist::Assist;
        use firn_sim::input::Buttons;

        let hill = Arc::new(Slope::cut(&[], 6., &accents(6, &[1., 2., 3.])));
        let lip = hill.forks[0].lip;
        for edge in [-0.305, 0., 0.305] {
            let mut ride = hill.ride();
            let mut assist = Assist::default();
            let mut offset = None;
            let mut grind = false;
            for _ in 0..960 {
                let remaining = lip - ride.snapshot().com.z;
                let turn = if (0. ..1.2 * PACE).contains(&remaining) {
                    edge
                } else {
                    0.
                };
                let input = InputFrame::from_axes(turn, 0., 0., 0., Buttons::default());
                ride.advance_driven(1. / 240., |r| assist.guide(&hill, r, input), |_| {});
                let s = ride.snapshot();
                assert_ne!(s.mode, SkierMode::Crashed);
                grind |= s.grind.on;
                if s.com.z >= lip {
                    offset.get_or_insert(hill.arc.x(s.com.z) - s.com.x);
                }
            }
            let x = offset.unwrap();
            println!("edge {edge}: offset {x:.2} m at lip, grind {grind}");
            assert_eq!(grind, edge == 0.);
            if edge != 0. {
                assert!(x * edge.signum() > 2.6);
            }
        }
    }

    #[test]
    fn a_slow_backflip_opens_less_and_a_fast_one_more() {
        use std::f64::consts::TAU;
        let opening = |turn, speed| release(-TAU * turn, -TAU * speed, 1., true, None);
        let ready = opening(0.70, 0.17);
        assert!(opening(0.70, 0.08) < ready);
        assert!(opening(0.70, 0.42) > ready);
        assert_eq!(opening(0., 0.), ready);
        assert_eq!(release(-TAU * 0.70, -TAU * 0.42, 1., false, None), ready);
        assert_eq!(opening(-0.70, -0.42), ready);
        assert_eq!(opening(1.50, 0.48), 1.20);
    }

    #[test]
    fn switch_pitch_stays_quiet_on_a_glide_and_held_carves() {
        use crate::rhythm::Stage;
        use firn_sim::input::Buttons;
        for edge in [0., -0.9, 0.9] {
            let (mut stage, mut line) = Stage::course(accents(8, &[]), 8.);
            let mut previous = None::<[f64; 2]>;
            let mut peak = 0_f64;
            let mut start = 0.;
            for frame in 1..=300 {
                let buttons = if frame == 60 {
                    Buttons::SWITCH
                } else {
                    Buttons::default()
                };
                let steer = if frame > 180 { edge } else { 0. };
                let input = InputFrame::from_axes(steer, 0., 0., 0., buttons);
                stage.advance(&mut line, frame as f64 / 60. - LEAD, input, false);
                assert_ne!(stage.snap.mode, SkierMode::Crashed);
                if frame < 180 {
                    continue;
                }
                assert!(stage.ride.sim().unwrap().skier.tricks.in_switch());
                let s = &stage.snap;
                let offset = s.com.x - stage.hill.arc.x(s.com.z);
                if frame == 180 {
                    start = offset;
                }
                if frame == 300 && edge != 0. {
                    assert!((start - offset) * edge.signum() > 7.);
                }
                let pitch = s.skis.map(|ski| ski.pose.forward().y.asin().to_degrees());
                if let Some(last) = previous.replace(pitch) {
                    for (a, b) in pitch.into_iter().zip(last) {
                        peak = peak.max((a - b).abs());
                    }
                }
            }
            assert!(peak < 1., "edge {edge}, pitch jumped {peak} degrees");
        }
    }

    #[test]
    fn switch_pitch_damping_only_touches_a_loaded_ski_on_snow() {
        use firn_sim::input::Buttons;
        let hill = Arc::new(Slope::new(&mut accents(6, &[]), 6.));
        let mut ride = hill.ride();
        for frame in 1..=180 {
            let buttons = if frame == 60 {
                Buttons::SWITCH
            } else {
                Buttons::default()
            };
            ride.advance(
                1. / 60.,
                InputFrame {
                    buttons,
                    ..InputFrame::default()
                },
            );
        }
        let skier = &mut ride.sim_mut().unwrap().skier;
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
        let hill = Arc::new(Slope::new(&mut accents(6, &[]), 6.));
        let mut ride = hill.ride();
        let skier = &mut ride.sim_mut().unwrap().skier;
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
            assert!((hill.surface(0., f.catch).dhdz + 0.36 + 0.1 * f.size).abs() < 1e-9);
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
    fn a_quarter_second_to_release_grabbed_singles_and_doubles() {
        use crate::rhythm::{Stage, chart::Accent};
        use firn_sim::{input::Buttons, skier::Landed};
        for (hz, span, flips) in [
            (30_usize, 3.60, -2),
            (60, 3.60, -2),
            (120, 3.60, -2),
            (30, 2.25, -1),
            (60, 2.94, -1),
            (120, 3.00, -1),
            (170, 2.88, -1),
        ] {
            // Save the highest-ranked lift for later so we can vary the
            // first single all the way up to the second-flip threshold.
            let (mut stage, mut line) = if flips == -2 {
                Stage::course(accents(12, &[5.5, 9.1]), 12.)
            } else {
                let mut chart = accents(26, &[]);
                chart.accents = [(5.5, 0.96), (5.5 + span, 0.5), (19., 1.)]
                    .map(|(at, strength)| Accent {
                        at,
                        strength,
                        bright: 0.4,
                        gate: None,
                    })
                    .to_vec();
                let (stage, line) = Stage::course(chart, 26.);
                let planned = SHORT + stage.hill.flights[0].size * (LONG - SHORT);
                assert!((planned - span).abs() < 0.01);
                (stage, line)
            };
            let mut open = None;
            let mut clean = false;
            for frame in 1..=13 * hz {
                let t = frame as f64 / hz as f64 - LEAD;
                let s = &stage.snap;
                if stage.let_go() {
                    open.get_or_insert(frame + hz.div_ceil(4));
                }
                // The first prompt was visible on the previous draw.
                if open.is_some_and(|at| frame < at) {
                    assert!(stage.let_go(), "cue ended early at {hz} Hz, t={t:.3}");
                }
                let input = if s.mode == SkierMode::Airborne
                    && open.is_none_or(|after| frame < after)
                {
                    InputFrame::from_axes(0., -1., 0., 0., Buttons::default()).with_body(0., -1.)
                } else {
                    InputFrame::default()
                };
                stage.advance(&mut line, t, input, false);
                if open.is_some_and(|at| frame >= at) {
                    assert!(!stage.let_go(), "cue after release at {hz} Hz");
                }
                assert_ne!(stage.snap.mode, SkierMode::Crashed, "t={t:.3}");
                clean |= stage.snap.events.iter().any(|event| {
                    matches!(event, SimEvent::Trick { trick, landed: Landed::Clean }
                    if trick.flips == flips && trick.grab.is_some())
                });
            }
            assert!(open.is_some() && clean, "{hz} Hz, {span} s");
        }
    }

    #[test]
    fn opening_a_grabbed_backflip_early_turns_a_double_into_a_clean_single() {
        use crate::rhythm::assist::Assist;
        use firn_sim::{input::Buttons, skier::Landed};

        // Same first press on every jump. On the summit only the held
        // tuck should go round twice. Observe the real contacts at 1 kHz.
        for (size, release, expected, rise) in [
            (0., 0.35, -1, 1.4..1.9),
            (0.5, 0.35, -1, 3.1..3.6),
            (1., 0.35, -1, 5.3..5.8),
            (1., 1.95, -2, 5.3..5.8),
        ] {
            let hill = Arc::new(Slope::cut(&[(5.5, size)], 14., &accents(14, &[])));
            let flight = hill.flights[0];
            let mut ride = hill.ride();
            let mut assist = Assist::default();
            let mut launch = None;
            let mut top = 0.0_f64;
            let mut touch = None;
            let mut verdict = None;
            let mut quarter = None;
            for frame in 0..720 {
                let t = frame as f64 / 60. - LEAD - 5.5;
                let hand = if (0.15..release).contains(&t) {
                    InputFrame::from_axes(0., -1., 0., 0., Buttons::default()).with_body(0., -1.)
                } else {
                    InputFrame::default()
                };
                ride.advance_driven(
                    1. / 60.,
                    |ride| assist.guide(&hill, ride, hand),
                    |s| {
                        let t = s.time - LEAD - 5.5;
                        assert_ne!(s.mode, SkierMode::Crashed, "size {size}, t={t}");
                        if s.com.z > flight.lip && touch.is_none() {
                            let y = *launch.get_or_insert(s.com.y);
                            top = top.max(s.com.y - y);
                            if s.trick.turned[1] < -std::f64::consts::FRAC_PI_2 {
                                quarter.get_or_insert(t);
                            }
                        }
                        for event in &s.events {
                            match event {
                                SimEvent::Landing { speed } => {
                                    assert!((1. ..7.).contains(speed));
                                    touch.get_or_insert(t);
                                }
                                SimEvent::Trick { trick, landed } if trick.grab.is_some() => {
                                    verdict = Some((trick.flips, *landed));
                                }
                                _ => {}
                            }
                        }
                    },
                );
            }
            assert!(rise.contains(&top), "size {size}, rose {top} m");
            assert!(quarter.unwrap() < 0.83);
            assert!((touch.unwrap() - (SHORT + (LONG - SHORT) * size)).abs() < 0.15);
            assert_eq!(verdict, Some((expected, Landed::Clean)), "size {size}");
        }
    }

    #[test]
    fn switch_can_unwind_a_carve_on_the_ramp_and_ride_out() {
        use crate::rhythm::assist::Assist;
        use firn_sim::input::Buttons;
        let hill = Arc::new(Slope::cut(&[(5., 0.5)], 14., &accents(14, &[])));
        let mut ride = hill.ride();
        let mut assist = Assist::default();
        let mut touched = false;
        for frame in 0..660 {
            let remaining = hill.flights[0].lip - ride.snapshot().com.z;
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
            let s = ride.advance_driven(1. / 60., |ride| assist.guide(&hill, ride, hand), |_| {});
            assert_ne!(s.mode, SkierMode::Crashed, "frame {frame}");
            if remaining < 40. {
                assert!(ride.sim().unwrap().skier.tricks.in_switch());
            }
            touched |= remaining < 0.
                && s.events
                    .iter()
                    .any(|e| matches!(e, SimEvent::Landing { .. }));
        }
        assert!(touched);
    }

    #[test]
    fn neutral_sticks_clear_the_largest_gap_at_the_music_clock() {
        let mut chart = accents(14, &[0.5, 1.8, 2.6, 6., 9.6]);
        let slope = Arc::new(Slope::new(&mut chart, 14.));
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
        assert!(rail && (23. ..25.).contains(&peak), "{rail} {peak}");
        assert!((takeoff.unwrap() - 6.).abs() < 0.08);
        assert!((landing.unwrap() - 9.6).abs() < 0.16);
    }
}
