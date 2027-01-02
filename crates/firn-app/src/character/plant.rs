//! A pole swings forward, touches down, then rolls back out as the
//! skier passes the mark. Only the contact phase pins a world point.
use super::CharacterTuning;
use firn_sim::math::smoothstep;
use glam::{DQuat, DVec3};

const REACH: f64 = 0.12;

/// How a pole is held between plants.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Hold {
    /// World direction at the previous picture, even across a change of grip.
    pub previous: Option<DVec3>,
    /// Where it hangs when nothing touches the snow.
    pub trail: DVec3,
    /// Clearance of the tip, m.
    pub lift: f64,
    /// Share of the way from there to dragging in the snow, 0 to 1.
    pub drag: f64,
    /// Which way the dragged tip lies from the hand.
    pub beside: DVec3,
    /// How much of the get-up is still in the shoulders.
    pub rising: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) enum Plant {
    #[default]
    Free,
    Reach(f64),
    Contact {
        time: f64,
        tip: DVec3,
        dir: DVec3,
        slide: f64,
    },
    Release {
        time: f64,
        dir: DVec3,
        slide: f64,
    },
}

impl Plant {
    #[cfg(test)]
    pub fn tip(self) -> Option<DVec3> {
        match self {
            Self::Contact { tip, .. } => Some(tip),
            _ => None,
        }
    }

    pub fn flick(self) -> f64 {
        match self {
            Self::Free => 0.,
            Self::Reach(t) => smoothstep(0., REACH, t),
            Self::Contact { .. } => 1.,
            Self::Release { time, .. } => 1. - smoothstep(0., 0.16, time),
        }
    }

    pub fn swing(
        &mut self,
        grip: DVec3,
        hold: Hold,
        normal: DVec3,
        out: DVec3,
        length: f64,
        ground: &dyn Fn(f64, f64) -> f64,
        tuning: &CharacterTuning,
        dt: f64,
    ) -> (DVec3, DVec3) {
        let trail = if hold.drag > 0. {
            let low = touch(grip, normal, hold.beside, length, ground);
            hold.trail.lerp(low, hold.drag).normalize_or(hold.trail)
        } else {
            hold.trail
        };
        let (dir, slide) = match *self {
            Self::Free => (trail, 0.),
            Self::Reach(t) => {
                let high = touch(grip, normal, out, length, ground);
                let tip = grip + high * length;
                let t = t + dt;
                let short = hold
                    .previous
                    .is_some_and(|last| last.angle_between(high) > SWING * dt);
                if t < REACH || short && t < tuning.pole_plant_lead_secs {
                    *self = Self::Reach(t);
                } else if !short && (tip.y - ground(tip.x, tip.z)).abs() < 0.0001 {
                    *self = Self::Contact {
                        time: 0.,
                        tip,
                        dir: high,
                        slide: 0.,
                    };
                } else {
                    *self = Self::Release {
                        time: 0.,
                        dir: high,
                        slide: 0.,
                    };
                }
                (
                    trail
                        .lerp(high, smoothstep(0., REACH, t))
                        .normalize_or(trail),
                    0.,
                )
            }
            Self::Contact {
                time,
                tip,
                dir,
                slide,
            } => {
                let delta = tip - grip;
                let shift = delta.length() - length;
                // Let the 15 cm handle slide a few cm inside the glove.
                // At speed the skier can outrun a plant well before timeout.
                if time + dt < tuning.pole_plant_hold_secs
                    && (-0.05..=0.035).contains(&shift)
                    // A transverse pass can outrun the wrist without
                    // leaving the handle. Let go of the print then too.
                    && dir.angle_between(delta) <= 14. * dt
                {
                    let axis = delta.normalize();
                    *self = Self::Contact {
                        time: time + dt,
                        tip,
                        dir: axis,
                        slide: shift,
                    };
                    return (grip + axis * shift, axis);
                }
                *self = Self::Release {
                    time: 0.,
                    dir,
                    slide,
                };
                (dir, slide)
            }
            Self::Release { time, dir, slide } => {
                let time = time + dt;
                let duration = tuning.pole_plant_release_secs.max(0.01);
                let u = smoothstep(0., duration, time);
                *self = if time >= duration {
                    Self::Free
                } else {
                    Self::Release { time, dir, slide }
                };
                (dir.lerp(trail, u).normalize_or(trail), slide * (1. - u))
            }
        };
        let lift = hold.lift * (1. - hold.drag) * (1. - self.flick());
        let dir = hold.previous.map_or(dir, |old| {
            // A recovering wrist guides the basket back into its trail.
            // The simulation hands back the controls in one tick and can
            // reverse the desired direction while the hand is still low.
            let mut limit = SWING * dt;
            if hold.rising > 0. {
                let follow = 1. - (-10. * dt / hold.rising).exp();
                limit = ((SWING - 6. * hold.rising) * dt).min(old.angle_between(dir) * follow);
            }
            sweep(old, dir, limit)
        });
        let dir = clear_snow(grip, dir, normal, length + slide, &|x, z| {
            ground(x, z) + lift
        });
        // When the skier lands upside down the ski normal can turn
        // through half a circle. Let a spike dip into the snow until
        // the wrist catches up rather than throwing it over the head.
        let dir = if matches!(self, Self::Contact { .. }) {
            dir
        } else {
            hold.previous.map_or(dir, |old| sweep(old, dir, 14. * dt))
        };
        (grip + dir * slide, dir)
    }
}

/// A wrist can flick a pole across a right angle in about a fifth of a
/// second. Apply that limit after the hand, the shoulder and the plant
/// have all had their say. A fixed tip and the snow still take precedence.
pub(super) const SWING: f64 = 9.0;

/// During a get-up a low hand can sweep the shaft through almost half a
/// turn. Turn the basket around the hand on the snow. A three-dimensional
/// blend between opposite grips can instead lift it right over the head.
pub(super) fn brace(
    grip: DVec3,
    last: DVec3,
    swing: &mut f64,
    away: DVec3,
    length: f64,
    ground: &dyn Fn(f64, f64) -> f64,
    rise: f64,
    dt: f64,
) -> DVec3 {
    // A ski can still be inverted or detached. Read the slope under the glove.
    let h = |x, z| ground(grip.x + x, grip.z + z);
    let up = DVec3::new(h(-0.13, 0.) - h(0.13, 0.), 0.26, h(0., -0.13) - h(0., 0.13)).normalize();
    let tangent = |v: DVec3| v.reject_from(up);
    let from = tangent(last).normalize_or(up.any_orthonormal_vector());
    let to = tangent(away).normalize_or(from);
    let yaw = up.dot(from.cross(to)).atan2(from.dot(to));
    // The target can sweep around behind a glove, through the seam at
    // half a turn. Brake the old swing before starting the opposite one.
    let rate = 2.5 + 2.3 * smoothstep(0.22, 0.74, rise) - 1.8 * smoothstep(0.78, 1., rise);
    let wanted = (14. * yaw).clamp(-rate, rate);
    let change = (wanted - *swing) * (1. - (-34. * dt).exp());
    *swing += change;
    let turn = DQuat::from_axis_angle(up, wanted * dt - change / 34.);
    // At full reach the radius of the basket's path on the snow
    // collapses to a point. Keep a little angle in the wrist, then
    // lower the basket into the print as the shoulder comes down.
    let spare = length - (grip.y - ground(grip.x, grip.z)) * up.y;
    let pad = 0.09;
    let lift = if spare < -pad {
        -spare
    } else {
        (pad - spare).max(0.).powi(2) / (4. * pad)
    };
    let heading = turn * from;
    let pole = touch(grip, up, heading, length, &|x, z| {
        ground(x, z) + lift / up.y.max(0.5)
    });
    let pole = if pole.dot(up) < -0.995 {
        (-up + heading * 0.1).normalize()
    } else {
        pole
    };
    // Brake a basket coming down from overhead. Leave the turn along
    // the slope alone, and follow a rising surface immediately.
    let swung = turn * last;
    let pole = if swung.dot(up) > pole.dot(up) {
        let lower = 1. - (-24. * dt).exp() * (1. - smoothstep(0.18, 0.28, rise));
        sweep(swung, pole, swung.angle_between(pole) * lower)
    } else {
        pole
    };
    sweep(last, pole, 12. * dt)
}

pub(super) fn sweep(old: DVec3, target: DVec3, angle: f64) -> DVec3 {
    let turn = old.angle_between(target);
    if turn <= angle {
        return target;
    }
    let arc = DQuat::from_rotation_arc(old, target);
    DQuat::IDENTITY.slerp(arc, angle / turn) * old
}

/// Swings a rigid pole up from straight down toward `out` until its tip is on
/// the actual terrain.
fn touch(
    grip: DVec3,
    normal: DVec3,
    out: DVec3,
    length: f64,
    ground: &dyn Fn(f64, f64) -> f64,
) -> DVec3 {
    let mut low = -normal;
    let mut high = (out + normal * 0.4).normalize_or(normal);
    for _ in 0..18 {
        let mid = (low + high).normalize_or(normal);
        let p = grip + mid * length;
        if p.y < ground(p.x, p.z) {
            low = mid;
        } else {
            high = mid;
        }
    }
    high
}

pub(super) fn clear_snow(
    grip: DVec3,
    dir: DVec3,
    normal: DVec3,
    length: f64,
    ground: &dyn Fn(f64, f64) -> f64,
) -> DVec3 {
    let buried = |axis: DVec3| {
        let tip = grip + length * axis;
        tip.y < ground(tip.x, tip.z)
    };
    if !buried(dir) {
        return dir;
    }
    let mut low = dir;
    // Above a curved wall, going vertically up can put the basket
    // outside the pipe. Lift away from the surface along its normal.
    let up = if normal.y > 0. && !buried(normal) {
        normal
    } else {
        DVec3::Y
    };
    let along = dir.reject_from(up).normalize_or(DVec3::NEG_Z);
    let mut high = (along + up * 0.4).normalize_or(up);
    if buried(high) {
        high = up;
    }
    for _ in 0..12 {
        let mid = (low + high).normalize_or(up);
        if buried(mid) {
            low = mid;
        } else {
            high = mid;
        }
    }
    high
}

#[test]
fn braced_pole_sweeps_the_slope_when_the_grip_reverses() {
    let up = DVec3::new(0., 1., 0.5).normalize();
    let ground = |_: f64, z: f64| -0.5 * z;
    let grip = up * 0.37;
    let length = 1.23;
    let mut dir = touch(grip, up, DVec3::X, length, &ground);
    for hz in [30., 60., 120.] {
        let dt = 1. / hz;
        let mut swing = 0.;
        for frame in 0..hz as usize {
            let rise = frame as f64 * dt;
            let new = brace(grip, dir, &mut swing, -DVec3::X, length, &ground, rise, dt);
            let tip = grip + length * new;
            assert!((tip.y - ground(tip.x, tip.z)).abs() < 0.001);
            assert!(dir.angle_between(new) <= 12. * dt + 1e-6);
            dir = new;
        }
        assert!(dir.x < -0.9);
        dir = touch(grip, up, DVec3::X, length, &ground);
    }
}

#[test]
fn the_basket_keeps_its_heading_as_the_glove_comes_into_reach() {
    let length = 1.2;
    let dt = 1. / 60.;
    let mut rate = 0.;
    let mut last = DVec3::new(0.1, -1., 0.).normalize();
    let mut step = DVec3::ZERO;
    for frame in -3..=8 {
        let grip = DVec3::Y * (length - f64::from(frame) * 0.045);
        let dir = brace(grip, last, &mut rate, DVec3::X, length, &|_, _| 0., 0.4, dt);
        let next = length * (dir - last);
        let tip = grip + dir * length;
        assert!(dir.x > 0.05 && dir.z.abs() < 0.001, "{dir:?}");
        assert!(next.distance(step) < 0.13, "basket snapped at {frame}");
        if frame >= 3 {
            assert!(tip.y.abs() < 0.001, "missed the snow at {tip:?}");
        }
        last = dir;
        step = next;
    }
}

#[test]
fn the_basket_brakes_before_reversing_on_the_snow() {
    let grip = DVec3::Y * 0.4;
    let ground = |_: f64, _: f64| 0.;
    let length = 1.2;
    for hz in [30., 60., 120.] {
        let mut dir = touch(grip, DVec3::Y, DVec3::X, length, &ground);
        let mut swing = 0.;
        let mut turn = |dir: DVec3, sign: f64| {
            let across = DVec3::Y.cross(dir) * sign;
            brace(
                grip,
                dir,
                &mut swing,
                across,
                length,
                &ground,
                0.75,
                1. / hz,
            )
        };
        for _ in 0..(hz / 6.) as usize {
            dir = turn(dir, 1.);
        }
        let next = turn(dir, -1.);
        assert!(dir.cross(next).y > 0., "instant reversal at {hz} Hz");
        dir = next;
        for _ in 0..(hz / 10.) as usize {
            dir = turn(dir, -1.);
        }
        assert!(dir.cross(turn(dir, -1.)).y < 0.);
    }
}

#[test]
fn a_transverse_pass_can_outrun_a_plant_without_stretching_the_arm() {
    let old = -DVec3::Y;
    let mut plant = Plant::Contact {
        time: 0.,
        tip: DVec3::ZERO,
        dir: old,
        slide: 0.,
    };
    let grip = DQuat::from_rotation_x(0.4) * DVec3::Y;
    let (_, axis) = plant.swing(
        grip,
        Hold {
            previous: Some(old),
            trail: old,
            ..Default::default()
        },
        DVec3::Y,
        DVec3::X,
        1.,
        &|_, _| 0.,
        &CharacterTuning::default(),
        1. / 60.,
    );
    assert!(plant.tip().is_none());
    assert!(axis.angle_between(old) <= 14. / 60. + 1e-6);
}
