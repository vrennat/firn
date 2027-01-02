//! Short, ballistic chips of light. Rail contact sheds ice, a linked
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
    landed: Option<f64>,
    on_box: bool,
    knocked: Option<f64>,
}

impl Spray {
    pub fn tick(&mut self, dt: f32, line: &Line, s: &Snapshot) -> ([Shard; COUNT], usize) {
        let t = line.time as f32;
        let linked = line
            .last
            .filter(|link| Some(link.at) != self.last && line.time - link.at < 0.09);
        self.last = line.last.map(|l| l.at);
        let snow = line
            .impact
            .filter(|h| Some(h.at) != self.landed && line.time - h.at < 0.09);
        self.landed = line.impact.map(|h| h.at);
        let impulse = linked.map_or(0, |link| match link.action {
            // The first contact has already thrown its spray by the
            // time a clean catch is confirmed.
            Move::Land | Move::Trick(_) => 0,
            Move::Gate | Move::Grind | Move::Pop | Move::Slide => 28,
            Move::Launch => 36,
            Move::Carve { .. } => 9,
            Move::Grab | Move::Spin => 0,
        });
        let flag = line
            .knock
            .filter(|k| Some(k.at) != self.knocked && line.time - k.at < 0.09);
        self.knocked = line.knock.map(|k| k.at);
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
        let burst = snow.map_or(0, |hit| 12 + (hit.strength * 46.) as usize);
        let n = impulse.max(burst) + self.left as usize;
        self.left = self.left.fract();
        let dir = line.direction;
        let side = DVec3::new(dir.y, 0., -dir.x);
        // A slow redraw still starts the burst at the solver's contact time.
        let contact = snow.map(|hit| hit.at);
        let mut rng = Pcg32::new(contact.map_or(s.tick, f64::to_bits), 212);
        for _ in 0..n {
            let sign = if rng.unit() > 0.5 { 1. } else { -1. };
            let ski = s.skis[usize::from(sign < 0.)];
            let at = if grind {
                s.grind.at + side * sign * rng.range(0.14, 0.39)
            } else {
                ski.pose.p - ski.pose.forward() * rng.range(0.25, 0.72)
            };
            let lift = if let Some(impact) = snow {
                rng.range(1.3, 3. + 6. * f64::from(impact.strength))
            } else if grind {
                rng.range(1.6, 6.2)
            } else {
                rng.range(1.4, 4.3)
            };
            let scale = if n >= 30 { 1.55 } else { 1. };
            let (along, across) = if burst > 0 {
                (rng.range(0.72, 1.18), rng.range(2.6, 9.6))
            } else if grind {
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
                at: (at + DVec3::Y * 0.06)
                    .as_vec3()
                    .extend(contact.map_or(t, |at| at as f32)),
                velocity: velocity.as_vec3().extend(warmth as f32),
            });
        }
        // A flag throws its light off the cloth, on ahead of the skier.
        for k in flag.iter().cycle().take(60) {
            let foot = s.skis[0].pose.p.y.min(s.skis[1].pose.p.y);
            let out = rng.range(0., 0.9);
            let at = DVec3::new(
                k.pole.x + k.side * out,
                foot + rng.range(0.7, 1.7),
                k.pole.y,
            );
            let away = DVec3::new(k.side * rng.range(-6., 8.), rng.range(0.5, 5.5), 0.);
            let velocity = s.velocity * rng.range(0.6, 1.25) + away;
            self.chips.push_front(Shard {
                at: at.as_vec3().extend(k.at as f32),
                velocity: velocity.as_vec3().extend(rng.range(0., 0.58) as f32),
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
