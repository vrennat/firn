//! Numbers a designer can change: how the drawn skier follows the simulated one. Their
//! values are in `data/character.ron`. What the simulation already has a number for is
//! taken from there, not repeated here.

use glam::DVec3;
use serde::{Deserialize, Serialize};

use super::FlightTuning;

/// The whole of `data/character.ron`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CharacterTuning {
    pub leg_soft_ratio: f64,
    pub arm_soft_ratio: f64,
    pub cruise_leg_ratio: f64,
    pub bump_hip_roll_gain: f64,
    pub torso_lag_omega: f64,
    pub landing_compress_depth: f64,
    pub landing_omega: f64,
    pub landing_zeta: f64,
    pub turn_glance_rad: f64,
    pub knee_turn_drive: f64,
    pub look_ahead_secs: f64,
    pub head_smooth_tau: f64,
    pub hand_spring_omega: f64,
    /// Hands on a rail, from the chest: out, up and forward, m.
    pub slide_hand: [f64; 3],
    pub pole_plant_lead_secs: f64,
    pub pole_plant_hold_secs: f64,
    pub pole_plant_release_secs: f64,
    /// How far clear of the snow a skier carries the pole tips, m.
    pub pole_carry: f64,
    pub pole_swing_omega: f64,
    pub pole_swing_zeta: f64,
    pub ragdoll_blend_secs: f64,
    /// Seconds to blend from the last pose on the way up into live steering.
    pub rise_blend_secs: f64,
    /// Time to lose a full coating at cruising speed on firm snow.
    pub snow_cling_fade_secs: f64,
    pub micro_shake_scale: f64,
    pub breathing_hz: f64,
    pub sense: SenseTuning,
    pub land: LandTuning,
    pub shake: ShakeTuning,
    pub mood: MoodTuning,
    pub cling: ClingTuning,
    pub turn: TurnTuning,
    pub buzz: BuzzTuning,
    pub stance: StanceTuning,
    pub knee: KneeTuning,
    pub back: BackTuning,
    pub shoulder: ShoulderTuning,
    pub bank: BankTuning,
    pub head: HeadTuning,
    pub hands: HandTuning,
    pub empty: EmptyTuning,
    pub elbow: ElbowTuning,
    pub collar: CollarTuning,
    pub wrist: WristTuning,
    pub poles: PoleTuning,
    pub carry: TuckCarry,
    pub thick: ThickTuning,
    pub flight: FlightTuning,
}

impl Default for CharacterTuning {
    fn default() -> Self {
        Self::from_ron(include_str!("../../../../data/character.ron"))
            .expect("embedded data/character.ron must be valid RON")
    }
}

impl CharacterTuning {
    /// Parses tuning data from a RON string (works on native and `wasm32`).
    pub fn from_ron(src: &str) -> Result<Self, ron::error::SpannedError> {
        ron::from_str(src)
    }
}

/// How fast the drawn skier takes in what the simulation does.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SenseTuning {
    /// Seconds over which the push on the body is smoothed, and the most of it that
    /// counts, m/s².
    pub push: [f64; 2],
    /// The same for the edges, s.
    pub edge: f64,
    /// Seconds in which a new height over the boots becomes the usual one.
    pub height: f64,
}

/// How the legs take a landing, besides `landing_*`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LandTuning {
    /// Speed into the snow from which it is a landing, m/s.
    pub from: f64,
    /// Least share of the whole crouch, and the speed at which it is due, m/s.
    pub least: [f64; 2],
    /// Speed at which the crouch begins to grow, and how much more makes it whole, m/s.
    pub hard: [f64; 2],
    /// How fast the hips follow into it, 1/s.
    pub dip: f64,
    /// Chest and arms follow with this share of `landing_omega`, and this damping.
    pub chest: [f64; 2],
}

/// Head and hands shake off a big landing.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShakeTuning {
    /// Speed into the snow that calls for it, m/s.
    pub from: f64,
    /// Seconds until it starts, and how long it goes on.
    pub wait: f64,
    pub secs: f64,
    /// Speed at which it is nothing, how much more makes it whole, m/s, and its least
    /// share.
    pub size: [f64; 3],
    /// Seconds until it starts, and its share, after getting up.
    pub risen: [f64; 2],
    /// Turn and tilt of the head, rad.
    pub head: [f64; 2],
    /// How far the hands go out, m, and which share of that down.
    pub hands: [f64; 2],
}

/// What the skier thinks of a fall. See `mood.rs`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MoodTuning {
    /// After how many of all falls, 0 to 1.
    pub often: f64,
    /// A blow that makes it a hard fall, m/s.
    pub hard: f64,
    /// Speed and for how long, m/s and s, or time in the air, s, that make a great line,
    /// and how long ago it may be when the fall begins, s.
    pub fast: [f64; 2],
    pub air: f64,
    pub recent: f64,
    /// Seconds until it starts.
    pub wait: f64,
    /// How long each takes, s, and by how much that varies, as a share.
    pub brush: f64,
    pub shake: f64,
    pub hands_up: f64,
    pub vary: f64,
    /// Gone so many seconds after the arms get work to do, or above this speed, m/s.
    pub leave: f64,
    pub still: f64,
    /// The stick and the speed, m/s, from which a turn needs the hands.
    pub carve: [f64; 2],
    /// Share of the turn of the head that a camera on the helmet takes part in.
    pub view: f64,
}

/// Snow on the clothes. All of a full coat unless it says otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClingTuning {
    /// Picked up at the start of a fall.
    pub crash: f64,
    /// Speed of a blow that packs a full coat, m/s, and the least and most of one.
    pub blow: [f64; 3],
    /// Distance from the blow at which clothes begin to stay clean, and are clean, m.
    pub near: [f64; 2],
    /// Picked up per metre of sliding, and the speed beyond which it is no more, m/s.
    pub slide: [f64; 2],
    /// Height of a sliding body at which it begins to miss the snow, and misses it, m.
    pub touch: [f64; 2],
    /// How fast it thaws at rest, as a share of the fade at cruising speed.
    pub thaw: f64,
    /// How fast it falls off while getting up, 1/s.
    pub rise: f64,
    /// Fade at speed: what `thaw` gains at the second, m/s, and at most how many times.
    pub wear: [f64; 3],
    /// Sinkage, m, and spray from which skiing throws powder on the legs.
    pub powder: [f64; 2],
    /// Sinkage at which that begins, and how much more makes it whole, m.
    pub sink: [f64; 2],
    /// Spray that makes it whole, and its largest share.
    pub spray: [f64; 2],
    /// Coat of a skier in powder: least, and what depth and spray add.
    pub coat: [f64; 2],
    /// How fast it builds up, 1/s.
    pub gather: f64,
    /// The most there is to pick up on powder, wet snow, a groomed run, crust and ice.
    pub supply: [f64; 5],
}

/// How a pose reads a turn and deep snow.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TurnTuning {
    /// Share of the wanted edge that is lean, and the miss that is a lost balance, rad.
    pub balance: [f64; 2],
    /// Shares of edge and lean in how deep a turn is.
    pub depth: [f64; 2],
    /// Hardness at which snow begins to be soft, and how much less is powder.
    pub soft: [f64; 2],
    /// Sinkage at which it begins to be deep, and how much more is powder, m.
    pub deep: [f64; 2],
}

/// The small shake of skis on snow, besides `micro_shake_scale`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BuzzTuning {
    /// Load that gives all of it, N, and at most how many times that.
    pub load: [f64; 2],
    /// The same for speed, m/s.
    pub speed: [f64; 2],
    /// Share that powder takes away.
    pub powder: f64,
    /// Two waves up and down and one sideways, rad/s, and how large each is.
    pub waves: [f64; 3],
    pub sizes: [f64; 3],
}

/// Hips over the boots.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct StanceTuning {
    /// Leg extension at which the knees begin to straighten, and are straight.
    pub tall: [f64; 2],
    /// Turn, rad, that brings the skier all the way down, and the share of the tall
    /// stance it takes.
    pub carve: [f64; 2],
    /// Farthest the hips rise over where the simulation has them, m.
    pub lift: f64,
    /// Roll of the hips in a turn, and most of it, rad.
    pub hike: [f64; 2],
    /// How fast the hips move to a new stance, 1/s.
    pub quick: f64,
    /// Knees under a push of the poles: how far they give, m, and how fast, 1/s.
    pub push: [f64; 2],
    /// Share of a bump the hips go along with, and most of it, m.
    pub bump: [f64; 2],
    /// How far a tuck and a turn lower the hips, m, and a turn moves them back.
    pub tuck: f64,
    pub low: f64,
    pub back: f64,
    /// Chest over a bump: seconds it lags, and farthest down and up, m.
    pub lag: [f64; 3],
    /// Its damping.
    pub lag_zeta: f64,
    /// Head and bend of the chest follow with this share of `torso_lag_omega`, and
    /// this damping.
    pub follow: [f64; 2],
    /// Bend of the chest per metre of a bump and of a landing, and most of it, rad.
    pub fold: [f64; 3],
    /// Upright share of the slope at which it begins to be steep, and is, and speeds,
    /// m/s, from which hips come forward on it.
    pub steep: [f64; 2],
    pub steep_from: [f64; 2],
    /// Share of travel that is backwards, and speeds, m/s, that count as switch.
    pub switch: [f64; 2],
    pub switch_from: [f64; 2],
    /// Metres back that a stance on the tails may be.
    pub tails: f64,
    /// Metres behind the boots from which hips come forward on a steep slope, and at
    /// most how far. The same in switch.
    pub forward: [f64; 2],
    pub forward_switch: [f64; 2],
    /// Stretch at which the knees begin to straighten in switch, and are straight, and
    /// the share of the leg kept bent until then.
    pub switch_tall: [f64; 2],
    pub switch_bend: f64,
    /// Hips over the ankles at the start of a run from a pin, m.
    pub crouch: DVec3,
    /// Room for a folded shin under the hips, m, and what a boot in front takes off it:
    /// how much, from where and to where, m.
    pub shin: f64,
    pub shin_near: [f64; 3],
    pub shin_far: [f64; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct KneeTuning {
    /// Most `knee_turn_drive` turns a knee, and how far it points out by itself.
    pub most: f64,
    pub out: f64,
    /// Share of the way from the boot to the hips it points.
    pub square: f64,
    /// How well boot and leg agree for the boot to begin to aim the knee, and to do so.
    pub steer: [f64; 2],
    /// How far a shin tips sideways in a boot on the snow before the cuff resists, and
    /// how much farther it can be pushed, rad.
    pub cuff: [f64; 2],
}

/// Bend of the back.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BackTuning {
    /// Farthest back and forward the simulated chest counts, rad.
    pub pitch: [f64; 2],
    /// Bend at ease, rad, what the stance adds, and the share of the simulated bend it
    /// takes back.
    pub ready: [f64; 3],
    /// Bend at the start of a run from a pin and in a push, rad.
    pub rise: f64,
    pub push: f64,
    /// Bend in a tuck, rad, and the share of the simulated bend it takes back.
    pub tuck: [f64; 2],
    /// More of it seen from outside the helmet, rad.
    pub hinge: f64,
    pub breath: f64,
    /// Turn of the chest over a shoulder, and more of it on snow, rad.
    pub open: [f64; 2],
    /// Sway while cruising, rad and rad/s.
    pub sway: [f64; 2],
    /// Share of the roll of the hips the chest takes back.
    pub level: f64,
    /// Lean into the hill on a slow traverse, rad.
    pub uphill: f64,
    /// Share of the lag of the chest that stretches the back, and most of it, m.
    pub stretch: [f64; 2],
}

/// Which shoulder a skier looks over in switch.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShoulderTuning {
    /// Slowest speed at which they do, m/s.
    pub speed: f64,
    /// Share of travel that is backwards at which they stop, and start.
    pub path: [f64; 2],
    /// A head turned this far already chooses the side.
    pub looking: f64,
    /// Sideways slide, and else the edge, rad, that ask for a side.
    pub slide: f64,
    pub edge: f64,
    /// Before the side changes: speed, m/s, share of travel that is backwards, how far
    /// the chest is open, and how clearly the other side is asked for.
    pub change: [f64; 4],
    /// Seconds that has to last with the stick and the edges agreed, and without, and
    /// how far they have to agree.
    pub wait: [f64; 2],
    pub agreed: f64,
    /// Share of travel that is backwards at which the chest begins to open, and is open.
    pub open: [f64; 2],
    /// How fast it does, 1/s, and at most, 1/s.
    pub quick: [f64; 2],
}

/// A slow traverse on a steep slope.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BankTuning {
    /// Slope across the skis at which it begins, and is all there.
    pub slope: [f64; 2],
    /// Speeds at which it begins to end, and is over, m/s.
    pub speed: [f64; 2],
    /// How far into a push of the poles it is over, for the body and for the wrist.
    pub push: [f64; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct HeadTuning {
    /// Seconds before the edges change at which the head turns, and the shares of
    /// `turn_glance_rad` at once and by then.
    pub glance: [f64; 3],
    /// Turn of the head into a turn per radian of edge, and most of it, rad.
    pub into: [f64; 2],
    /// How fast a glance turns, 1/s.
    pub quick: f64,
    /// Nearest it looks, m.
    pub near: f64,
    /// Share of the slope of the path the eyes follow on the snow.
    pub level: f64,
    /// Nod over a bump, rad per metre of lag, and most of it, rad.
    pub nod: [f64; 2],
    /// Share of travel that is backwards at which a slow skier begins to look ahead
    /// only, and does.
    pub ahead: [f64; 2],
    /// Speed, m/s, or how far the chest is open, at which they look back all the same.
    pub back: f64,
    pub back_open: [f64; 2],
    /// Fastest turn, and more of it on a rail, rad/s.
    pub fastest: [f64; 2],
    /// Share of a turn of the head in the neck.
    pub neck: f64,
}

/// Where the hands are, from the chest: out, up and forward, m.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct HandTuning {
    pub home: DVec3,
    /// Farther out to catch the balance or to load a pole, and up for the balance.
    pub reach: f64,
    pub balance: f64,
    /// Swing while cruising, m and rad/s, and lead of the outside hand in a turn.
    pub sway: [f64; 2],
    pub lead: f64,
    /// Speeds at which a skier begins to move off, and has, m/s, where the hands are
    /// until then, and what is different between the two, up and forward.
    pub still: [f64; 2],
    pub rest: DVec3,
    pub uneven: [f64; 2],
    /// The hand on the side of the hill on a slow traverse.
    pub uphill: DVec3,
    /// Share of a bump they lag behind, and most of it, m.
    pub bump: [f64; 2],
    /// In a landing, and the crouch that asks for all of it, m.
    pub land: DVec3,
    pub land_full: f64,
    pub powder: DVec3,
    /// In a turn, rad, that asks for all of it: the outside and the inside hand.
    pub carve: f64,
    pub outside: DVec3,
    pub inside: DVec3,
    /// Forward with a glance of the head, and farthest back and forward.
    pub glance: [f64; 3],
    /// In switch: back and out with the look, and with an open chest.
    pub look: [f64; 2],
    pub open: DVec3,
    /// Effort from which arms flail, how fast, rad/s, and how far the right one is
    /// behind, rad.
    pub flail_from: f64,
    pub flail_pace: [f64; 2],
    /// Out and up all along, the swing in every direction, and how much faster it goes
    /// up and down.
    pub flail: [f64; 2],
    pub flail_swing: DVec3,
    pub flail_up: f64,
    /// Highest a raised hand goes on the snow.
    pub top: f64,
    /// Seen from the helmet, on snow and in the air.
    pub worn: DVec3,
    pub worn_air: DVec3,
    /// In a tuck, from outside and seen from the helmet.
    pub tuck: DVec3,
    pub tuck_worn: DVec3,
    /// With the flick of a pole.
    pub flick: DVec3,
    /// In a skating stride: up and forward per metre of stride, more with an open
    /// chest, the longest stride, m, and the width of one, m.
    pub stride: [f64; 3],
    pub stride_most: f64,
    pub stride_width: [f64; 2],
    /// A push of the poles along the slope: where it starts, where it ends, and how
    /// far it dips.
    pub push_from: DVec3,
    pub push_to: DVec3,
    pub push_dip: f64,
    pub breath: f64,
    pub buzz: f64,
    /// Farther out around a belly.
    pub girth: f64,
    /// Height kept over the snow, and over the hill on a slow traverse.
    pub snow: f64,
    pub hill: f64,
}

/// What is different about hands without poles.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct EmptyTuning {
    /// Speeds at which arms begin to open, and are open, m/s.
    pub pace: [f64; 2],
    /// Beside the thighs, and what speed, rest, a turn and balance add.
    pub beside: DVec3,
    pub fast: [f64; 2],
    pub rest: [f64; 2],
    pub turn: [f64; 2],
    pub balance: f64,
    /// In switch, and the trailing arm there at speeds, m/s, more so in the air.
    pub open: DVec3,
    pub trail: DVec3,
    pub trail_air: f64,
    pub trail_from: [f64; 2],
    /// Past the knees in a tuck, and on the way there.
    pub tuck: DVec3,
    pub tuck_way: [f64; 2],
    /// Over a thigh that has come inside the shoulder.
    pub thigh: DVec3,
    /// Up over a knee in a deep tuck.
    pub knee: f64,
    /// Turn and bend of the wrist hanging and in a tuck, rad.
    pub roll: [f64; 2],
    pub bend: [f64; 2],
    /// How a loose glove hangs: with the push on the body, against its own speed, and
    /// at most, rad.
    pub hang: [f64; 3],
}

/// Where elbows point, from the chest: out, up and forward.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ElbowTuning {
    pub home: DVec3,
    /// Farther out in a turn and when flailing.
    pub carve: f64,
    pub flail: f64,
    pub approach: DVec3,
    pub tuck: DVec3,
    /// Farther out in a tuck without poles.
    pub tuck_free: f64,
    pub uphill: DVec3,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CollarTuning {
    /// A hand at this height leaves the shoulder alone, m, how far it lifts it, rad per
    /// metre, and farthest down and up, rad.
    pub raise: [f64; 4],
    /// The same forward and back.
    pub ahead: [f64; 4],
    /// Share of the arm from which the shoulder reaches for a grab, and how far, rad.
    pub reach: [f64; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WristTuning {
    /// Bend at rest, rad.
    pub rest: f64,
    /// How far it turns from there to keep hold of a pole, and the fingers after that,
    /// rad.
    pub range: f64,
    pub fingers: f64,
    /// How fast it follows, s.
    pub secs: f64,
    /// Tuck in which it is straight.
    pub tuck: f64,
    /// Roll of the forearm on a slow traverse, in a tuck, seen from the helmet and in
    /// switch, rad, and the tuck that asks for all of it.
    pub roll: [f64; 4],
    pub roll_tuck: f64,
}

/// Holding the poles under the upper arms. Pairs of poses go from chase to helmet.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TuckCarry {
    /// Tuck and forward travel needed to bring the shafts in.
    pub tuck: [f64; 2],
    pub forward: [f64; 2],
    /// Maximum fraction per second, on release and entry.
    pub rate: [f64; 2],
    /// Wrists relative to the upper chest (m), elbow directions and forearm roll (rad).
    pub hands: [DVec3; 2],
    pub elbows: [DVec3; 2],
    pub roll: [f64; 2],
    pub lag: f64,
    /// Shaft below the shoulder, how much lower and further out it runs in
    /// helmet (m), and direction in transition.
    pub under: DVec3,
    pub lower: f64,
    pub aside: f64,
    pub swing: DVec3,
}

/// Poles that nobody plants, besides `pole_*`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PoleTuning {
    /// Drag at which an arm begins to open, and is open, N.
    pub drag: [f64; 2],
    /// Speeds at which they begin to trail the path rather than the ski, and do, m/s.
    pub path: [f64; 2],
    /// Speed that sweeps them all the way back, m/s.
    pub sweep: f64,
    /// Down, back and out: carried, and what speed adds.
    pub carry: [f64; 3],
    pub carry_fast: [f64; 2],
    /// How far they swing out with the sway of the hands.
    pub sway: f64,
    /// The same on the way into a tuck and in one.
    pub fold: [f64; 3],
    pub fold_fast: [f64; 2],
    pub tuck: [f64; 3],
    /// Down the slope in a tuck seen from the helmet.
    pub tuck_worn: f64,
    /// Seconds they lag behind a push on the body and behind the hand.
    pub inertia: f64,
    pub lag: f64,
    /// Farther out half way into a tuck, and in switch.
    pub fan: [f64; 2],
    /// Beside the back of the ski on a slow traverse: out and down.
    pub uphill: [f64; 2],
    /// Least they point out.
    pub outside: f64,
    /// Seconds from one plant to the next.
    pub again: f64,
}

/// How thick parts are that poles and gloves keep clear of, m, for a usual body.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThickTuning {
    pub trunk: f64,
    pub shin: f64,
    /// More of a leg in the air, and of a cuff for a glove.
    pub air: f64,
    pub cuff: f64,
    /// A thigh for a glove, whose palm is that far below the wrist.
    pub thigh: f64,
    pub palm: f64,
    /// Outside the boot for a hand that loads a pole.
    pub boot: f64,
    /// Upper arm and forearm.
    pub sleeve: [f64; 2],
}
