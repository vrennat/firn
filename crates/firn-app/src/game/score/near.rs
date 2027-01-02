//! A pass crosses the skier's side, not just the edge of a search circle.
use super::*;
use firn_sim::terrain::{ObstacleKind, Terrain};
use firn_world::{
    World,
    scenery::{Model, Solid},
};
use glam::{DVec3, Vec3Swizzles};
use std::collections::{BTreeSet, VecDeque};

const SPEED: f64 = 30. * 0.44704;
const GAP: f64 = 1.22;
const SAMPLE: u64 = 20;
const CLEAR: u64 = 1_000;
const ROW: u64 = 650;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialOrd, PartialEq)]
enum Target {
    Fixed(u64, u64),
    Rider(usize),
}

#[derive(Clone, Debug, Default)]
pub(super) struct Passes {
    before: Option<DVec3>,
    riders: Vec<(usize, u64, DVec3)>,
    seen: BTreeSet<Target>,
    waiting: VecDeque<(u64, u64)>,
    blocked_until: u64,
    row: Option<(u64, u32)>,
}

// Project the jacket and both edges (including tips and tails while
// skidding) on the side the object passes. Keep their heights distinct.
fn outline(s: &Snapshot, mut point: impl FnMut(DVec3, f64)) {
    point(s.pelvis.p, 0.23);
    point(s.upper.p, 0.28);
    for ski in &s.skis {
        if ski.attached {
            for node in [
                &ski.nodes[0],
                &ski.nodes[ski.nodes.len() / 2],
                &ski.nodes[ski.nodes.len() - 1],
            ] {
                point(ski.pose.point(DVec3::new(0., node.height, node.s)), 0.06);
            }
        }
    }
}

impl Passes {
    pub(super) fn fall(&mut self) {
        self.before = None;
        self.riders.clear();
        self.waiting.clear();
        self.row = None;
    }

    fn pass(&mut self, tick: u64, id: Target, gap: f64, speed: f64) {
        if tick < self.blocked_until
            || !(gap > 0. && gap <= GAP && speed > SPEED)
            || !self.seen.insert(id)
        {
            return;
        }
        let base = 40. + 60. * (1. - gap / GAP) + 3. * (speed.min(55.) - SPEED);
        self.waiting.push_back((tick, base.round() as u64));
    }

    pub(super) fn step(
        &mut self,
        s: &Snapshot,
        world: Option<&World>,
        on_snow: bool,
    ) -> Option<(u64, u64)> {
        // A leading ski can touch before the hips pass, a tail just after.
        if s.events.iter().any(|e| {
            matches!(
                e,
                SimEvent::ObstacleHit { .. }
                    | SimEvent::BodyImpact { .. }
                    | SimEvent::RailOn { .. }
            )
        }) {
            self.blocked_until = s.tick + 150;
            self.waiting.retain(|&(t, _)| t + 150 < s.tick);
        }
        if !on_snow || s.velocity.length_squared() <= SPEED * SPEED {
            self.before = None;
            self.riders.clear();
        } else if s.tick.is_multiple_of(SAMPLE)
            && let Some(w) = world
        {
            self.scenery(s, w);
        }
        let &(t, base) = self.waiting.front()?;
        if s.tick <= t + CLEAR {
            return None;
        }
        self.waiting.pop_front();
        Some((t, base))
    }

    fn scenery(&mut self, s: &Snapshot, w: &World) {
        self.sweep(s, |here, post| {
            w.forest(here.x, here.z, 4., &mut |o| {
                let height = match o.kind {
                    ObstacleKind::Tree => o.height,
                    ObstacleKind::Rock if o.variant % 3 == 1 => 0.35 * o.radius,
                    ObstacleKind::Rock => 0.,
                };
                post(o.position, height, o.radius);
            });
            // Scenery's general obstacle list also contains walls, windows
            // and furniture. Count only upright trees and towers here.
            w.things(here.x, here.z, 4., &mut |thing| {
                if matches!(
                    thing.model,
                    Model::GondolaTower
                        | Model::Mast
                        | Model::OldPine
                        | Model::Birch
                        | Model::Snag
                        | Model::Dwarf
                ) && !(thing.model == Model::Dwarf && thing.size < 2.)
                    && let [Solid::Post(_, _, r, h), ..] = thing.model.solids()
                {
                    post(thing.position, h * thing.size, r * thing.size);
                }
            });
            for rail in w.rails() {
                let (centre, r) = rail.ball();
                if centre.distance_squared(here) > (r + 4.).powi(2) {
                    continue;
                }
                rail.supports(|head, foot, w, d| {
                    // Only upright posts actually painted under the rail, never the deck or braces.
                    if head.y > foot.y
                        && head.xz() == foot.xz()
                        && (foot - here).xz().length_squared() < 16.
                    {
                        post(foot, head.y - foot.y, 0.5 * w.max(d));
                    }
                });
            }
        });
    }

    fn sweep(&mut self, s: &Snapshot, visit: impl FnOnce(DVec3, &mut dyn FnMut(DVec3, f64, f64))) {
        let here = s.com;
        let Some(old) = self.before.replace(here) else {
            return;
        };
        let by = (here - old).xz();
        let distance = by.length();
        if !(0.01..2.).contains(&distance) {
            return;
        }
        let way = by / distance;
        let speed = s.velocity.length();
        let mut post = |p: DVec3, height: f64, radius: f64| {
            let d = (p - old).xz();
            let along = d.dot(way);
            if along <= 0. || along > distance {
                return;
            }
            let across = way.perp_dot(d);
            if across.abs() <= radius {
                return;
            }
            let mut gap = f64::INFINITY;
            outline(s, |q, r| {
                let side = way.perp_dot((p - q).xz()) * across.signum();
                let dy = q.y - q.y.clamp(p.y, p.y + height);
                let edge = side.max(0.).hypot(dy) - radius - r;
                gap = gap.min(edge);
            });
            self.pass(
                s.tick,
                Target::Fixed(p.x.to_bits(), p.z.to_bits()),
                gap,
                speed,
            );
        };
        visit(here, &mut post);
    }

    fn rider(&mut self, s: &Snapshot, id: usize, other: &Snapshot) {
        let d = other.com - s.com;
        let relative = s.velocity - other.velocity;
        if d.length_squared() > 100. || relative.length_squared() <= SPEED * SPEED {
            return;
        }
        let sample = (id, s.tick, d);
        let Some(old) = self.riders.iter_mut().find(|r| r.0 == id) else {
            self.riders.push(sample);
            return;
        };
        let (_, then, from) = std::mem::replace(old, sample);
        let ticks = s.tick.saturating_sub(then);
        if !(1..100).contains(&ticks)
            || (from - d - relative * (ticks as f64 * TICK)).length_squared() > 0.45 * 0.45
        {
            return;
        }
        let way = relative.xz().normalize_or_zero();
        if from.xz().dot(way) <= 0. || d.xz().dot(way) > 0. {
            return;
        }
        let across = way.perp_dot(d.xz());
        if across.abs() < 0.56 {
            return;
        }
        let side = across.signum();
        let mut gap = f64::INFINITY;
        outline(s, |p, r| {
            outline(other, |q, r2| {
                let across = way.perp_dot((q - p).xz()) * side;
                gap = gap.min(across.max(0.).hypot(q.y - p.y) - r - r2);
            })
        });
        self.pass(s.tick, Target::Rider(id), gap, relative.length());
    }
}

impl Score {
    pub(crate) fn passing<'a>(
        &mut self,
        s: &Snapshot,
        others: impl Iterator<Item = (usize, (f64, &'a Snapshot))>,
    ) {
        if s.mode != SkierMode::Skiing
            || s.grind.on
            || s.velocity.length_squared() <= SPEED * SPEED
            || !s.skis.iter().any(|ski| ski.attached && ski.load > 20.)
        {
            self.passes.riders.clear();
            return;
        }
        for (id, (visible, other)) in others {
            if visible >= 0.75 {
                self.passes.rider(s, id, other);
            }
        }
        self.passes.riders.retain(|r| r.1 == s.tick);
    }

    pub(super) fn near_miss(&mut self, s: &Snapshot, world: Option<&World>, on_snow: bool) {
        let Some((at, base)) = self.passes.step(s, world, on_snow) else {
            return;
        };
        if self.history[0] == Some(Move::NearMiss)
            && self.links > 0
            && let Some((last, count)) = self.passes.row
            && at <= last + ROW
            && let Some((name, total)) = &mut self.last
        {
            // Extend the same link. Tight rows give a small bonus per trunk
            // without racing through all five multiplier steps.
            let gain = (base * u64::from(self.multiplier) / 4).min(MAX_COMBO - self.pending);
            self.pending += gain;
            self.pending_technique += gain;
            *total += gain;
            *name = format!("Near miss ×{}", count + 1);
            self.passes.row = Some((at, count + 1));
            self.clock = COMBO_TICKS;
            self.remaining = 1.;
        } else {
            self.award(Move::NearMiss, base);
            self.passes.row = Some((at, 1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn riding(tick: u64, x: f64, z: f64, speed: f64) -> Snapshot {
        let mut s = Snapshot {
            tick,
            com: DVec3::new(x, 1., z),
            velocity: DVec3::Z * speed,
            ..Snapshot::default()
        };
        s.upper.p = s.com + DVec3::Y * 0.35;
        s.pelvis.p = s.com;
        for (i, ski) in s.skis.iter_mut().enumerate() {
            ski.attached = true;
            ski.load = 400.;
            ski.pose.p = DVec3::new(x + if i == 0 { -0.18 } else { 0.18 }, 0., z);
            ski.nodes[0].s = -0.8;
            ski.nodes[16].s = 1.;
        }
        s
    }

    fn past(score: &mut Score, t: u64, x: f64, speed: f64) {
        let p = DVec3::X * x;
        score.passes.before = Some(DVec3::new(0., 1., -0.2));
        score
            .passes
            .sweep(&riding(t, 0., 0.2, speed), |_, post| post(p, 8., 0.25));
    }

    #[test]
    fn near_miss_is_a_pass_at_speed_clear_of_both_jacket_and_skis() {
        let points = |x, speed| {
            let mut score = Score::default();
            past(&mut score, 20, x, speed);
            score.tick(&riding(1021, 0., 20., speed));
            score.pending
        };
        let close = points(0.6, 18.);
        assert!(close > points(1.74, 18.) && points(1.74, 18.) > 0);
        assert!(points(0.6, 30.) > close);
        assert_eq!(points(-0.6, 18.), close);
        for (x, v) in [(0.52, 18.), (1.76, 18.), (0.8, 13.4)] {
            assert_eq!(points(x, v), 0);
        }
        let mut s = riding(20, 0., 0.2, 18.);
        s.skis[0].pose.p.x = -0.8;
        let mut p = Passes {
            before: Some(DVec3::new(0., 1., -0.2)),
            ..Passes::default()
        };
        p.sweep(&s, |_, post| {
            post(DVec3::new(-1., 0., 0.), 8., 0.25);
            post(DVec3::new(1., 0., 0.3), 8., 0.25);
            post(DVec3::new(1., 5., 0.), 8., 0.25);
        });
        assert!(p.waiting.is_empty());
        p.before = Some(DVec3::new(0., 1., -0.2));
        p.sweep(&s, |_, post| post(DVec3::new(-2., 0., 0.), 0., 0.25));
        assert_eq!(p.waiting.len(), 1);
    }

    #[test]
    fn a_row_grows_as_one_link_and_each_target_counts_once_until_restart() {
        let mut score = Score::default();
        score.award(Move::Carve, 100);
        past(&mut score, 20, 1., 18.);
        past(&mut score, 240, -1., 20.);
        score.tick(&riding(1020, 0., 20., 18.));
        assert_eq!(score.pending, 100);
        score.tick(&riding(1021, 0., 20., 18.));
        let first = score.pending;
        assert!(first > 100);
        score.tick(&riding(1241, 0., 24., 18.));
        assert!(score.pending > first);
        assert_eq!((score.links, score.multiplier), (2, 2));
        assert_eq!(score.last.as_ref().unwrap().0, "Near miss ×2");
        past(&mut score, 1800, 1., 30.);
        past(&mut score, 1900, 1.3, 30.);
        score.tick(&riding(2901, 0., 50., 18.));
        assert_eq!(score.links, 3);
        score.bank();
        assert_eq!(score.banked, score.technique);
        let mut restart = riding(3100, 0., 0., 0.);
        restart.events.push(SimEvent::Restart);
        score.tick(&restart);
        past(&mut score, 3200, 1., 30.);
        score.tick(&riding(4201, 0., 20., 30.));
        assert_eq!(score.links, 1);
    }

    #[test]
    fn contact_and_falling_during_the_first_second_cancel_the_pass() {
        for (time, event) in [
            (1020, SimEvent::Crash { energy: 200. }),
            (
                130,
                SimEvent::BodyImpact {
                    position: DVec3::ZERO,
                    speed: 3.,
                },
            ),
            (
                100,
                SimEvent::ObstacleHit {
                    position: DVec3::ZERO,
                    speed: 1.,
                    rock: false,
                },
            ),
        ] {
            let mut score = Score::default();
            past(&mut score, 20, 1., 18.);
            let mut s = riding(time, 0., 2., 18.);
            s.events.push(event);
            score.tick(&s);
            score.tick(&riding(1021, 0., 20., 18.));
            assert_eq!((score.links, score.pending, score.banked), (0, 0, 0));
        }
    }

    #[test]
    fn a_skier_must_pass_beside_us_with_real_relative_speed() {
        let cross = |v: f64, x: f64, mode, loaded: bool, grind, fade| {
            let mut score = Score::default();
            for (t, d) in [(100, -0.01), (120, 0.01)] {
                let mut s = riding(t, 0., 20. * d, 20.);
                s.mode = mode;
                s.grind.on = grind;
                if !loaded {
                    for ski in &mut s.skis {
                        ski.load = 0.;
                    }
                }
                let other = riding(t, x, v * d, v);
                score.passing(&s, std::iter::once((7, (fade, &other))));
            }
            score.tick(&riding(1121, 0., 22., 20.));
            score.pending
        };
        let snow = SkierMode::Skiing;
        let good = cross(0., 1., snow, true, false, 1.);
        assert!(good > 0);
        assert!(cross(-10., 1., snow, true, false, 1.) > good);
        for n in [
            cross(19., 1., snow, true, false, 1.),
            cross(0., 0.4, snow, true, false, 1.),
            cross(0., 1., SkierMode::Airborne, true, false, 1.),
            cross(0., 1., snow, false, false, 1.),
            cross(0., 1., snow, true, true, 1.),
            cross(0., 1., snow, true, false, 0.),
        ] {
            assert_eq!(n, 0);
        }
    }
}
