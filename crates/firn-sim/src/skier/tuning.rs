//! Numbers a designer can change. Loaded from `data/skier.ron`.

use serde::{Deserialize, Serialize};

use super::{FlightTuning, PopTuning, RideTuning, SteadyTuning, TrickTuning};
use crate::math::fabs;

// Version 1 runs predate the third value in both the course and brake
// settings. Keep their recorded gains and fill in only the missing limit.
/// The right stick to a side throws the body's weight there (Playtest, 2026-12-24: "maybe
/// should shift weight?").
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShiftTuning {
    /// Time the body takes to move over, s.
    pub time: f64,
    /// The turn it makes by itself, or takes from one to the other side, as a share of
    /// the left stick.
    pub turn: f64,
    /// Into a turn that the left stick already holds: how much harder the skis may push
    /// and how much tighter the path gets, as shares, and what the hidden hand may add
    /// to that, g.
    pub deeper: [f64; 3],
    /// How far the hips and the chest tip over, rad.
    pub tip: [f64; 2],
}

impl Default for ShiftTuning {
    fn default() -> Self {
        Self {
            time: 0.08,
            turn: 0.53,
            deeper: [0.25, 0.4, 0.2],
            tip: [0.17, 0.45],
        }
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Gains {
    Current([f64; 3]),
    Original([f64; 2]),
}

impl Gains {
    fn with_limit(self, limit: f64) -> [f64; 3] {
        match self {
            Self::Current(values) => values,
            Self::Original([a, b]) => [a, b, limit],
        }
    }
}

fn course<'de, D: serde::Deserializer<'de>>(d: D) -> Result<[f64; 3], D::Error> {
    Ok(Gains::deserialize(d)?.with_limit(SkierTuning::default().course[2]))
}

pub(super) fn brake<'de, D: serde::Deserializer<'de>>(d: D) -> Result<[f64; 3], D::Error> {
    Ok(Gains::deserialize(d)?.with_limit(SteadyTuning::default().brake[2]))
}

/// Total equipped mass. The legs and equipment keep their 29 kg.
///
/// The game has one weight for everybody, the standard one. The others are for runs
/// that were logged while it could be chosen, and for comparisons.
///
/// Written as kilograms: the live tuning panel keeps its files as plain values, and
/// those have no room for the name of a choice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "f64", from = "f64")]
pub enum SkierSize {
    Light,
    #[default]
    Standard,
    Heavy,
}

impl SkierSize {
    pub const ALL: [Self; 3] = [Self::Light, Self::Standard, Self::Heavy];

    pub fn kg(self) -> f64 {
        match self {
            Self::Light => 72.,
            Self::Standard => 87.,
            Self::Heavy => 102.,
        }
    }

    pub(super) fn torso_scale(self) -> f64 {
        (self.kg() - 29.) / 58.
    }
}

impl From<SkierSize> for f64 {
    fn from(size: SkierSize) -> Self {
        size.kg()
    }
}

/// The nearest there is.
impl From<f64> for SkierSize {
    fn from(kg: f64) -> Self {
        let off = |size: &Self| fabs(size.kg() - kg);
        let near = Self::ALL
            .into_iter()
            .min_by(|a, b| off(a).total_cmp(&off(b)));
        near.unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SkierTuning {
    pub size: SkierSize,
    /// Edge angle at full stick, rad.
    pub most_edge: f64,
    /// Edge angles at which moving the load fore and aft starts to steer, and
    /// steers fully, rad.
    pub press_edge: [f64; 2],
    /// Going straight, both skis ride a little on their inside edges, rad, until
    /// they are edged together by the second angle. Flat skis swing freely; a
    /// pair of inside edges keeps itself straight, and shifting weight steers.
    pub glide_edge: [f64; 2],
    /// Share of the straight-running inside edge released when rolling both
    /// skis through flat in a linked carve. Older runs held it all the way.
    #[serde(default)]
    pub parallel_transfer: f64,
    /// Share of available rotation torque lost to rail contact at body
    /// weight. A hop frees the skis to finish a swap.
    #[serde(default)]
    pub grind_drag: f64,
    /// Share of rail alignment released at full opposing stick on snow.
    /// Runs recorded before the change used the full pull at entry.
    #[serde(default)]
    pub rail_yield: f64,
    /// Seconds of help just before rail entry. Older runs used the entire
    /// approach and added a steering input as well as a sideways force.
    #[serde(default)]
    pub rail_guide: f64,
    /// Include picnic benches in leg contact. Earlier runs only hit the deck.
    #[serde(default)]
    pub rail_seats: bool,
    /// Deflect the tip or tail that brushes a missed tube. Earlier runs
    /// checked only the boots beside it.
    #[serde(default)]
    pub rail_tips: bool,
    /// Let a glancing entry go and read partial taps on wide tops.
    /// Older runs held the skis in and always tapped a whole stance.
    #[serde(default)]
    pub rail_release: bool,
    /// Measure turn lag in the direction of travel when riding backwards.
    /// Earlier recordings compared a boot-space turn with a travel-space skid.
    #[serde(default)]
    pub switch_braking: bool,
    /// Keep a switch slash through walking speed. Earlier recordings
    /// eased out of the slash as soon as the skier slowed to 3 m/s.
    #[serde(default)]
    pub switch_slash: bool,
    /// How far the body tips back from square to the slope toward the way the
    /// ground is really pushing: none on frictionless snow, plumb at a steady
    /// speed.
    pub upright: f64,
    /// How fast the ground tilting under the skier is felt, s, and how much of
    /// it counts, 0 to 1.
    pub tilt: [f64; 2],
    /// Stick centred: how hard the skier leans to stay on the line they were on,
    /// per second, and how far ahead they look at the way it is bending, s.
    /// The third value limits the correction in g.
    #[serde(deserialize_with = "course")]
    pub course: [f64; 3],
    /// A hard stop swings the skis once the body leans less than the first of
    /// these, rad, and not at all past the second.
    pub swing_from: [f64; 2],
    /// The same for skis that swing back along the path, rad, and how much of
    /// the swing waits.
    pub swing_back: [f64; 3],
    /// Sideways push to lean on beyond what the snow already gives, in g, at
    /// walking pace and from 10 m/s. Slow skis cannot turn as tightly as a full
    /// stick asks.
    pub trust: [f64; 2],
    /// The same during a hard stop.
    pub stop_trust: f64,
    /// Sinkage at which the ski starts and finishes banking on its sides, m.
    pub sidewall_depth: [f64; 2],
    /// Full-stick angle used to budget side force on buried skis, rad.
    pub bank_edge: f64,
    /// Share of common steering torque used while banking.
    pub bank_steer: f64,
    /// Largest lean the controller will ask for, as sideways over normal force.
    pub most_side: f64,
    /// Sideways force an edge holds on groomed snow, over load: about this
    /// times tan(edge) for a low edge.
    /// From `examples/edge_hold.rs`.
    pub hold: f64,
    /// The same in deep snow, and how long the skier takes to feel it, s.
    pub deep_hold: f64,
    pub deep_learn: f64,
    /// How much more edge than the turn needs, as a ratio of grip.
    pub grip_reserve: f64,
    /// Sideways speed under which a braking skier stands back up, m/s.
    pub brake_fade: f64,
    /// Most braking asked of skis turned sideways, over normal force.
    pub brake_side: f64,
    /// Sideslip with the stick centred: how firmly its speed is held, 1/s; the
    /// share of the slope's pull let through to start it; and the most extra
    /// push used to stop it, m/s².
    pub slip: [f64; 3],
    /// Sideways drift that does not count as slipping: m/s, and more per m/s of
    /// speed.
    pub creep: [f64; 2],
    /// Slip speed with the skis fully released, m/s.
    pub slip_speed: f64,
    /// Extra edge kept in hand while carving, rad.
    pub edge_margin: f64,
    /// How fast the wanted turn may change, per second of full range.
    pub turn_rate: f64,
    /// How much fore-aft stance and leg extension tighten a part-stick turn.
    pub commitment: [f64; 2],
    #[serde(default)]
    pub shift: ShiftTuning,
    /// How fast balance errors are closed, 1/s, and how far ahead the edges look
    /// to make up for the time a ski takes to answer, s.
    pub balance: [f64; 2],
    /// How briskly the body moves to a new lean, 1/s, and the most its rate
    /// changes, rad/s², and how far it may run ahead of the body's, rad/s.
    pub lean_rate: [f64; 3],
    /// Most edge used against the lean to correct balance while gliding, rad.
    pub counter_edge: f64,
    /// How much quicker the body may start to tip than stop, times.
    pub lean_start: f64,
    /// How far over the stick must be before the skier starts to leave the old
    /// edges, and before none of the lean against the turn is left.
    pub cross: [f64; 2],
    /// How far over the stick must be for the skier to hurry, and to hurry fully,
    /// and `lean_rate` then.
    pub keen: [f64; 2],
    pub keen_lean: [f64; 3],
    /// Ground that bends up this hard starts to stop them, and stops them, in g.
    pub keen_bend: [f64; 2],
    /// From one turn into the opposite one: how many times faster the old turn is
    /// let go, and `edge_rate` meanwhile.
    pub cross_turn: f64,
    pub cross_edge: f64,
    /// Turn and edge rates for an air, a hard stop or a transition.
    pub measured_rates: [f64; 2],
    /// The hidden hand's pull that starts the body across, in g, the lean against
    /// the new turn from which it gives all of that, rad, the time it takes to
    /// come and go, s, and how much harder than `bend` it bends the path, in g.
    pub carry: [f64; 4],
    /// Edge rolled into a new turn before the body follows, rad.
    pub first_edge: f64,
    /// Least sideways push while leaning in further, as a share of the push that
    /// would hold the lean.
    pub least_push: f64,
    /// How far back the load sits on edged skis, m, and how far forward in
    /// deep snow.
    pub tail_trim: f64,
    pub deep_trim: f64,
    /// Skid held into a turn in deep snow, rad, how much stronger the legs
    /// steer there, and how much slower the body tips.
    pub deep_point: f64,
    pub deep_steer: f64,
    pub deep_lean: f64,
    /// How much stronger `press` is in deep snow.
    pub deep_press: f64,
    /// How much gentler the skier corrects balance in an even turn in deep snow, as a
    /// share. A ski has to sink before that snow pushes back, and whoever answers it as
    /// on a piste throws the weight from foot to foot.
    #[serde(default)]
    pub deep_gentle: f64,
    /// Extra load shift that corrects a skid, m per rad, a turn rate, m per
    /// rad/s, and its limit, m.
    pub press: [f64; 3],
    /// Time the edge command takes to answer, s.
    pub edge_time: f64,
    /// How far the stick may move in a turn that settles, and how long after that it
    /// begins to settle and has settled, s.
    pub settle: [f64; 3],
    /// In a settled turn: how long the skier goes on leaning on what the snow gave
    /// before it gave less, s, how slowly the edges follow a small change, deeper
    /// and back out, s, and the change they follow at once all the same, rad.
    pub calm: [f64; 4],
    /// Rate of rolling a loaded ski between edges, rad/s.
    pub edge_rate: f64,
    /// Farthest the load may sit from the boot along a flat and an edged ski, m.
    pub press_reach: [f64; 2],
    /// Most the hips bend or straighten to catch a fore-aft fall, rad.
    pub hip_bend: f64,
    /// Fore-aft balance spring and damping.
    pub stance: [f64; 2],
    /// Fore-aft travel of the centre of mass at full stick, m.
    pub stance_travel: f64,
    /// Resting fore-aft position over the boot, m.
    pub stance_centre: f64,
    /// Leg length: flexed, relaxed and extended, m.
    pub leg: [f64; 3],
    /// Length of the outside leg in a deep lean, m.
    pub leg_long: f64,
    /// Height of the body's centre above the hips when upright, m.
    pub body_height: f64,
    /// Sine of the furthest lean the body lowers itself for.
    pub lowest: f64,
    /// Most the legs push the body up to take a landing, in body weights beyond
    /// what holds it up.
    pub absorb: f64,
    pub flight: FlightTuning,
    pub pop: PopTuning,
    pub tricks: TrickTuning,
    /// A fresh tap during a pivot can carry it into the next half turn.
    /// Older recordings ignored taps until both skis had settled.
    #[serde(default)]
    pub link_pivots: bool,
    /// Speeds from which going means a tuck, and only that, m/s.
    pub tuck_from: [f64; 2],
    /// How much sooner to fold into a tuck when running down a steep pitch,
    /// m/s. Recorded tunings without this field use the original speed ramp.
    #[serde(default)]
    pub descent_tuck: f64,
    /// Share of a tuck that can be kept at full stick in a clean carve.
    #[serde(default)]
    pub carve_tuck: f64,
    /// Time the body takes to stand up from low, s.
    pub rise_time: f64,
    /// Response time of a deliberate leg extension, s.
    pub extend_time: f64,
    /// Height spring and damping, per kilogram of body.
    pub leg_spring: [f64; 2],
    /// Damping of one foot against the other, N·s/m.
    pub leg_each: f64,
    /// Shares of body weight on the snow below which the skier starts to hold
    /// the skis along the slope with the ankles, and above which they do not.
    pub light: [f64; 2],
    /// The wedge that slows skis pointed down the hill: how far each tip turns
    /// in, rad, how far each ski rolls onto its inside edge, rad, the room left
    /// between the tips, m, and the most the legs push the feet apart, N.
    pub wedge: [f64; 4],
    /// How firmly skis that splay are turned back toward each other: N·m/rad,
    /// N·m·s/rad, the angle between them left alone, rad, and at most N·m. The
    /// angle is small: at 0.2 the inside ski pointed across the outer one in
    /// hard turns at speed.
    pub parallel: [f64; 4],
    /// How far the stick is over, 0 to 1, for the left trigger to mean a side
    /// stop rather than a wedge: least to stay in one, to start with one, and to
    /// change to one from a wedge.
    pub sideways: [f64; 3],
    /// Shares of that angle and edge in soft snow, where a full wedge pumps the
    /// feet in and out until they cross.
    pub wedge_soft: [f64; 2],
    /// How much of a firm-snow skid the skis swing to in a hard stop in deep
    /// snow, which grabs skis set all the way across.
    pub slash: f64,
    /// Ski angles off the path, rad, at which a stop in deep snow starts to
    /// get help, and gets all of it.
    pub slashed: [f64; 2],
    /// How far ski tips may drop below the slope, rad, before the ankles pull
    /// them up whatever the load, and how hard, N·m/rad.
    pub nose: [f64; 2],
    /// Leg travel stops and most muscle force, m and N.
    pub leg_limits: [f64; 2],
    /// Length kept in hand before the outside leg reaches its stop, m.
    pub leg_spare: f64,
    pub leg_force: f64,
    /// Structure behind the stops, N/m and N·s/m.
    pub leg_stop: [f64; 2],
    /// Torque limits, N·m: hip sideways, hip fore-aft, twist, boot roll, boot flex.
    pub hip_side: f64,
    pub hip_fore: f64,
    /// How far a leg can swing at the hip.
    pub hips: super::HipTuning,
    pub twist: f64,
    pub boot_roll: f64,
    pub boot_flex: f64,
    /// How firmly the ankle calms a boot that rocks fore and aft on the springy
    /// ski, N·m·s/rad, and how soon it gives in to slower pitching, s.
    pub boot_damp: [f64; 2],
    /// Most angle between shin and leg line sideways, rad.
    pub knee_angulation: f64,
    /// Edge servo, N·m/rad and N·m·s/rad.
    pub edge_servo: [f64; 2],
    /// Sideways share of travel at which skis start to refuse, and fully refuse,
    /// an edge they are sliding toward.
    pub caught: [f64; 2],
    /// How fast a lasting error in edge angle is corrected, 1/s, and by at most
    /// how much, rad.
    pub edge_trim: [f64; 2],
    /// Ski steering servo.
    pub yaw_servo: [f64; 2],
    /// Boot pressure moved along the skis to stop them swinging, m per rad/s of
    /// turn rate and per rad of skid past `[3]`, and its limit, m.
    pub quick_press: [f64; 4],
    /// How far the chest may turn away from the skis before the legs stop
    /// twisting against it, rad.
    pub waist_room: f64,
    /// Distance between the feet on firm and deep snow, m.
    pub stance_width: [f64; 2],
    pub stance_servo: [f64; 2],
    pub waist_servo: [f64; 2],
    /// The same about the body's long axis. Loose, so the legs turn first.
    pub waist_twist: [f64; 2],
    pub waist_torque: f64,
    pub pelvis_servo: [f64; 2],
    pub pelvis_twist: [f64; 2],
    /// Joint between pelvis and upper body, N/m and N·s/m.
    pub waist_joint: [f64; 2],
    /// Forward bend of the upper body and pelvis, rad.
    pub bend: [f64; 2],
    /// Share of the lean taken by pelvis and upper body.
    pub body_roll: [f64; 2],
    /// Share of the angle to the direction of travel kept by the upper body.
    pub counter: f64,
    /// Drag area upright and tucked, m².
    pub drag_area: [f64; 2],
    /// At racing airspeeds the tuck shelters less of the skier. Onset and full
    /// effect in m/s, then the extra drag area in a full tuck, m².
    /// Runs recorded before this curve keep their original drag.
    #[serde(default)]
    pub tuck_drag_rise: [f64; 3],
    /// Hidden help.
    pub steady: SteadyTuning,
    /// Pipes, quarterpipes and other curved walls.
    pub ride: RideTuning,
    /// How fast the hand brings the body back over the feet, fore and aft, 1/s.
    pub fore_rate: f64,
    /// Seconds over which sensed acceleration is smoothed.
    pub sense: f64,
    /// Skid angle at full stick when the turn cannot be carved, and with the
    /// skis released, rad.
    pub skid: [f64; 2],
    /// Lean at which the skis may be swung fully sideways, rad.
    pub pivot_lean: f64,
    /// How far the edges are let go while swinging, 0 to 1.
    pub pivot_flat: f64,
    /// Sideways push while the skis swing, over normal force, and how far along
    /// the skis the load moves to swing them, m.
    pub pivot_push: f64,
    pub pivot_press: f64,
    /// How far the skis may lag behind the path, rad, before a turn starts to
    /// wait for them, and before it waits altogether.
    pub lag: [f64; 2],
    /// Winding up the body for a pivot: torque, N·m, turning momentum to reach,
    /// N·m·s, and edge angle that holds the skis meanwhile, rad.
    pub wind: [f64; 3],
    /// Turning momentum still to come per radian the gripping skis trail behind
    /// the path when they are let go, N·m·s.
    pub wind_grip: f64,
    /// How fast the skis swing toward the skid asked for, 1/s, and how hard
    /// that swing can be stopped, rad/s^2.
    pub swing: [f64; 2],
    /// Least edge angle while they swing, rad.
    pub swing_edge: f64,
    /// Boot pressure moved along the skis to follow that swing, m per rad/s.
    pub swing_press: f64,
    /// How much of the skid the chest does not follow in a pivot, 0 to 1.
    pub pivot_counter: f64,
    /// Steering with a dragged pole: most drag, N, how far out the tip is, m,
    /// and turning torque per rad/s the skis are off, N·m·s.
    pub pole: [f64; 3],
    /// How far the body may wander along the skis while they brake sideways, m,
    /// and how little its speed there is damped, 0 to 1.
    pub brake_room: f64,
    pub brake_loose: f64,
    /// How far the body moves back over the feet for a pivot, m.
    pub pivot_back: f64,
    /// Edge added per m/s of unwanted slip, rad, and its limit.
    pub slip_edge: [f64; 2],
}

impl Default for SkierTuning {
    fn default() -> Self {
        Self {
            size: SkierSize::Standard,
            most_edge: 1.20,
            press_edge: [0.02, 0.1],
            glide_edge: [0.1, 0.15],
            parallel_transfer: 1.0,
            grind_drag: 0.35,
            rail_yield: 1.,
            rail_guide: 0.55,
            rail_seats: true,
            rail_tips: true,
            rail_release: true,
            switch_braking: true,
            switch_slash: true,
            upright: 1.0,
            tilt: [0.05, 0.7],
            course: [0.8, 0.12, 9.0],
            swing_from: [0.35, 0.6],
            swing_back: [0.55, 0.75, 0.5],
            trust: [0.1, 0.25],
            stop_trust: 0.5,
            sidewall_depth: [0.008, 0.024],
            bank_edge: 0.8,
            bank_steer: 0.5,
            most_side: 0.9,
            hold: 0.95,
            deep_hold: 0.705,
            deep_learn: 0.217,
            grip_reserve: 1.2,
            brake_fade: 3.85,
            brake_side: 1.07,
            slip: [1.91, 0.42, 3.0],
            creep: [0.05, 0.0922],
            slip_speed: 2.5,
            edge_margin: 0.02,
            turn_rate: 8.0,
            commitment: [0.60, 0.40],
            shift: ShiftTuning::default(),
            balance: [8.24, 0.15],
            lean_start: 2.5,
            cross: [0.1, 0.35],
            keen: [0.35, 0.7],
            keen_lean: [5.0, 7.5, 1.0],
            keen_bend: [0.5, 1.5],
            cross_turn: 3.0,
            // Release the old turn quickly. Give the skier time to get
            // their weight across before the new edges bite.
            cross_edge: 1.90,
            measured_rates: [5.0, 1.7],
            carry: [0.2, 0.3, 0.05, 0.4],
            lean_rate: [3.0, 3.6, 0.456],
            counter_edge: 0.0467,
            first_edge: 0.08,
            least_push: 0.166,
            tail_trim: 0.149,
            deep_trim: 0.0335,
            deep_point: 0.0502,
            deep_steer: 2.36,
            deep_lean: 0.71,
            deep_press: 3.26,
            deep_gentle: 0.7,
            press: [0.266, 0.0309, 0.0854],
            edge_time: 0.0369,
            settle: [0.04, 0.3, 0.7],
            calm: [0.6, 0.15, 0.8, 0.28],
            edge_rate: 1.45,
            press_reach: [0.365, 0.448],
            hip_bend: 0.287,
            stance: [20.0, 13.3],
            stance_travel: 0.10,
            stance_centre: -0.0396,
            leg: [0.60, 0.79, 0.88],
            leg_long: 0.833,
            body_height: 0.25,
            lowest: 0.82,
            absorb: 4.5,
            flight: FlightTuning::default(),
            pop: PopTuning::default(),
            tricks: TrickTuning::default(),
            link_pivots: true,
            tuck_from: [8.5, 11.0],
            descent_tuck: 1.25,
            carve_tuck: 0.3,
            rise_time: 0.465,
            extend_time: 0.12,
            leg_spring: [130.0, 24.1],
            leg_each: 600.0,
            light: [0.15, 0.5],
            wedge: [0.35, 0.60, 0.1, 800.0],
            parallel: [1500.0, 40.0, 0.02, 300.0],
            sideways: [0.12, 0.3, 0.6],
            wedge_soft: [1.0, 0.40],
            slash: 0.45,
            slashed: [0.03, 0.25],
            nose: [0.12, 400.0],
            leg_limits: [0.50, 0.90],
            leg_spare: 0.0084,
            leg_force: 2200.0,
            leg_stop: [6.0e4, 1500.0],
            hip_side: 200.0,
            hip_fore: 250.0,
            hips: super::HipTuning::default(),
            twist: 80.0,
            boot_roll: 285.0,
            boot_flex: 200.0,
            boot_damp: [20.0, 0.1],
            knee_angulation: 0.25,
            edge_servo: [2150.0, 45.0],
            caught: [0.162, 0.345],
            edge_trim: [5.78, 0.15],
            yaw_servo: [123.0, 21.0],
            quick_press: [0.0348, 0.2, 0.12, 0.15],
            waist_room: 0.866,
            stance_width: [0.36, 0.24],
            stance_servo: [3000.0, 170.0],
            waist_servo: [435.0, 101.0],
            waist_twist: [94.0, 30.3],
            waist_torque: 600.0,
            pelvis_servo: [358.0, 16.3],
            pelvis_twist: [336.0, 8.72],
            waist_joint: [1.5e5, 1300.0],
            bend: [0.62, 0.16],
            body_roll: [0.797, 0.433],
            counter: 0.103,
            drag_area: [0.65, 0.25],
            tuck_drag_rise: [72.0, 80.0, 0.20],
            steady: SteadyTuning::default(),
            ride: RideTuning::default(),
            fore_rate: 4.0,
            sense: 0.0143,
            skid: [0.0256, 1.46],
            pivot_lean: 0.0591,
            pivot_flat: 1.36,
            pivot_push: 0.4,
            pivot_press: 0.30,
            lag: [0.05, 0.2],
            wind: [60.0, 6.0, 0.10],
            wind_grip: 60.0,
            swing: [8.0, 4.0],
            swing_edge: 0.06,
            swing_press: 0.05,
            pivot_counter: 0.6,
            pole: [70.0, 0.75, 45.0],
            brake_room: 0.18,
            brake_loose: 0.7,
            pivot_back: 0.20,
            slip_edge: [0.121, 0.138],
        }
    }
}
