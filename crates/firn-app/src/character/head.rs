//! Where the eyes go, and how the neck and the head bring them there.
use core::f64::consts::PI;

use firn_sim::math::{look_rotation, smoothstep};
use firn_sim::snapshot::RagdollBone;
use glam::{DQuat, DVec3};

use super::{
    back::Turned,
    hips::{Offsets, Seat},
    joints::relative,
    landing::Shaken,
    reading::{Frame, Reading},
    skeleton::{BONE_COUNT, Bone, RigidTransform},
    slide,
    springs::DampedSpring1,
    tumble::Tumble,
};

/// All of it belongs to one run.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Head {
    /// A look into the next turn, to the left, rad.
    glance: DampedSpring1,
    /// How the head is turned on the chest.
    gaze: Option<DQuat>,
}

/// Turn of the head against the chest: down, to the left and over, rad.
#[derive(Clone, Copy, Debug)]
struct Nod {
    pitch: f64,
    yaw: f64,
    roll: f64,
}

impl Head {
    /// How far the skier looks to the left.
    pub fn looking(&self) -> f64 {
        self.gaze.map_or(0., |q| (q * DVec3::Z).x)
    }

    pub fn glance(&self) -> f64 {
        self.glance.pos
    }

    pub fn look(
        &mut self,
        f: &Frame,
        now: &Reading,
        seat: &Seat,
        offset: &Offsets,
        turned: &Turned,
        shaken: &Shaken,
        gesture: DVec3,
        edge_rate: f64,
        tumble: &Tumble,
        world: &mut [RigidTransform; BONE_COUNT],
    ) {
        let chest = world[Bone::Spine3.idx()];
        let neck_p = chest.point(f.skel.local_offset(Bone::Spine3, Bone::Neck));
        self.expect_turn(f, edge_rate);
        let eyes = neck_p + chest.q * f.skel.local_offset(Bone::Neck, Bone::Head);
        let mut nod = self.aim(f, now, turned, chest, eyes);
        // Shake it off after a big landing, and hold it steady over a bump.
        let level = f.tune.head.nod;
        nod.pitch += ((offset.head - offset.chest) * level[0]).clamp(-level[1], level[1]);
        nod.pitch += gesture.x;
        nod.yaw += shaken.yaw + gesture.y;
        nod.roll += shaken.roll + gesture.z;
        nod.yaw = self.within_reach(f, now, turned, chest, nod.yaw);
        nod.go_round(f, now, turned, chest, seat.pelvis.q * DVec3::Z);
        let lim = f.skel.limits;
        let wanted = yxz_to_quat(
            nod.pitch.clamp(lim.head_pitch.0, lim.head_pitch.1),
            nod.yaw,
            nod.roll.clamp(-lim.head_roll, lim.head_roll),
        );
        let gaze = self.follow(f, wanted, spun(f, now, turned));
        let fallen = relative(&tumble.rag, RagdollBone::Chest, RagdollBone::Head);
        hold_up(f, neck_p, chest, gaze.slerp(fallen, now.fall), world);
    }

    /// Glances into the coming turn just before the edges change, and into this one
    /// until then.
    fn expect_turn(&mut self, f: &Frame, edge_rate: f64) {
        let (s, tune) = (f.s, f.tune);
        let edge_t = s.control.edge_target;
        // Mid-turn look-in toward active carve apex (right turn => -yaw).
        let look_in = (-edge_t * tune.head.into[0]).clamp(-tune.head.into[1], tune.head.into[1]);
        let desired_glance = if f.look_ahead.is_some() {
            0.0
        } else if edge_t * edge_rate < -0.04 {
            let t_to_zero = (-edge_t / edge_rate).clamp(0.0, 2.0);
            if t_to_zero < tune.head.glance[0] {
                // Turning right (edge > 0) ending -> next turn is LEFT (+yaw).
                let next_sign = if edge_t > 0.0 { 1.0 } else { -1.0 };
                let urgency = 1.0 - (t_to_zero / tune.head.glance[0]);
                next_sign
                    * tune.turn_glance_rad
                    * (tune.head.glance[1] + tune.head.glance[2] * urgency)
            } else {
                look_in
            }
        } else {
            look_in
        };
        self.glance.step(desired_glance, tune.head.quick, 1.0, f.dt);
    }

    /// Turns the eyes to where they look, before the neck has a say in it.
    fn aim(
        &self,
        f: &Frame,
        now: &Reading,
        turned: &Turned,
        chest: RigidTransform,
        eyes: DVec3,
    ) -> Nod {
        let (s, tune, flight, speed) = (f.s, f.tune, f.flight, now.speed);
        let look_target = if let Some(target) = f.look_ahead {
            target
        } else if let Some(target) = flight.gaze(eyes, s.velocity) {
            target
        } else if speed > tune.shoulder.speed {
            let vel_dir = s.velocity / speed;
            eyes + vel_dir * (speed * tune.look_ahead_secs).max(tune.head.near)
        } else {
            eyes + (chest.q * DVec3::Z) * 10.0
        };

        let gaze = slide::gaze(&s.grind, look_target - eyes, eyes);
        let mut look_dir = gaze.normalize_or(chest.q * DVec3::Z);
        if f.look_ahead.is_none() {
            // Turn the gaze in world space so a glance doesn't bank the goggles.
            // In the air the eyes go all the way down to the landing.
            look_dir.y *= tune.head.level + (1. - tune.head.level) * flight.aloft;
            look_dir = DQuat::from_rotation_y(self.glance.pos) * look_dir.normalize();
        }
        let horizon_up = if look_dir.y.abs() > 0.999 {
            DVec3::Z
        } else {
            DVec3::Y.lerp(chest.q * DVec3::Y, flight.over())
        };
        let desired_head_world_q = look_rotation(look_dir, horizon_up);
        let mut desired_head_local = chest.q.conjugate() * desired_head_world_q;
        if desired_head_local.w < 0.0 {
            desired_head_local = -desired_head_local;
        }
        let (pitch, mut yaw, roll) = quat_to_yxz_pitch_yaw_roll(desired_head_local);
        if turned.side != 0. && f.look_ahead.is_none() {
            yaw = turned.side * yaw.abs();
        }
        Nod { pitch, yaw, roll }
    }

    /// A glance left over from braking can pick the wrong shoulder
    /// when starting backwards. At walking pace centre the gaze first,
    /// then let the head follow the shoulders into the traverse.
    fn within_reach(
        &self,
        f: &Frame,
        now: &Reading,
        turned: &Turned,
        chest: RigidTransform,
        wanted: f64,
    ) -> f64 {
        let (s, tune, flight, lim) = (f.s, f.tune, f.flight, f.skel.limits);
        let over = tune.shoulder;
        let Reading {
            speed,
            path,
            turn,
            travel,
            ..
        } = *now;
        let automatic = f.look_ahead.is_none() && now.skiing && s.grind.stance == 0.;
        let yaw_limit = if automatic {
            let backing = smoothstep(tune.head.ahead[0], tune.head.ahead[1], -path.z);
            // Let a slow skier look back once the shoulders open.
            let ready = smoothstep(over.speed, tune.head.back, speed).max(smoothstep(
                tune.head.back_open[0],
                tune.head.back_open[1],
                turned.open,
            ));
            lim.head_yaw * (1. - backing * (1. - ready))
        } else {
            lim.head_yaw
        };
        let mut yaw = wanted.clamp(-yaw_limit, yaw_limit);
        // In fast switch the path can stay beyond neck reach for an entire
        // turn. Let the eyes cover part of the angle as the edges release
        // or a sustained change of side starts to draw the gaze across.
        if automatic
            && turned.side != 0.
            && f.worn == 0.
            && !s.grind.on
            && flight.time == 0.
            && now.fall == 0.
        {
            let follow = smoothstep(6., 12., -now.along) * now.backing * now.on_snow;
            let settled = smoothstep(over.change[2], 1., turned.side * turned.turn);
            let into = smoothstep(0., over.change[3], -turned.side * turn);
            let lead = smoothstep(0., over.wait[0], turned.other_secs);
            let glance = tune.turn_glance_rad - turned.side * self.glance.pos;
            // Ease only as far as the path stays in the forward half of
            // the gaze, measured in the same plane as neck yaw.
            let way = chest.q.conjugate() * travel;
            let from_back = (turned.side * way.x).atan2(-way.z);
            let room = (yaw.abs() + from_back - 0.5 * PI).clamp(0., yaw.abs());
            let ease = (0.4 * glance).clamp(0., room);
            yaw -= turned.side * follow * settled * into.max(lead) * ease;
        }
        yaw
    }

    /// Brings the head to `wanted` as fast as a neck does. In a spin on the snow, `spun`
    /// 1, the chest leans another way at every moment and the neck makes up for it at
    /// once. Behind by its usual time, the head would nod to all sides with each turn.
    fn follow(&mut self, f: &Frame, wanted: DQuat, spun: f64) -> DQuat {
        let (s, tune, dt) = (f.s, f.tune, f.dt);
        // Start with the eyes on the path. Easing out of the bind pose
        // would nod the head and pull the hair off the hood at spawn.
        let gaze = self.gaze.get_or_insert(wanted);
        let behind = tune.head_smooth_tau * (1. - 0.9 * spun);
        let head_alpha = 1.0 - (-dt / behind.max(0.005)).exp();
        if gaze.dot(wanted) < 0.0 {
            *gaze = -*gaze;
        }
        // A change of gaze across the landing or the edge of a spin
        // takes time even when the target itself has jumped.
        let arc = 2. * gaze.dot(wanted).clamp(0., 1.).acos();
        let quick = tune.head.fastest[0] + tune.head.fastest[1] * slide::share(&s.grind);
        let head_alpha = head_alpha.min(quick * dt / arc.max(1e-6));
        *gaze = gaze.slerp(wanted, head_alpha).normalize();
        *gaze
    }
}

/// How much the head goes round with the body in a spin on the snow.
fn spun(f: &Frame, now: &Reading, turned: &Turned) -> f64 {
    if f.look_ahead.is_some() {
        return 0.;
    }
    turned.round * (1. - f.worn) * (1. - now.fall)
}

impl Nod {
    /// Look level round the turn in a spin on the snow. Blend the angles of the
    /// neck, since the way ahead can be right behind the chest.
    fn go_round(
        &mut self,
        f: &Frame,
        now: &Reading,
        turned: &Turned,
        chest: RigidTransform,
        hips: DVec3,
    ) {
        let along = spun(f, now, turned);
        if along > 0. {
            // The turn of the chest about the vertical. Where its front points on the
            // map runs ahead and behind with every turn of a leaning body.
            let round = DQuat::from_xyzw(0., chest.q.y, 0., chest.q.w);
            let front = if round.length_squared() > 1e-3 {
                round.normalize() * DVec3::Z
            } else {
                hips
            };
            let round = DQuat::from_rotation_y(turned.lead) * front;
            let local = chest.q.conjugate() * look_rotation(round, DVec3::Y);
            let (pitch, turn, roll) = quat_to_yxz_pitch_yaw_roll(local);
            self.pitch += (pitch - self.pitch) * along;
            self.yaw += (turn - self.yaw) * along;
            self.roll += (roll - self.roll) * along;
        }
    }
}

/// Sets the neck and the head on the chest, and shares the turn between them.
fn hold_up(
    f: &Frame,
    neck_p: DVec3,
    chest: RigidTransform,
    turn: DQuat,
    world: &mut [RigidTransform; BONE_COUNT],
) {
    let lim = f.skel.limits;
    let (pitch, yaw, roll) = quat_to_yxz_pitch_yaw_roll(turn);
    let head = yxz_to_quat(
        pitch.clamp(lim.head_pitch.0, lim.head_pitch.1),
        yaw.clamp(-lim.head_yaw, lim.head_yaw),
        roll.clamp(-lim.head_roll, lim.head_roll),
    );
    let neck_local_q = DQuat::IDENTITY.slerp(head, f.tune.head.neck).normalize();
    let head_rel_q = neck_local_q.conjugate() * head;
    let neck_tf = RigidTransform::new(neck_p, chest.q * neck_local_q);
    let head_p = neck_tf.point(f.skel.local_offset(Bone::Neck, Bone::Head));
    let head_tf = RigidTransform::new(head_p, neck_tf.q * head_rel_q);
    world[Bone::Neck.idx()] = neck_tf;
    world[Bone::Head.idx()] = head_tf;
}

fn quat_to_yxz_pitch_yaw_roll(q: DQuat) -> (f64, f64, f64) {
    let m = glam::DMat3::from_quat(q.normalize());
    let sin_x = (-m.z_axis.y).clamp(-1.0, 1.0);
    let pitch = sin_x.asin();
    let (yaw, roll) = if m.z_axis.y.abs() < 0.9999 {
        (m.z_axis.x.atan2(m.z_axis.z), m.x_axis.y.atan2(m.y_axis.y))
    } else {
        ((-m.x_axis.z).atan2(m.x_axis.x), 0.0)
    };
    (
        pitch.clamp(-PI, PI),
        yaw.clamp(-PI, PI),
        roll.clamp(-PI, PI),
    )
}

#[inline]
fn yxz_to_quat(pitch: f64, yaw: f64, roll: f64) -> DQuat {
    (DQuat::from_rotation_y(yaw) * DQuat::from_rotation_x(pitch) * DQuat::from_rotation_z(roll))
        .normalize()
}
