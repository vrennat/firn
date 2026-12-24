//! Skier skeleton definition: 50 bones, bind poses, inverse bind transforms,
//! and joint limits.
//!
//! Conventions (from `SPEC.md` section 10.1 and `firn-sim`):
//! - SI units (metres, radians).
//! - Standing bind pose faces `+Z`, `+Y` is up, `+X` is the skier's left.
//! - Index 0 is left (`+X`), index 1 is right (`-X`).
//! - `y = 0` is the ski base; boot ankle bones sit at `y = 0.14`, `z = -0.03`,
//!   matching `firn_sim::snapshot::Snapshot::boots`.

use glam::{DMat3, DQuat, DVec3, Mat4, Quat, Vec3};

use super::look::Body;
use crate::mesh::MAX_BONES;

/// Number of bones per ski along its length (tail to tip).
pub const SKI_BONES: usize = 7;

/// Longitudinal parameter `u` in `[-1, 1]` for each ski bone (tail to tip).
/// Bone index 3 sits at `u = 0.0` (boot/binding centre).
pub const SKI_BONE_U: [f64; SKI_BONES] = [-0.92, -0.62, -0.31, 0.0, 0.31, 0.62, 0.92];

/// Every bone in the skier rig.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(usize)]
pub enum Bone {
    Pelvis = 0,
    Spine1 = 1,
    Spine2 = 2,
    Spine3 = 3,
    Neck = 4,
    Head = 5,

    ClavicleL = 6,
    UpperArmL = 7,
    ForearmL = 8,
    HandL = 9,

    ClavicleR = 10,
    UpperArmR = 11,
    ForearmR = 12,
    HandR = 13,

    ThighL = 14,
    ShankL = 15,
    BootL = 16,

    ThighR = 17,
    ShankR = 18,
    BootR = 19,

    SkiL0 = 20,
    SkiL1 = 21,
    SkiL2 = 22,
    SkiL3 = 23,
    SkiL4 = 24,
    SkiL5 = 25,
    SkiL6 = 26,

    SkiR0 = 27,
    SkiR1 = 28,
    SkiR2 = 29,
    SkiR3 = 30,
    SkiR4 = 31,
    SkiR5 = 32,
    SkiR6 = 33,

    PoleL = 34,
    PoleR = 35,

    Pack = 36,

    Scarf0 = 37,
    Scarf1 = 38,
    Scarf2 = 39,
    Scarf3 = 40,

    Hood0 = 41,
    Hood1 = 42,

    HemFront = 43,
    HemBack = 44,
    HemLeft = 45,
    HemRight = 46,

    Hair0 = 47,
    Hair1 = 48,
    Hair2 = 49,
}

pub const BONE_COUNT: usize = 50;

const _: () = assert!(BONE_COUNT <= MAX_BONES);

impl Bone {
    pub const ALL: [Bone; BONE_COUNT] = [
        Bone::Pelvis,
        Bone::Spine1,
        Bone::Spine2,
        Bone::Spine3,
        Bone::Neck,
        Bone::Head,
        Bone::ClavicleL,
        Bone::UpperArmL,
        Bone::ForearmL,
        Bone::HandL,
        Bone::ClavicleR,
        Bone::UpperArmR,
        Bone::ForearmR,
        Bone::HandR,
        Bone::ThighL,
        Bone::ShankL,
        Bone::BootL,
        Bone::ThighR,
        Bone::ShankR,
        Bone::BootR,
        Bone::SkiL0,
        Bone::SkiL1,
        Bone::SkiL2,
        Bone::SkiL3,
        Bone::SkiL4,
        Bone::SkiL5,
        Bone::SkiL6,
        Bone::SkiR0,
        Bone::SkiR1,
        Bone::SkiR2,
        Bone::SkiR3,
        Bone::SkiR4,
        Bone::SkiR5,
        Bone::SkiR6,
        Bone::PoleL,
        Bone::PoleR,
        Bone::Pack,
        Bone::Scarf0,
        Bone::Scarf1,
        Bone::Scarf2,
        Bone::Scarf3,
        Bone::Hood0,
        Bone::Hood1,
        Bone::HemFront,
        Bone::HemBack,
        Bone::HemLeft,
        Bone::HemRight,
        Bone::Hair0,
        Bone::Hair1,
        Bone::Hair2,
    ];

    #[inline]
    pub const fn idx(self) -> usize {
        self as usize
    }

    #[inline]
    pub const fn ski_bone(side: usize, seg: usize) -> Bone {
        let base = if side == 0 {
            Bone::SkiL0 as usize
        } else {
            Bone::SkiR0 as usize
        };
        Bone::ALL[base + seg]
    }

    #[inline]
    pub const fn parent(self) -> Option<Bone> {
        use Bone::*;
        match self {
            Pelvis => None,
            Spine1 => Some(Pelvis),
            Spine2 => Some(Spine1),
            Spine3 => Some(Spine2),
            Neck => Some(Spine3),
            Head => Some(Neck),

            ClavicleL => Some(Spine3),
            UpperArmL => Some(ClavicleL),
            ForearmL => Some(UpperArmL),
            HandL => Some(ForearmL),

            ClavicleR => Some(Spine3),
            UpperArmR => Some(ClavicleR),
            ForearmR => Some(UpperArmR),
            HandR => Some(ForearmR),

            ThighL => Some(Pelvis),
            ShankL => Some(ThighL),
            BootL => Some(ShankL),

            ThighR => Some(Pelvis),
            ShankR => Some(ThighR),
            BootR => Some(ShankR),

            // Skis are driven from `Snapshot::skis` so detached skis move freely.
            SkiL0 | SkiL1 | SkiL2 | SkiL3 | SkiL4 | SkiL5 | SkiL6 => None,
            SkiR0 | SkiR1 | SkiR2 | SkiR3 | SkiR4 | SkiR5 | SkiR6 => None,

            PoleL => Some(HandL),
            PoleR => Some(HandR),

            Pack => Some(Spine3),

            Scarf0 => Some(Spine3),
            Scarf1 => Some(Scarf0),
            Scarf2 => Some(Scarf1),
            Scarf3 => Some(Scarf2),

            Hood0 => Some(Spine3),
            Hood1 => Some(Hood0),

            HemFront | HemBack | HemLeft | HemRight => Some(Spine1),

            Hair0 => Some(Head),
            Hair1 => Some(Hair0),
            Hair2 => Some(Hair1),
        }
    }
}

/// Angular limits in radians for anatomical joints (relative to parent).
#[derive(Clone, Copy, Debug)]
pub struct JointLimits {
    /// Min/max knee flexion (0 = straight, positive = bent).
    pub knee_flex: (f64, f64),
    /// Min/max elbow flexion (0 = straight, positive = bent).
    pub elbow_flex: (f64, f64),
    /// Max spine per-segment pitch (forward/back), lateral roll, axial yaw.
    pub spine_pitch: (f64, f64),
    pub spine_roll: f64,
    pub spine_yaw: f64,
    /// Total neck+head limits relative to upper chest.
    pub head_yaw: f64,
    pub head_pitch: (f64, f64),
    pub head_roll: f64,
    /// Max shoulder swing angle from neutral down-forward cone.
    pub shoulder_cone: f64,
    /// Max hip swing angle from neutral down-forward cone.
    pub hip_cone: f64,
    /// Max spring bone deflection from rest orientation.
    pub scarf_max_angle: f64,
    pub hood_max_angle: f64,
    pub hem_max_angle: f64,
}

impl Default for JointLimits {
    fn default() -> Self {
        Self {
            knee_flex: (0.04, 2.55), // ~2.3 deg to ~146 deg
            elbow_flex: (0.06, 2.50),
            spine_pitch: (-0.30, 0.58),
            spine_roll: 0.35,
            spine_yaw: std::f64::consts::FRAC_PI_4 / 3.,
            head_yaw: 1.15,
            head_pitch: (-0.90, 0.78),
            head_roll: 0.52,
            shoulder_cone: 1.92,
            hip_cone: 1.40,
            scarf_max_angle: 1.35,
            hood_max_angle: 0.65,
            hem_max_angle: 0.50,
        }
    }
}

/// Rigid transform in bind space or world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RigidTransform {
    pub p: DVec3,
    pub q: DQuat,
}

impl Default for RigidTransform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl RigidTransform {
    pub const IDENTITY: Self = Self {
        p: DVec3::ZERO,
        q: DQuat::IDENTITY,
    };

    #[inline]
    pub fn new(p: DVec3, q: DQuat) -> Self {
        Self {
            p,
            q: q.normalize(),
        }
    }

    #[inline]
    pub fn inverse(self) -> Self {
        let iq = self.q.conjugate();
        Self {
            p: -(iq * self.p),
            q: iq,
        }
    }

    #[inline]
    pub fn compose(self, rhs: Self) -> Self {
        Self {
            p: self.p + self.q * rhs.p,
            q: (self.q * rhs.q).normalize(),
        }
    }

    #[inline]
    pub fn point(self, local: DVec3) -> DVec3 {
        self.p + self.q * local
    }

    #[inline]
    pub fn to_mat4_relative(self, origin: DVec3) -> Mat4 {
        let t = (self.p - origin).as_vec3();
        let q = dquat_to_quat(self.q);
        Mat4::from_rotation_translation(q, t)
    }

    #[inline]
    pub fn to_mat4(self) -> Mat4 {
        Mat4::from_rotation_translation(dquat_to_quat(self.q), self.p.as_vec3())
    }
}

#[inline]
pub fn dquat_to_quat(q: DQuat) -> Quat {
    let q = q.normalize();
    Quat::from_xyzw(q.x as f32, q.y as f32, q.z as f32, q.w as f32).normalize()
}

/// Builds a right-handed limb bone frame whose local `-Y` points along `down_dir`
/// (parent -> child) and whose local `+Z` aligns with `forward_hint` projected
/// perpendicular to `down_dir`.
pub fn limb_frame(down_dir: DVec3, forward_hint: DVec3) -> DQuat {
    let up = (-down_dir).normalize_or_zero();
    let up = if up.length_squared() < 1e-12 {
        DVec3::Y
    } else {
        up
    };
    let mut fwd = forward_hint - up * forward_hint.dot(up);
    if fwd.length_squared() < 1e-12 {
        let fallback = if up.z.abs() < 0.9 { DVec3::Z } else { DVec3::X };
        fwd = fallback - up * fallback.dot(up);
    }
    let z = fwd.normalize();
    let x = up.cross(z).normalize();
    let y = z.cross(x);
    DQuat::from_mat3(&DMat3::from_cols(x, y, z)).normalize()
}

/// Arms of the bind pose stand this far out from hanging, rad. Halfway between
/// hanging and reaching, so that sleeves and shoulders stretch little.
pub const ARM_OUT: f64 = 0.80;

/// Skier skeleton in bind pose, 1.80 m tall unless the body says otherwise.
///
/// Bind pose stands upright on skis (`y = 0` at ski base, `y = 0.04` boot sole,
/// `y = 1.84` crown of head, `y = 1.88` helmet shell) with the arms out in an A.
/// Boots, bindings and skis are those of the simulation whatever the body.
#[derive(Clone, Debug)]
pub struct Skeleton {
    /// World/character-space bind pose of each bone.
    pub bind: [RigidTransform; BONE_COUNT],
    /// Inverse bind matrix in f32 for skinning (`M_current * inv_bind`).
    pub inv_bind: [Mat4; BONE_COUNT],
    /// Inverse bind rigid transform in f64 for exact composition.
    pub inv_bind_rigid: [RigidTransform; BONE_COUNT],
    /// Key limb dimensions derived directly from bind poses.
    pub thigh_len: f64,
    pub shank_len: f64,
    pub upper_arm_len: f64,
    pub forearm_len: f64,
    pub pole_len: f64,
    /// Size of the body against the simulated skier.
    pub scale: f64,
    /// Build of the body from -1, slight, to 1, heavy.
    pub girth: f64,
    pub limits: JointLimits,
}

impl Default for Skeleton {
    fn default() -> Self {
        Self::new(0.88)
    }
}

impl Skeleton {
    /// Constructs the 1.80 m adult skier skeleton for a ski of given half-length (m).
    pub fn new(ski_half_len: f64) -> Self {
        Self::fitted([-ski_half_len, ski_half_len], Body::default())
    }

    /// The skeleton of a taller, shorter, broader or narrower skier on skis
    /// from `tail` (negative) to `tip`, m from the boot.
    pub fn fitted([tail, tip]: [f64; 2], body: Body) -> Self {
        let scale = f64::from(body.scale());
        let frame = f64::from(body.frame());
        // Everything above the ankles grows with the body.
        const ANKLE: f64 = 0.14;
        let up = |y: f64| ANKLE + (y - ANKLE) * scale;
        let at = |x: f64, y: f64, z: f64| DVec3::new(x * scale, up(y), z * scale);
        let mut bind = [RigidTransform::IDENTITY; BONE_COUNT];

        // Core vertical stack (y = 0 is ski base; ankle at y = 0.14, z = -0.03).
        // Hip offset matches firn_sim::skier::HIP = (+/-0.105, -0.035, 0.0).
        let pelvis_p = at(0.0, 1.075, -0.03);
        let spine1_p = at(0.0, 1.175, -0.025);
        let spine2_p = at(0.0, 1.305, -0.02);
        let spine3_p = at(0.0, 1.44, -0.015);
        let neck_p = at(0.0, 1.56, -0.01);
        let head_p = at(0.0, 1.65, 0.0);

        bind[Bone::Pelvis.idx()] = RigidTransform::new(pelvis_p, DQuat::IDENTITY);
        bind[Bone::Spine1.idx()] = RigidTransform::new(spine1_p, DQuat::IDENTITY);
        bind[Bone::Spine2.idx()] = RigidTransform::new(spine2_p, DQuat::IDENTITY);
        bind[Bone::Spine3.idx()] = RigidTransform::new(spine3_p, DQuat::IDENTITY);
        bind[Bone::Neck.idx()] = RigidTransform::new(neck_p, DQuat::IDENTITY);
        bind[Bone::Head.idx()] = RigidTransform::new(head_p, DQuat::IDENTITY);

        // Legs: hip -> knee -> ankle, thigh = 0.45 m, shank = 0.45 m (max reach = 0.90 m,
        // matching SPEC section 8.2).
        for (side_idx, sign) in [(0usize, 1.0f64), (1usize, -1.0f64)] {
            let hip_p = at(sign * 0.105 * (1. - 0.06 * frame), 1.04, -0.03);
            let boot_p = DVec3::new(sign * 0.145, ANKLE, -0.03);
            let knee_p = hip_p.lerp(boot_p, 0.5) + DVec3::Z * 0.005;

            let thigh_q = limb_frame(knee_p - hip_p, DVec3::Z);
            let shank_q = limb_frame(boot_p - knee_p, DVec3::Z);

            let (b_thigh, b_shank, b_boot) = if side_idx == 0 {
                (Bone::ThighL, Bone::ShankL, Bone::BootL)
            } else {
                (Bone::ThighR, Bone::ShankR, Bone::BootR)
            };
            bind[b_thigh.idx()] = RigidTransform::new(hip_p, thigh_q);
            bind[b_shank.idx()] = RigidTransform::new(knee_p, shank_q);
            // Boot bone frame matches snapshot.boots axes (identity in standing bind pose).
            bind[b_boot.idx()] = RigidTransform::new(boot_p, DQuat::IDENTITY);
        }

        let upper_arm_len = 0.31 * scale;
        let forearm_len = 0.28 * scale;
        let pole_len = 1.24 * scale;

        for (side_idx, sign) in [(0usize, 1.0f64), (1usize, -1.0f64)] {
            let clav_p = at(sign * 0.055, 1.505, -0.01);
            let shldr_p = at(sign * 0.215 * (1. + 0.07 * frame), 1.50, -0.015);
            let arm_dir = DVec3::new(sign * ARM_OUT.sin(), -ARM_OUT.cos(), 0.04).normalize();
            let elbow_p = shldr_p + arm_dir * upper_arm_len;
            let fore_dir = (arm_dir + DVec3::new(0.0, 0.0, 0.08)).normalize();
            let hand_p = elbow_p + fore_dir * forearm_len;

            let upper_q = limb_frame(elbow_p - shldr_p, DVec3::Z);
            let fore_q = limb_frame(hand_p - elbow_p, DVec3::Z);

            let (b_clav, b_upper, b_fore, b_hand, b_pole) = if side_idx == 0 {
                (
                    Bone::ClavicleL,
                    Bone::UpperArmL,
                    Bone::ForearmL,
                    Bone::HandL,
                    Bone::PoleL,
                )
            } else {
                (
                    Bone::ClavicleR,
                    Bone::UpperArmR,
                    Bone::ForearmR,
                    Bone::HandR,
                    Bone::PoleR,
                )
            };
            bind[b_clav.idx()] = RigidTransform::new(clav_p, DQuat::IDENTITY);
            bind[b_upper.idx()] = RigidTransform::new(shldr_p, upper_q);
            bind[b_fore.idx()] = RigidTransform::new(elbow_p, fore_q);
            bind[b_hand.idx()] = RigidTransform::new(hand_p, fore_q);

            // Pole grip sits inside the hand, extending along local -Y.
            let grip_p = hand_p + fore_q * DVec3::new(0.0, -0.075, 0.02);
            bind[b_pole.idx()] = RigidTransform::new(grip_p, DQuat::IDENTITY);
        }

        // Skis along Z at boot X, y = 0 (ski base).
        for (side_idx, sign) in [(0usize, 1.0f64), (1usize, -1.0f64)] {
            let x = sign * 0.145;
            for seg in 0..SKI_BONES {
                let u = SKI_BONE_U[seg];
                let s = if u < 0. { -u * tail } else { u * tip };
                let bone = Bone::ski_bone(side_idx, seg);
                bind[bone.idx()] = RigidTransform::new(DVec3::new(x, 0.0, s), DQuat::IDENTITY);
            }
        }

        // Small freeride backpack behind upper torso.
        bind[Bone::Pack.idx()] = RigidTransform::new(at(0.0, 1.34, -0.175), DQuat::IDENTITY);

        // Scarf trailing from rear collar down over the left shoulder, aligned
        // directly with the mesh ribbon routing outside the backpack.
        let scarf_positions = [
            at(0.14, 1.54, -0.09),
            at(0.20, 1.45, -0.18),
            at(0.25, 1.35, -0.27),
            at(0.29, 1.24, -0.35),
        ];
        for (k, &p) in scarf_positions.iter().enumerate() {
            let b = Bone::ALL[Bone::Scarf0.idx() + k];
            bind[b.idx()] = RigidTransform::new(p, DQuat::IDENTITY);
        }

        // Folded jacket hood resting behind the collar.
        bind[Bone::Hood0.idx()] = RigidTransform::new(at(0.0, 1.54, -0.12), DQuat::IDENTITY);
        bind[Bone::Hood1.idx()] = RigidTransform::new(at(0.0, 1.46, -0.20), DQuat::IDENTITY);

        // Hair that hangs from the back of the head: ponytail, braids, locks.
        for (bone, y, z) in [
            (Bone::Hair0, 1.69, -0.10),
            (Bone::Hair1, 1.60, -0.13),
            (Bone::Hair2, 1.50, -0.15),
        ] {
            bind[bone.idx()] = RigidTransform::new(at(0.0, y, z), DQuat::IDENTITY);
        }

        // Four jacket hem spring bones around the lower skirt flare.
        bind[Bone::HemFront.idx()] = RigidTransform::new(at(0.0, 0.96, 0.14), DQuat::IDENTITY);
        bind[Bone::HemBack.idx()] = RigidTransform::new(at(0.0, 0.96, -0.16), DQuat::IDENTITY);
        bind[Bone::HemLeft.idx()] = RigidTransform::new(at(0.19, 0.96, -0.02), DQuat::IDENTITY);
        bind[Bone::HemRight.idx()] = RigidTransform::new(at(-0.19, 0.96, -0.02), DQuat::IDENTITY);

        let thigh_len = (bind[Bone::ShankL.idx()].p - bind[Bone::ThighL.idx()].p).length();
        let shank_len = (bind[Bone::BootL.idx()].p - bind[Bone::ShankL.idx()].p).length();

        let mut inv_bind = [Mat4::IDENTITY; BONE_COUNT];
        let mut inv_bind_rigid = [RigidTransform::IDENTITY; BONE_COUNT];
        for i in 0..BONE_COUNT {
            let inv = bind[i].inverse();
            inv_bind_rigid[i] = inv;
            inv_bind[i] = inv.to_mat4();
        }

        Self {
            bind,
            inv_bind,
            inv_bind_rigid,
            thigh_len,
            shank_len,
            upper_arm_len,
            forearm_len,
            pole_len,
            scale,
            girth: f64::from(body.girth()),
            limits: JointLimits::default(),
        }
    }

    /// Computes the skinning matrix `M_world_rel * inv_bind` for one bone,
    /// keeping everything rigid and precision-safe relative to `origin`.
    #[inline]
    pub fn skin_matrix(&self, bone: Bone, world: RigidTransform, origin: DVec3) -> Mat4 {
        let rel = RigidTransform::new(world.p - origin, world.q);
        rel.compose(self.inv_bind_rigid[bone.idx()]).to_mat4()
    }

    /// Recovers a bone's world position from a `SkinPose`.
    #[inline]
    pub fn world_bone_position(&self, bone: Bone, origin: DVec3, bones: &[Mat4]) -> DVec3 {
        let bind_p: Vec3 = self.bind[bone.idx()].p.as_vec3();
        let p_rel = bones[bone.idx()].transform_point3(bind_p);
        origin + p_rel.as_dvec3()
    }

    /// Recovers a bone's world orientation from a `SkinPose`.
    #[inline]
    pub fn world_bone_rotation(&self, bone: Bone, bones: &[Mat4]) -> DQuat {
        let m = bones[bone.idx()];
        let q_skin = Quat::from_mat4(&m);
        let q_skin_d = DQuat::from_xyzw(
            f64::from(q_skin.x),
            f64::from(q_skin.y),
            f64::from(q_skin.z),
            f64::from(q_skin.w),
        );
        (q_skin_d * self.bind[bone.idx()].q).normalize()
    }

    /// Local offset of `child` in `parent`'s bind frame.
    #[inline]
    pub fn local_offset(&self, parent: Bone, child: Bone) -> DVec3 {
        let inv_p = self.inv_bind_rigid[parent.idx()];
        inv_p.point(self.bind[child.idx()].p)
    }

    /// Local rigid transform of `child` in `parent`'s bind frame.
    #[inline]
    pub fn local_bind(&self, parent: Bone, child: Bone) -> RigidTransform {
        self.inv_bind_rigid[parent.idx()].compose(self.bind[child.idx()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bone_count_and_height_are_valid() {
        let skel = Skeleton::default();
        const {
            assert!(BONE_COUNT < MAX_BONES);
            assert!(BONE_COUNT >= 45 && BONE_COUNT <= 60);
        }
        // Leg max reach matches SPEC section 8.2 (~0.90 m).
        let max_leg = skel.thigh_len + skel.shank_len;
        assert!(
            (max_leg - 0.90).abs() < 0.02,
            "expected leg reach ~0.90 m, got {max_leg}"
        );
        // Head pivot + skull radius sits near 1.80 m above boot sole (y = 0.04).
        let head_top = skel.bind[Bone::Head.idx()].p.y + 0.19;
        assert!((head_top - 1.84).abs() < 0.03);
    }

    #[test]
    fn bind_skin_matrices_are_identity() {
        let skel = Skeleton::default();
        for b in Bone::ALL {
            let m = skel.skin_matrix(b, skel.bind[b.idx()], DVec3::ZERO);
            for col in 0..4 {
                for row in 0..4 {
                    let expected = if col == row { 1.0 } else { 0.0 };
                    assert!(
                        (m.col(col)[row] - expected).abs() < 1e-5,
                        "bone {b:?} entry ({row},{col}) = {}",
                        m.col(col)[row]
                    );
                }
            }
        }
    }
}
