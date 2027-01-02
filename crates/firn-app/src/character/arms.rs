//! From the shoulders to the baskets: where each hand goes ([`reach`]), how it gets
//! there past the legs and the snow ([`hand`]), the sleeve and the wrist behind it
//! ([`sleeve`]) and the pole in the glove ([`shaft`]).
use firn_sim::math::{Pose, smoothstep};
use firn_sim::ski::{SkiPreset, SkiShape};
use firn_sim::snapshot::{RAGDOLL_BODIES, RagdollBone, SkierMode};
use glam::{DQuat, DVec3};

use super::{
    CharacterTuning,
    back::Turned,
    contact::Guard,
    fall::Strap,
    hips::Offsets,
    plant::Plant,
    reading::{Frame, Reading},
    skeleton::{BONE_COUNT, Bone, RigidTransform},
    springs::{DampedSpring1, DampedSpring3},
    trunk::Trunk,
};

mod hand;
mod reach;
mod room;
mod shaft;
mod shares;
mod sleeve;
mod timing;

use room::Room;
use shares::Shares;
use timing::Timing;

/// One hand on its way, in the frame of the chest.
#[derive(Clone, Copy, Debug)]
struct Swing {
    hand: DampedSpring3,
    /// How the hand is turned against its forearm.
    wrist: DQuat,
    /// Direction in which the pole hangs from it.
    shaft: DampedSpring3,
    /// Roll of the forearm round a handle, rad.
    roll: f64,
    /// Roll of the upper arm that lays the hand on the snow in a fall, rad.
    laid: f64,
}

/// What a hand does with the pole in it.
#[derive(Clone, Copy, Debug)]
struct Grip {
    /// Detour around a raised knee, in chest space.
    detour: DVec3,
    plant: Plant,
    /// Direction of the pole in the last frame, in the world and in the frame of
    /// the forearm.
    axis: Option<DVec3>,
    /// Where the pole is drawn while a rail holds it up.
    lifted: Option<DVec3>,
    held: DVec3,
    strap: Strap,
    /// Angular velocity of the basket about the slope normal during a rise.
    turning: f64,
}

impl Grip {
    fn new(tune: &CharacterTuning) -> Self {
        Self {
            detour: DVec3::ZERO,
            plant: Plant::default(),
            axis: None,
            lifted: None,
            held: DQuat::from_rotation_x(tune.wrist.rest) * DVec3::NEG_Z,
            strap: Strap::default(),
            turning: 0.,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Swings {
    arms: [Swing; 2],
    /// How far the elbows are spread to fight for balance.
    flare: DampedSpring1,
    timing: Timing,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Arms {
    /// How far the poles are folded under the arms. Starts again with another body
    /// and with another run.
    body: f64,
    /// Starts again with other poles and with another run.
    poles: [Grip; 2],
    /// Starts again with another run.
    run: Swings,
}

/// What the rest of the body tells the arms.
#[derive(Clone, Copy)]
pub(super) struct Cues<'a> {
    pub turned: &'a Turned,
    pub offset: &'a Offsets,
    pub guard: &'a Guard,
    /// The body in a fall.
    pub rag: &'a [Pose; RAGDOLL_BODIES],
    pub hips: DQuat,
    /// The look into the next turn, rad, the shake after a landing and how far the
    /// chest is down in one, m.
    pub glance: f64,
    pub shaken: f64,
    /// Where a gesture takes each hand, from the chest, m, and how much of it.
    pub gesture: &'a [(DVec3, f64); 2],
    pub landing: f64,
    /// Acceleration of the skier, m/s², and change of the wanted edge, rad/s.
    pub push: DVec3,
    pub edge_rate: f64,
}

/// The bones of one arm.
struct Limb {
    collar: Bone,
    upper: Bone,
    fore: Bone,
    hand: Bone,
    pole: Bone,
    fist: Bone,
    fallen: [RagdollBone; 3],
}

const LIMBS: [Limb; 2] = [
    Limb {
        collar: Bone::ClavicleL,
        upper: Bone::UpperArmL,
        fore: Bone::ForearmL,
        hand: Bone::HandL,
        pole: Bone::PoleL,
        fist: Bone::FistL,
        fallen: [
            RagdollBone::UpperArmL,
            RagdollBone::ForearmL,
            RagdollBone::HandL,
        ],
    },
    Limb {
        collar: Bone::ClavicleR,
        upper: Bone::UpperArmR,
        fore: Bone::ForearmR,
        hand: Bone::HandR,
        pole: Bone::PoleR,
        fist: Bone::FistR,
        fallen: [
            RagdollBone::UpperArmR,
            RagdollBone::ForearmR,
            RagdollBone::HandR,
        ],
    },
];

/// A hand on a ski.
#[derive(Clone, Copy)]
struct Grab {
    /// How firmly, 0 to 1.
    firm: f64,
    /// The ski, and where on it.
    leg: usize,
    spot: DVec3,
}

/// One arm in one frame: what it goes by, and nothing that it changes.
#[derive(Clone, Copy)]
struct Arm<'a> {
    f: &'a Frame<'a>,
    now: &'a Reading,
    cues: &'a Cues<'a>,
    shares: &'a Shares,
    room: &'a Room,
    chest: RigidTransform,
    side_idx: usize,
    /// 1 for the left arm, -1 for the right one.
    sign: f64,
    limb: &'static Limb,
    /// Away from the body, from the chest and from the hips.
    outwards: DVec3,
    outside: DVec3,
    /// Leaning on the pole in a hard stop.
    drag: f64,
    /// Room for a thick sleeve in a tuck, m.
    padding: f64,
    /// How far the hand is ahead in a turn, m.
    lead: f64,
    /// Standing about.
    rest: f64,
    uphill: f64,
    support: f64,
    /// In front of a lens that looks back past the shoulder.
    past: f64,
    /// Reaching down between two poses in the air.
    air_reach: f64,
    /// How far the boot on this side is out in a skating step, m.
    aside: f64,
    /// Fingers round the handle for a tuck.
    tuck_grip: f64,
    /// Reaching for a pole plant.
    flick: f64,
    grab: Option<Grab>,
}

impl<'a> Arm<'a> {
    fn new(
        f: &'a Frame<'a>,
        now: &'a Reading,
        cues: &'a Cues<'a>,
        shares: &'a Shares,
        room: &'a Room,
        world: &[RigidTransform; BONE_COUNT],
        skis: SkiPreset,
        (side_idx, sign): (usize, f64),
        swing: &Swing,
        grip: &Grip,
    ) -> Self {
        let (s, tune, flight, equipped) = (f.s, f.tune, f.flight, f.equipped);
        let (speed, across, stroke) = (now.speed, now.across, now.stroke);
        let turned = cues.turned;
        let chest = world[Bone::Spine3.idx()];
        // Start opening the loaded arm before the pole drags. The
        // grip has to clear the shin through the end of a hard stop.
        let drag = if now.skiing && equipped {
            smoothstep(
                tune.poles.drag[0],
                tune.poles.drag[1],
                -sign * s.control.pole,
            )
        } else {
            0.
        };
        let hands = tune.hands;
        let lead = sign * (hands.sway[0] * (s.time * hands.sway[1]).sin() + hands.lead * now.turn);
        let rest = (1. - smoothstep(hands.still[0], hands.still[1], speed)) * (1. - flight.aloft);
        let high_side = sign * across.y > 0.;
        let uphill = if high_side { turned.rest_on_edge } else { 0. };
        let past = if equipped {
            (sign * turned.over).max(0.) * f.worn * shares.in_hand
        } else {
            0.
        };
        let air_reach = if shares.air_reach > 0. {
            let down = -swing.shaft.pos.normalize_or_zero().y;
            shares.air_reach * smoothstep(0.80, 0.95, down)
        } else {
            0.
        };
        let boot = s.boots[side_idx].p - s.pelvis.p;
        let aside = (sign * boot.dot(across) - 0.22).max(0.);
        // The elbow reaches first in a push. Keep the handle upright
        // a little longer while the basket takes the load.
        let support = if high_side {
            turned.bank * (1. - smoothstep(0., tune.bank.push[1], stroke))
        } else {
            0.
        };
        Self {
            f,
            now,
            cues,
            shares,
            room,
            chest,
            side_idx,
            sign,
            limb: &LIMBS[side_idx],
            outwards: chest.q * DVec3::X * sign,
            outside: cues.hips * DVec3::X * sign,
            drag,
            padding: shares.padding * (1. - drag),
            lead,
            rest,
            uphill,
            support,
            past,
            air_reach,
            aside,
            tuck_grip: smoothstep(0., tune.wrist.tuck, now.tuck),
            flick: grip.plant.flick(),
            grab: Grab::new(f, sign, skis, world),
        }
    }

    /// Out to the side of this hand.
    fn out(&self, v: DVec3) -> DVec3 {
        v.with_x(self.sign * v.x)
    }

    /// How firmly the hand holds a ski, 0 to 1.
    fn holds(&self) -> f64 {
        self.grab.map_or(0., |grab| grab.firm)
    }
}

impl Grab {
    fn new(
        f: &Frame,
        sign: f64,
        skis: SkiPreset,
        world: &[RigidTransform; BONE_COUNT],
    ) -> Option<Self> {
        let (firm, left, spot) = f.flight.holds(&f.tune.flight, sign)?;
        let boot = if left { Bone::BootL } else { Bone::BootR };
        // The reach scales with the skier. The ski doesn't.
        // Leave a palm's width at the end of a short ski.
        let mut grip = spot * f.skel.scale;
        let ski = SkiShape::preset(skis);
        let ankle = firn_sim::skier::ANKLE.z;
        grip.z = grip
            .z
            .clamp(ski.tail() + 0.05 - ankle, ski.tip() - 0.05 - ankle);
        Some(Self {
            firm,
            leg: usize::from(!left),
            spot: world[boot.idx()].point(grip),
        })
    }
}

/// How far each leg has to bring its ski to the hand that holds it, m.
pub(super) type Shortfall = [Option<DVec3>; 2];

impl Arms {
    pub fn new(tune: &CharacterTuning) -> Self {
        let left = tune.hands.home;
        Self {
            body: 0.,
            poles: [Grip::new(tune); 2],
            run: Swings {
                arms: [left, left.with_x(-left.x)].map(|home| Swing {
                    hand: DampedSpring3::new(home),
                    wrist: DQuat::from_rotation_x(tune.wrist.rest),
                    shaft: DampedSpring3::new(DVec3::new(0., -0.82, -0.57).normalize()),
                    roll: 0.,
                    laid: 0.,
                }),
                flare: DampedSpring1::default(),
                timing: Timing::default(),
            },
        }
    }

    pub fn new_body(&mut self) {
        self.body = 0.;
    }

    pub fn new_poles(&mut self, tune: &CharacterTuning) {
        self.poles = [Grip::new(tune); 2];
    }

    #[cfg(test)]
    pub fn planted(&self) -> [Option<DVec3>; 2] {
        self.poles.map(|grip| grip.plant.tip())
    }

    /// Reaches from the fitted shoulders with both arms.
    pub fn swing(
        &mut self,
        f: &Frame,
        now: &Reading,
        cues: &Cues,
        skis: SkiPreset,
        trunk: &mut Trunk,
        world: &mut [RigidTransform; BONE_COUNT],
    ) -> Shortfall {
        if f.s.rise == 0. {
            for grip in &mut self.poles {
                grip.turning = 0.;
            }
        }
        if f.equipped {
            self.run
                .timing
                .step(f, now, cues.edge_rate, &mut self.poles);
        }
        let shares = Shares::new(f, now, cues, &mut self.body);
        // Effort can fall away in one tick as a ski unloads. Let the
        // elbows spread and settle at the same rate as the gloves.
        (self.run.flare).step(shares.flail, f.tune.hand_spring_omega, 1., f.dt);
        let room = Room::new(f, trunk, world);

        let mut shortfall = [None; 2];
        // When lying on one side, seat the lower arm first. The other
        // glove can then come to rest beside the fitted sleeve.
        let mut sides = [(0usize, 1.0f64), (1usize, -1.0f64)];
        let side_on = if !f.equipped && f.s.mode == SkierMode::Crashed {
            (world[Bone::Spine3.idx()].q * DVec3::X).dot(trunk.snow.up)
        } else {
            0.
        };
        if side_on > 0. {
            sides.reverse();
        }
        let mut brace = None;
        for side in sides {
            let (swing, grip) = (&mut self.run.arms[side.0], &mut self.poles[side.0]);
            let arm = Arm::new(f, now, cues, &shares, &room, world, skis, side, swing, grip);
            let placed = hand::place(&arm, reach::target(&arm), swing, grip);
            let sleeve = sleeve::fit(
                &arm,
                &placed,
                swing,
                grip,
                self.run.flare.pos,
                brace,
                trunk,
                world,
            );
            if let Some(Grab { firm, leg, spot }) = arm.grab {
                shortfall[leg] = Some(cues.hips.inverse() * (spot - sleeve.wrist) * firm.powi(4));
            }
            if f.equipped {
                shaft::hold(&arm, &sleeve, swing, grip, trunk, world);
                continue;
            }
            if side_on.abs() > 0.35 {
                brace = Some((
                    [sleeve.elbow, sleeve.wrist],
                    now.fall * smoothstep(0.35, 0.80, side_on.abs()),
                ));
            }
            // Keep the finger bones in the hand's frame for grabs and
            // falls. Skip pole targeting, strap inertia and plants.
            let fingers = RigidTransform::new(sleeve.grip, sleeve.hand.q);
            world[arm.limb.fist.idx()] = fingers;
            world[arm.limb.pole.idx()] = fingers;
        }
        shortfall
    }
}
