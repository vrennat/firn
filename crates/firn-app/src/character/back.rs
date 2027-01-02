//! From the hips up to the shoulders: which shoulder a skier looks back over, how
//! far the chest opens to it, and the bend of the spine.
use firn_sim::crash::Ragdoll;
use firn_sim::math::smoothstep;
use firn_sim::snapshot::{RagdollBone, SkierMode};
use glam::DVec3;

use super::{
    contact::Guard,
    hips::{Offsets, Seat},
    joints::{Spine, relative},
    pivot::Pivot,
    reading::{Frame, Reading},
    skeleton::{BONE_COUNT, Bone, RigidTransform},
    slide,
    tumble::Tumble,
};

#[derive(Clone, Copy, Debug, Default)]
struct Held {
    /// How the back was bent in the last frame.
    spine: Option<Spine>,
    pivot: Pivot,
}

/// When the tips point uphill the fall line crosses the -π/π seam.
/// Carry the shoulder chosen as the skier turned, through that seam.
#[derive(Clone, Copy, Debug, Default)]
struct Shoulder {
    /// 1 for the left one, -1 for the right one, 0 for neither.
    side: f64,
    /// Seconds in which the other side would have been the better one.
    other_secs: f64,
    /// How far the chest has opened, to that side.
    turn: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Back {
    /// Starts again with another body and with another run.
    body: Held,
    /// Starts again with another run.
    run: Shoulder,
}

/// How the shoulders are turned, for the head and the arms on them. Sides are 1 for
/// left and -1 for right, shares 0 to 1.
#[derive(Clone, Copy, Debug)]
pub(super) struct Turned {
    /// The shoulder that the skier looks back over, and seconds in which the other
    /// one would have been better.
    pub side: f64,
    pub other_secs: f64,
    /// How far the chest is open to it: as it moves, without the poses that have
    /// shoulders of their own, and on the snow only.
    pub turn: f64,
    pub over: f64,
    pub switch: f64,
    pub open: f64,
    /// Staying over the downhill ski on a steep traverse, and not pushing meanwhile.
    pub bank: f64,
    pub rest_on_edge: f64,
    /// Empty hands at ease between two turns.
    pub relaxed: f64,
    /// The head goes round with the body, and leads it by this, rad.
    pub round: f64,
    pub lead: f64,
}

impl Back {
    pub fn new_body(&mut self) {
        self.body = Held::default();
    }

    /// `looking` is how far the head is turned to the left.
    pub fn bend(
        &mut self,
        f: &Frame,
        now: &Reading,
        seat: &Seat,
        offset: &Offsets,
        guard: &Guard,
        tumble: &Tumble,
        looking: f64,
        world: &mut [RigidTransform; BONE_COUNT],
    ) -> Turned {
        self.run.choose(f, now, looking);
        (self.body.pivot).step(f.s.pelvis.q.normalize() * DVec3::Z, now.on_snow > 0.5, f.dt);
        self.run.open(f, now, &self.body.pivot);
        let turned = self.turned(f, now);

        // Blend in joint space before projecting limits. World-space blends
        // between two folded poses can shorten bones or reverse hinges.
        let posture = posture(f, now, &turned, offset, guard);
        let fall = now.fall;
        let delta = (seat.skiing.conjugate() * f.s.upper.q).slerp(
            relative(&tumble.rag, RagdollBone::Pelvis, RagdollBone::Chest),
            fall,
        );
        let spine = Spine::new(delta, posture * (1. - fall), f.skel.limits).after(
            self.body.spine,
            f.dt,
            f.s.mode != SkierMode::Crashed && fall == 0.,
        );
        self.body.spine = Some(spine);
        stack(f, now, seat, offset, &spine, world);
        if fall > 0. {
            press_shoulders(f, now, seat, tumble, world);
        }
        world[Bone::Pack.idx()] =
            world[Bone::Spine3.idx()].compose(f.skel.local_bind(Bone::Spine3, Bone::Pack));
        turned
    }

    fn turned(&self, f: &Frame, now: &Reading) -> Turned {
        let (s, tune, flight) = (f.s, f.tune, f.flight);
        let Reading {
            fall,
            tuck,
            speed,
            across,
            on_snow,
            turn,
            ..
        } = *now;
        // Open the shoulders further on snow to see past the leading
        // hip. Leave the airborne look and rail balance to their poses.
        let over = self.run.turn * (1. - fall) * (1. - s.grind.stance) * (1. - tuck);
        let switch = over * (1. - flight.aloft);
        let open = switch.abs();
        // On a steep traverse the uphill shoulder can be only a forearm
        // above the snow. Stay over the downhill ski through a slow slip.
        let bank = if now.skiing {
            smoothstep(tune.bank.slope[0], tune.bank.slope[1], across.y.abs())
                * (1. - smoothstep(tune.bank.speed[0], tune.bank.speed[1], speed))
                * (1. - flight.aloft)
                * (1. - fall)
                * (1. - tuck)
        } else {
            0.
        };
        let rest_on_edge = bank * (1. - smoothstep(0., tune.bank.push[0], now.stroke));
        // As a turn unwinds let the resting lead hand stay a little
        // forward, with the corresponding shoulder following the glove.
        // The next edge or tuck takes over from it.
        let relaxed = if f.equipped {
            0.
        } else {
            on_snow
                * (1. - tuck)
                * (1. - open)
                * (1. - smoothstep(0., tune.hands.carve, turn.abs()))
                * smoothstep(tune.hands.still[0], tune.hands.still[1], speed)
        };
        Turned {
            side: self.run.side,
            other_secs: self.run.other_secs,
            turn: self.run.turn,
            over,
            switch,
            open,
            bank,
            rest_on_edge,
            relaxed,
            round: self.body.pivot.share(),
            lead: self.body.pivot.lead(),
        }
    }
}

impl Shoulder {
    /// Look back over one shoulder while travelling tails first. Ease
    /// the chest into the look and keep the eyes free for the landing.
    fn choose(&mut self, f: &Frame, now: &Reading, looking: f64) {
        let (s, over, dt) = (f.s, f.tune.shoulder, f.dt);
        let Reading {
            speed,
            path,
            turn,
            across,
            on_snow,
            edge: avg_edge,
            ..
        } = *now;
        if speed < over.speed || path.z > -over.path[0] || s.trick.on {
            self.side = 0.;
        } else if self.side == 0. && path.z < -over.path[1] {
            self.side = if looking.abs() > over.looking {
                looking
            } else {
                path.x
            }
            .signum();
        }
        // Look into the turn, or downhill on a traverse. A clear sideways
        // slide takes priority. Wait for a sustained change and let the
        // chest finish opening before considering the other side again.
        let toward = if path.x.abs() > over.slide {
            path.x
        } else if avg_edge.abs() > over.edge {
            -turn
        } else {
            -across.y
        };
        if on_snow > 0.9
            && speed > over.change[0]
            && path.z < -over.change[1]
            && self.turn * self.side > over.change[2]
            && toward * self.side < -over.change[3]
        {
            self.other_secs += dt;
            // An edge matching the steering input confirms the new turn
            // sooner than the changing weight on a skating ski.
            let steering = avg_edge * s.control.stick > over.agreed;
            let hold = over.wait[usize::from(!steering)];
            if self.other_secs >= hold {
                self.side = -self.side;
                self.other_secs = 0.;
            }
        } else {
            self.other_secs = 0.;
        }
        self.side = slide::over(&s.grind, self.side, path);
    }

    fn open(&mut self, f: &Frame, now: &Reading, pivot: &Pivot) {
        let (over, dt, path) = (f.tune.shoulder, f.dt, now.path);
        // Round and round on the snow the shoulders stay with the hips.
        let turn_back =
            self.side * smoothstep(over.open[0], over.open[1], -path.z) * (1. - pivot.share());
        let reach = (turn_back - self.turn) * (1. - (-dt * over.quick[0]).exp());
        self.turn += reach.clamp(-over.quick[1] * dt, over.quick[1] * dt);
    }
}

/// How the back is bent against the hips: forward, turned left and to the side, rad.
fn posture(f: &Frame, now: &Reading, turned: &Turned, offset: &Offsets, guard: &Guard) -> DVec3 {
    let (s, tune, flight, t) = (f.s, f.tune, f.flight, f.s.time);
    let (tuck, rise, press, breath, across) =
        (now.tuck, now.rise, now.press, now.breath, now.across);
    let folded = flight.chest();
    // Match the chest centre as well as its orientation. The physical
    // upper body is a single hinged mass. A curved spine carries less
    // forward pitch at the shoulders to leave room for the neck.
    let chest = s.pelvis.inv_point(s.upper.p);
    let chest_pitch = chest
        .z
        .atan2(chest.y)
        .clamp(tune.back.pitch[0], tune.back.pitch[1]);
    // Keep the deliberate fore-aft shift visible through the posture
    // correction that normally holds the shoulders upright.
    let ready = (tune.back.ready[0] + tune.back.ready[1] * s.control.stance
        - tune.back.ready[2] * chest_pitch)
        * (1. - tuck);
    // Hinge over the knees as the hands come up. The helmet view
    // already brings the gloves forward to meet the line of sight.
    let fold = tuck * (1. - flight.aloft) * (1. - f.worn);
    DVec3::new(
        ready
            + rise * tune.back.rise
            + press * tune.back.push
            + tuck * (tune.back.tuck[0] - tune.back.tuck[1] * chest_pitch)
            + tune.back.hinge * fold
            + offset.fold
            + offset.lean.chest
            + folded.x
            + breath * tune.back.breath,
        folded.y + turned.turn * tune.back.open[0] + turned.switch * tune.back.open[1]
            - turned.relaxed * tune.back.sway[0]
            - offset.upright
                * tune.back.sway[0]
                * (t * tune.back.sway[1]).sin()
                * (1. - flight.aloft),
        folded.z - offset.hike * tune.back.level
            + tune.back.uphill * across.y * turned.rest_on_edge,
    ) + guard.chest() * (1. - flight.aloft)
}

/// Sets the three bones of the back on the hips.
fn stack(
    f: &Frame,
    now: &Reading,
    seat: &Seat,
    offset: &Offsets,
    spine: &Spine,
    world: &mut [RigidTransform; BONE_COUNT],
) {
    let tune = f.tune;
    let spine_lag_dy = ((offset.chest - offset.hips) * tune.back.stretch[0])
        .clamp(-tune.back.stretch[1], tune.back.stretch[1]);
    let mut parent = Bone::Pelvis;
    for (i, child) in [Bone::Spine1, Bone::Spine2, Bone::Spine3]
        .into_iter()
        .enumerate()
    {
        let mut offset = f.skel.local_offset(parent, child);
        if i == 0 {
            offset.y += spine_lag_dy * (1. - now.fall);
        }
        let p = world[parent.idx()].point(offset);
        world[child.idx()] =
            RigidTransform::new(p, seat.pelvis.q * spine.rotation((i + 1) as f64 / 3.));
        parent = child;
    }
}

/// The collision rig puts its shoulder sockets higher than the
/// jacket's bind pose. Match their midpoint so both elbows press
/// the same snow as the solver. Spread the difference up the back
/// and keep the hips pinned to the pelvis through the blend.
fn press_shoulders(
    f: &Frame,
    now: &Reading,
    seat: &Seat,
    tumble: &Tumble,
    world: &mut [RigidTransform; BONE_COUNT],
) {
    let skel = f.skel;
    let fallen = tumble.rag[RagdollBone::Pelvis as usize];
    let chest = tumble.rag[RagdollBone::Chest as usize];
    let socket_y = skel.local_offset(Bone::Spine3, Bone::ClavicleL).y
        + skel.local_offset(Bone::ClavicleL, Bone::UpperArmL).y;
    let back = world[Bone::Spine3.idx()];
    let target = (chest.p - fallen.p + chest.q * DVec3::Y * Ragdoll::SHOULDER.y) * skel.scale;
    let actual = back.p - seat.pelvis.p + back.q * DVec3::Y * socket_y;
    let reach = (target - actual).clamp_length_max(0.105) * now.fall;
    for (i, b) in [Bone::Spine1, Bone::Spine2, Bone::Spine3]
        .into_iter()
        .enumerate()
    {
        world[b.idx()].p += reach * ((i + 1) as f64 / 3.);
    }
}
