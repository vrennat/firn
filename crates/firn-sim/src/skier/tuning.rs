//! Numbers a designer can change. Loaded from `data/skier.ron`.

use serde::{Deserialize, Serialize};

/// How much help the skier gets (SPEC section 8.4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Assist {
    /// The stick commands lean directly. No balance feedback.
    Raw,
    /// Full controller, internal forces only.
    #[default]
    SkilledLegs,
    /// Adds a bounded righting torque on the pelvis.
    TrainingWheels,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SkierTuning {
    /// Edge angle at full stick, rad.
    pub most_edge: f64,
    /// Largest lean the controller will ask for, as sideways over normal force.
    pub most_side: f64,
    /// Sideways force a unit of tan(edge) holds on groomed snow, over load.
    /// From `examples/edge_hold.rs`.
    pub hold: f64,
    /// How much more edge than the turn needs, as a ratio of grip.
    pub grip_reserve: f64,
    /// Extra edge kept in hand while carving, rad.
    pub edge_margin: f64,
    /// How fast the wanted turn may change, per second of full range.
    pub turn_rate: f64,
    /// How fast balance errors are closed, 1/s, and how far ahead the edges look
    /// to make up for the time a ski takes to answer, s.
    pub balance: [f64; 2],
    /// How briskly the body moves to a new lean, 1/s.
    pub lean_rate: f64,
    /// Most edge used against the turn to start leaning into it, rad.
    pub counter_edge: f64,
    /// Least sideways push while leaning in further, as a share of the push that
    /// would hold the lean.
    pub least_push: f64,
    /// Fore-aft shift that helps the skis turn or run straight, m per rad/s of
    /// missing turn rate, and its limit.
    pub press: [f64; 2],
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
    /// How much longer than relaxed the outside leg gets in a lean, m.
    pub leg_split: f64,
    /// Leg spring and damping, per kilogram of body.
    pub leg_spring: [f64; 2],
    /// Leg travel stops and most muscle force, m and N.
    pub leg_limits: [f64; 2],
    pub leg_force: f64,
    /// Structure behind the stops, N/m and N·s/m.
    pub leg_stop: [f64; 2],
    /// Torque limits, N·m: hip sideways, hip fore-aft, twist, boot roll, boot flex.
    pub hip_side: f64,
    pub hip_fore: f64,
    pub twist: f64,
    pub boot_roll: f64,
    pub boot_flex: f64,
    /// Most angle between shin and leg line sideways, rad.
    pub knee_angulation: f64,
    /// Edge servo, N·m/rad and N·m·s/rad.
    pub edge_servo: [f64; 2],
    /// Ski steering servo.
    pub yaw_servo: [f64; 2],
    /// Distance between the feet on firm and deep snow, m.
    pub stance_width: [f64; 2],
    pub stance_servo: [f64; 2],
    pub waist_servo: [f64; 2],
    pub waist_torque: f64,
    pub pelvis_servo: [f64; 2],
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
    /// Bound on the training-wheels torque, N·m.
    pub assist_torque: f64,
    /// Seconds over which sensed acceleration is smoothed.
    pub sense: f64,
    /// Skid angle at full stick when the turn cannot be carved, and with the
    /// skis released, rad.
    pub skid: [f64; 2],
    /// Edge added per m/s of unwanted slip, rad, and its limit.
    pub slip_edge: [f64; 2],
}

impl Default for SkierTuning {
    fn default() -> Self {
        Self {
            most_edge: 1.20,
            most_side: 1.7,
            hold: 0.8,
            grip_reserve: 1.2,
            edge_margin: 0.03,
            turn_rate: 5.0,
            balance: [5.0, 0.10],
            lean_rate: 5.0,
            counter_edge: 0.05,
            least_push: 0.4,
            press: [0.20, 0.10],
            press_reach: [0.32, 0.20],
            hip_bend: 0.20,
            stance: [40.0, 16.0],
            stance_travel: 0.10,
            stance_centre: -0.02,
            leg: [0.60, 0.79, 0.88],
            leg_split: 0.05,
            leg_spring: [120.0, 18.0],
            leg_limits: [0.50, 0.90],
            leg_force: 2200.0,
            leg_stop: [6.0e4, 1500.0],
            hip_side: 200.0,
            hip_fore: 250.0,
            twist: 80.0,
            boot_roll: 200.0,
            boot_flex: 200.0,
            knee_angulation: 0.27,
            edge_servo: [1400.0, 28.0],
            yaw_servo: [300.0, 45.0],
            stance_width: [0.36, 0.24],
            stance_servo: [3000.0, 170.0],
            waist_servo: [700.0, 62.0],
            waist_torque: 260.0,
            pelvis_servo: [420.0, 24.0],
            waist_joint: [1.5e5, 1300.0],
            bend: [0.62, 0.16],
            body_roll: [0.80, 0.45],
            counter: 0.35,
            drag_area: [0.65, 0.25],
            assist_torque: 120.0,
            sense: 0.012,
            skid: [0.30, 1.30],
            slip_edge: [0.10, 0.20],
        }
    }
}
