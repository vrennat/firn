//! A pole swings forward, touches down, then rolls back out as the
//! skier passes the mark. Only the contact phase pins a world point.
use super::{CharacterTuning, animate::AnimView};
use firn_sim::math::smoothstep;
use glam::DVec3;

const REACH: f64 = 0.12;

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
        trail: DVec3,
        normal: DVec3,
        out: DVec3,
        length: f64,
        view: &AnimView<'_>,
        tuning: &CharacterTuning,
        dt: f64,
    ) -> (DVec3, DVec3) {
        let (dir, slide) = match *self {
            Self::Free => (trail, 0.),
            Self::Reach(t) => {
                // Intersect a rigid pole's sweep with the actual terrain.
                let mut low = -normal;
                let mut high = (out + normal * 0.4).normalize_or(normal);
                for _ in 0..18 {
                    let mid = (low + high).normalize_or(normal);
                    let p = grip + mid * length;
                    if p.y < (view.ground)(p.x, p.z) {
                        low = mid;
                    } else {
                        high = mid;
                    }
                }
                let tip = grip + high * length;
                let t = t + dt;
                if t < REACH {
                    *self = Self::Reach(t);
                } else if (tip.y - (view.ground)(tip.x, tip.z)).abs() < 0.0001 {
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
                if time + dt < tuning.pole_plant_hold_secs && (-0.05..=0.035).contains(&shift) {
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
        let dir = clear_snow(grip, dir, length + slide, view.ground);
        (grip + dir * slide, dir)
    }
}
fn clear_snow(grip: DVec3, dir: DVec3, length: f64, ground: &dyn Fn(f64, f64) -> f64) -> DVec3 {
    let buried = |axis: DVec3| {
        let tip = grip + length * axis;
        tip.y < ground(tip.x, tip.z)
    };
    if !buried(dir) {
        return dir;
    }
    let mut low = dir;
    let mut high = (dir.with_y(0.).normalize_or(DVec3::NEG_Z) + DVec3::Y).normalize();
    for _ in 0..9 {
        let mid = (low + high).normalize();
        if buried(mid) {
            low = mid;
        } else {
            high = mid;
        }
    }
    high
}
