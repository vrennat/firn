//! Where the hips are over the boots: tall when cruising, low in a turn or a tuck,
//! giving under bumps and landings, and never so far that a leg runs out.
use firn_sim::crash::Ragdoll;
use firn_sim::math::smoothstep;
use firn_sim::snapshot::{RagdollBone, SkierMode, Snapshot};
use glam::{DQuat, DVec3};

use super::{
    balance::{Balance, Lean},
    ik::pelvis_soft_drop,
    landing::Landing,
    reading::{Frame, Reading},
    skeleton::{Bone, RigidTransform, Skeleton},
    slide,
    springs::DampedSpring1,
    trunk::Trunk,
    tumble::Tumble,
};

/// How long the hips take to come up again after a lip, s.
const CREST_SECS: f64 = 0.45;

/// How far the boots are from the hips in the simulation, before the flight
/// draws the legs anywhere else.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Legroom {
    /// Mean length from hip to boot, m.
    length: f64,
    /// Mean height of the boots from the pelvis, m.
    height: f64,
}

impl Legroom {
    pub fn new(skel: &Skeleton, s: &Snapshot) -> Self {
        let pq = s.pelvis.q.normalize();
        let hl = s.pelvis.p + pq * skel.local_offset(Bone::Pelvis, Bone::ThighL);
        let hr = s.pelvis.p + pq * skel.local_offset(Bone::Pelvis, Bone::ThighR);
        let dl = (hl - s.boots[0].p).length();
        let dr = (hr - s.boots[1].p).length();
        let up = pq * DVec3::Y;
        let hl = (s.boots[0].p - s.pelvis.p).dot(up);
        let hr = (s.boots[1].p - s.pelvis.p).dot(up);
        Self {
            length: 0.5 * (dl + dr),
            height: 0.5 * (hl + hr),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Height {
    /// Distance from hip to boot that a skier is used to, m.
    cruise: f64,
    boots: f64,
    crouch: f64,
    /// How far the hips are tipped into the slope over a lip, rad.
    crest: f64,
    forward: DampedSpring1,
    switch_flex: DampedSpring1,
    push_dip: DampedSpring1,
}

impl Height {
    fn new(legs: Legroom) -> Self {
        Self {
            cruise: legs.length,
            boots: legs.height,
            crouch: 0.,
            crest: 0.,
            forward: DampedSpring1::default(),
            switch_flex: DampedSpring1::default(),
            push_dip: DampedSpring1::default(),
        }
    }
}

/// The swing and the lean of a run.
#[derive(Clone, Copy, Debug, Default)]
struct Swing {
    hike: DampedSpring1,
    chest_y: DampedSpring1,
    chest_pitch: DampedSpring1,
    head_y: DampedSpring1,
    rail: Balance,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Hips {
    /// Starts again with another body and with another run.
    body: Height,
    /// Starts again with another run.
    run: Swing,
    /// Outlasts a run: the fall that a run begins in carries it on.
    correction: RigidTransform,
}

/// The hips over the boots of the simulation, before the legs are fitted.
#[derive(Clone, Copy, Debug)]
pub(super) struct Stand {
    at: RigidTransform,
    pub offset: Offsets,
}

/// How the rest of the body moves against the hips.
#[derive(Clone, Copy, Debug)]
pub(super) struct Offsets {
    /// Hips from where the simulation has them, chest and head on their way there, m.
    pub hips: f64,
    pub chest: f64,
    pub head: f64,
    /// Chest folded over the knees, and hips rolled to the higher ski, rad.
    pub fold: f64,
    pub hike: f64,
    /// Share of a tall stance.
    pub upright: f64,
    /// Keeping the balance on a rail.
    pub lean: Lean,
}

/// The hips and the boots that the legs go between.
#[derive(Clone, Copy, Debug)]
pub(super) struct Seat {
    pub pelvis: RigidTransform,
    pub boots: [RigidTransform; 2],
    /// The hips as they would be without the fall.
    pub skiing: DQuat,
    pub stood: RigidTransform,
}

/// Where the thighs begin, from the pelvis.
pub(super) fn sockets(skel: &Skeleton) -> [DVec3; 2] {
    [Bone::ThighL, Bone::ThighR].map(|thigh| skel.local_offset(Bone::Pelvis, thigh))
}

impl Hips {
    pub fn new(legs: Legroom) -> Self {
        Self {
            body: Height::new(legs),
            run: Swing::default(),
            correction: RigidTransform::IDENTITY,
        }
    }

    pub fn new_body(&mut self, legs: Legroom) {
        self.body = Height::new(legs);
    }

    /// Keep the crouch on a return to a pin, but leave the swing
    /// and the lean of the previous run behind.
    pub fn new_run(&mut self, legs: Legroom) {
        *self = Self {
            correction: self.correction,
            ..Self::new(legs)
        };
    }

    /// `first` is the first frame of a body or a run.
    pub fn stand(
        &mut self,
        f: &Frame,
        now: &Reading,
        legs: Legroom,
        landing: &Landing,
        first: bool,
    ) -> Stand {
        let (s, tune, flight, dt) = (f.s, f.tune, f.flight, f.dt);
        let Reading {
            turn, tuck, blend, ..
        } = *now;
        let [shake_x, shake_y] = now.shake;
        let stance_tune = tune.stance;
        let [hips_down, hips_back, hips_turn] = flight.hips();
        let max_leg_len = f.skel.thigh_len + f.skel.shank_len;
        // A held extension should still straighten the knees after the
        // cruise baseline catches up. Only use the remaining soft reach.
        let [left, right] = s.control.leg_extension;
        let tall = smoothstep(
            stance_tune.tall[0],
            stance_tune.tall[1],
            (left + right) * 0.5,
        );
        let cruise = tune.cruise_leg_ratio;
        let spare = (tune.leg_soft_ratio - cruise).max(0.);
        let cruise_target_d = max_leg_len * (cruise + tall * spare);

        // Slowly adapt the cruising baseline so fast +/-8 cm bumps pass
        // straight through into knee/hip flexion rather than getting cancelled out!
        let base_alpha = 1.0 - (-dt / tune.sense.height).exp();
        self.body.cruise += (legs.length - self.body.cruise) * base_alpha;

        // Tall, relaxed cruising lift keeps knees softly bent (~25..40 deg) instead of a squat,
        // and fades cleanly out when tucking or leaning deep into a carve.
        let carve_crouch = smoothstep(0., stance_tune.carve[0], turn.abs());
        // The turn fades as soon as the skis unload. Keep the crouch
        // over a crest so that a moment without edges cannot stand the
        // skier up. Ease back into the new turn as the boots settle.
        let keep = if flight.time > 0. {
            1. - base_alpha
        } else if flight.aloft > 0.001 {
            (-dt / (tune.sense.height * flight.aloft)).exp()
        } else {
            0.
        };
        self.body.crouch = if blend > 0. {
            0.
        } else {
            carve_crouch.max(self.body.crouch * keep)
        };
        // Let the flight pose take over when the legs gather.
        let carve_crouch = carve_crouch + (self.body.crouch - carve_crouch).max(0.) * flight.tall();
        let upright_factor =
            (1.0 - tuck) * (1.0 - stance_tune.carve[1] * carve_crouch) * slide::upright(&s.grind);
        let cruise_lift = if s.mode == SkierMode::Crashed {
            0.0
        } else {
            (cruise_target_d - self.body.cruise).clamp(0.0, stance_tune.lift)
                * upright_factor
                * flight.tall()
        };

        // Detect bump motion of boots relative to pelvis for hip hike & upper-body lag.
        let base_pelvis_q = s.pelvis.q.normalize();
        let pelvis_up = base_pelvis_q * DVec3::Y;
        let boot_diff_y = (s.boots[0].p - s.boots[1].p).dot(pelvis_up);
        let boot_bump_vel = ((legs.height - self.body.boots) / dt).clamp(-4.0, 4.0);
        self.body.boots = legs.height;

        // Asymmetric uneven snow hikes the pelvis toward the higher ski (+Z roll raises +X left hip).
        let target_hip_hike = (boot_diff_y * tune.bump_hip_roll_gain
            + stance_tune.hike[0] * turn * (1. - tuck))
            .clamp(-stance_tune.hike[1], stance_tune.hike[1]);
        self.run
            .hike
            .step(target_hip_hike, stance_tune.quick, 1.0, dt);

        // The shoulders load the poles first. The knees give under the
        // push, then open through the recovery even if the stroke stops.
        self.body.push_dip.step(
            now.press * stance_tune.push[0] * f.skel.scale,
            stance_tune.push[1],
            1.,
            dt,
        );

        // Pelvis absorbs landing compression monotonically (single follow-through, zero bounce)
        // plus subtle upward bump lift when both boots rise over a bump.
        let bump_pelvis_follow = ((legs.length - self.body.cruise) * -stance_tune.bump[0])
            .clamp(-stance_tune.bump[1], stance_tune.bump[1]);
        let pelvis_y_offset = cruise_lift + bump_pelvis_follow - landing.dip() + shake_y
            - self.body.push_dip.pos
            - stance_tune.tuck * tuck
            - stance_tune.low * carve_crouch * (1. - tuck)
            - hips_down;

        // Subtle torso & head natural vertical/pitch lag behind rapid boot bumps and landings.
        let lag_target_y = (pelvis_y_offset - boot_bump_vel * stance_tune.lag[0])
            .clamp(stance_tune.lag[1], stance_tune.lag[2]);
        let lag_w = tune.torso_lag_omega.max(2.0);
        if first && now.speed == 0. {
            // A skier already at rest has no bump to absorb.
            self.run.chest_y = DampedSpring1::new(lag_target_y);
            self.run.head_y = self.run.chest_y;
        }
        self.run
            .chest_y
            .step(lag_target_y, lag_w, stance_tune.lag_zeta, dt);
        self.run.head_y.step(
            self.run.chest_y.pos,
            lag_w * stance_tune.follow[0],
            stance_tune.follow[1],
            dt,
        );

        // When legs compress over a bump or landing, upper torso folds forward slightly with lag.
        let bump_compress = (self.body.cruise - legs.length).max(0.0);
        let desired_torso_pitch_lag = (bump_compress * stance_tune.fold[0]
            + landing.chest() * stance_tune.fold[1])
            .clamp(0.0, stance_tune.fold[2]);
        self.run.chest_pitch.step(
            desired_torso_pitch_lag,
            lag_w * stance_tune.follow[0],
            stance_tune.follow[1],
            dt,
        );

        let pelvis_q = (base_pelvis_q
            * DQuat::from_rotation_y(hips_turn)
            * DQuat::from_rotation_z(self.run.hike.pos))
        .normalize();
        let pelvis_p = s.pelvis.p
            + base_pelvis_q
                * DVec3::new(
                    shake_x,
                    pelvis_y_offset,
                    -stance_tune.back * carve_crouch - hips_back,
                );
        let lean = self.run.rail.step(
            &s.grind,
            &s.boots.map(|b| RigidTransform::new(b.p, b.q)),
            dt,
        );
        Stand {
            at: RigidTransform {
                p: pelvis_p + self.over_boots(f, now) + lean.hips * f.skel.scale,
                q: pelvis_q,
            },
            offset: Offsets {
                hips: pelvis_y_offset,
                chest: self.run.chest_y.pos,
                head: self.run.head_y.pos,
                fold: self.run.chest_pitch.pos,
                hike: self.run.hike.pos,
                upright: upright_factor,
                lean,
            },
        }
    }

    /// On a steep descent the cruise lift can leave both knees behind
    /// the cuffs. Bring the hips back over the boots along the snow,
    /// leaving room for a deliberate shift onto the tails.
    fn over_boots(&mut self, f: &Frame, now: &Reading) -> DVec3 {
        let (s, stance_tune, dt) = (f.s, f.tune.stance, f.dt);
        let Reading {
            stance,
            forward,
            snow_up,
            tuck,
            travel,
            backing,
            on_snow,
            along,
            ..
        } = *now;
        let scale = f.skel.scale;
        // A traverse still follows the pitch of the face. In a tuck the
        // tips can ride high in soft snow, understating the descent. Let
        // the downhill component of travel bring the knees over the cuffs
        // as the path reaches the start of the steep range.
        let descent = smoothstep(
            0.,
            (1. - stance_tune.steep[0].powi(2)).max(f64::EPSILON),
            travel.y.min(0.).powi(2),
        );
        let steep = smoothstep(stance_tune.steep[0], stance_tune.steep[1], snow_up.y)
            .max(tuck * descent)
            * smoothstep(stance_tune.steep_from[0], stance_tune.steep_from[1], along);
        // In switch allow the hips farther down the hill, but don't let
        // both boots get so far uphill that dropping the hips can't help.
        let back = -stance.dot(forward) / scale + stance_tune.tails * s.control.stance;
        let shift = (back - stance_tune.forward[0]).clamp(0., stance_tune.forward[1]) * steep
            + (back - stance_tune.forward_switch[0]).clamp(0., stance_tune.forward_switch[1])
                * backing;
        // On a steep roll the hips can also run downhill of the ankles.
        // Keep pressure on the tips, but ease back along the fall line
        // before the shins fold flat against the fronts of the boots.
        let steep_run = smoothstep(0.68, 0.82, -travel.y) * smoothstep(4., 12., along);
        let past = stance.dot(travel) / scale - stance_tune.tails * s.control.stance.max(0.);
        let recover = past.clamp(0., 0.23) * steep_run;
        self.body
            .forward
            .step((shift - recover) * on_snow, stance_tune.quick, 1., dt);

        // Riding switch often loads one straight leg for a whole arc.
        // Keep about 25 degrees of flex unless asked to stand tall. A
        // change of shoulder alone shouldn't make the knees straighten.
        let extend = smoothstep(
            stance_tune.switch_tall[0],
            stance_tune.switch_tall[1],
            -s.control.draw,
        );
        self.body
            .switch_flex
            .step(backing * on_snow * (1. - extend), stance_tune.quick, 1., dt);
        forward * (scale * self.body.forward.pos.max(0.))
    }

    /// Fits the hips to the boots, which stay on their skis.
    pub fn fit(
        &mut self,
        f: &Frame,
        now: &Reading,
        stand: &Stand,
        mut boots: [RigidTransform; 2],
        tumble: &Tumble,
        trunk: &Trunk,
        pack: bool,
    ) -> Seat {
        let (stance_tune, max_leg_len) = (f.tune.stance, f.skel.thigh_len + f.skel.shank_len);
        let hip_local = sockets(f.skel);
        let pelvis_q = self.crest(f, now, stand, &boots);
        let mut pelvis_p = stand.at.p;

        // Minimum pelvis drop with C2 soft extension so knees never pop and boots
        // lock exactly to those of the simulation.
        let drop_offset = pelvis_soft_drop(
            pelvis_p,
            pelvis_q,
            hip_local,
            [boots[0].p, boots[1].p],
            max_leg_len * (1. - stance_tune.switch_bend * self.body.switch_flex.pos),
            f.tune.leg_soft_ratio,
        );
        pelvis_p += drop_offset;
        let up = pelvis_q * DVec3::Y;
        let low = RigidTransform {
            p: pelvis_p,
            q: pelvis_q,
        };
        let lift = make_room(f, now, low, &mut boots);
        pelvis_p += up * lift;

        // Give back the correction as the outside leg extends so
        // neither ski gets pulled off the ground.
        if self.body.forward.pos < 0. && now.fall == 0. {
            let reach = [0, 1].map(|i| (pelvis_p + pelvis_q * hip_local[i]).distance(boots[i].p));
            let reach = reach[0].max(reach[1]);
            let slack = (0.95 - reach / max_leg_len).max(0.);
            let share = slack / (slack + 0.075);
            let above = (DVec3::Y - now.travel * now.travel.y).normalize_or(now.snow_up);
            let offset =
                (now.travel - above * 0.32) * (self.body.forward.pos * f.skel.scale * share);
            let room = (0.99 * max_leg_len - reach).max(0.);
            pelvis_p += offset.clamp_length_max(room)
                * ((1. - f.flight.aloft) * slide::upright(&f.s.grind));
        }
        let stood = RigidTransform {
            p: pelvis_p,
            q: pelvis_q,
        };
        self.follow_fall(f, now, stood, boots, tumble, trunk, pack)
    }

    /// Over a convex lip both feet can trail the hips. Tip the pelvis
    /// into the slope before fitting the knees. Once a straight leg
    /// reaches the back of the hip socket the ankle would otherwise
    /// swing down through the ski. Leave single-leg tricks alone.
    fn crest(
        &mut self,
        f: &Frame,
        now: &Reading,
        stand: &Stand,
        boots: &[RigidTransform; 2],
    ) -> DQuat {
        let (s, flight, dt) = (f.s, f.flight, f.dt);
        let max_leg_len = f.skel.thigh_len + f.skel.shank_len;
        let hip_local = sockets(f.skel);
        let RigidTransform {
            p: pelvis_p,
            q: pelvis_q,
        } = stand.at;
        let trail = |i: usize| {
            let leg = pelvis_q.conjugate() * (boots[i].p - pelvis_p) - hip_local[i];
            (
                (-leg.z).atan2((-leg.y).max(0.01)),
                leg.length() / max_leg_len,
            )
        };
        let [(left, l), (right, r)] = [trail(0), trail(1)];
        let follow = (left.min(right) - 0.48).clamp(0., 0.58)
            * smoothstep(0.74, 0.95, l.max(r))
            * (1. - flight.aloft)
            * slide::upright(&s.grind);
        // Ease the hips back up over the length of a flight. Letting go as
        // the skis leave the snow would stand the skier up in mid-air.
        // A trick or a grab has the body to itself.
        let keep = if now.blend > 0. {
            0.
        } else if flight.time > 0. {
            (-dt / CREST_SECS).exp()
        } else if flight.aloft > 0.001 {
            (-dt / (CREST_SECS * flight.aloft)).exp()
        } else {
            0.
        };
        self.body.crest = follow.max(self.body.crest * keep);
        pelvis_q * DQuat::from_rotation_x(follow.max(self.body.crest * flight.unoccupied()))
    }

    fn follow_fall(
        &mut self,
        f: &Frame,
        now: &Reading,
        stood: RigidTransform,
        boots: [RigidTransform; 2],
        tumble: &Tumble,
        trunk: &Trunk,
        pack: bool,
    ) -> Seat {
        let (s, stance_tune) = (f.s, f.tune.stance);
        let (fall, rise) = (now.fall, now.rise);
        let physical = RigidTransform::new(s.pelvis.p, s.pelvis.q.normalize());
        let mut skiing = RigidTransform::new(stood.p, stood.q);
        if s.mode == SkierMode::Crashed {
            // Keep following the moving pelvis during impact. Fade out
            // the last skiing correction rather than dropping it in one frame.
            skiing = physical.compose(self.correction);
        } else {
            let ankle = (boots[0].p + boots[1].p) * 0.5;
            let crouch = ankle + stood.q * stance_tune.crouch;
            skiing.p = skiing.p.lerp(crouch, rise);
            self.correction = physical.inverse().compose(skiing);
        }
        let fallen = tumble.rag[RagdollBone::Pelvis as usize];
        // Follow the fitted hips throughout the fall. Ease into a soft
        // knee as the bindings seat, before the downhill leg runs out of
        // reach. Let the skiing stance take over as the weight settles.
        let mut pelvis_tf = blend_rigid(skiing, RigidTransform::new(physical.p, fallen.q), fall);
        let loaded = if s.mode == SkierMode::Crashed {
            Ragdoll::seating(s.rise)
        } else {
            smoothstep(0.5, 1., fall)
        };
        if loaded > 0. {
            pelvis_tf.p += loaded
                * pelvis_soft_drop(
                    pelvis_tf.p,
                    pelvis_tf.q,
                    sockets(f.skel),
                    boots.map(|boot| boot.p),
                    (f.skel.thigh_len + f.skel.shank_len) * 0.95,
                    f.tune.leg_soft_ratio,
                );
        }
        trunk.snow.back(
            &mut pelvis_tf,
            tumble.rag[RagdollBone::Chest as usize].q,
            pack,
        );
        Seat {
            pelvis: pelvis_tf,
            boots,
            skiing: skiing.q,
            stood,
        }
    }
}

/// Landing compression, the tuck and a grab can all ask for the
/// same last few centimetres of travel. Leave space for the folded
/// shank. A shin below the shoulders needs a little more room to
/// clear the visor. Out in front the boot can come up for a grab.
///
/// Gives back how far the hips have to go up, m.
fn make_room(
    f: &Frame,
    now: &Reading,
    pelvis: RigidTransform,
    boots: &mut [RigidTransform; 2],
) -> f64 {
    let (stance_tune, scale) = (f.tune.stance, f.skel.scale);
    let hip_local = sockets(f.skel);
    let up = pelvis.q * DVec3::Y;
    let space = [0, 1].map(|i| {
        let ankle = (pelvis.q.conjugate() * (boots[i].p - pelvis.p) - hip_local[i]) / scale;
        let near = stance_tune.shin_near;
        let far = stance_tune.shin_far;
        let depth = stance_tune.shin
            - near[0] * smoothstep(near[1], near[2], ankle.z)
            - far[0] * smoothstep(far[1], far[2], ankle.z);
        (ankle.y + depth).max(0.) * scale * (1. - now.fall)
    });
    // On snow, ease off the crouch. In flight trim only the offending
    // leg's lift, leaving the other leg and the flight path alone.
    let lift = space[0].max(space[1]) * (1. - f.flight.hanging());
    for i in 0..2 {
        boots[i].p -= up * (space[i] - lift).max(0.);
    }
    lift
}

#[inline]
fn blend_rigid(a: RigidTransform, b: RigidTransform, t: f64) -> RigidTransform {
    let qa = a.q;
    let qb = if qa.dot(b.q) < 0.0 { -b.q } else { b.q };
    RigidTransform::new(a.p.lerp(b.p, t), qa.slerp(qb, t))
}
