//! Short, ballistic chips of light. Rail contact sheds amber, a linked
//! landing kicks up ice. Emission follows the loaded skis and music time.
use super::{Line, Move, Snapshot, Vec4, VecDeque};
use firn_sim::{math::Pcg32, snapshot::SkierMode};
use glam::DVec3;

pub(super) const COUNT: usize = 128;

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Shard {
    at: Vec4,
    velocity: Vec4,
}

#[derive(Default)]
pub(super) struct Spray {
    chips: VecDeque<Shard>,
    left: f32,
    last: Option<f64>,
    on_box: bool,
}

impl Spray {
    pub fn tick(&mut self, dt: f32, line: &Line, s: &Snapshot) -> ([Shard; COUNT], usize) {
        let t = line.time as f32;
        let linked = line
            .last
            .filter(|link| Some(link.at) != self.last && line.time - link.at < 0.09);
        self.last = line.last.map(|l| l.at);
        let impulse = linked.map_or(0, |link| match link.action {
            Move::Land | Move::Trick(_) => 62,
            Move::Grind | Move::Pop | Move::Slide => 28,
            Move::Launch => 36,
            Move::Gate(_) => 32,
            Move::Carve => 15,
            Move::Grab | Move::Spin => 0,
        });
        let mut chips = [Shard::default(); COUNT];
        if s.mode == SkierMode::Crashed || s.velocity.length_squared() < 9. {
            self.chips.clear();
            self.on_box = false;
            return (chips, 0);
        }
        let grind = s.grind.on;
        if grind {
            let pulse = line.chart.light(line.time).pulse;
            self.left += dt * (126. + 99. * pulse);
            if !self.on_box {
                self.left += 34.;
            }
        }
        self.on_box = grind;
        let n = impulse + self.left as usize;
        self.left = self.left.fract();
        let dir = line.direction;
        let side = DVec3::new(dir.y, 0., -dir.x);
        let mut rng = Pcg32::new(s.tick, 212);
        for _ in 0..n {
            let sign = match linked.map(|link| link.action) {
                Some(Move::Gate(direction)) => direction.sign(),
                _ if rng.unit() > 0.5 => 1.,
                _ => -1.,
            };
            let ski = s.skis[usize::from(sign < 0.)];
            let at = if grind {
                s.grind.at + side * sign * rng.range(0.14, 0.39)
            } else {
                ski.pose.p - ski.pose.forward() * rng.range(0.25, 0.72)
            };
            let lift = if grind {
                rng.range(1.6, 6.2)
            } else {
                rng.range(1.4, 4.3)
            };
            let scale = if n >= 30 { 1.55 } else { 1. };
            let (along, across) = if grind {
                (rng.range(0.54, 0.86), rng.range(3.1, 9.8))
            } else {
                (rng.range(0.29, 0.72), rng.range(0.8, 4.8))
            };
            let velocity = s.velocity * along + DVec3::Y * lift + side * (sign * across * scale);
            let warmth = if grind {
                rng.range(0.85, 1.)
            } else {
                rng.range(0., 0.58)
            };
            self.chips.push_front(Shard {
                at: (at + DVec3::Y * 0.06).as_vec3().extend(t),
                velocity: velocity.as_vec3().extend(warmth as f32),
            });
        }
        self.chips.truncate(COUNT);
        while self.chips.back().is_some_and(|c| t - c.at.w > 0.58) {
            self.chips.pop_back();
        }
        let n = self.chips.len();
        for (out, &chip) in chips.iter_mut().zip(&self.chips) {
            *out = chip;
        }
        (chips, n)
    }
}
