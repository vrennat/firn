//! Contact beside a tube or table, separate from taking a stance on top.
use super::{Grind, Rail};
use crate::math::{G, fabs, fmax, fmin, sin, sqrt};
use crate::ski::{Body, Ski};
use crate::skier::Skier;
use glam::DVec3;

impl Grind {
    /// On a lean the cuff can meet a bench while the base of the ski
    /// still clears its outside edge. Check the leg at plank height.
    pub(super) fn bench(&mut self, s: &Skier, rail: &Rail, leg: usize, at: f64, dt: f64) {
        let ankle = s.ankle(leg);
        let f = rail.at(at);
        let up = s.hip(leg) - ankle;
        let height = -(ankle - f.p).dot(f.up) - rail.seat_height();
        let reach = up.dot(f.up);
        if height <= 0. || height > 0.5 * reach {
            return;
        }
        let point = ankle + up * (height / reach);
        let at = rail.nearest(point, Some(at));
        if !(0.0..=rail.length()).contains(&at) {
            return;
        }
        let f = rail.at(at);
        let side = (point - f.p).dot(f.left);
        let gap = fabs(side) - rail.seat_offset() - Rail::SEAT_WIDTH * 0.5;
        // A leaning cuff is wider in the plane of the plank. Include
        // the trouser shell and limit the projection for a folded leg.
        let lean = fmin(fabs(up.dot(f.left)) / reach, 1.5);
        let radius = (self.tune.shin + 0.05) * sqrt(1. + lean * lean);
        if gap > radius || gap < -Rail::SEAT_WIDTH {
            return;
        }

        let out = f.left * side.signum();
        self.blow = fmax(self.blow, -s.feet[leg].velocity.dot(out));
        // Absorb the incoming normal speed over a few centimetres of
        // give, with no bounce or extra kick for two legs.
        let speed = -s.velocity().dot(out);
        if speed > 0. {
            // v² = 2as. Cap the speed loss at one tick of incoming motion.
            let twice_distance = fmax(2. * (gap - radius + 0.035), dt * speed);
            let brake = speed * speed / twice_distance;
            self.pull += out * fmax(0., brake - self.pull.dot(out));
        }
    }

    /// The boots can miss a tube while the leaning cuff catches its round side.
    fn cuffs(&mut self, s: &Skier, rail: &Rail, dt: f64) {
        let radius = rail.half();
        let mut push = DVec3::ZERO;
        for (leg, body) in s.feet.iter().enumerate() {
            let foot = body.pose;
            let at = rail.nearest(foot.p, None);
            let f = rail.at(at);
            let off = foot.p - f.p;
            let (high, side) = (off.dot(f.up), off.dot(f.left));
            // Leave high skis and boots already caught by bump alone.
            if high > -0.08
                || high < -rail.plan.height - 0.2
                || fabs(side) <= radius + self.tune.shin
                || fabs(side) > 1.
            {
                continue;
            }

            // Find the closest point on the lower 40 cm of the shin,
            // following the boot's forward lean. Recheck on the bend.
            let ankle = s.ankle(leg);
            let shin = (foot.up() + foot.forward() * 0.2).normalize();
            let across = shin.reject_from_normalized(f.along);
            let axis = f.p - f.up * radius;
            let reach = (axis - ankle).dot(across) / fmax(1e-8, across.length_squared());
            let point = ankle + shin * reach.clamp(0., 0.4);
            let at = rail.nearest(point, Some(at));
            if !(0.0..=rail.length()).contains(&at) {
                continue;
            }
            let f = rail.at(at);
            let d = (point - f.p + f.up * radius).reject_from_normalized(f.along);
            let out = f.left * side.signum();
            let gap = d.length() - radius - self.tune.shin - 0.05;
            if d.dot(out) < 0. || gap > 0. {
                continue;
            }
            // Same shell and give as the bench. Only absorb incoming
            // sideways speed, once even if both legs touch.
            let speed = -s.velocity().dot(out);
            if speed <= 0. {
                continue;
            }
            self.blow = fmax(self.blow, -body.velocity.dot(out));
            let brake = speed * speed / fmax(2. * (gap + 0.035), dt * speed);
            let slow = fmin(brake, self.tune.fend[2]);
            if slow > push.length() {
                push = out * slow;
            }
        }
        self.pull += push;
    }

    pub(super) fn deflect(&mut self, s: &mut Skier, rail: &Rail, dt: f64) {
        // Both boots have gone by on the same side. A rail between the
        // feet still belongs to the existing leg and landing checks.
        let radius = rail.half();
        let mid = (s.feet[0].pose.p + s.feet[1].pose.p) * 0.5;
        let along = rail.nearest(mid, None);
        let frame = rail.at(along);
        let sign = (mid - frame.p).dot(frame.left).signum();
        let outside = frame.left * sign;
        if s.feet
            .iter()
            .any(|foot| (foot.pose.p - frame.p).dot(outside) <= radius)
        {
            return;
        }
        self.cuffs(s, rail, dt);
        let path = s.velocity().normalize_or_zero();
        let moving = fmin(1., s.velocity().length() / 4.);
        let limit = self.tune.most_up * G;
        let mass = s.mass();
        let mut guide = DVec3::ZERO;
        for (foot, ski) in s.feet.iter_mut().zip(&s.skis) {
            let Some((hit, normal, depth, out)) = brush(rail, foot, ski, along, sign) else {
                continue;
            };
            let pose = foot.pose;
            // Same spring and damper as the top, solved along the contact
            // normal. A light tip can turn without flinging the boot.
            let speed = foot.velocity_at(hit).dot(normal);
            let arm = (hit - foot.com()).cross(normal);
            let q = pose.q;
            let turn = q * ((q.conjugate() * arm) / foot.inertia);
            let inverse_mass = foot.mass.recip() + arm.dot(turn);
            let [k, c] = self.tune.contact;
            let force = (k * depth - c * speed) / (1. + dt * (c + dt * k) * inverse_mass);
            // Allow 2 mm of give. A ski held against the tube can
            // work its way out without bouncing the skier off the rail.
            let ease = (25. * (depth - 0.002)).clamp(0., 0.2);
            let rebound = fmax(ease, -0.2 * speed);
            let stop = fmax(0., rebound - speed) / inverse_mass;
            let impulse = fmin(stop, fmin(fmax(0., force), limit * mass) * dt);
            foot.velocity += normal * (impulse / foot.mass);
            foot.spin += turn * impulse;
            // Follow the deflected ski out of the way. No pull along the
            // direction of travel, and no extra shove from the second ski.
            let blow = moving * impulse;
            let pressure = fmin(blow * normal.dot(out) / (dt * foot.mass), limit);
            let nudge = (out - path * out.dot(path)) * pressure;
            if nudge.length_squared() > guide.length_squared() {
                guide = nudge;
            }
        }
        self.pull += guide;
    }
}

/// The deepest point of the ski against the outside of a round bar.
fn brush(
    rail: &Rail,
    foot: &Body,
    ski: &Ski,
    along: f64,
    sign: f64,
) -> Option<(DVec3, DVec3, f64, DVec3)> {
    let radius = rail.half();
    let pose = foot.pose;
    let at = rail.nearest(pose.p, Some(along));
    let f = rail.at(at);
    let out = f.left * sign;
    let high = (pose.p - f.p).dot(f.up);
    let across = pose.forward().dot(out);
    let shape = &ski.shape;
    let end = if across < 0. {
        shape.tip()
    } else {
        shape.tail()
    };
    if high > -0.025
        || high < -2. * radius - 0.3
        || (pose.p - f.p).dot(out) > radius - across * end + 0.15
    {
        return None;
    }
    // Follow the bent ski, including the lifted shovel. Only a
    // point on the near side of the tube can push the ski back.
    let mut depth = 0.;
    let mut hit = DVec3::ZERO;
    let mut normal = DVec3::ZERO;
    const SPANS: i32 = 16;
    for i in 0..=SPANS + 1 {
        let z = if i <= SPANS {
            end * f64::from(i) / f64::from(SPANS)
        } else if depth == 0. {
            // The width tapers to zero at the very end. A swinging
            // ski can catch on the arc halfway across that last span.
            end * (1. - 0.5 / f64::from(SPANS))
        } else {
            break;
        };
        let (h, twist) = ski.deflection(z);
        let w = shape.half_width(z);
        let half = shape.thickness(z) * 0.5;
        let centre = pose.point(DVec3::new(0., h + half, z));
        let t = rail.nearest(centre, Some(at));
        for x in [-w, 0., w] {
            let p = pose.point(DVec3::new(x, h + x * sin(twist) + half, z));
            let on = rail.nearest(p, Some(t));
            if !(0.0..=rail.length()).contains(&on) {
                continue;
            }
            let face = rail.at(on);
            let axis = face.p - face.up * radius;
            let d = (p - axis).reject_from_normalized(face.along);
            let overlap = radius + half - d.length();
            if overlap > depth && d.dot(out) > 0. {
                depth = overlap;
                normal = d.normalize();
                hit = p;
            }
        }
    }
    (depth > 0.).then_some((hit, normal, depth, out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grind::{Leg, Mode, Plan, Style};
    use crate::sim::TICK;
    use crate::ski::SkiShape;
    use alloc::vec;
    use glam::DQuat;

    fn tube() -> Rail {
        let plan = Plan {
            name: "test".into(),
            style: Style::Tube,
            width: 0.20,
            height: 0.44,
            legs: vec![Leg {
                long: 12.,
                ..Leg::default()
            }],
            round: 0.9,
            lip: Default::default(),
        };
        Rail::build(&plan, &|_, _| 0., 0., 0., DVec3::Z)
    }

    // Both boots clear the bar, but the ski nearer the tube swings
    // across it in a hard stop. Exercise both sides, tips and tails.
    fn passing(rail: &Rail, side: f64, end: f64) -> Skier {
        let shape = SkiShape::preset(Default::default());
        let mut s = Skier::new(&shape, Default::default(), &Default::default());
        let f = rail.at(5.);
        let out = f.left * side;
        s.pelvis.pose.p = f.p + out * 0.65;
        s.feet[0].pose.p = f.p + out * 0.45 - f.up * 0.10;
        s.feet[1].pose.p = f.p + out * 0.85 - f.up * 0.10;
        s.feet[0].pose.q = DQuat::from_rotation_y(-side * end * 0.58);
        s.feet[0].spin = -f.up * side * end * 6.;
        for foot in &mut s.feet {
            foot.velocity = f.along * 16.;
        }
        s.upper.velocity = f.along * 16.;
        s.pelvis.velocity = f.along * 16.;
        s
    }

    #[test]
    fn a_leaning_cuff_only_checks_motion_into_the_side_of_the_tube() {
        let rail = tube();
        for side in [-1., 1.] {
            let f = rail.at(5.);
            let out = f.left * side;
            let pass = |lean, speed, along| {
                let mut s = passing(&rail, side, 1.);
                s.feet[0].pose.q = DQuat::from_rotation_z(side * lean);
                s.feet[0].spin = DVec3::ZERO;
                let v = f.along * 16. - out * speed;
                s.upper.velocity = v;
                s.pelvis.velocity = v;
                for (foot, gap) in s.feet.iter_mut().zip([0.37, 0.72]) {
                    foot.pose.p = rail.at(along).p + out * gap - f.up * 0.35;
                    foot.velocity = v;
                }
                let mut g = Grind::default();
                g.bump(&mut s, core::slice::from_ref(&rail), 0..1, TICK);
                assert_eq!(g.mode, Mode::Free);
                assert!(!g.touching() && g.moment.is_none());
                g
            };
            let graze = pass(0.62, 2., 5.);
            assert_eq!(graze.blow, 2.);
            assert!(graze.pull.dot(out) > 0. && graze.pull.length() <= graze.tune.fend[2]);
            assert_eq!(graze.pull.dot(f.along), 0.);
            assert_eq!(graze.pull.dot(f.up), 0.);
            for miss in [pass(0., 2., 5.), pass(0.62, -2., 5.), pass(0.62, 2., 12.5)] {
                assert_eq!((miss.pull, miss.blow), (DVec3::ZERO, 0.));
            }
        }
    }

    #[test]
    fn the_side_catches_a_swinging_ski_without_starting_a_grind() {
        let rail = tube();
        for side in [-1., 1.] {
            for end in [-1., 1.] {
                let mut s = passing(&rail, side, end);
                let mut g = Grind::default();
                let previous = s.feet;
                let v = s.velocity();
                g.bump(&mut s, core::slice::from_ref(&rail), 0..1, TICK);
                assert!(s.feet[0].kinetic() < previous[0].kinetic(), "{side} {end}");
                assert!(s.feet[0].spin.y.abs() < previous[0].spin.y.abs());
                assert_eq!(s.feet[1], previous[1]);
                assert!(g.pull.x * side > 0. && g.pull.dot(v).abs() < 1e-8);
                assert!(g.pull.length() <= g.tune.most_up * G + 1e-9);
                assert_eq!(g.mode, Mode::Free);
                assert!(!g.touching() && g.moment.is_none());
            }
        }
    }

    #[test]
    fn no_side_push_for_clear_skis_or_a_ski_drawing_away() {
        let rail = tube();
        let mut clear = passing(&rail, 1., 1.);
        clear.feet[0].pose.q = DQuat::IDENTITY;
        let mut away = passing(&rail, 1., 1.);
        away.feet[0].spin *= -1.;
        let mut high = passing(&rail, 1., 1.);
        high.feet[0].pose.p.y += 0.22;
        for mut skier in [clear, away, high] {
            let mut g = Grind::default();
            let before = skier.feet;
            g.bump(&mut skier, core::slice::from_ref(&rail), 0..1, TICK);
            assert_eq!(before, skier.feet);
            assert_eq!(g.pull, DVec3::ZERO);
        }
    }

    #[test]
    fn contact_ends_at_the_steel_even_when_the_boot_is_beyond_it() {
        let rail = tube();
        for end in [-1., 1.] {
            for (gap, reaches) in [(0.35, true), (1.4, false)] {
                let mut s = passing(&rail, 1., end);
                let at = if end > 0. { -gap } else { rail.length() + gap };
                let offset = rail.at(at).p - rail.at(5.).p;
                s.pelvis.pose.p += offset;
                for f in &mut s.feet {
                    f.pose.p += offset;
                }
                let before = s.feet;
                Grind::default().bump(&mut s, core::slice::from_ref(&rail), 0..1, TICK);
                assert_eq!(s.feet != before, reaches, "{end} {gap}");
            }
        }
    }

    #[test]
    fn aiming_for_the_next_rail_does_not_erase_the_previous_one() {
        let rail = tube();
        let mut s = passing(&rail, 1., 1.);
        let mut g = Grind {
            mode: Mode::Aim,
            rail: 1,
            ..Grind::default()
        };
        let before = s.feet;
        g.bump(&mut s, core::slice::from_ref(&rail), 0..1, TICK);
        assert_ne!(s.feet[0], before[0]);
        assert_eq!(g.rail, 1);
        assert_eq!(g.mode, Mode::Aim);
    }

    #[test]
    fn an_embedded_tip_at_rest_moves_gently_out_of_the_bar() {
        let rail = tube();
        let mut s = passing(&rail, 1., 1.);
        s.feet[0].spin = DVec3::ZERO;
        s.upper.velocity = DVec3::ZERO;
        s.pelvis.velocity = DVec3::ZERO;
        for foot in &mut s.feet {
            foot.velocity = DVec3::ZERO;
        }
        let (hit, normal, ..) = brush(&rail, &s.feet[0], &s.skis[0], 5., 1.).unwrap();
        let mut g = Grind::default();
        g.bump(&mut s, core::slice::from_ref(&rail), 0..1, TICK);
        let speed = s.feet[0].velocity_at(hit).dot(normal);
        assert!(speed > 0. && speed < 0.21, "{speed}");
        assert!(g.pull.length() < 1e-8);
    }
}
