//! Temporary room for the visible skis in the filtered snow surface.
//! The simulation owns the persistent tracks. Here the grid can be coarser
//! than a ski, and its last few cells may not have seen the tip yet.

use crate::{
    character::{draw::dual_quat, Animator, Bone, SKI_BONES},
    mesh::SkinPose,
};
use firn_sim::{
    ski::SkiShape,
    snapshot::{SkierMode, Snapshot},
};
use glam::{DVec3, Quat, Vec3, Vec3Swizzles, Vec4, Vec4Swizzles};

// About one sample per 5 cm grid cell, including both rounded ends.
// Two headers followed by cross sections, see light.wgsl and partSnow.
const STEPS: usize = 32;
pub(super) type Channel = [Vec4; 2 + STEPS + 1];
const EMPTY: Channel = [Vec4::ZERO; 2 + STEPS + 1];

pub(super) fn channels(
    s: &Snapshot,
    eye: DVec3,
    animator: &Animator,
    pose: &SkinPose,
) -> [Channel; 2] {
    if s.mode != SkierMode::Skiing || s.grind.on {
        return [EMPTY; 2];
    }
    let shape = SkiShape::preset(animator.skis());
    let skeleton = animator.skeleton();
    std::array::from_fn(|side| {
        let ski = &s.skis[side];
        if !ski.attached || ski.load <= 0. {
            return EMPTY;
        }

        let binding = Bone::ski_bone(side, SKI_BONES / 2).idx();
        let bind = skeleton.bind[binding].p.as_vec3();
        let middle = pose.bones[binding].transform_point3(bind);
        let along = pose.bones[binding].z_axis.xz();
        if along.length_squared() < 0.16 {
            return EMPTY;
        }
        let axis = along.normalize();
        let left = -axis.perp();
        let first = Bone::ski_bone(side, 0).idx();
        let bones: [_; SKI_BONES] = std::array::from_fn(|i| dual_quat(pose.bones[first + i]));

        // Bend the base in exactly the boot frame used by the picture,
        // with the same two dual quaternions as dressed() in skier.wgsl.
        // In particular the IK and the filtered tip can lead the raw pose.
        let section = |i: usize| {
            let z = shape.tail() + (shape.tip() - shape.tail()) * i as f64 / STEPS as f64;
            let [(a, wa), (b, wb)] = skeleton.ski_weights(side, z as f32);
            let [qa, da] = bones[a.idx() - first];
            let [qb, db] = bones[b.idx() - first];
            let wb = if qa.dot(qb) < 0. { -wb } else { wb };
            let real = qa * wa + qb * wb;
            let [q, d] = [real, da * wa + db * wb].map(|v| v / real.length());
            let shift = 2. * (q.w * d.xyz() - d.w * q.xyz() + q.xyz().cross(d.xyz()));
            let turn = Quat::from_vec4(q);
            let p = turn * Vec3::new(bind.x, shape.base(z) as f32, z as f32) + shift - middle;

            // Height across a slice of constant horizontal distance along
            // the ski. On a pitch, rolling an edge also moves it lengthwise.
            let x = turn * Vec3::X;
            let f = turn * Vec3::Z;
            let cross = x - f * (axis.dot(x.xz()) / axis.dot(f.xz()).max(0.25));
            let width = cross.xz().dot(left);
            let half = width.abs() * shape.half_width(z) as f32;
            let grade = (cross.y * width.signum() / width.abs().max(0.15)).clamp(-2., 2.);
            (
                axis.dot(p.xz()),
                Vec4::new(left.dot(p.xz()), p.y, half, grade),
            )
        };
        let samples: [_; STEPS + 1] = std::array::from_fn(section);
        let start = samples[0].0;
        let span = samples[STEPS].0 - start;
        if span < 0.4 {
            return EMPTY;
        }

        let mut out = EMPTY;
        let cut = (0.035 + 1.45 * ski.sinkage as f32).min(0.50);
        out[0] = ((pose.origin - eye).as_vec3() + middle).extend(cut);
        out[1] = Vec4::new(axis.x, axis.y, start, STEPS as f32 / span);
        // Uniform horizontal steps let a terrain vertex find the two
        // relevant cross sections directly, even on a steep slope.
        let mut j = 0;
        for (i, row) in out[2..].iter_mut().enumerate() {
            let d = start + span * i as f32 / STEPS as f32;
            while j + 1 < STEPS && samples[j + 1].0 < d {
                j += 1;
            }
            let [(a, lo), (b, hi)] = [samples[j], samples[j + 1]];
            *row = lo.lerp(hi, ((d - a) / (b - a).max(0.001)).clamp(0., 1.));
        }
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character::skeleton::BONE_COUNT;
    use glam::Mat4;

    #[test]
    fn clearance_follows_the_drawn_rocker_and_edges_only_in_contact() {
        let eye = DVec3::new(1550., 2550., 1980.);
        let mut s = Snapshot::default();
        let anim = Animator::new(&Default::default());
        let mut pose = SkinPose {
            origin: eye + DVec3::new(0.01, -2., 4.),
            bones: vec![Mat4::IDENTITY; BONE_COUNT],
            ..Default::default()
        };
        let ski = &mut s.skis[0];
        ski.attached = true;
        ski.load = 480.;
        let [c, other] = channels(&s, eye, &anim, &pose);
        assert_eq!(other, EMPTY);
        assert!(c[0].xyz().distance(Vec3::new(0.155, -2., 4.)) < 1e-5);
        assert!(c[0].w > 0. && c[0].w < 0.04);
        assert!(c[2].y > 0. && c[2 + STEPS].y > 0.03);
        assert!(c[2 + STEPS / 2].y.abs() < 0.003);

        s.skis[0].sinkage = 0.12;
        pose.bones
            .fill(Mat4::from_rotation_x(0.5) * Mat4::from_rotation_z(0.4));
        let rolled = channels(&s, eye, &anim, &pose)[0];
        let middle = rolled[2 + STEPS / 2];
        assert!(rolled[0].w > 0.12);
        assert!((middle.w - 0.4_f32.tan() / 0.5_f32.cos()).abs() < 0.001);
        assert!(rolled[2].y > 0.3 && rolled[2 + STEPS].y < -0.28);
        for mode in [SkierMode::Crashed, SkierMode::Airborne] {
            s.mode = mode;
            assert_eq!(channels(&s, eye, &anim, &pose)[0], EMPTY);
        }
        s.mode = SkierMode::Skiing;
        s.skis[0].load = 0.;
        assert_eq!(channels(&s, eye, &anim, &pose)[0], EMPTY);
        s.skis[0].load = 400.;
        s.skis[0].attached = false;
        assert_eq!(channels(&s, eye, &anim, &pose)[0], EMPTY);
    }
}
