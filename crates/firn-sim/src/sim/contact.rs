//! Contact with the upright skier. The ragdoll has its own swept shapes.
use super::*;
use crate::math::closest;
use crate::terrain::{Contact, ContactKind, Obstacle, ObstacleKind};

/// The nearest point on the skier relative to the axis of the prop.
#[derive(Clone, Copy)]
struct Touch {
    delta: DVec3,
    depth: f64,
    ski: usize,
}

/// Build the ski segments only when there is something nearby.
struct Rider<'a> {
    skier: &'a Skier,
    girth: f64,
    skis: Option<[[DVec3; 5]; 2]>,
}

impl Rider<'_> {
    fn touch(
        &mut self,
        axis: [DVec3; 2],
        radius: f64,
        shape: Option<ObstacleKind>,
    ) -> Option<Touch> {
        let s = self.skier;
        let mut best = None;
        let mut check = |line: [DVec3; 2], width: f64, ski: usize| {
            // Posts have flat tops. A wide building must not grow a rounded
            // obstacle above its roof or below its foundation.
            if shape == Some(ObstacleKind::Tree)
                && (line[0].y.min(line[1].y) > axis[1].y + width
                    || line[0].y.max(line[1].y) < axis[0].y - width)
            {
                return;
            }
            let (t, u) = closest(line, axis);
            let delta = line[0].lerp(line[1], t) - axis[0].lerp(axis[1], u);
            if delta.length_squared() < (radius + width) * (radius + width) {
                let depth = 1. - delta.length() / (radius + width);
                if best.is_none_or(|b: Touch| depth > b.depth) {
                    best = Some(Touch { delta, depth, ski });
                }
            }
        };
        let hip = s.pelvis.pose.p;
        let chest = s.upper.pose.p;
        let head = s.upper.pose.point(DVec3::new(0., 0.36, 0.04));
        let width = self.girth
            * if shape == Some(ObstacleKind::Rock) {
                0.5
            } else {
                1.
            };
        check([hip, chest], width, 0);
        check([chest, head], width, 0);
        for i in 0..2 {
            check([s.feet[i].pose.p, s.hip(i)], width.min(0.12), i);
        }
        let skis = self.skis.get_or_insert_with(|| {
            core::array::from_fn(|i| {
                let ski = &s.skis[i];
                let shape = &ski.shape;
                [
                    shape.tail(),
                    -shape.rise_from_tail,
                    0.,
                    shape.rise_from_tip,
                    shape.tip(),
                ]
                .map(|z| s.feet[i].pose.point(DVec3::new(0., ski.deflection(z).0, z)))
            })
        });
        for (i, points) in skis.iter().enumerate() {
            for pair in points.windows(2) {
                check([pair[0], pair[1]], s.skis[i].shape.waist * 0.55, i);
            }
        }
        best
    }
}

#[derive(Default)]
pub(super) struct Response {
    pub fall: bool,
    pub trunk: Option<Obstacle>,
    push: DVec3,
    drag: f64,
    twist: f64,
    event: Option<(f64, SimEvent)>,
}

impl Response {
    fn report(&mut self, strength: f64, event: SimEvent) {
        if self.event.is_none_or(|(old, _)| strength > old) {
            self.event = Some((strength, event));
        }
    }

    fn solid(
        &mut self,
        t: Touch,
        v: DVec3,
        bump: f64,
        position: DVec3,
        obstacle: Option<&Obstacle>,
    ) {
        let normal = t
            .delta
            .with_y(0.)
            .normalize_or(-v.with_y(0.).normalize_or_zero());
        let into = -v.dot(normal);
        // A smooth post can be brushed at speed. Only the velocity into
        // its side needs arresting. A ski end hitting it still catches.
        let post = obstacle.is_some_and(|o| o.kind == ObstacleKind::Tree && !o.is_whole());
        let impact = if post { into } else { v.length() };
        if impact > bump {
            self.fall = true;
            return;
        }
        if into > 0. {
            let push = normal * (into + 0.25);
            if push.length_squared() > self.push.length_squared() {
                self.push = push;
            }
            self.report(
                into,
                SimEvent::ObstacleHit {
                    position,
                    speed: into,
                    rock: obstacle.is_some_and(|o| o.kind == ObstacleKind::Rock),
                },
            );
        }
    }

    fn brush(
        &mut self,
        s: &Skier,
        speed: f64,
        position: DVec3,
        depth: f64,
        event: Option<SimEvent>,
    ) {
        let rel = position - s.pelvis.pose.p;
        let d = rel.with_y(0.).length();
        let side = clamp(-rel.dot(s.pelvis.pose.left()) / fmax(d, 0.25), -1., 1.);
        let intensity = clamp(depth * clamp(speed / 14., 0.18, 1.), 0.1, 1.);
        self.drag = fmax(self.drag, depth * fmin(speed / 12., 1.5));
        self.twist += side * depth * fmin(speed / 12., 1.2);
        self.report(
            intensity,
            event.unwrap_or(SimEvent::BranchBrush {
                position,
                intensity,
                side,
            }),
        );
    }

    pub fn apply(self, s: &mut Skier, cooldown: &mut f64, events: &mut Vec<SimEvent>) {
        *cooldown = fmax(*cooldown - TICK, 0.);
        if self.push != DVec3::ZERO {
            s.upper.velocity += self.push;
            s.pelvis.velocity += self.push;
            for foot in &mut s.feet {
                foot.velocity += self.push;
            }
        }
        if self.drag > 0. {
            let damp = 1. - fmin(0.32 * self.drag * TICK, 0.015);
            s.upper.velocity *= damp;
            s.pelvis.velocity *= damp;
            s.upper.spin += DVec3::Y * (self.twist * 1.6 * TICK);
        }
        if let Some((_, event)) = self.event
            && *cooldown <= 0.
        {
            events.push(event);
            *cooldown = 0.085;
        }
    }
}

pub(super) fn collide(
    terrain: &dyn Terrain,
    s: &Skier,
    tuning: &FallTuning,
    time: f64,
) -> Response {
    let at = s.pelvis.pose.p;
    let v = s.velocity();
    let speed = v.length();
    let mut rider = Rider {
        skier: s,
        girth: tuning.girth,
        skis: None,
    };
    let mut response = Response::default();
    terrain.obstacles(at.x, at.z, 4.5, &mut |o: &Obstacle| {
        let rock = o.kind == ObstacleKind::Rock;
        let p = o.position;
        let d = (at - p).with_y(0.).length();
        if d < o.radius + 2.5 {
            let axis = o.axis();
            if let Some(hit) = rider.touch(axis, o.radius, Some(o.kind)) {
                response.solid(hit, v, tuning.bump, p, Some(o));
                if !rock && o.is_whole() && speed > 2.8 {
                    response.trunk = Some(*o);
                }
                return;
            }
        }
        // The crown tapers towards the tip, differently for each species.
        if rock || !o.is_whole() || speed <= 0.8 {
            return;
        }
        let y = s.upper.pose.p.y - p.y;
        let share = y / fmax(o.height, 0.1);
        if share > 0.04 && share < 0.98 {
            let shape = o.variant as usize % 3;
            let t = clamp((share - 0.13) / 0.845, 0., 1.);
            let whorl = 1. - 0.87 * libm::pow(t, [1.18, 0.89, 1.67][shape]);
            let outer = o.height * [0.117, 0.145, 0.093][shape] * whorl * 1.28 + 0.42;
            if d < outer {
                let span = fmax(outer - (o.radius + tuning.girth), 0.25);
                response.brush(
                    s,
                    speed,
                    p + DVec3::Y * y,
                    clamp((outer - d) / span, 0., 1.),
                    None,
                );
            }
        }
    });
    terrain.contacts(at.x, at.z, 2.5, time, &mut |c: Contact| {
        let Some(hit) = rider.touch(c.axis, c.radius, None) else {
            return;
        };
        let p = c.axis[0].midpoint(c.axis[1]);
        let event = match c.kind {
            ContactKind::Barrier => {
                response.solid(hit, v, tuning.bump, p, None);
                return;
            }
            ContactKind::Foliage => None,
            ContactKind::Crust => Some(SimEvent::CrustBreak { ski: hit.ski }),
            ContactKind::Marker => Some(SimEvent::ObstacleHit {
                position: p,
                speed: speed * 0.25,
                rock: false,
            }),
        };
        if speed > 0.05 {
            response.brush(s, speed, p, 0.3 + 0.7 * hit.depth, event);
        }
    });
    response
}
