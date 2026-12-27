//! The skier's gains by name, shared by the search and the trace.

use firn_sim::skier::SkierTuning;

pub type Knob = (&'static str, fn(&mut SkierTuning) -> &mut f64, f64);

macro_rules! knobs {
    ($($spread:literal $name:ident $(. $part:ident)? $([$i:literal])?),* $(,)?) => {
        &[$((
            concat!(stringify!($name) $(, ".", stringify!($part))? $(, "[", $i, "]")?),
            |t: &mut SkierTuning| &mut t.$name $(.$part)? $([$i])?,
            $spread,
        )),*]
    };
}

/// Each gain to search, with how widely to search, as a share of its value. What the stick
/// asks for (`hold`, `grip_reserve`, `most_side`, ...) must stay out of here: the
/// search once "won" by never leaning at all.
pub const KNOBS: &[Knob] = knobs![
    0.2 caught[0], 0.2 caught[1], 0.3 waist_room, 0.5 skid[0], 0.4 quick_press[0], 0.4 quick_press[1], 0.2 quick_press[2], 0.3 quick_press[3], 0.4 leg_spare, 0.4 edge_trim[0], 0.3 creep[1], 0.3 slip[1], 0.1 deep_hold,
    0.3 deep_learn, 0.3 press_edge[0], 0.3 press_edge[1], 0.3 glide_edge[0], 0.3 glide_edge[1], 0.3 upright, 0.3 tilt[0], 0.3 tilt[1], 0.0 fore_rate, 0.0 steady.side[0], 0.0 steady.side[1], 0.0 steady.fore[0], 0.0 steady.fore[1], 0.0 steady.body, 0.0 steady.slow[0], 0.0 steady.slow[1], 0.0 steady.step[0], 0.0 steady.step[1], 0.0 steady.step[2], 0.0 steady.hold[0], 0.0 steady.hold[1], 0.0 steady.slack[0], 0.0 steady.slack[1], 0.0 steady.skis[0], 0.0 steady.skis[1], 0.0 steady.skis[2], 0.3 course[0], 0.3 course[1], 0.2 sidewall_depth[0], 0.2 sidewall_depth[1], 0.2 bank_edge, 0.2 bank_steer,
    0.3 balance[0], 0.3 balance[1], 0.5 lean_rate[0], 0.5 lean_rate[1], 0.5 lean_rate[2], 0.2 lean_start, 0.2 cross[0], 0.2 cross[1], 0.0 keen[0], 0.0 keen[1], 0.0 cross_turn, 0.0 keen_lean[0], 0.0 keen_lean[1], 0.0 keen_lean[2], 0.0 cross_edge, 0.0 carry[0], 0.0 carry[1], 0.0 carry[2], 0.0 carry[3],
    0.4 counter_edge, 0.4 first_edge, 0.3 slip[0], 0.3 least_push, 0.4 tail_trim, 0.4 deep_trim, 0.4 deep_press, 0.4 deep_gentle, 0.4 deep_point, 0.4 deep_steer, 0.3 deep_lean, 0.4 press[0], 0.4 press[1], 0.3 press[2],
    0.3 edge_time, 0.2 edge_rate, 0.2 press_reach[0], 0.2 press_reach[1], 0.3 hip_bend,
    0.3 stance[0], 0.3 stance[1], 0.3 stance_centre, 0.02 leg_long, 0.3 rise_time, 0.0 extend_time, 0.0 commitment[0], 0.0 commitment[1],
    0.2 leg_spring[0], 0.2 leg_spring[1], 0.4 leg_each, 0.3 wedge[0], 0.3 wedge[1], 0.3 wedge[2], 0.0 wedge[3], 0.0 wedge_soft[0], 0.0 wedge_soft[1], 0.3 slash, 0.3 slashed[0], 0.3 slashed[1], 0.3 light[0], 0.3 light[1], 0.3 nose[0], 0.3 nose[1],
    0.5 edge_servo[0], 0.3 edge_servo[1], 0.3 boot_roll, 0.2 knee_angulation, 0.3 yaw_servo[0], 0.3 yaw_servo[1],
    0.2 waist_servo[0], 0.2 waist_servo[1], 0.3 waist_twist[0], 0.3 waist_twist[1],
    0.2 pelvis_servo[0], 0.2 pelvis_servo[1], 0.3 pelvis_twist[0], 0.3 pelvis_twist[1],
    0.1 body_roll[0], 0.1 body_roll[1], 0.2 counter,
    0.4 edge_margin, 0.2 brake_fade,  0.3 pivot_lean, 0.3 pivot_flat, 0.3 pivot_push, 0.2 pivot_press, 0.2 pole[2], 0.2 brake_room, 0.2 brake_loose, 0.2 wind[0], 0.2 wind[1], 0.2 wind[2], 0.2 wind_grip, 0.2 swing[0], 0.2 swing[1], 0.2 swing_press, 0.3 swing_edge, 0.2 pivot_counter, 0.2 lag[0], 0.2 lag[1], 0.3 pivot_back,   0.3 slip_edge[0], 0.3 slip_edge[1], 0.2 sense,
];

/// Gains that can be set by hand but are never searched.
const FIXED: &[Knob] = knobs![
    0.0 ride.holds[0], 0.0 ride.holds[1], 0.0 ride.holds[2], 0.0 ride.leave[0], 0.0 ride.leave[1], 0.0 ride.cross[0], 0.0 ride.cross[1], 0.0 ride.cross[2], 0.0 ride.steer, 0.0 ride.ready[0], 0.0 ride.ready[1], 0.0 ride.aim[0], 0.0 ride.aim[1], 0.0 ride.sheer[0], 0.0 ride.sheer[1], 0.0 ride.sheer[2], 0.0 ride.wait[0], 0.0 ride.wait[1], 0.0 ride.greet[0], 0.0 ride.greet[1], 0.0 ride.effort, 0.0 ride.legs[0], 0.0 ride.legs[1], 0.0 ride.legs[2], 0.0 ride.pop[0], 0.0 ride.pop[1], 0.0 ride.hop[0], 0.0 ride.hop[1], 0.0 ride.hop[2], 0.0 ride.land[0], 0.0 ride.land[1], 0.0 ride.land[2], 0.0 ride.upright, 0.0 ride.catch[0], 0.0 ride.catch[1], 0.0 ride.catch[2], 0.0 ride.catch[3], 0.0 ride.catch[4], 0.0 ride.calm, 0.0 ride.heavy, 0.0 ride.carry[0], 0.0 ride.carry[1], 0.0 ride.stand[0], 0.0 ride.stand[1], 0.0 ride.exit[0], 0.0 ride.exit[1], 0.0 ride.exit[2], 0.0 ride.turn[0], 0.0 ride.turn[1], 0.0 ride.turn[2], 0.0 ride.held, 0.0 ride.flick, 0.0 ride.against[1], 0.0 ride.against[2], 0.0 ride.half[0], 0.0 ride.half[1], 0.0 ride.flip[0], 0.0 ride.flip[1], 0.0 ride.flip[2], 0.0 ride.flip[3], 0.0 ride.tidy[0], 0.0 ride.tidy[1], 0.0 ride.tidy[2], 0.0 ride.across[0], 0.0 ride.across[1], 0.0 ride.spin[0], 0.0 ride.spin[1], 0.0 ride.spin[2], 0.0 ride.spin[3], 0.0 tricks.caught[0], 0.0 tricks.caught[1], 0.0 tricks.caught[2], 0.0 tricks.caught[3], 0.0 tricks.saved[0], 0.0 tricks.saved[1], 0.0 tricks.saved[2], 0.0 tricks.arms[0], 0.0 tricks.arms[1], 0.0 tricks.tuck[0], 0.0 tricks.tuck[1], 0.0 tricks.tight[0], 0.0 tricks.throw, 0.0 tricks.torque[0], 0.0 tricks.torque[2], 0.0 tricks.slide[0], 0.0 tricks.slide[1], 0.0 tricks.slide[2], 0.0 tricks.slide[3],
    0.0 steady.bend[0], 0.0 steady.bend[1], 0.0 steady.bend[2], 0.0 steady.brake[0], 0.0 steady.brake[1], 0.0 steady.brake[2], 0.0 steady.guide_time, 0.0 steady.follow, 0.0 course[2], 0.0 swing_from[0], 0.0 swing_from[1], 0.0 swing_back[0], 0.0 swing_back[1], 0.0 swing_back[2], 0.0 stop_trust, 0.0 trust[0], 0.0 trust[1], 0.0 steady.catch[0], 0.0 steady.catch[1], 0.0 steady.catch[2], 0.0 steady.catch[3], 0.0 steady.about[0], 0.0 steady.about[1], 0.0 steady.about[2],
    0.0 pop.push, 0.0 pop.strength, 0.0 pop.speed, 0.0 pop.least, 0.0 pop.fill, 0.0 tuck_from[0], 0.0 tuck_from[1],
    0.0 lowest, 0.0 absorb, 0.0 flight.soft, 0.0 flight.spare[0], 0.0 flight.spare[1], 0.0 flight.steep[0], 0.0 flight.steep[1], 0.0 flight.worst[0], 0.0 flight.worst[1], 0.0 flight.cushion[0], 0.0 flight.cushion[1], 0.0 flight.valley, 0.0 flight.held[0], 0.0 flight.held[1], 0.0 flight.again[0], 0.0 flight.again[1], 0.0 flight.squeeze[0], 0.0 flight.squeeze[1], 0.0 flight.squeeze[2], 0.0 flight.clear, 0.0 flight.tip, 0.0 flight.bend, 0.0 flight.reach, 0.0 flight.style[0], 0.0 flight.style[1], 0.0 flight.swing[0], 0.0 flight.swing[1], 0.0 most_edge, 0.0 pole[0], 0.0 pole[1], 0.0 most_side, 0.0 hold, 0.0 grip_reserve, 0.0 brake_side, 0.0 slip[2], 0.0 creep[0], 0.0 edge_trim[1], 0.0 slip_speed, 0.0 turn_rate, 0.0 stance_travel, 0.0 leg[0], 0.0 leg[1], 0.0 leg[2], 0.0 body_height, 0.0 leg_limits[0], 0.0 leg_limits[1], 0.0 leg_force, 0.0 leg_stop[0], 0.0 leg_stop[1], 0.0 hip_side, 0.0 hip_fore, 0.0 twist, 0.0 boot_flex, 0.0 boot_damp[0], 0.0 boot_damp[1], 0.0 settle[0], 0.0 settle[1], 0.0 settle[2], 0.0 calm[0], 0.0 calm[1], 0.0 calm[2], 0.0 calm[3], 0.0 stance_width[0], 0.0 stance_width[1], 0.0 stance_servo[0], 0.0 stance_servo[1], 0.0 waist_torque, 0.0 waist_joint[0], 0.0 waist_joint[1], 0.0 bend[0], 0.0 bend[1], 0.0 drag_area[0], 0.0 drag_area[1], 0.0 skid[1], 0.0 flight.legs, 0.0 flight.soft_legs, 0.0 steady.brace,
];

/// The default gains with the changes named in `SET`, as `name=value name=value`.
pub fn tuned() -> SkierTuning {
    change(
        SkierTuning::default(),
        &std::env::var("SET").unwrap_or_default(),
    )
}

/// `t` with the changes named in `set`.
#[allow(dead_code)]
pub fn change(mut t: SkierTuning, set: &str) -> SkierTuning {
    for change in set.split_whitespace() {
        let (name, value) = change.split_once('=').expect("name=value");
        let (_, at, _) = KNOBS
            .iter()
            .chain(FIXED)
            .find(|(n, ..)| n.replace(' ', "") == name)
            .unwrap_or_else(|| panic!("no gain called {name}"));
        *at(&mut t) = value.parse().expect("a number");
    }
    t
}
