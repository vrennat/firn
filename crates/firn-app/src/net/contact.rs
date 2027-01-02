//! A meeting is inferred from two moving bodies. Each machine decides
//! only what happens to its own skier. No force travels on the wire.
use firn_sim::{
    sim::Bump,
    snapshot::{SkierMode, Snapshot},
};
use glam::DVec3;

// A jacket at the shoulders and at the hips. Ski tips, hands and loose
// equipment can overlap without knocking the two skiers down.
const WIDTH: f64 = 0.56;

#[derive(Clone, Copy)]
pub(super) struct Body {
    centres: [DVec3; 2],
    velocity: DVec3,
    skiing: bool,
}

impl Body {
    pub(super) fn at(s: &Snapshot, lead: f64) -> Self {
        Self {
            centres: [s.upper.p, s.pelvis.p].map(|p| p + s.velocity * lead),
            velocity: s.velocity,
            skiing: s.mode == SkierMode::Skiing,
        }
    }

    fn continuous(self, before: Self, dt: f64) -> bool {
        let travel = (before.velocity + self.velocity) * (0.5 * dt);
        self.centres
            .into_iter()
            .zip(before.centres)
            .all(|(p, q)| (p - q - travel).length_squared() < 0.45 * 0.45)
    }
}

#[derive(Clone, Copy)]
struct Sample {
    tick: u64,
    start: u64,
    own: Body,
    other: Body,
}

#[derive(Default)]
pub(super) struct Crossing {
    previous: Option<Sample>,
    ready: bool,
    /// Relative velocity just before the other skier visibly yielded.
    entering: Option<(u64, DVec3)>,
}

impl Crossing {
    pub(super) fn step(&mut self, s: &Snapshot, start: u64, other: Option<Body>) -> Option<Bump> {
        let Some(other) = other.filter(|_| s.mode != SkierMode::Crashed) else {
            *self = Self::default();
            return None;
        };
        let own = Body::at(s, 0.);
        let now = Sample {
            tick: s.tick,
            start,
            own,
            other,
        };
        let previous = self.previous.replace(now);
        let clear = own.centres.iter().all(|p| {
            other
                .centres
                .iter()
                .all(|q| p.distance_squared(*q) > 0.8 * 0.8)
        });
        // A join inside somebody, restart, pause or correction cannot
        // sweep a body through the other skier. Separate before rearming.
        let Some(old) = previous.filter(|old| {
            let ticks = s.tick.saturating_sub(old.tick);
            let dt = ticks as f64 * 0.001;
            old.start == start
                // A delayed packet can leave five frames at 60 Hz
                // between samples. A tenth of a second is too old.
                && (1..100).contains(&ticks)
                && own.continuous(old.own, dt)
                && other.continuous(old.other, dt)
        }) else {
            self.ready = clear;
            self.entering = None;
            return None;
        };
        if !self.ready {
            self.ready = clear;
            return None;
        }
        let relative = old.other.velocity - old.own.velocity;
        self.approach(old, now, relative);
        let mut first = 1. + f64::EPSILON;
        let mut hit = None;
        for i in 0..2 {
            for j in 0..2 {
                // First entry into a sphere in relative coordinates.
                // Both ends of a fast crossing can be outside it.
                let from = old.own.centres[i] - old.other.centres[j];
                let by = own.centres[i] - other.centres[j] - from;
                let c = from.length_squared() - WIDTH * WIDTH;
                let b = -from.dot(by);
                let disc = b * b - by.length_squared() * c;
                if c <= 0. || b <= 0. || disc <= 0. {
                    continue;
                }
                let t = c / (b + disc.sqrt());
                if t >= first {
                    continue;
                }
                let mut n = (from + by * t).normalize_or_zero();
                if i != j && old.own.skiing && old.other.skiing {
                    // A tucked shoulder can touch a hip first. Pushing up
                    // and down lets the skis absorb the blow and the jackets
                    // pass through one another. Share it at the same height.
                    let jacket = |a: Body, b: Body| {
                        a.centres[0] - b.centres[0] + (a.centres[1] - b.centres[1])
                    };
                    let line = jacket(old.own, old.other)
                        .lerp(jacket(own, other), t)
                        .normalize_or_zero();
                    if line.dot(n) > 0.5 {
                        n = line;
                    }
                }
                let closing = self.closing(s.tick, relative, n);
                if let Some(bump) = Bump::between_skiers(n, closing) {
                    first = t;
                    hit = Some(bump);
                }
            }
        }
        if hit.is_some() {
            self.entering = None;
            self.ready = false;
        }
        hit
    }

    // For a gentle brush the other machine may apply its half several
    // poses before we reach the jacket here. A sudden loss of roughly
    // half the closing speed is consistent with that first impulse.
    fn approach(&mut self, old: Sample, now: Sample, relative: DVec3) {
        if !old.own.skiing
            || !old.other.skiing
            || !now.own.skiing
            || !now.other.skiing
            || now.own.centres[1].distance_squared(now.other.centres[1]) > 1.2 * 1.2
        {
            self.entering = None;
            return;
        }
        let change = old.other.velocity - now.other.velocity;
        let drop = relative.dot(change);
        if change.length_squared() > 0.3 * 0.3
            && drop > 0.25 * relative.length_squared()
            && drop < 0.8 * relative.length_squared()
        {
            self.entering = Some((old.tick, relative));
        }
    }

    // Keep the impact direction from the actual crossing. Only restore
    // speed to a brush that would register on its own. Even a mistaken
    // estimate must stay below the fall threshold.
    fn closing(&self, tick: u64, relative: DVec3, normal: DVec3) -> f64 {
        let speed = relative.dot(normal);
        if (0.2..4.).contains(&speed)
            && let Some((at, before)) = self.entering
            && tick.saturating_sub(at) < 400
        {
            return before.dot(normal).clamp(speed, (speed * 2.5).min(4.));
        }
        speed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn passing(x: f64, y: f64, speed: f64) -> Body {
        Body {
            centres: [DVec3::new(x, y, 0.); 2],
            velocity: DVec3::X * speed,
            skiing: true,
        }
    }

    #[test]
    fn a_fast_crossing_finds_the_first_contact_even_between_frames() {
        for (y, hit) in [(0., true), (0.5, true), (0.57, false), (2., false)] {
            let mut pair = Crossing::default();
            let mut s = Snapshot::default();
            assert_eq!(pair.step(&s, 1, Some(passing(-2., y, 50.))), None);
            s.tick = 80;
            let first = pair.step(&s, 1, Some(passing(2., y, 50.)));
            assert_eq!(first.is_some(), hit);
            if y == 0. {
                assert_eq!(first, Bump::between_skiers(DVec3::X, 50.));
            }
        }
    }

    #[test]
    fn a_brush_uses_the_speed_before_the_other_skier_gave_way() {
        let mut pair = Crossing::default();
        let mut s = Snapshot::default();
        let mut sample = |time, x, speed| {
            s.tick = time;
            pair.step(&s, 1, Some(passing(x, 0., speed)))
        };
        assert_eq!(sample(0, -0.82, 2.), None);
        assert_eq!(sample(60, -0.7, 2.), None);
        assert_eq!(sample(100, -0.62, 0.9), None);
        assert_eq!(sample(150, -0.575, 0.9), None);
        assert_eq!(sample(180, -0.548, 0.9), Bump::between_skiers(DVec3::X, 2.));
    }

    #[test]
    fn arrivals_and_corrections_do_not_sweep_through_the_player() {
        let mut pair = Crossing::default();
        let mut s = Snapshot::default();
        let mut sample = |time, start, x, speed| {
            s.tick = time;
            pair.step(&s, start, Some(passing(x, 0., speed)))
        };
        assert_eq!(sample(0, 1, -0.6, 10.), None);
        assert_eq!(sample(20, 1, -0.4, 10.), None); // first seen too close
        assert_eq!(sample(40, 1, -1.1, 10.), None);
        assert_eq!(sample(100, 2, -0.5, 10.), None); // new start
        assert_eq!(sample(120, 2, -1.5, 10.), None);
        assert_eq!(sample(220, 2, -0.5, 10.), None); // long frame
        assert_eq!(sample(240, 2, -1.5, 10.), None);
        assert_eq!(sample(250, 2, -0.5, 10.), None); // correction
        assert_eq!(sample(260, 2, -1.1, 10.), None);
        assert!(sample(320, 2, -0.5, 10.).is_some());
        assert_eq!(sample(340, 2, -0.6, 10.), None);
        assert_eq!(sample(360, 2, -0.4, 10.), None); // same contact
        assert_eq!(sample(380, 2, -1.1, 10.), None);
        assert!(sample(440, 2, -0.5, 10.).is_some());
    }
}
