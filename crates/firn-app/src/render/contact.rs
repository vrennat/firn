//! Temporary room for the visible skis in the filtered snow surface.
//! The simulation owns the persistent tracks. Here the grid can be coarser
//! than a ski, and its last few cells may not have seen the tip yet.

use crate::{
    character::{Animator, Bone, SKI_BONES, draw::dual_quat},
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
        // A ski that only just touches needs room as well. One that is clear of
        // the snow has nothing over it, and nothing moves.
        if !ski.attached {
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
        let cut = (0.08 + 1.45 * ski.sinkage as f32).min(0.50);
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
        assert!(c[0].w > 0. && c[0].w < 0.10);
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
        // The light ski of a turn keeps its room.
        s.skis[0].load = 0.;
        assert_ne!(channels(&s, eye, &anim, &pose)[0], EMPTY);
        s.skis[0].attached = false;
        assert_eq!(channels(&s, eye, &anim, &pose)[0], EMPTY);
    }

    /// As `partSnow` in snow.wgsl.
    fn parted(p: Vec3, spacing: f32, skis: &[Channel; 2]) -> f32 {
        let mut y = p.y;
        for c in skis {
            let (base, axis) = (c[0], c[1]);
            let d = p.xz() - base.xz();
            if base.w <= 0. || d.length_squared() > 1.96 {
                continue;
            }
            let s = (d.dot(axis.xy()) - axis.z) * axis.w;
            let beyond = (s - s.clamp(0., 32.)).abs() / axis.w;
            let across = d.dot(glam::Vec2::new(axis.y, -axis.x));
            let j = (s as i32).clamp(0, 31) as usize;
            let row = c[2 + j].lerp(c[3 + j], (s - j as f32).clamp(0., 1.));
            let off = across - row.x;
            let rim = beyond.max(off.abs() - row.z);
            let t = ((rim - 1.3 * spacing) / 0.078).clamp(0., 1.);
            let amount = 1. - t * t * (3. - 2. * t);
            let surface = base.y + row.y + row.w * off.clamp(-row.z, row.z) - 0.005;
            y = y.min(p.y - amount * (p.y - surface).clamp(0., base.w));
        }
        y
    }

    /// Most snow over the top sheets, m: over all of them, and over the shovels.
    /// `height` is the snow as the skis left it.
    fn buried(
        skis: &[Channel; 2],
        shape: &SkiShape,
        eye: DVec3,
        spacing: f64,
        height: &dyn Fn(f64, f64) -> f64,
    ) -> [f32; 2] {
        let mut worst = [f32::MIN; 2];
        for c in skis {
            if *c == EMPTY {
                continue;
            }
            let (base, axis) = (c[0], c[1]);
            for i in 0..=STEPS {
                let row = c[2 + i];
                for k in [-0.9, 0., 0.9] {
                    let at = base.xz()
                        + axis.xy() * (axis.z + i as f32 / axis.w)
                        + glam::Vec2::new(axis.y, -axis.x) * (row.x + k * row.z);
                    let end = (i as f64 / STEPS as f64 * 2. - 1.).abs();
                    let thick = shape.thick_mid + (shape.thick_end - shape.thick_mid) * end;
                    let top = base.y + row.y + row.w * k * row.z + thick as f32;
                    let world = at.as_dvec2() + glam::DVec2::new(eye.x, eye.z);
                    let cell = ((world - 0.025) / spacing).floor();
                    let f = (((world - 0.025) / spacing) - cell).as_vec2();
                    let corner = |dx: f64, dz: f64| {
                        let q = (cell + glam::DVec2::new(dx, dz)) * spacing + 0.025;
                        let p = (DVec3::new(q.x, height(q.x, q.y), q.y) - eye).as_vec3();
                        parted(p, spacing as f32, skis)
                    };
                    let (b, d) = (corner(1., 0.), corner(0., 1.));
                    let snow = if f.x + f.y < 1. {
                        let a = corner(0., 0.);
                        a + f.x * (b - a) + f.y * (d - a)
                    } else {
                        let e = corner(1., 1.);
                        e + (1. - f.x) * (d - e) + (1. - f.y) * (b - e)
                    };
                    worst[0] = worst[0].max(snow - top);
                    if i >= STEPS * 7 / 8 {
                        worst[1] = worst[1].max(snow - top);
                    }
                }
            }
        }
        worst
    }

    /// Skis pressed 12 cm into flat snow that has not given way yet. All of it has
    /// to go down under them, 5 mm below the base, wherever they lie on the grid.
    #[test]
    fn deep_snow_gives_way_under_the_whole_ski() {
        let mut s = Snapshot::default();
        let anim = Animator::new(&Default::default());
        for ski in &mut s.skis {
            ski.attached = true;
            ski.sinkage = 0.12;
        }
        for i in 0..40 {
            let turn = Quat::from_rotation_y(i as f32 * 0.37);
            let pose = SkinPose {
                origin: DVec3::new(20. + 0.0131 * f64::from(i), 0., 30. + 0.0077 * f64::from(i)),
                bones: vec![Mat4::from_quat(turn); BONE_COUNT],
                ..Default::default()
            };
            let skis = channels(&s, pose.origin, &anim, &pose);
            let middle = f64::from(skis[0][0].y + skis[0][2 + STEPS / 2].y);
            for spacing in [0.05, 0.1] {
                let shape = SkiShape::preset(anim.skis());
                let flat = |_, _| middle + 0.12;
                let [all, _] = buried(&skis, &shape, pose.origin, spacing, &flat);
                assert!(
                    all < 0.,
                    "{all} m over a ski, {spacing} m to a cell, place {i}"
                );
            }
        }
    }

    /// The snow of the rings near the skis, 5 and 10 cm to a cell, as it is drawn.
    #[test]
    fn no_snow_lies_over_the_skis() {
        use firn_sim::{input::InputFrame, sim::Setup, snow::SurfaceKind, test_hill::Lane};
        let steer = |steer| InputFrame {
            steer,
            ..Default::default()
        };
        let weave = |t: f64, by| steer(if t % 4. < 2. { by } else { -by });
        for lane in [Lane::Groomed, Lane::Ice, Lane::Powder] {
            for way in ["glide", "traverse", "turns", "brake"] {
                let mut ride = crate::ride::Ride::real_test_hill(
                    lane,
                    Setup::default(),
                    Default::default(),
                    Default::default(),
                );
                let mut anim = Animator::new(&Default::default());
                for frame in 1..600 {
                    let t = f64::from(frame) / 60.;
                    let input = match way {
                        "traverse" => steer(if t < 3. { 14000 } else { 3000 }),
                        "turns" => weave(t, 22000),
                        "brake" => InputFrame {
                            slow: if t % 3. > 2. { 40000 } else { 0 },
                            ..Default::default()
                        },
                        _ => InputFrame::default(),
                    };
                    let s = ride.advance_driven(1. / 60., |_| input, |_| ());
                    let view = crate::character::AnimView {
                        look_ahead: None,
                        ground: &|x, z| ride.hill.height(x, z),
                        dt: 1. / 60.,
                    };
                    let pose = anim.update(&s, &view);
                    if s.mode != SkierMode::Skiing {
                        continue;
                    }
                    let skis = channels(&s, s.com, &anim, &pose);
                    let shape = SkiShape::preset(anim.skis());
                    let (hill, tiles, _) = ride.snow();
                    let height = |x, z| hill.height(x, z) + tiles.height_change(x, z);
                    for spacing in [0.05, 0.1] {
                        let [all, shovel] = buried(&skis, &shape, s.com, spacing, &height);
                        // Deep powder may dust the skis, most of all under the boots.
                        // A traverse of the ice ends in the powder beside it.
                        let deep = lane == Lane::Powder
                            || s.skis.iter().any(|k| k.surface == SurfaceKind::Powder);
                        let [most, tip] = if deep { [0.025, 0.006] } else { [0.002; 2] };
                        assert!(
                            all < most && shovel < tip,
                            "{lane:?} {way} at {t:.2} s: {all} m over the skis, {shovel} m over a shovel"
                        );
                    }
                }
            }
        }
    }
}
