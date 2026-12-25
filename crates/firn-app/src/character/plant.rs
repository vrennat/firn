//! A pole swings forward, touches down, then rolls back out as the
//! skier passes the mark. Only the contact phase pins a world point.
use super::CharacterTuning;
use firn_sim::math::smoothstep;
use glam::DVec3;

const REACH: f64 = 0.12;

/// How a pole is held between plants.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Hold {
    /// Where it hangs when nothing touches the snow.
    pub trail: DVec3,
    /// Clearance of the tip, m.
    pub lift: f64,
    /// Share of the way from there to dragging in the snow, 0 to 1.
    pub drag: f64,
    /// Which way the dragged tip lies from the hand.
    pub beside: DVec3,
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
                if t < REACH {
                    *self = Self::Reach(t);
                } else if (tip.y - ground(tip.x, tip.z)).abs() < 0.0001 {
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
        let lift = hold.lift * (1. - hold.drag) * (1. - self.flick());
        let dir = clear_snow(grip, dir, length + slide, &|x, z| ground(x, z) + lift);
        (grip + dir * slide, dir)
    }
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
