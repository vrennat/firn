//! How much each way of carrying the arms counts in a frame, for both of them.
use firn_sim::math::smoothstep;
use firn_sim::snapshot::SkierMode;

use super::Cues;
use crate::character::{
    look::Part,
    people,
    reading::{Frame, Reading},
};

/// Shares are 0 to 1.
#[derive(Clone, Copy, Debug)]
pub(super) struct Shares {
    /// Deep in a turn.
    pub carve: f64,
    /// Empty hands, in the open stance and in a tuck.
    pub free: f64,
    pub loose: f64,
    pub tucked: f64,
    /// A tuck seen from the helmet.
    pub helmet: f64,
    /// The poles under control: not so in the air.
    pub in_hand: f64,
    /// Poles folded under the arms, and letting go of that.
    pub carry: f64,
    pub powder_release: f64,
    pub landing_release: f64,
    /// Reaching down between two poses in the air.
    pub air_reach: f64,
    /// Room for a thick sleeve in a tuck, m.
    pub padding: f64,
    /// Fighting for balance on the snow.
    pub flail: f64,
    /// Hands behind the hips over a bump, m.
    pub bump: f64,
}

impl Shares {
    /// `held` is how far the poles are folded from frame to frame.
    pub fn new(f: &Frame, now: &Reading, cues: &Cues, held: &mut f64) -> Self {
        let (s, tune, flight, dt, equipped) = (f.s, f.tune, f.flight, f.dt, f.equipped);
        let Reading {
            skiing,
            tuck,
            turn,
            fall,
            stroke,
            snow_up,
            path,
            balance,
            effort,
            edge: avg_edge,
            ..
        } = *now;
        let open = cues.turned.open;
        let carve_depth = smoothstep(0., tune.hands.carve, turn.abs()) * (1. - tuck);
        let free = if !equipped && (skiing || s.mode == SkierMode::Airborne) {
            flight.free_hands() * (1. - s.grind.stance) * (1. - open)
        } else {
            0.
        };
        // Helmet reaches farther forward, nearly along the shafts.
        // Ease the roll and lower the baskets together so the fingers
        // don't fold back over the cuffs. On steep pitches the grips
        // need more height to stay above the elbows.
        let helmet_tuck = if skiing && equipped {
            f.worn * (1. - open) * smoothstep(0.30, 1., tuck) * snow_up.y.powi(2)
        } else {
            0.
        };
        // At speed the shaft runs under the upper arm. Leave a lane
        // between the elbow and the jacket before drawing the grip in.
        let hold = tune.carry;
        // Reaching straight ahead when the skis lift lays the shaft
        // along the sleeve. Keep the grip over the lip in helmet view,
        // leaving both arms free as a grab or rotation takes over.
        let in_hand = 1. - flight.aloft * (1. - f.worn * flight.unoccupied());
        let over_lip = f.worn > 0. && s.mode == SkierMode::Airborne;
        let tuck_goal = smoothstep(hold.tuck[0], hold.tuck[1], tuck);
        let carry = if equipped && (skiing || over_lip) {
            tuck_goal
                * in_hand
                * (1. - fall)
                * (1. - s.grind.stance)
                * smoothstep(hold.forward[0], hold.forward[1], path.z)
        } else {
            0.
        };
        *held += (carry - *held).clamp(-hold.rate[0] * dt, hold.rate[1] * dt);
        let carry = if equipped {
            *held * in_hand * (1. - fall)
        } else {
            0.
        };
        // Reach over the baskets only while the carry lags the release.
        let release = if skiing && carry > tuck_goal && stroke == 0. && !s.grind.on {
            smoothstep(0., 0.22, carry - tuck_goal) * smoothstep(0., hold.tuck[0], tuck)
        } else {
            0.
        };
        let powder_release = release * now.powder * (1. - f.worn) * (1. - open);
        // In Helmet, compression at touchdown leaves the shafts high
        // under the elbows. Open the hands out and over the poles as
        // the airborne pose settles.
        let landing_release = release * f.worn * (1. - open) * smoothstep(0.05, 0.25, flight.aloft);
        // A half tuck over a lip can draw the hands up to the goggles
        // before the shafts have swung back. Reach down and forward
        // between the open and tucked poses as the baskets trail.
        let air_reach = if s.mode == SkierMode::Airborne && equipped && !s.grind.on {
            let fold = smoothstep(0.30, 0.80, tuck);
            4. * fold
                * (1. - fold)
                * flight.aloft
                * flight.unoccupied()
                * (1. - flight.fight)
                * (1. - f.worn)
                * (1. - fall)
                * (1. - open)
        } else {
            0.
        };
        // In a racing tuck the quilted sleeve fills the gap under the
        // shoulder. Keep the wider reaches for powder and helmet view,
        // and wait for the skis to flatten before folding the poles in.
        const PUFFER: u8 = 1;
        let padding = if skiing
            && carry > 0.
            && stroke == 0.
            && !s.grind.on
            && f.look.part(Part::Jacket).style == PUFFER
        {
            people::sleeve_room(PUFFER)
                * carry
                * (1. - smoothstep(0.5 * tune.hands.carve, tune.hands.carve, avg_edge.abs()))
                * (1. - f.worn)
                * (1. - now.powder)
                * (1. - open)
        } else {
            0.
        };
        let loose = free * (1. - tuck);
        let tucked = free * tuck;
        let flail =
            smoothstep(tune.hands.flail_from, 1., effort) * balance.abs() * (1. - flight.aloft);
        let arm_bump_lag_y = ((cues.offset.chest - cues.offset.hips) * tune.hands.bump[0])
            .clamp(-tune.hands.bump[1], tune.hands.bump[1]);
        Self {
            carve: carve_depth,
            free,
            loose,
            tucked,
            helmet: helmet_tuck,
            in_hand,
            carry,
            powder_release,
            landing_release,
            air_reach,
            padding,
            flail,
            bump: arm_bump_lag_y,
        }
    }
}
