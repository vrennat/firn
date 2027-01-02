//! A run cut to the track. The same continuous snow underlies the contact
//! solver, the view and the light projected onto the course.
use super::{LEAD, chart::Chart, fork::Fork};
use firn_sim::{
    grind::{Leg, LipPlan, Mode, Plan, Rail, Style},
    input::InputFrame,
    sim::{Sim, Spawn, TICK},
    snow::{ContactProfile, SnowPreset, SurfaceDesc},
    terrain::{Bounds, Obstacle, SurfacePoint, Terrain},
    test_hill::Plane,
};
use glam::DVec3;

mod banks;
mod hop;
mod timing;
mod variety;
use timing::Timing;
use variety::Variety;

pub const PACE: f64 = 36.;
// The skier starts at race speed, then loses forward speed on the
// run-ins and in flight. This only places terrain. A tuck, carve or
// brake still changes the time at which the skis actually get there.
const CRUISE: f64 = 32.5;
const START: f64 = 6.;

fn distance_at(song_time: f64) -> f64 {
    (song_time + LEAD) * PACE - (song_time - START).max(0.) * (PACE - CRUISE)
}

fn time_at(z: f64) -> f64 {
    let beyond = (z - distance_at(START)).max(0.);
    (z - beyond) / PACE - LEAD + beyond / CRUISE
}

const GRADE: f64 = -0.28;
const RUN_IN: f64 = 111.;
// Keep room for a carve and an edge change before a box. A shorter
// flight gives this snow back to the runout.
const RECOVERY: f64 = 125.;
const MIN_BETWEEN: f64 = (RUN_IN + RECOVERY) * 0.9 + 3.;

// Measured launch speeds across the three ramp sizes, including air drag.
// The old jump assumed a speed boost. Match the landing to a free glide.
const SHORT: f64 = 1.50;
const LONG: f64 = 2.60;
const BIG_AIR: f64 = 0.86;

fn hang(size: f64) -> f64 {
    SHORT + (LONG - SHORT) * size
}

fn size_for_hang(span: f64) -> f64 {
    ((span - SHORT) / (LONG - SHORT)).clamp(0., 1.)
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

/// The valley with its jumps and boxes lies side by side with itself this far
/// apart, m, so that there is always one close by. It is wider than the
/// shoulders of the biggest jump, which fade out before the next begins.
pub const WIDE: f64 = 84.;
/// Valleys with boxes to each side of the first. Farther than anybody gets in a song.
const VALLEYS: i32 = 22;
/// Time in the air from which a skier has jumped and not only bumped, s.
const JUMPED: f64 = 0.6;
/// A box takes a skier who is at most this far off its direction, degrees, and
/// one who jumps at it on purpose this far.
const CROOKED: [f64; 2] = [5., 7.];

/// How far to the side each valley with boxes lies, in the order of the boxes.
pub fn valleys() -> impl Iterator<Item = f64> {
    (-VALLEYS..=VALLEYS).map(|v| WIDE * f64::from(v))
}

/// Where `x` is as seen from `middle`, or from its copy in the nearest valley.
pub(crate) fn off(x: f64, middle: f64) -> f64 {
    let d = x - middle;
    d - WIDE * (d / WIDE).round()
}

impl Bends {
    /// The middle of the valley nearest to `x`.
    pub fn near(self, x: f64, z: f64) -> f64 {
        x - off(x, self.x(z))
    }
    pub fn x(self, z: f64) -> f64 {
        self.width * (1. - (z * self.frequency).cos())
    }
    pub fn tangent(self, z: f64) -> f64 {
        self.width * self.frequency * (z * self.frequency).sin()
    }
}

pub struct Slope {
    #[cfg(test)]
    timing: Timing,
    /// Which of the many hills for this song.
    pub seed: u32,
    swell: super::swell::Swell,
    pub arc: Bends,
    banks: banks::Banks,
    profile: ContactProfile,
    knots: Vec<Knot>,
    /// Boxes of the first valley, down the hill.
    boxes: Vec<Rail>,
    /// Those of every valley, one valley after the other.
    rails: Vec<Rail>,
    pub forks: Vec<Fork>,
    pub flights: Vec<Flight>,
}

struct Launch {
    at: f64,
    rank: f32,
    rise: f32,
    lift: f64,
    featured: bool,
}

/// Jumps after the last strong beat, by the same clock. Somebody in a tuck gets
/// that far a minute early, and there must still be something to jump. Big and
/// middling ones take turns, never at the same distance. Who keeps to the clock
/// gets a middling one while the song fades, with time to land.
fn onwards(chart: &Chart, last: f64, duration: f64, seed: u32) -> Vec<(f64, f64)> {
    const LAND: f64 = 9.;
    const FASTEST: f64 = 1.3;
    let mut vary = Variety::onwards(seed);
    let mut all: Vec<(f64, f64)> = Vec::new();
    let mut at = last;
    while at < FASTEST * duration {
        let [apart, size] = vary();
        at += apart;
        if (duration - LAND..duration + 2.).contains(&at) {
            at = duration + 2.;
        }
        at = landing_beat(chart, at, 0.3, 0.3).unwrap_or(at);
        let big = at > duration && all.last().is_none_or(|(_, before)| *before < 0.75);
        let size = if big {
            0.8 + 0.2 * size
        } else {
            0.4 + 0.25 * size
        };
        // As long as there is a beat, come down on one too.
        let land = landing_beat(chart, at + hang(size), 0.25, 0.25);
        all.push((at, land.map_or(size, |beat| size_for_hang(beat - at))));
    }
    all
}

fn landing_beat(chart: &Chart, goal: f64, early: f64, late: f64) -> Option<f64> {
    let i = chart.beats.partition_point(|t| *t < goal - early);
    chart.beats[i..]
        .iter()
        .copied()
        .take_while(|t| *t <= goal + late)
        .min_by(|a, b| (a - goal).abs().total_cmp(&(b - goal).abs()))
}

// Keep a full crest unless a nearby beat fits without cutting it short.
fn full_landing(chart: &Chart, at: f64) -> f64 {
    landing_beat(chart, at + LONG, 0.14, 0.08).unwrap_or(at + LONG)
}

impl Launch {
    fn size(&self, chart: &Chart, duration: f64, first: bool) -> f64 {
        let at = self.at;
        let summit = first || self.featured;
        let favourite = if summit {
            1.
        } else {
            (self.rank as f64 * 0.27 + self.lift).clamp(0.08, 0.74)
        };
        // Match the catch to another accent where possible.
        let ideal = at + SHORT + (LONG - SHORT) * favourite;
        let distance = |t: f64| (t - ideal).abs();

        let next = if self.featured {
            full_landing(chart, at)
        } else {
            let i = chart.accents.partition_point(|a| a.at < at + SHORT - 0.08);
            chart.accents[i..]
                .iter()
                .map(|a| a.at)
                .take_while(|t| *t < at + LONG + 0.08)
                .filter(|&t| {
                    (summit || t - at < LONG - 0.25) && t + 0.6 < duration && distance(t) < 0.48
                })
                .min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
                .unwrap_or_else(|| match summit {
                    true => full_landing(chart, at),
                    false => landing_beat(chart, ideal, 0.25, 0.25).unwrap_or(ideal),
                })
        };
        let span = (next - at).min(duration - at - 0.6);
        size_for_hang(span)
    }
}

// A steady pulse can quantize every landing to the same interval.
// When three similar jumps repeat at high energy, keep the first
// and make a short jump lead into a full crest on the same takeoffs.
fn vary_repeats(chart: &Chart, jumps: &mut [(f64, f64)]) {
    for i in 2..jumps.len() {
        let (at, size) = jumps[i];
        if jumps[i - 2..=i]
            .iter()
            .any(|&(t, s)| s > BIG_AIR || (s - size).abs() > 0.16 || chart.light(t).section < 0.65)
            || phrase_lip(chart, at) != Some(at)
        {
            continue;
        }
        let high = size_for_hang(full_landing(chart, at) - at);
        if let Some(&(next, _)) = jumps.get(i + 1)
            && distance_at(next) - distance_at(at) < gap(high) + MIN_BETWEEN
        {
            continue;
        }
        jumps[i].1 = high;
        let (start, low) = &mut jumps[i - 1];
        if let Some(beat) = landing_beat(chart, *start + SHORT, 0.02, 0.31) {
            *low = low.min(size_for_hang(beat - *start));
        }
    }
}

// Four measured intervals around a change distinguish a sustained
// phrase from an isolated hit. Launch into a lift. On a breakdown,
// take the preceding beat so the cut can arrive near the apex.
fn phrase_lip(chart: &Chart, at: f64) -> Option<f64> {
    let falling = chart.light(at - 1.).section - chart.light(at + 1.).section > 0.35;
    let target = if falling { at - 1.3 } else { at };
    let lo = chart.beats.partition_point(|t| *t < target - 4.);
    let hi = chart.beats.partition_point(|t| *t <= target + 4.);
    let beats = &chart.beats[lo..hi];
    if !beats
        .windows(5)
        .any(|b| b[4] - b[0] <= 3.4 && b[0] <= target + 0.84 && b[4] >= target - 0.84)
    {
        return None;
    }
    if falling {
        let gap = |t: f64| (target - t).abs();
        if let Some(beat) = beats
            .iter()
            .copied()
            .filter(|t| *t >= 3. && gap(*t) < 0.33)
            .min_by(|a, b| gap(*a).total_cmp(&gap(*b)))
        {
            return Some(beat);
        }
    }
    Some(at)
}

impl Slope {
    pub fn new(chart: &mut Chart, duration: f64, seed: u32) -> Self {
        let mut vary = Variety::launches(seed);
        // Choose launches by contrast, so a lift into a loud passage wins
        // over one more onset inside it. Keep enough flat snow to grind.
        let mut rate = |at: f64, strength: f32| {
            let after = chart.light(at + 1.).section;
            let lift = after - chart.light(at - 1.).section;
            let [luck, height] = vary();
            Launch {
                at,
                rank: strength + 1.7 * lift + 0.3 * after + luck as f32,
                rise: lift,
                lift: height,
                featured: false,
            }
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
        for change in chart.changes().filter(|t| *t >= 3. && *t + 5.4 < duration) {
            let phrase = phrase_lip(chart, change);
            let at = phrase.unwrap_or(change);
            if let Some(cue) = candidates
                .iter_mut()
                .find(|c| (c.at - at).abs() <= super::line::WINDOW)
            {
                cue.rank += CHANGE;
                cue.featured = phrase.is_some();
            } else if chart.light(at).presence > 0.5 && chart.light(at + 0.8).presence > 0.5 {
                candidates.push(Launch {
                    featured: phrase.is_some(),
                    ..rate(at, 0.52 + CHANGE)
                });
            }
        }
        candidates.sort_by(|a, b| {
            b.featured
                .cmp(&a.featured)
                .then_with(|| b.rank.total_cmp(&a.rank))
        });
        let mut takeoffs: Vec<(f64, f64)> = Vec::new();
        // Choose the strongest lifts first, leaving room for boxes.
        // A second pass can fit a transition into a long gap without
        // crowding out the main jump or cutting across its landing.
        for fill in [false, true] {
            for launch in &candidates {
                let at = launch.at;
                if fill && (launch.rank < 0.26 || launch.rise < -0.08) {
                    continue;
                }
                let size = launch.size(chart, duration, takeoffs.is_empty());
                let fits = takeoffs.iter().all(|&(other, height)| {
                    let prior = if other < at { height } else { size };
                    if fill || launch.featured {
                        // Compress each approach and runout by at
                        // most a tenth when fitting an extra transition.
                        (distance_at(other) - distance_at(at)).abs() - gap(prior) >= MIN_BETWEEN
                    } else {
                        (other - at).abs() >= 12.4
                    }
                });
                if fits {
                    takeoffs.push((at, size));
                }
            }
        }
        takeoffs.sort_by(|a, b| a.0.total_cmp(&b.0));
        vary_repeats(chart, &mut takeoffs);
        for &(at, _) in &takeoffs {
            chart.mark_takeoff(at);
        }
        // A song with nothing to jump on keeps its quiet hill.
        if let Some(&(last, _)) = takeoffs.last() {
            takeoffs.extend(onwards(chart, last, duration, seed));
        }
        Self::cut(&takeoffs, duration, chart, seed)
    }

    fn cut(takeoffs: &[(f64, f64)], duration: f64, chart: &Chart, seed: u32) -> Self {
        let mut variety = Variety::new(seed);
        let timing = Timing::new(takeoffs);
        let to = takeoffs.last().map_or(0., |t| t.0 + 6.).max(duration);
        let end = timing.distance_at(to);
        let cues: Vec<_> = chart
            .accents
            .iter()
            .map(|a| a.at)
            // Past the end there is no beat to lay a box on, but still room for some.
            .chain((1..).map(|i| duration + 1.5 * f64::from(i)))
            .take_while(|t| *t < to)
            .map(|t| timing.distance_at(t))
            .collect();
        // The steel and lights follow the same drainage as the banks.
        let arc = variety.arc;
        let mut knots = vec![Knot {
            z: 0.,
            y: 1800.,
            grade: GRADE,
        }];
        let mut flights = Vec::new();
        let mut rails = Vec::new();
        for (i, &(at, size)) in takeoffs.iter().enumerate() {
            // The approach costs about 3.5 m to friction and drag.
            let target = timing.distance_at(at);
            let z = target - 3.45;
            let from = knots.last().copied().unwrap();
            let start = from.extend((z - RUN_IN).max(from.z + 2.));
            Self::bridge(&mut rails, &knots, from.z, start.z, &cues, &mut variety);
            let lip = start.turn(z, 0.12 + size * 0.095);
            let edge = lip.turn(z + 2.4, -0.055);
            let distance = gap(size);
            // A tabletop rolls onto a long down-slope. Slower launches
            // catch the top of it and a strong pop lands further down.
            // Later approaches have spent some of their entry speed.
            // Lower the whole catch so a slower arc clears the deck
            // without leaving a flat shelf at the point of impact.
            let drop = if i == 0 { 0. } else { 2.2 + size };
            let catch = Knot {
                z: z + distance,
                y: lip.y + distance * lip.grade - 4.905 * hang(size).powi(2) + 0.4 - drop,
                grade: -0.21 - 0.20 * size,
            };
            let deck = catch.extend(z + distance * 0.65);
            // Share a short gap proportionally between the catch
            // and the following incline. Keep both gradients continuous.
            let room = takeoffs.get(i + 1).map_or(1., |&(next, _)| {
                ((timing.distance_at(next) - target - distance - 3.) / (RUN_IN + RECOVERY))
                    .clamp(0.9, 1.)
            });
            knots.extend([start, lip, edge, deck, catch]);
            // A full tuck can carry another 90 m past the normal
            // landing. Roll back into a steeper pitch under that arc,
            // gently enough that a shorter landing stays loaded.
            let tail = if size > BIG_AIR {
                let near = catch.turn(catch.z + 22., -0.34);
                let far = near.turn(catch.z + 89., -0.50);
                knots.extend([near, far]);
                far
            } else {
                catch
            };
            let out = tail.turn(catch.z + RECOVERY * room, GRADE);
            knots.push(out);
            flights.push(Flight::new(
                start,
                lip,
                catch,
                out,
                size,
                i + variety.hips,
                arc,
            ));
        }
        let from = knots.last().unwrap().z;
        Self::bridge(&mut rails, &knots, from, end, &cues, &mut variety);
        let forks = rails
            .iter()
            .enumerate()
            .map(|(i, r)| Fork::new(i + variety.hits, r))
            .collect::<Vec<_>>();
        let all = valleys()
            .flat_map(|x| rails.iter().map(move |r| r.moved(DVec3::X * x)))
            .collect();
        Self {
            arc,
            banks: banks::Banks::new(chart, end, &mut variety, &flights, &forks, &timing),
            seed,
            #[cfg(test)]
            timing,
            swell: super::swell::Swell::new(chart),
            knots,
            forks,
            boxes: rails,
            rails: all,
            flights,
            profile: Plane::preset(0., SnowPreset::FirmGroomed).profile,
        }
    }

    fn bridge(
        rails: &mut Vec<Rail>,
        knots: &[Knot],
        from: f64,
        to: f64,
        cues: &[f64],
        variety: &mut Variety,
    ) {
        let arc = variety.arc;
        // The nose and the first loaded ski are a few metres apart.
        // Reserve a run-up and space to pop off before the next kicker.
        let spare = (to - from - 98.).clamp(0., 45.);
        let mut after = from + 30. + variety.rails.unit() * spare;
        while let Some(cue) = cues
            .iter()
            .copied()
            .find(|&z| z > after - 10. && z < to - 23.)
        {
            if to - after < 68. {
                break;
            }
            let z = (cue - 5.).clamp(after, to - 68.);
            let limit = (to - 28.).min(z + variety.rails.range(66., 106.));
            let end = cues
                .iter()
                .copied()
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

    /// Match fall and rail recovery to the speed of the ridge.
    pub fn tune(sim: &mut Sim) {
        sim.falls.landing = 17.;
        // At this pace a short rail bend can briefly unload a ski.
        // Let the rider recover the balance before declaring a loss.
        sim.skier.grind.tune.lost = 0.98;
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

    pub(crate) fn crosses_drift(&self, low: f64, high: f64, z: f64) -> bool {
        self.banks.crosses_drift(low, high, z)
    }

    /// The boxes of the first valley. Those of the others are the same ones moved.
    pub fn boxes(&self) -> &[Rail] {
        &self.boxes
    }

    pub fn nose(&self, z: f64) -> Option<&Rail> {
        let i = self.boxes.partition_point(|r| r.lip().top.z < z - 4.25);
        self.boxes.get(i)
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

        let z = s.com.z;
        let along = self.fork(z).is_some_and(|f| z > f.lip + 1.5 && z < f.end);

        let skier = &mut sim.skier;
        // Race posture in a glide, lower still in a tuck. Opening a
        // wedge exposes the full standing area again. Gravity, snow and
        // quadratic drag set the speed, including after a brake check.
        skier.tune.drag_area = [0.24 + 0.41 * skier.control.wedge(), 0.15];

        // More bite across the path, with the solver's usual roll-in,
        // weight transfer and low-speed turn rate. Never aim at a line.
        skier.tune.steady.bend[0] = 1.1;
        skier.tune.steady.bend[2] = 0.4;

        // A curved box can support a turn under load. Don't pull either
        // ski towards it during the approach. Only prepare the
        // rail stance for a trajectory over the actual width of the box.
        skier.grind.tune.reach[1] = 0.;
        skier.tune.rail_guide = skier.grind.tune.blend[0];
        // Skis that stop on the deck while the body slides on across it are a
        // fall. Whoever comes at more of an angle glides over instead.
        // Partway along, the box belongs to somebody who jumps on. Skis that go
        // light for a moment while they cross its edge have not chosen it.
        let flight = &skier.control.flight;
        let jumped = skier.tricks.popped() || flight.air + flight.left > JUMPED;
        // From the front the game has lined them up with it by then.
        let free = skier.grind.mode == Mode::Free;
        // After a pop the pull in the air stops the drift across the box before
        // the skis are down. Without it the body slides on over them.
        let meant = skier.tricks.popped();
        skier.grind.tune.reach[2] = if meant {
            CROOKED[1]
        } else if along && free && !jumped {
            0.
        } else {
            CROOKED[0]
        };
        let pull = firn_sim::grind::GrindTuning::default().pull;
        skier.grind.tune.pull = if skier.grind.touching() {
            pull
        } else if meant {
            [0., pull[1]]
        } else {
            [0.; 2]
        };

        // Short, deliberate throws work off any real lip. The solver
        // reads the player's release and estimates its own time to snow.
        let turns = &mut skier.tune.tricks;
        let normal = firn_sim::skier::TrickTuning::default();
        let air = skier.control.flight.air;
        // On long flights a held spin can draw in farther over the next
        // half second. Opening restores inertia, and the player still
        // supplies the throw and decides when to release.
        let long_air = ((air - 1.) * 2.).clamp(0., 1.);
        turns.draws[0] = normal.draws[0] + (0.59 - normal.draws[0]) * long_air;
        // Keep the short pop's catch. Off a big lip, leave a little yaw
        // for the loaded skis to scrub off. A flip still needs room to
        // get the bases back under the skier.
        turns.reach[0][1] = 0.90 - 0.25 * long_air;
        turns.reach[1][1] = 1.35 - 0.10 * long_air;
        // A flick released before the takeoff signal (120 ms of air)
        // has to finish in an open posture. Later pushes can stay tucked.
        turns.plan[1][1] = if air < 0.12 { 1.065 } else { normal.plan[1][1] };
        turns.tap = [0.07, 0.11];
        turns.throw = 0.31;
        turns.torque = [30., 30., turns.torque[2], 15., 0.02];

        if loaded {
            damp_switch_pitch(skier);
        }
        catch_edge(skier, grade);
        self.hop(sim, input)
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

    /// Seconds from the nearest beat and the nearest strong beat to a moment
    /// of the ride. Positive when the moment is late.
    pub fn off_beat(&self, seconds: f64) -> [Option<f64>; 2] {
        self.swell.off(seconds)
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
        let mut lifted = SurfacePoint::default();
        if let Some(rail) = self.nose(z)
            && (z - rail.lip().top.z).abs() < 24.
        {
            let lip = rail.lip().snow(self.arc.x(z) + off(x, self.arc.x(z)), z);
            point.height += lip.height;
            point.dhdx += lip.dhdx;
            point.dhdz += lip.dhdz;
            lifted = lip;
        }
        if let Some(fork) = self.fork(z) {
            fork.terrain(self.arc, x, z, &mut point);
            fork.bank(self.arc, x, z, lifted, &mut point);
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
            // The snow goes on to both sides. An edge would blow up a skier
            // who only followed the gates away from the middle.
            min_x: -1.0e6,
            max_x: 1.0e6,
            min_z: -200.,
            // The last grade extends like Plane. A sustained tuck can
            // outrun the chart, so let the song clock end the descent.
            max_z: 1.0e6,
        }
    }
    fn rails(&self) -> &[Rail] {
        &self.rails
    }
    // Valley by valley. Those of the next valley to each side can be in reach.
    fn rails_near(&self, at: DVec3) -> std::ops::Range<usize> {
        let valley = ((at.x - self.arc.x(at.z)) / WIDE).round() as i32 + VALLEYS;
        let [from, to] = [valley - 1, valley + 2]
            .map(|v| v.clamp(0, 2 * VALLEYS + 1) as usize * self.boxes.len());
        from..to
    }
}

#[cfg(test)]
mod tests;
