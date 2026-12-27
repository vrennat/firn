//! What changes in the drawn skier on a rail: low, arms out for balance, eyes on
//! the far end. Where hips, chest and boots are comes from the simulation.

use firn_sim::grind::GrindSnap;
use firn_sim::math::{fabs, smoothstep};
use glam::DVec3;

use super::CharacterTuning;

/// How far the skier has taken up the stance for a rail, 0 to 1.
pub fn share(grind: &GrindSnap) -> f64 {
    smoothstep(0.0, 1.0, grind.stance)
}

/// Where to look: past the end of the rail, down to where the landing is.
pub fn gaze(grind: &GrindSnap, ahead: DVec3, head: DVec3) -> DVec3 {
    let way = (grind.end - head) * DVec3::new(1.0, 0.0, 1.0);
    // Close to the end the eyes are already on the snow beyond, and nobody looks back at an
    // end that lies behind.
    let near = if way.dot(ahead) < 0.0 {
        1.0
    } else {
        smoothstep(6.0, 1.5, way.length())
    };
    let end = grind.end + ahead.normalize_or_zero() * 3.0;
    ahead.lerp(end - head, share(grind) * (1.0 - near))
}

/// Which shoulder to look back over, +1 for the left one. `way` is where the skier
/// goes, seen from the hips. Turning on a rail they pass it from one to the other as
/// soon as the end is clearly on that side.
pub fn over(grind: &GrindSnap, shoulder: f64, way: DVec3) -> f64 {
    if grind.stance > 0.5 && shoulder * way.x < -0.25 {
        -shoulder
    } else {
        shoulder
    }
}

/// Where a hand goes, seen from the chest. `sign` is +1 for the left one, `t` the
/// time.
pub fn hand(grind: &GrindSnap, tune: &CharacterTuning, sign: f64, usual: DVec3, t: f64) -> DVec3 {
    let [out, up, fore] = tune.slide_hand;
    let across = smoothstep(0.3, 0.93, fabs(grind.yaw.sin()));
    // The arm on the side the rail runs to points along it, the other one trails
    // a little higher.
    let leads = sign * grind.yaw.sin() < 0.0;
    let turned = if leads {
        DVec3::new(0.02, -0.05, 0.10)
    } else {
        DVec3::new(0.0, 0.09, -0.13)
    };
    let sway = grind.sway.clamp(-1.0, 1.0);
    let falling = (sign * sway).max(0.0);
    let away = (-sign * sway).max(0.0);
    // Small steady corrections, larger when it gets close.
    let beat = (t * 6.1 + sign).sin() * (0.012 + 0.05 * fabs(sway));
    let spot = DVec3::new(
        out + turned.x * across + 0.06 * falling,
        up + turned.y * across - 0.16 * falling + 0.24 * away + beat,
        fore + turned.z * across,
    );
    usual.lerp(DVec3::new(sign * spot.x, spot.y, spot.z), share(grind))
}

/// Elbows nearly straight and a little back.
pub fn elbow(grind: &GrindSnap, sign: f64, usual: DVec3) -> DVec3 {
    usual.lerp(DVec3::new(sign * 0.12, -0.70, -0.62), share(grind))
}

/// How much of the relaxed upright stance is left.
pub fn upright(grind: &GrindSnap) -> f64 {
    1.0 - share(grind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character::{AnimView, Animator, Bone};
    use firn_sim::terrain::Terrain;
    use firn_world::rails::trial::{Entry, Flick, Trick, attempt};
    use firn_world::{World, mountain};

    #[test]
    fn beside_a_rail_the_arms_and_eyes_are_as_ever() {
        let grind = GrindSnap::default();
        let (usual, tune) = (DVec3::new(0.3, -0.4, 0.5), CharacterTuning::default());
        for sign in [-1.0, 1.0] {
            assert_eq!(hand(&grind, &tune, sign, usual, 3.0), usual);
            assert_eq!(elbow(&grind, sign, usual), usual);
        }
        assert_eq!(gaze(&grind, DVec3::Z, usual), DVec3::Z);
        assert_eq!(upright(&grind), 1.0);
    }

    /// Out over the end of a box with a spin, to both sides. The end is behind the skier by
    /// the time the skis have come into line, and the stance for the rail is back.
    #[test]
    fn behind_a_rail_the_head_stays_up_until_the_snow() {
        let world = World::build(mountain("park").unwrap()).unwrap();
        let index = (world.rails().iter())
            .position(|r| r.plan.name == "Flat box")
            .unwrap();
        for side in [-1.0, 1.0] {
            let entry = Entry {
                trick: Trick::Pop(Flick {
                    late: true,
                    ..Flick::over(-0.5, 0.2)
                }),
                side,
                ..Entry::default()
            };
            let mut anim = Animator::new(&CharacterTuning::default());
            let (mut tick, mut seen, mut most) = (0, 0, 0.0_f64);
            let told = attempt(&world, index, &entry, |sim, _| {
                tick += 1;
                if tick % 16 != 0 {
                    return;
                }
                let snap = sim.snapshot();
                let view = AnimView {
                    look_ahead: None,
                    ground: &|x, z| world.surface(x, z).height,
                    dt: 0.016,
                };
                let pose = anim.update(snap, &view);
                let past = (snap.com - snap.grind.end).dot(snap.velocity.normalize());
                if snap.grind.stance > 0.0 && past > 3.0 {
                    seen += 1;
                    let q = (anim.skeleton()).world_bone_rotation(Bone::Head, &pose.bones);
                    most = most.max((q * DVec3::Y).angle_between(DVec3::Y).to_degrees());
                }
            });
            assert!(told.fell.is_none() && seen > 12, "{side}: {seen} {told:?}");
            assert!(most < 40.0, "{side}: the head hangs {most:.0} degrees");
        }
    }

    /// The drawn skier on a box, skis straight, and on a thin rail, skis across.
    #[test]
    fn on_a_rail_the_skier_is_low_with_arms_out_and_looks_to_the_end() {
        let world = World::build(mountain("park").unwrap()).unwrap();
        for (name, across) in [("Flat box", false), ("Down rail", true)] {
            let index = (world.rails().iter())
                .position(|r| r.plan.name == name)
                .unwrap();
            let mut anim = Animator::new(&CharacterTuning::default());
            let (mut tick, mut seen, mut on) = (0, 0, 0);
            attempt(&world, index, &Entry::default(), |sim, _| {
                tick += 1;
                if tick % 16 != 0 {
                    return;
                }
                let snap = sim.snapshot();
                let view = AnimView {
                    look_ahead: None,
                    ground: &|x, z| world.surface(x, z).height,
                    dt: 0.016,
                };
                let pose = anim.update(snap, &view);
                let grind = &snap.grind;
                // Settled on it, with the end still some way off. The first touch can
                // bounce, with the legs still long.
                on = if grind.on { on + 1 } else { 0 };
                let left = (grind.end - snap.com).length();
                let yaw = fabs(grind.yaw).to_degrees();
                if on < 7 || grind.stance < 1.0 || left < 2.5 || across != (yaw > 80.0) {
                    return;
                }
                seen += 1;
                let skel = anim.skeleton();
                let at = |b| skel.world_bone_position(b, pose.origin, &pose.bones);
                let way = snap.velocity.normalize();
                let left = DVec3::Y.cross(way).normalize();
                let boots = (at(Bone::BootL) + at(Bone::BootR)) * 0.5;
                let chest = at(Bone::Spine3);
                let lean = (chest - boots).dot(left);
                assert!(fabs(lean) < 0.22, "{name}: chest {lean} m beside the feet");
                for (hip, knee, foot) in [
                    (Bone::ThighL, Bone::ShankL, Bone::BootL),
                    (Bone::ThighR, Bone::ShankR, Bone::BootR),
                ] {
                    let bend = (at(knee) - at(hip)).angle_between(at(foot) - at(knee));
                    let bend = bend.to_degrees();
                    assert!((25.0..125.0).contains(&bend), "{name}: knee at {bend}");
                }
                // Both hands well out from the body and from each other.
                let [a, b] = [at(Bone::HandL), at(Bone::HandR)];
                let hips = at(Bone::Pelvis);
                assert!((a - b).length() > 0.95, "{name}: {}", (a - b).length());
                let low = a.y.min(b.y) - hips.y;
                assert!(low > -0.12, "{name}: a hand hangs {low} m from the hips");
                let eyes = skel.world_bone_rotation(Bone::Head, &pose.bones) * DVec3::Z;
                let off = eyes.angle_between(grind.end - at(Bone::Head)).to_degrees();
                assert!(off < 40.0, "{name}: looks {off} degrees beside the end");
            });
            assert!(seen > 8, "{name}: {seen}");
        }
    }
}
