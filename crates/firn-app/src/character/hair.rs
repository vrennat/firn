//! The elastic follows the head. Below it, each lock hangs in world space
//! so looking over a shoulder cannot compound the twist down the tail. Two plaits lie on
//! the chest until the wind of a run takes them back over the shoulders.

use super::people::Hold;
use super::skeleton::{BONE_COUNT, Bone, RigidTransform, Skeleton};
use super::springs::{DampedSpring1, DampedSpring3};
use firn_sim::math::smoothstep;
use glam::{DQuat, DVec3, Vec3};
use std::f64::consts::TAU;

#[derive(Clone, Debug, Default)]
pub(super) struct Hair {
    links: Option<[DampedSpring3; 3]>,
    nape: DVec3,
    /// How many eddies have passed over the head.
    eddies: f64,
    /// Travel over each shoulder, from the chest to the back.
    plaits: [DampedSpring1; 2],
}

/// The most each link turns against the one before, rad. Hair bends in a wide arc.
const BENDS: [f64; 3] = [1.05, 0.70, 0.60];

/// Where a plait begins behind the left ear, where it lies on the chest and where it ends,
/// from the bone of the head, m.
const PLAIT: [DVec3; 3] = [
    DVec3::new(0.063, 0.005, -0.057),
    DVec3::new(0.090, -0.170, 0.118),
    DVec3::new(0.084, -0.250, 0.134),
];
/// How hair that lies on a jacket is made, on the body that wears it, m.
#[derive(Clone, Debug)]
pub(super) struct Drape {
    /// Where it turns, from its root to its end: up and forward from the bone of the head.
    pub turns: [[f64; 2]; 4],
    pub rim: Option<Rim>,
}

/// The rolled rim of a hood behind the neck. When the head tips back, as in a tuck, the
/// hair goes over it.
#[derive(Clone, Debug)]
pub(super) struct Rim {
    /// Its middle on the standing skier, and what holds it.
    pub p: Vec3,
    pub hold: Hold,
    /// How near the hair comes to it, by the straight lines between its turns.
    pub room: f64,
}

impl Rim {
    fn middle(&self, skel: &Skeleton, world: &[RigidTransform; BONE_COUNT]) -> DVec3 {
        let held = self.hold.shares().map(|(bone, share)| {
            let moved = world[bone].compose(skel.inv_bind_rigid[bone]);
            moved.point(self.p.as_dvec3()) * f64::from(share)
        });
        held.sum()
    }

    /// Up, or back behind it, for hair at `q` from its middle in the frame of the chest. It
    /// goes around the neck, so nothing gets past it to a side, and the wind of a run, up
    /// to `stream` 1, holds the hair to the middle of it.
    fn clear(&self, q: DVec3, stream: f64) -> DVec3 {
        let behind = DVec3::new(0., q.y.max(0.), q.z.min(0.));
        let most = (self.room.powi(2) - q.z.max(0.).powi(2)).max(0.).sqrt();
        let short = most - behind.length();
        if short <= 0. {
            return DVec3::ZERO;
        }
        behind.normalize_or(DVec3::Y) * short - DVec3::X * q.x * 0.5 * stream
    }
}

impl Hair {
    /// `drape` is the way that hair is made, if it does not follow its bones.
    pub fn solve(
        &mut self,
        skel: &Skeleton,
        drape: Option<&Drape>,
        world: &mut [RigidTransform; BONE_COUNT],
        wind: DVec3,
        inertia: DVec3,
        dt: f64,
    ) {
        let head = world[Bone::Head.idx()];
        let chest = world[Bone::Spine3.idx()];
        // Work from the cut of the hair, including the bend over the
        // collar. Turning a straight bone and then hanging a curved lock
        // on it would count that bend twice.
        let turns = drape.map_or_else(
            || {
                let [a, b, c] = [Bone::Hair0, Bone::Hair1, Bone::Hair2]
                    .map(|bone| skel.local_offset(Bone::Head, bone));
                [a, b, c, c - DVec3::Y * 0.085 * skel.scale]
            },
            |line| line.turns.map(|[y, z]| DVec3::new(0., y, z)),
        );
        let mut anchor = head.point(turns[0]);
        let nape = anchor - chest.p;
        let swing = if self.links.is_some() {
            ((self.nape - nape) / dt).clamp_length_max(2.)
        } else {
            DVec3::ZERO
        };
        self.nape = nape;
        let speed = wind.length();
        let forward = world[Bone::Pelvis.idx()].q * DVec3::Z;
        let reverse = (wind.dot(forward) / speed.max(1.)).clamp(0., 1.);
        self.eddies = (self.eddies + dt * (0.5 + 0.13 * speed)) % 1000.;
        let lively = speed * speed / (speed * speed + 200.);
        let beside = wind.cross(DVec3::Y).normalize_or_zero();
        let drag = wind * ((0.048 * speed).min(1.05) * (1. - 0.90 * reverse));
        let pull = DVec3::NEG_Y * 9.81 + inertia * 0.34 + swing * 3.2;
        let stream = (-wind.dot(forward) / 10.).clamp(0., 1.);
        let rim = drape.and_then(|line| line.rim.as_ref());
        let rim = rim.map(|rim| (rim, rim.middle(skel, world)));
        let over = |p: DVec3| {
            rim.map_or(DVec3::ZERO, |(rim, middle)| {
                chest.q * rim.clear(chest.q.conjugate() * (p - middle), stream)
            })
        };
        // At a low tie the rim can be directly under the first link.
        // Carry the root over it before turning the link down the back.
        anchor += over(anchor);
        if let Some((rim, centre)) = rim {
            let q = chest.q.conjugate() * (anchor - centre);
            let rise = (rim.room * skel.scale.min(1.) - q.y).max(0.);
            anchor += chest.q * DVec3::Y * rise;
        }
        let down = chest.q * DVec3::NEG_Y;
        let links = self.links.get_or_insert_with(|| {
            std::array::from_fn(|i| {
                DampedSpring3::new(chest.q * (turns[i + 1] - turns[i]).normalize_or(DVec3::NEG_Y))
            })
        });
        let mut previous = down;
        for (i, bone) in [Bone::Hair0, Bone::Hair1, Bone::Hair2]
            .into_iter()
            .enumerate()
        {
            let lies = turns[i + 1] - turns[i];
            let reach = lies.length();
            let rest = lies.normalize_or(DVec3::NEG_Y);
            let made = chest.q * rest;
            let link = &mut links[i];
            // Air catches the ends first. The part behind the nape
            // stays sheltered as the skier turns through the wind.
            let force = pull + drag * [0.20, 0.40, 1.][i] + previous * [0., 1.4, 0.9][i];
            let turn = self.eddies * TAU - i as f64 * 1.2;
            let shake = beside * turn.sin() + DVec3::Y * 0.8 * (turn * 1.31 + 1.).sin();
            let free = force.normalize_or(down) + shake * lively * [0.04, 0.12, 0.22][i];
            let wanted = made.lerp(free, (speed / 12.).min(1.) * (1. - 0.82 * reverse));
            let old = link.pos;
            link.step(wanted, [18., 14., 11.][i], 0.76, dt);
            // The collar supports the lock from below. Wind can lift it
            // off the jacket, but cannot drive it forward through the neck.
            let mut axis = link.pos.normalize_or(made);
            let mut local = chest.q.conjugate() * axis;
            local.x = local.x.clamp(-0.72, 0.72);
            local.y = local.y.min(if i == 0 { 0. } else { -0.10 });
            local.z = local
                .z
                .min(rest.z * (-local.y).max(0.) / (-rest.y).max(0.1));
            axis = chest.q * local.normalize_or(rest);
            if i > 0 {
                axis = toward(previous, axis, BENDS[i].max(bent(turns, i) + 0.45));
            }
            for share in [0.5, 1.] {
                let p = anchor + axis * reach * share;
                let out = over(p);
                if out != DVec3::ZERO {
                    axis = (p + out - anchor).normalize_or(axis);
                }
            }
            if drape.is_some() {
                // Let it bend around the rim instead of carrying the lift
                // of the root down the whole lock. In a tuck it lies flat.
                let lifted = down.dot(DVec3::NEG_Y).clamp(0., 1.);
                let room = [0.42, 0.10, 0.20][i] + lifted * lifted * [0., 0.90, 1.10][i];
                axis = toward(made, axis, room);
            }
            // A shoulder check carries the root around the neck. Let the
            // first link reach back to the collar instead of taking the
            // whole sheet around with the head.
            if i == 0 && rim.is_some() {
                let seat = chest.point(skel.local_offset(Bone::Spine3, Bone::Head) + turns[1]);
                let behind = chest.q * DVec3::NEG_Z;
                let short = (seat - anchor - axis * reach).dot(behind).max(0.);
                let slide = (seat - anchor - made * reach).dot(chest.q * DVec3::X);
                let out = behind * short + chest.q * DVec3::X * slide * 0.45;
                axis = (axis * reach + out).normalize_or(axis);
            }
            axis = (old + (axis - old).clamp_length_max(9. * dt)).normalize_or(axis);
            link.pos = axis;
            link.vel -= axis * link.vel.dot(axis);
            // Carry the twist of the head only as far as the collar.
            let frame = head.q.slerp(chest.q, [0.55, 0.9, 1.][i]);
            let q = DQuat::from_rotation_arc(frame * rest, axis) * frame;
            let own = turns[i] - skel.local_offset(Bone::Head, bone);
            world[bone.idx()] = RigidTransform::new(anchor - q * own, q);
            anchor += axis * reach;
            previous = axis;
        }
    }

    /// Two plaits, each on a bone of its own: those of a tail, which such hair has not. They
    /// hang from behind the ears. `solve` comes first.
    pub fn plait(
        &mut self,
        skel: &Skeleton,
        world: &mut [RigidTransform; BONE_COUNT],
        wind: DVec3,
        dt: f64,
    ) {
        let head = world[Bone::Head.idx()];
        let chest = world[Bone::Spine3.idx()];
        let ribs = world[Bone::Spine2.idx()];
        let forward = world[Bone::Pelvis.idx()].q * DVec3::Z;
        let lies = chest.q.slerp(ribs.q, 0.5);
        let across = lies * DVec3::X;
        let against = -wind.dot(forward);
        let sidewind = wind.dot(across);
        // A plait is curved to fit the coat. Swinging its chord through
        // the shoulder would send the middle of that curve inside the
        // sleeve. Lift first, sweep out past the shoulder, then let it
        // down behind. Follow the same arc in reverse in switch.
        for (i, bone) in [Bone::Hair1, Bone::Hair2].into_iter().enumerate() {
            let sign = [1., -1.][i];
            let side = DVec3::new(sign, 1., 1.) * skel.scale;
            let air = against + sign * 0.18 * sidewind;
            let travel = &mut self.plaits[i];
            travel.step(smoothstep(9., 16., air), 8., 1., dt);
            let t = travel.pos.clamp(0., 1.);
            let turn = self.eddies * TAU + i as f64 * 2.1;
            let far = smoothstep(0.65, 1., t);
            let sweep = smoothstep(0.08, 0.90, t);
            let up = smoothstep(0., 0.35, t);
            let yaw = 2.59 * sweep
                + far * (0.02 + 0.07 * turn.sin() - 0.012 * sign * sidewind.clamp(-9., 9.));
            let lean = (lies * DVec3::NEG_Z).y.clamp(0., 1.);
            let lift = 0.77 * up - far * (0.45 + 0.13 * lean + 0.04 * (turn * 1.37).sin());
            // Steer the tip without twisting the curved braid upside down.
            let flat = ((PLAIT[2] - PLAIT[0]) * side).normalize();
            let way = DQuat::from_rotation_y(sign * yaw) * DQuat::from_rotation_x(-lift) * flat;
            // Let the bend rest on the back with its tip pointing down.
            let roll = DQuat::from_axis_angle(flat, -sign * 1.1 * far);
            let q = lies * DQuat::from_rotation_arc(flat, way) * roll;
            let bind = skel.local_offset(Bone::Head, bone);
            let on = PLAIT[1] * side;
            let of = |b: Bone| world[b.idx()].point(on - skel.local_offset(Bone::Head, b));
            let coat = of(Bone::Spine3).midpoint(of(Bone::Spine2));
            let root = PLAIT[0] * side;
            let pivot = coat + lies * (root - on);
            // Most of a shoulder check is taken up between ear and collar.
            let follow = (head.point(root) - pivot).clamp_length_max(0.035 * skel.scale);
            // The collar guides the plait past the ear, even when the
            // head has turned toward the other shoulder.
            let outside = across * sign * (0.018 * skel.scale);
            let hung = pivot + (follow * far + outside) * up - q * (root - bind);
            world[bone.idx()] = RigidTransform::new(hung, q);
        }
    }
}

/// How far hair is made to turn at the end of link `i - 1`, rad. A pack pushes the end of a
/// tail up so far that nothing of the last link is left.
fn bent(turns: [DVec3; 4], i: usize) -> f64 {
    let [above, below] = [turns[i] - turns[i - 1], turns[i + 1] - turns[i]];
    if above.length().min(below.length()) < 1e-6 {
        return 0.;
    }
    above.angle_between(below)
}

/// From `from` toward `to`, but by `most` rad at most.
fn toward(from: DVec3, to: DVec3, most: f64) -> DVec3 {
    let angle = from.angle_between(to);
    if angle <= most {
        return to;
    }
    let t = most / angle;
    let across = (to - from * from.dot(to)).normalize_or(from.any_orthonormal_vector());
    from * (t * angle).cos() + across * (t * angle).sin()
}

#[cfg(test)]
mod tests {
    use super::super::look::{Look, Part};
    use super::super::people;
    use super::*;

    /// A standing skier some time after the wind has begun to blow.
    fn after(seconds: f64, wind: DVec3) -> (Skeleton, [RigidTransform; BONE_COUNT]) {
        let skel = Skeleton::new(0.9);
        let stand = |b: Bone| skel.local_offset(Bone::Pelvis, b);
        let mut world = Bone::ALL.map(|b| RigidTransform::new(stand(b), DQuat::IDENTITY));
        let mut hair = Hair::default();
        for _ in 0..(seconds * 60.) as usize {
            hair.solve(&skel, None, &mut world, wind, DVec3::ZERO, 1. / 60.);
            hair.plait(&skel, &mut world, wind, 1. / 60.);
        }
        (skel, world)
    }

    /// Where the end of the left plait is from the bone of the head.
    fn end(skel: &Skeleton, world: &[RigidTransform; BONE_COUNT]) -> DVec3 {
        let own = PLAIT[2] - skel.local_offset(Bone::Head, Bone::Hair1);
        world[Bone::Hair1.idx()].point(own) - world[Bone::Head.idx()].p
    }

    #[test]
    fn plaits_lie_on_the_chest_until_the_wind_takes_them_back() {
        let (skel, world) = after(2., DVec3::NEG_Z * 5.);
        assert!(end(&skel, &world).distance(PLAIT[2]) < 0.01);
        let (skel, world) = after(2., DVec3::NEG_Z * 28.);
        let end = end(&skel, &world);
        assert!(end.z < -0.2 && end.y > -0.25, "{end}");
        // Backward at speed they stay in front.
        let (skel, world) = after(2., DVec3::Z * 20.);
        assert!(self::end(&skel, &world).z > 0.1);
    }

    #[test]
    fn a_low_tie_folds_over_the_hood_then_follows_the_back() {
        let mut look = Look::default();
        look.part_mut(Part::Hair).style = 4;
        look.part_mut(Part::Headwear).style = 2;
        look.part_mut(Part::Jacket).style = 1;
        look.part_mut(Part::Pack).style = 0;
        let line = people::draped(&look).unwrap();
        let skel = Skeleton::fitted([-0.8, 0.9], look.body);
        let turns = line.turns.map(|[y, z]| DVec3::new(0., y, z));
        for fps in [30, 60, 120] {
            let mut hair = Hair::default();
            let mut last = None::<DVec3>;
            for frame in 0..fps * 4 {
                let t = f64::from(frame) / f64::from(fps);
                let tuck = (t.min(3. - t) * 2.).clamp(0., 1.);
                let q = DQuat::from_rotation_x(1.20 * tuck);
                let mut world = skel.bind.map(|b| RigidTransform::new(q * b.p, q * b.q));
                let head = &mut world[Bone::Head.idx()];
                head.q *= DQuat::from_rotation_x(-0.60 * tuck);
                let root = head.point(turns[0]);
                hair.solve(
                    &skel,
                    Some(&line),
                    &mut world,
                    DVec3::NEG_Z * 25. * tuck,
                    DVec3::ZERO,
                    1. / f64::from(fps),
                );
                let end = world[Bone::Hair2.idx()]
                    .point(turns[3] - skel.local_offset(Bone::Head, Bone::Hair2));
                let tip = q.conjugate() * (end - root);
                if let Some(previous) = last {
                    assert!(
                        tip.distance(previous) * f64::from(fps) < 3.,
                        "{fps} Hz {t}: {previous} -> {tip}"
                    );
                }
                if (1.0..2.4).contains(&t) {
                    assert!(tip.y < -0.08 && tip.z < -0.10, "{fps} Hz {t}: {tip}");
                }
                if t > 3.8 {
                    assert!(tip.x.abs() < 0.015 && tip.y < -0.12, "{fps} Hz {t}: {tip}");
                }
                last = Some(tip);
            }
        }
    }

    #[test]
    fn long_hair_trails_a_spin_and_settles_back_on_the_coat() {
        let mut look = Look::default();
        look.part_mut(Part::Hair).style = 3;
        look.part_mut(Part::Pack).style = 0;
        let line = people::draped(&look).unwrap();
        let skel = Skeleton::fitted([-0.8, 0.9], look.body);
        for fps in [30, 60, 120] {
            let mut hair = Hair::default();
            let mut last = None::<DVec3>;
            let mut bend = 0_f64;
            for frame in 0..fps * 4 {
                let t = f64::from(frame) / f64::from(fps);
                let q = DQuat::from_rotation_y(t.min(1.) * TAU);
                let mut world = skel.bind.map(|b| RigidTransform::new(q * b.p, q * b.q));
                let wind = DVec3::NEG_Z * 24. * (2. - t).clamp(0., 1.);
                hair.solve(
                    &skel,
                    Some(&line),
                    &mut world,
                    wind,
                    DVec3::ZERO,
                    1. / f64::from(fps),
                );
                let links = hair.links.unwrap().map(|s| s.pos);
                bend = bend.max(links[1].angle_between(links[2]));
                let tip = links[2];
                if let Some(old) = last {
                    assert!(old.angle_between(tip) * f64::from(fps) < 10.);
                }
                if t > 3.5 {
                    let rest = world[Bone::Hair2.idx()].q;
                    assert!(rest.angle_between(DQuat::IDENTITY) < 0.04, "{rest}");
                }
                last = Some(tip);
            }
            assert!(bend > 0.3, "{fps} Hz {bend}");
        }
    }

    #[test]
    fn plaits_clear_the_shoulder_both_ways_through_switch() {
        let skel = Skeleton::new(0.9);
        for fps in [30, 60, 120] {
            let mut hair = Hair::default();
            let mut world = skel.bind;
            let mut last = [None::<DVec3>; 2];
            let mut crossings = [0; 2];
            for frame in 0..fps * 5 {
                let t = f64::from(frame) / f64::from(fps);
                let speed = (t * 16.).min(24.) - ((t - 2.).max(0.) * 24.).min(44.);
                let wind = DVec3::NEG_Z * speed;
                let dt = 1. / f64::from(fps);
                world[Bone::Head.idx()].q = DQuat::from_rotation_y(smoothstep(2., 3., t));
                hair.solve(&skel, None, &mut world, wind, DVec3::ZERO, dt);
                hair.plait(&skel, &mut world, wind, dt);
                for (i, bone) in [Bone::Hair1, Bone::Hair2].into_iter().enumerate() {
                    let sign = [1., -1.][i];
                    let at = |p: DVec3| {
                        world[bone.idx()]
                            .point(p.with_x(p.x * sign) - skel.local_offset(Bone::Head, bone))
                            - world[Bone::Spine3.idx()].p
                    };
                    let tip = at(PLAIT[2]);
                    if let Some(old) = last[i] {
                        assert!(
                            old.distance(tip) < dt * 6.,
                            "{fps} Hz at {t}: {old} -> {tip}"
                        );
                        if old.z.signum() != tip.z.signum() {
                            crossings[i] += 1;
                        }
                    }
                    for p in [tip, at(PLAIT[1]), at(DVec3::new(0.092, -0.112, 0.084))] {
                        if p.z.abs() < 0.09 && p.x.abs() > 0.13 {
                            assert!(p.y > 0.15 || p.x.abs() > 0.33, "{fps} Hz at {t}: {p}");
                        }
                    }
                    last[i] = Some(tip);
                }
            }
            assert_eq!(crossings, [2; 2]);
        }
    }

    #[test]
    fn hair_bends_in_an_arc() {
        let skel = Skeleton::new(0.9);
        for speed in [0., 12., 28., 40.] {
            let mut hair = Hair::default();
            let (_, mut world) = after(0., DVec3::ZERO);
            for _ in 0..200 {
                let wind = DVec3::NEG_Z * speed;
                hair.solve(&skel, None, &mut world, wind, DVec3::ZERO, 1. / 60.);
            }
            let ways = hair.links.expect("it was solved").map(|link| link.pos);
            for (pair, most) in ways.windows(2).zip(&BENDS[1..]) {
                let turn = pair[0].angle_between(pair[1]);
                // The hood may bend it more, most of all where it lies on it at rest.
                let more = if speed > 0. { 0.25 } else { 0.45 };
                assert!(turn < most + more, "{turn} at {speed} m/s");
            }
        }
    }

    #[test]
    fn a_tail_that_ends_on_a_pack_has_no_turn_there() {
        for hat in 0..Part::Headwear.styles().len() {
            let mut look = Look::default();
            look.part_mut(Part::Hair).style = 4;
            look.part_mut(Part::Pack).style = 1;
            look.part_mut(Part::Headwear).style = hat as u8;
            // Hidden in a hood it does not hang at all.
            let Some(line) = people::draped(&look) else {
                continue;
            };
            let turns = line.turns.map(|[y, z]| DVec3::new(0., y, z));
            assert!([1, 2].iter().all(|&i| bent(turns, i).is_finite()), "{hat}");
        }
    }

    #[test]
    fn hair_that_nobody_sees_is_not_laid_on_the_jacket() {
        for hair in [3, 4] {
            let mut look = Look::default();
            look.part_mut(Part::Hair).style = hair;
            look.part_mut(Part::Pack).style = 0;
            assert!(people::draped(&look).is_some());
            // A balaclava goes over the whole head.
            look.part_mut(Part::Face).style = 3;
            assert!(people::draped(&look).is_none());
        }
    }

    /// It is made as it lies on the hood. The bones would lift it off if they bent it as much
    /// as hair that is made to hang.
    #[test]
    fn hair_on_a_jacket_stays_there_until_the_wind_takes_it() {
        let skel = Skeleton::new(0.9);
        let turned = |line: &Drape, speed: f64| {
            let mut hair = Hair::default();
            let (_, mut world) = after(0., DVec3::ZERO);
            for _ in 0..200 {
                let wind = DVec3::NEG_Z * speed;
                hair.solve(&skel, Some(line), &mut world, wind, DVec3::ZERO, 1. / 60.);
            }
            [Bone::Hair0, Bone::Hair1, Bone::Hair2]
                .map(|b| world[b.idx()].q.angle_between(DQuat::IDENTITY))
        };
        for (hair, jacket) in [3, 4].into_iter().flat_map(|h| (0..6).map(move |j| (h, j))) {
            let mut look = Look::default();
            look.part_mut(Part::Hair).style = hair;
            look.part_mut(Part::Jacket).style = jacket;
            look.part_mut(Part::Pack).style = 0;
            look.part_mut(Part::Headwear).style = 0;
            let line = people::draped(&look).unwrap();
            let still = turned(&line, 0.);

            assert!(still.iter().all(|&a| a < 0.05), "{hair} {jacket} {still:?}");
            let blown = turned(&line, 28.);
            assert!(blown[2] > 0.6, "{hair} {jacket} {blown:?}");
        }
    }
}
