//! When to jump and when the snow comes back. On a line across the lip, and then on
//! one across the landing, two lights run in from both ends. They meet when the
//! skis get there. This only reads the flight, nothing here changes how it ends.
use super::{Line, smooth};
use crate::rhythm::Stage;
use firn_sim::{math::G, snapshot::SkierMode, terrain::Terrain};
use glam::{DVec2, DVec3, Vec3Swizzles, Vec4};

/// How long before the lip its line begins to show, s.
const AHEAD: f64 = 1.7;
/// Shorter flights than this get no line, unless they are off a built jump, s.
const WORTH: f64 = 0.7;
/// Time off the snow that is a flight and not chatter, s.
const OFF: f64 = 0.06;
/// Half the length of both lines, m.
const HALF: f64 = 8.5;
/// What the air takes off the speed, per metre flown.
const DRAG: f64 = 0.0025;
/// How far off the landing typically still is, in metres per second left.
const VAGUE: f64 = 1.5;
/// Fastest a line moves over the snow, m/s.
const SLIDE: f64 = 16.;

/// Middle on the snow (xz), seconds left and strength, then half the length
/// and how unsure the place is, m.
pub(super) type Sign = [Vec4; 2];

#[derive(Clone, Copy)]
struct Mark {
    at: DVec2,
    /// Song time at which the lights meet.
    meet: f64,
    /// How far off the place may be, m.
    unsure: f64,
    /// Song time of its first and, once it is over, last moment.
    since: f64,
    done: Option<f64>,
}

impl Mark {
    fn sign(&self, now: f64) -> Sign {
        let over = self.done.map_or(0., |t| ((now - t) / 0.35) as f32);
        let strength = smooth((now - self.since) as f32 / 0.18) * (1. - smooth(over));
        let left = if self.done.is_some() {
            0.
        } else {
            self.meet - now
        };
        [
            self.at
                .as_vec2()
                .extend(left.max(0.) as f32)
                .extend(strength),
            Vec4::new(HALF as f32, self.unsure as f32, 0., 0.),
        ]
    }
}

/// Seconds until something that flies on from `at` is back on the snow, and where.
/// Over a bump it may skim the snow on the way up, which is not yet the landing.
fn touch(height: impl Fn(f64, f64) -> f64, mut at: DVec3, mut v: DVec3) -> Option<(f64, DVec2)> {
    const STEP: f64 = 1. / 30.;
    let mut gap = at.y - height(at.x, at.z);
    for i in 0..150 {
        let pull = -DVec3::Y * G - v * (DRAG * v.length());
        let next = at + v * STEP + pull * (0.5 * STEP * STEP);
        v += pull * STEP;
        let below = next.y - height(next.x, next.z);
        if below <= 0. && below < gap {
            let gap = gap.max(0.);
            let part = gap / (gap - below);
            return Some(((f64::from(i) + part) * STEP, at.lerp(next, part).xz()));
        }
        (at, gap) = (next, below);
    }
    None
}

#[derive(Default)]
pub(super) struct Signs {
    now: f64,
    lip: Option<Mark>,
    landing: Option<Mark>,
}

impl Signs {
    pub fn next(&mut self, stage: &Stage, line: &Line) -> [Sign; 2] {
        let now = line.time;
        let dt = now - self.now;
        if !(0. ..0.25).contains(&dt) {
            *self = Self::default();
        }
        self.now = now;
        let s = &stage.snap;
        let foot = (s.skis[0].pose.p + s.skis[1].pose.p) * 0.5;
        let crashed = s.mode == SkierMode::Crashed;
        self.lip(stage, foot.xz(), now, dt.clamp(0., 0.1), crashed);
        self.landing(stage, foot, now, dt.clamp(0., 0.1), crashed);
        for mark in [&mut self.lip, &mut self.landing] {
            mark.take_if(|m| m.done.is_some_and(|t| now - t > 0.35));
        }
        [self.lip, self.landing].map(|m| m.map_or([Vec4::ZERO; 2], |m| m.sign(now)))
    }

    fn lip(&mut self, stage: &Stage, foot: DVec2, now: f64, dt: f64, crashed: bool) {
        let v = stage.snap.velocity;
        let next = stage.hill.flights.iter().find(|f| f.lip >= foot.y);
        let coming = next.and_then(|f| {
            let left = (f.lip - foot.y) / v.z.max(5.);
            let on = left < AHEAD && !crashed && f.kicker(foot.x + v.x * left) > 0.3;
            // Where this skier will cross it, as far as the jump is wide.
            let middle = f.near(foot.x);
            let x = (foot.x + v.x * left).clamp(middle - 11., middle + 11.);
            on.then(|| (DVec2::new(x, f.lip), now + left))
        });
        match (coming, &mut self.lip) {
            (Some((at, meet)), Some(mark)) if mark.at.y == at.y => {
                let way = (at.x - mark.at.x) * (1. - (-6. * dt).exp());
                mark.at.x += way.clamp(-SLIDE * dt, SLIDE * dt);
                mark.meet = meet;
                mark.done = None;
            }
            (Some((at, meet)), lip) => {
                *lip = Some(Mark {
                    at,
                    meet,
                    unsure: 0.,
                    since: now,
                    done: None,
                });
            }
            (None, Some(mark)) => {
                mark.done.get_or_insert(now);
            }
            (None, None) => {}
        }
    }

    fn landing(&mut self, stage: &Stage, foot: DVec3, now: f64, dt: f64, crashed: bool) {
        let s = &stage.snap;
        let flight = stage.ride.sim().map(|sim| sim.skier.control.flight);
        let goal = flight
            .filter(|f| s.mode == SkierMode::Airborne && !crashed && f.air > OFF)
            .and_then(|f| {
                Some((
                    f.air,
                    touch(|x, z| stage.hill.height(x, z), foot, s.velocity)?,
                ))
            });
        let Some((air, (left, at))) = goal else {
            if let Some(mark) = &mut self.landing {
                mark.done.get_or_insert(now);
            }
            return;
        };
        if let Some(mark) = self.landing.as_mut().filter(|m| m.done.is_none()) {
            let way = at - mark.at;
            let step = (way * (1. - (-9. * dt).exp())).clamp_length_max(SLIDE * dt);
            mark.at += step;
            mark.meet += (now + left - mark.meet) * (1. - (-14. * dt).exp());
            // Crisp only once the forecast has stopped moving and little is left of it.
            let unsure = (0.5 * way.length()).min(4.).max(VAGUE * left);
            mark.unsure = unsure.max(mark.unsure * (-3. * dt).exp());
        } else if air + left > WORTH {
            self.landing = Some(Mark {
                at,
                meet: now + left,
                unsure: VAGUE * left,
                since: now,
                done: None,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rhythm::{Chart, decode::Song, player::LEAD};

    /// Forty seconds with a loud hit every four, which is something to jump on.
    fn hits() -> Song {
        let mut noise = 6123_u32;
        let frames = (0..40 * 8000).map(|i| {
            noise ^= noise << 13;
            noise ^= noise >> 17;
            noise ^= noise << 5;
            let fade = (-f64::from(i % 32_000) / 900.).exp();
            let level = f64::from(noise as i32) / f64::from(i32::MAX) * (0.02 + 0.7 * fade);
            [(level * 32_000.) as i16; 2]
        });
        Song {
            rate: 8000,
            frames: frames.collect(),
        }
    }

    #[test]
    fn the_lights_meet_when_the_skis_get_there_and_the_line_never_jumps() {
        let (mut stage, mut line) = Stage::on(Chart::read(&hits()), 40., 3);
        let mut signs = Signs::default();
        let (mut lips, mut landings) = (0, 0);
        let mut before = [[Vec4::ZERO; 2]; 2];
        let mut air = 0.;
        let mut t = -LEAD;
        while t < 39. {
            t += 1. / 60.;
            stage.advance(&mut line, t, Default::default(), false);
            let now = signs.next(&stage, &line);
            let [lip, landing] = now.map(|s| s[0]);
            let [old_lip, old_landing] = before.map(|s| s[0]);
            let foot = (stage.snap.skis[0].pose.p + stage.snap.skis[1].pose.p) * 0.5;
            // Past it by now, or about to be: the last that was shown was near zero.
            if old_lip.z > 0. && lip.z == 0. && foot.z as f32 >= old_lip.y {
                assert!(old_lip.z < 0.06, "met {} s late", old_lip.z);
                lips += 1;
            }
            let airborne = stage.snap.mode == SkierMode::Airborne;
            if !airborne && air > 1. && stage.snap.mode == SkierMode::Skiing {
                let off = (old_landing.y - foot.z as f32).abs();
                assert!(old_landing.z < 0.08, "met {} s late", old_landing.z);
                assert!(off < 3., "{off} m off");
                landings += 1;
            }
            air = if airborne { air + 1. / 60. } else { 0. };
            if old_landing.z > 0. && landing.z > 0. {
                let way = landing.truncate().truncate() - old_landing.truncate().truncate();
                assert!(way.length() < 1.1 * SLIDE as f32 / 60., "jumped {way}");
            }
            before = now;
        }
        assert!(
            lips >= 3 && landings >= 3,
            "{lips} lips, {landings} landings"
        );
    }

    #[test]
    fn a_bump_that_skims_the_snow_is_not_the_landing() {
        let (left, at) = touch(
            |_, _| 0.,
            DVec3::new(0., -0.02, 0.),
            DVec3::new(0., 5., 20.),
        )
        .unwrap();
        assert!((left - 1.02).abs() < 0.03, "{left}");
        assert!((18. ..20.5).contains(&at.y), "{at}");
    }
}
