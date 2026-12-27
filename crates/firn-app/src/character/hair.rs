//! The elastic follows the head. Below it, each lock hangs in world space
//! so looking over a shoulder cannot compound the twist down the tail. Two plaits lie on
//! the chest until the wind of a run takes them back over the shoulders.

use super::people::Hold;
use super::skeleton::{BONE_COUNT, Bone, RigidTransform, Skeleton};
use super::springs::DampedSpring3;
use glam::{DQuat, DVec3, Vec3};
use std::f64::consts::TAU;

#[derive(Clone, Debug, Default)]
pub(super) struct Hair {
    links: Option<[DampedSpring3; 3]>,
    nape: DVec3,
    /// How many eddies have passed over the head.
    eddies: f64,
    /// Which way each plait points, and whether the wind has them.
    plaits: Option<[DampedSpring3; 2]>,
    blown: bool,
}

/// The most each link turns against the one before, rad. Hair bends in a wide arc.
const BENDS: [f64; 3] = [1.05, 0.70, 0.60];

/// Where a plait begins behind the left ear, where it lies on the chest and where it ends,
/// from the bone of the head, m.
const PLAIT: [DVec3; 3] = [
    DVec3::new(0.054, 0.042, -0.062),
    DVec3::new(0.090, -0.170, 0.118),
    DVec3::new(0.084, -0.250, 0.134),
];
/// Wind along the way at which plaits come off the chest and go back to it, m/s.
const LIFTS: [f64; 2] = [14., 10.];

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
        let back = chest.q * DVec3::NEG_Z;
        let mut anchor = head.point(skel.local_offset(Bone::Head, Bone::Hair0));
        // Account for a moving tie separately from the skier's acceleration.
        // Working relative to the shoulders also makes camera cuts harmless.
        let nape = anchor - chest.p;
        let swing = if self.links.is_some() {
            ((self.nape - nape) / dt).clamp_length_max(2.)
        } else {
            DVec3::ZERO
        };
        self.nape = nape;
        let links = self
            .links
            .get_or_insert([DampedSpring3::new(DVec3::NEG_Y); 3]);
        // In switch the torso shields the upper back and splits airflow around
        // the shoulders rather than blowing hair straight upward.
        let speed = wind.length();
        let forward = world[Bone::Pelvis.idx()].q * DVec3::Z;
        let reverse = (wind.dot(forward) / speed.max(1.)).clamp(0., 1.);
        let chest_right = chest.q * DVec3::X;
        let side_flow = chest_right
            * (anchor - chest.p).dot(chest_right).signum()
            * (0.14 * speed).min(1.6)
            * reverse;
        // Never quite steady, and livelier in a gale.
        self.eddies = (self.eddies + dt * (0.5 + 0.13 * speed)) % 1000.;
        let lively = speed * speed / (speed * speed + 200.);
        let beside = wind.cross(DVec3::Y).normalize_or_zero();
        let drag = wind * ((0.048 * speed).min(1.05) * (1. - 0.84 * reverse)) + side_flow;
        // Real gravity weight dominates at rest and in switch; no constant
        // horizontal `back * 3` push forcing the tail out like a stiff rod.
        let pull = DVec3::NEG_Y * 9.81 + inertia * 0.34 + swing * 3.2;
        // The upper back with the hood that lies on it, as an egg around the chest.
        // Hair slides over it and never through it.
        let broad = skel.scale * (1. + 0.11 * skel.girth);
        let mut egg = DVec3::new(0.20 * broad, 0.165 * skel.scale, 0.185 * broad);
        let behind = DVec3::NEG_Z * 0.035 * skel.scale;
        let middle = chest.point(behind);
        // The places where the hair itself turns.
        let turns = drape.map(|line| line.turns.map(|[y, z]| DVec3::new(0., y, z)));
        let stream = (-wind.dot(forward) / 10.).clamp(0., 1.);
        let rim = drape.and_then(|line| line.rim.as_ref());
        let rim = rim.map(|rim| (rim, rim.middle(skel, world)));
        let over = |p: DVec3| {
            rim.map_or(DVec3::ZERO, |(rim, middle)| {
                chest.q * rim.clear(chest.q.conjugate() * (p - middle), stream)
            })
        };
        if let Some(turns) = turns {
            // Without a hood the hair is made to lie closer.
            let head = skel.local_offset(Bone::Spine3, Bone::Head) - behind;
            for (a, b) in turns.into_iter().zip(turns.into_iter().skip(1)) {
                for p in [head + a.midpoint(b), head + b] {
                    let level = 1. - (p.y / egg.y).powi(2);
                    if level > 0. {
                        egg.z = egg.z.min(0.98 * -p.z / level.sqrt());
                    }
                }
            }
        }
        let push = |p: DVec3| {
            let q = chest.q.conjugate() * (p - middle);
            let deep = (q / egg).length();
            // Before the middle of it is the neck, so there only the way back is free. The
            // wind of a run takes hair from a shoulder to the middle of the back.
            let free = -0.12 + 1.2 * q.x.abs() / broad * (1. - stream);
            let way = DVec3::new(q.x * (1. - 0.3 * stream), q.y, q.z.min(free * broad));
            (deep < 1.).then(|| chest.q * (way / (way / egg).length().max(0.3) - q))
        };
        let mut previous = back * 0.45 + DVec3::NEG_Y * 0.89;
        let rest = skel
            .local_offset(Bone::Hair0, Bone::Hair1)
            .normalize_or(DVec3::NEG_Y);
        let mut before = head.q * rest;
        if let Some(turns) = turns {
            anchor = head.point(turns[0]);
            anchor += over(anchor);
        }
        for (i, (bone, offset)) in [
            (Bone::Hair0, skel.local_offset(Bone::Hair0, Bone::Hair1)),
            (Bone::Hair1, skel.local_offset(Bone::Hair1, Bone::Hair2)),
            (Bone::Hair2, DVec3::NEG_Y * 0.085 * skel.scale),
        ]
        .into_iter()
        .enumerate()
        {
            let link = &mut links[i];
            let force = pull + drag * [0.42, 0.78, 1.][i] + previous * [1.1, 1.4, 0.9][i];
            // A wave runs down it, wider toward the end.
            let turn = self.eddies * TAU - i as f64 * 1.2;
            let shake = beside * turn.sin() + DVec3::Y * 0.8 * (turn * 1.31 + 1.).sin();
            let wanted = force.normalize_or(DVec3::NEG_Y) + shake * lively * [0.04, 0.12, 0.22][i];
            let lies = turns.map_or(offset, |turns| turns[i + 1] - turns[i]);
            // At least as far as it is made.
            let made = turns.filter(|_| i > 0).map_or(0., |turns| bent(turns, i));
            let bend = BENDS[i].max(made);
            let wanted = toward(before, wanted.normalize_or(DVec3::NEG_Y), bend);
            let old = link.pos;
            link.step(wanted, [18., 14., 11.][i], 0.76, dt);
            let reach = lies.length();
            let mut axis = link.pos.normalize_or(wanted);
            for share in [0.5, 1.] {
                let p = anchor + axis * reach * share;
                let up = over(p);
                let out = push(p + up).map_or(up, |out| up + out);
                if out != DVec3::ZERO {
                    axis = (p + out - anchor).normalize_or(axis);
                    let out = out.normalize_or_zero();
                    link.vel -= out * link.vel.dot(out).min(0.);
                }
            }
            let frame = head.q.slerp(chest.q, [0.25, 0.65, 1.][i]);
            if turns.is_some() {
                // The jacket is right under it. Only beside the neck is there a way forward.
                let made = frame * lies.normalize_or(DVec3::NEG_Y);
                let into = back.dot(made - axis).max(0.);
                let aside = (axis - made).dot(chest_right).abs();
                let held = 1. - ((aside - 0.25) / 0.35).clamp(0., 1.);
                axis = (axis + back * into * held).normalize_or(axis);
            }
            // Around a shoulder it slides, and does not jump.
            axis = (old + (axis - old).clamp_length_max(9. * dt)).normalize_or(axis);
            link.pos = axis;
            link.vel -= axis * link.vel.dot(axis);
            // On the hood it leans back as it is, and turns only by what is beyond that.
            let bind = offset.normalize();
            let lean = if lies.z * bind.y > lies.y * bind.z {
                bind.angle_between(lies)
            } else {
                0.
            };
            let aside = frame.conjugate() * axis - bind;
            let back = (-aside.z / aside.x.hypot(aside.z).max(1e-6)).clamp(0., 1.);
            let from = toward(frame * bind, axis, lean * back);
            let q = DQuat::from_rotation_arc(from, axis) * frame;
            let own = turns.map_or(DVec3::ZERO, |turns| {
                turns[i] - skel.local_offset(Bone::Head, bone)
            });
            world[bone.idx()] = RigidTransform::new(anchor - q * own, q);
            anchor += q * lies;
            previous = axis;
            before = axis;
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
        let speed = wind.length();
        let against = -wind.dot(forward);
        self.blown = against > LIFTS[usize::from(self.blown)];
        let lies = chest.q.slerp(ribs.q, 0.5);
        let sides = [1., -1.].map(|side| DVec3::new(side, 1., 1.) * skel.scale);
        let along = sides.map(|side| ((PLAIT[2] - PLAIT[0]) * side).normalize());
        let plaits = *self
            .plaits
            .get_or_insert_with(|| along.map(|way| DampedSpring3::new(lies * way)));
        // The body to the shoulders, with the coat on it.
        let broad = skel.scale * (1. + 0.11 * skel.girth);
        let egg = DVec3::new(0.225 * broad, 0.185 * skel.scale, 0.18 * broad);
        let middle = chest.point(DVec3::NEG_Y * 0.02 * skel.scale);
        for (i, mut plait) in plaits.into_iter().enumerate() {
            let side = sides[i];
            let bone = [Bone::Hair1, Bone::Hair2][i];
            let root = head.point(PLAIT[0] * side);
            let flat = lies * along[i];
            let out = chest.q * DVec3::X * side.x.signum();
            let mut wanted = flat;
            if self.blown {
                let turn = self.eddies * TAU + i as f64 * 2.1;
                let shake = out * 0.14 * turn.sin() + DVec3::Y * 0.16 * (turn * 1.37 + 1.).sin();
                // Heavier than hair that is loose.
                let force = DVec3::NEG_Y * 9.81 + wind * (0.030 * speed).min(0.65);
                wanted = force.normalize_or(flat) + out * 0.12 + shake;
            }
            // The way there and back is around the shoulder.
            let far = plait.pos.angle_between(wanted);
            wanted += out * 1.3 * ((far - 0.7) / 0.6).clamp(0., 1.);
            let old = plait.pos;
            plait.step(wanted.normalize_or(flat), 11., 0.7, dt);
            let mut axis = plait.pos.normalize_or(flat);
            let long = (PLAIT[2] - PLAIT[0]).length() * skel.scale;
            let off = ((axis.angle_between(flat) - 0.1) / 0.8).clamp(0., 1.);
            for share in [0.5, 0.75, 1.] {
                let p = root + axis * long * share;
                let q = chest.q.conjugate() * (p - middle);
                let deep = (q / egg).length();
                if off > 0. && deep < 1. {
                    let out = chest.q * (q / deep.max(0.3) - q);
                    axis = (p + out * off - root).normalize_or(axis);
                }
            }
            axis = (old + (axis - old).clamp_length_max(11. * dt)).normalize_or(axis);
            plait.pos = axis;
            plait.vel -= axis * plait.vel.dot(axis);
            self.plaits.get_or_insert(plaits)[i] = plait;
            let q = DQuat::from_rotation_arc(flat.normalize(), axis) * lies;
            // On the chest it goes with the coat, in the wind with the head.
            let bind = skel.local_offset(Bone::Head, bone);
            let on = PLAIT[1] * side;
            let of = |b: Bone| world[b.idx()].point(on - skel.local_offset(Bone::Head, b));
            let coat = of(Bone::Spine3).lerp(of(Bone::Spine2), 0.5) - q * (on - bind);
            let hung = root - q * (PLAIT[0] * side - bind);
            world[bone.idx()] = RigidTransform::new(coat.lerp(hung, off), q);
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
