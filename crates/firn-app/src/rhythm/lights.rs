//! Visual score in mountain coordinates. The history records both actual
//! ski tails, including crossings, inverts and slides over a box.
use super::{
    GameSession, Line,
    line::{Move, PREVIEW},
};
use crate::game::places::places;
use firn_sim::snapshot::{SkierMode, Snapshot};
use glam::{DVec2, Vec3Swizzles, Vec4};
use std::collections::VecDeque;

mod shards;
const N: usize = 72;
// At most 1 + floor((2.4 s preview + 0.55 s release) / 0.68 s) accents.
const WAVES: usize = 5;

#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Pair {
    left: Vec4,
    right: Vec4,
    // Local attack, steering, flight and chain at the instant of emission.
    accent: Vec4,
}

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub(super) struct Lights {
    // Time, mix, mean level and local transient.
    timing: Vec4,
    // Section, colour, rail stance and flight.
    music: Vec4,
    // Midpoint between skis, horizontal travel speed.
    feet: Vec4,
    body: Vec4,
    // Travel direction (xz), power of last link, link type.
    along: Vec4,
    // Centre of last linked action (xz), age, current chain.
    reward: Vec4,
    // Position and direction across the nearest actual lip.
    lip: Vec4,
    rail: [Vec4; 2],
    // Time to arrival, distance, strength, timbre.
    waves: [Vec4; WAVES],
    tails: [Pair; N],
    counts: Vec4,
    chips: [shards::Shard; shards::COUNT],
}

#[derive(Default)]
pub(super) struct History {
    samples: VecDeque<Pair>,
    spray: shards::Spray,
    rail: f32,
    air: f32,
    time: f32,
    start: Option<f32>,
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}

fn pair(s: &Snapshot, t: f32, rail: f32, accent: Vec4) -> Pair {
    let tail = |i: usize| {
        let ski = &s.skis[i];
        let node = ski.nodes[0];
        let p = ski.pose.p
            + ski.pose.forward() * node.s.min(-0.6)
            + ski.pose.up() * (node.height + 0.065);
        p.as_vec3()
    };
    Pair {
        left: tail(0).extend(t),
        right: tail(1).extend(rail),
        accent,
    }
}

impl History {
    fn sample(&mut self, s: &Snapshot, t: f32, pulse: f32, chain: f32) -> [Pair; N] {
        let dt = t - self.time;
        self.time = t;
        let last = self.samples.front();
        if !(0. ..0.24).contains(&dt)
            || s.mode == SkierMode::Crashed
            || last.is_some_and(|p| p.left.truncate().distance(s.com.as_vec3()) > 8.)
        {
            self.samples.clear();
            self.spray = shards::Spray::default();
            self.rail = 0.;
            self.air = 0.;
        }
        let dt = dt.clamp(0., 0.08);
        let rate = 1. - (-dt * 9.).exp();
        self.rail += (u8::from(s.grind.on) as f32 - self.rail) * rate;
        self.air += (u8::from(s.mode == SkierMode::Airborne) as f32 - self.air) * rate;
        // Interpolate at display rate but retain enough history at 144 Hz.
        let accent = Vec4::new(pulse, s.control.stick.abs() as f32, self.air, chain);
        let now = pair(s, t, self.rail, accent);
        if self
            .samples
            .front()
            .is_none_or(|p| t - p.left.w >= 1. / 85.)
        {
            self.samples.push_front(now);
            self.samples.truncate(N);
        }
        let mut result = [*self.samples.back().unwrap_or(&now); N];
        result[0] = now;
        for (out, &sample) in result.iter_mut().skip(1).zip(&self.samples) {
            *out = sample;
        }
        result
    }

    pub fn next(&mut self, game: &GameSession, line: &Line) -> Lights {
        let s = &game.last_snapshot;
        let time = line.time as f32;
        let dt = (time - self.time).clamp(0., 0.08);
        if time < self.time {
            self.start = None;
        }
        let age = time - *self.start.get_or_insert(time);
        let energy = line.chart.light(line.time);
        let chain = (line.chain as f32 / 8.).min(1.);
        let tails = self.sample(s, time, energy.pulse, chain);
        let (chips, count) = self.spray.tick(dt, line, s);
        let segments = self
            .samples
            .iter()
            .take(N - 1)
            .take_while(|p| time - p.left.w < 1.12)
            .count();
        let foot = (s.skis[0].pose.p + s.skis[1].pose.p) * 0.5;
        let origin = foot.xz();
        let mut waves = [Vec4::ZERO; WAVES];
        let index = line
            .chart
            .accents
            .partition_point(|a| a.at < line.time - 0.55);
        for (wave, a) in waves.iter_mut().zip(&line.chart.accents[index..]) {
            let dt = a.at - line.time;
            if dt > PREVIEW {
                break;
            }
            *wave = Vec4::new(dt as f32, (dt * line.speed) as f32, a.strength, a.bright);
        }
        let opacity = smooth(age / 1.2)
            * smooth(energy.presence)
            * smooth((line.duration as f32 - time) / 0.85);
        let mut along = line.direction.as_vec2().extend(0.).extend(0.);
        let mut reward = Vec4::ZERO;
        if let Some(link) = line.last {
            let age = (line.time - link.at) as f32;
            reward = link.point.as_vec2().extend(age).extend(chain);
            along.z = (1. - smooth(age / 0.85)) * smooth(age / 0.10);
            along.w = match link.action {
                Move::Carve => 0.,
                Move::Slide | Move::Grind | Move::Pop => 1.,
                Move::Land | Move::Trick(_) => 3.,
                _ => 2.,
            };
        }
        let rail = game
            .ride
            .hill
            .rails()
            .iter()
            .filter_map(|r| {
                let top = r.at(0.).p;
                let d = top.distance_squared(foot);
                (d < 85. * 85.).then_some((d, r, top))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or([Vec4::ZERO; 2], |(_, r, top)| {
                [
                    top.as_vec3().extend(r.half() as f32),
                    r.at(r.length()).p.as_vec3().extend(r.length() as f32),
                ]
            });
        let lip = nearest_lip(game.ride.place(), origin);
        Lights {
            timing: Vec4::new(time, opacity, energy.level, energy.pulse),
            music: Vec4::new(energy.section, energy.bright, self.rail, self.air),
            feet: foot.as_vec3().extend(if s.mode == SkierMode::Crashed {
                0.
            } else {
                line.speed as f32
            }),
            body: s.com.as_vec3().extend(0.),
            along,
            reward,
            lip,
            rail,
            waves,
            tails,
            counts: Vec4::new(segments as f32, count as f32, 0., 0.),
            chips,
        }
    }
}

fn nearest_lip(id: &str, origin: DVec2) -> Vec4 {
    let Some(place) = places().iter().find(|p| p.id == id) else {
        return Vec4::ZERO;
    };
    place
        .lips
        .iter()
        .filter_map(|&[a, b]| {
            let mid = (a + b) * 0.5;
            let d = mid.distance_squared(origin);
            (d < 100. * 100.).then_some((d, mid, (b - a) * 0.5))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(Vec4::ZERO, |(_, mid, side)| {
            Vec4::new(mid.x as f32, mid.y as f32, side.x as f32, side.y as f32)
        })
}

impl Lights {
    pub fn vertices(&self) -> u32 {
        if self.feet.w == 0. {
            return 3;
        }
        3 + self.counts.x as u32 * 12 + self.counts.y as u32 * 6
    }
}
