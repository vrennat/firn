//! Visual score in mountain coordinates. The history records both actual
//! ski tails, including crossings, inverts and slides over a box.
use super::{
    Line,
    line::{Move, PREVIEW},
};
use crate::game::places::places;
use firn_sim::snapshot::{SkierMode, Snapshot};
use glam::{DVec2, Vec3Swizzles, Vec4};
use std::collections::VecDeque;

mod shards;
const N: usize = 72;
// Up to 2.4 s ahead plus 0.55 s of wake, at least 349 ms apart.
const WAVES: usize = 9;
const GATES: usize = 8;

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
    // Centre of mass, then direction of the last successful post.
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
    // Generated course only. Mode, animation, seed, ground beneath subject.
    prism: Vec4,
    // Width and spatial frequency of the bend, current offset, tangent.
    bend: Vec4,
    // Launch z and elevation, landing z and elevation.
    flight: Vec4,
    // Two ski bases, their forward axes, then the valley's ice formations.
    bases: [Vec4; 4],
    ridges: [Vec4; 28],
    arches: [Vec4; 6],
    // Base of each slalom post in world space, then requested direction.
    gates: [Vec4; GATES],
    // Side hit alongside the next box. Lip, end and signed side.
    fork: Vec4,
    // Colours of the current musical section with travel and local lift.
    sky: [Vec4; 2],
    // Actual snow tangent plane under the skier. Gradient and height.
    snow: Vec4,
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

    pub fn fit(&mut self, lights: &mut Lights, skis: [[glam::Vec3; 3]; 2]) {
        let mut sample = lights.tails[0];
        let raise = glam::Vec3::Y * (0.062 * (1. - self.air));
        sample.left = (skis[0][0] + raise).extend(sample.left.w);
        sample.right = (skis[1][0] + raise).extend(sample.right.w);
        lights.tails[0] = sample;
        if let Some(first) = self.samples.front_mut()
            && first.left.w == sample.left.w
        {
            *first = sample;
            lights.tails[1] = sample;
        }
        for (i, [tail, boot, tip]) in skis.into_iter().enumerate() {
            lights.bases[2 * i] = boot.extend(0.);
            lights.bases[2 * i + 1] = (tip - tail).normalize_or_zero().extend(0.);
        }
    }

    pub fn next(&mut self, ride: &crate::ride::Ride, s: &Snapshot, line: &Line) -> Lights {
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
                Move::Gate(_) | Move::Carve => 0.,
                Move::Slide | Move::Grind | Move::Pop => 1.,
                Move::Land | Move::Trick(_) => 3.,
                _ => 2.,
            };
        }
        let rail = ride
            .hill
            .rails()
            .iter()
            .filter_map(|r| {
                let top = r.at(0.).p;
                let end = r.at(r.length()).p;
                let span = end - top;
                let at = ((foot - top).dot(span) / span.length_squared().max(0.01)).clamp(0., 1.);
                let d = (top + at * span).distance_squared(foot);
                (d < 85. * 85.).then_some((d, r, top))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or([Vec4::ZERO; 2], |(_, r, top)| {
                [
                    top.as_vec3().extend(r.half() as f32),
                    r.at(r.length()).p.as_vec3().extend(r.length() as f32),
                ]
            });
        let lip = nearest_lip(ride.place(), origin);
        Lights {
            timing: Vec4::new(time, opacity, energy.level, energy.pulse),
            music: Vec4::new(energy.section, energy.bright, self.rail, self.air),
            feet: foot.as_vec3().extend(if s.mode == SkierMode::Crashed {
                0.
            } else {
                line.speed as f32
            }),
            body: s
                .com
                .as_vec3()
                .extend(match line.last.map(|link| link.action) {
                    Some(Move::Gate(side)) => side.sign() as f32,
                    _ => 0.,
                }),
            along,
            reward,
            lip,
            rail,
            waves,
            tails,
            counts: Vec4::new(segments as f32, count as f32, 0., 0.),
            chips,
            prism: Vec4::ZERO,
            bend: Vec4::ZERO,
            flight: Vec4::ZERO,
            bases: [Vec4::ZERO; 4],
            ridges: [Vec4::ZERO; 28],
            arches: [Vec4::ZERO; 6],
            gates: [Vec4::ZERO; GATES],
            fork: Vec4::ZERO,
            sky: [Vec4::ZERO; 2],
            snow: Vec4::ZERO,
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
    pub fn course(&mut self, stage: &super::Stage, line: &Line, quiet: bool) {
        use firn_sim::terrain::Terrain;
        let hill = &*stage.hill;
        let z = stage.snap.com.z;
        self.prism = Vec4::new(1., f32::from(!quiet), stage.seed, hill.height(0., z) as f32);
        self.bend = Vec4::new(
            hill.arc.width as f32,
            hill.arc.frequency as f32,
            hill.arc.x(z) as f32,
            hill.arc.tangent(z) as f32,
        );
        self.counts.z = stage.fade;
        let floor = hill.surface(self.feet.x as f64, self.feet.z as f64);
        self.snow = Vec4::new(
            floor.dhdx as f32,
            floor.dhdz as f32,
            floor.height as f32,
            0.,
        );
        let [ice, hem] = line.chart.palette(if quiet { 0. } else { line.time });
        let motion = if quiet {
            Default::default()
        } else {
            line.chart.light(line.time)
        };
        self.sky = [ice.extend(motion.phase), hem.extend(motion.gust)];
        self.fork = hill.fork(z).map_or(Vec4::ZERO, |f| {
            Vec4::new(f.lip as f32, f.end as f32, f.side as f32, 0.)
        });
        // The binding midpoint must cross the illuminated opening.
        // Keep it fixed on the snow, even if the rider veers away.
        use super::slalom::{INNER, OUTER, plane};
        let cues = &line.chart.accents;
        let first = cues.partition_point(|a| a.at < line.time - 0.28);
        let on_snow = cues[first..]
            .iter()
            .take_while(|a| a.at < line.time + 2.5)
            .filter_map(|a| a.gate.map(|side| (plane(a.at), side.sign())));
        self.gates.fill(Vec4::ZERO);
        for (slot, (at, side)) in self.gates.iter_mut().rev().zip(on_snow) {
            let x = hill.arc.x(at) - side * INNER;
            *slot = Vec4::new(x as f32, hill.height(x, at) as f32, at as f32, side as f32);
        }
        self.counts.w = (OUTER - INNER) as f32;
        // Carry every measured pulse through the valley, including
        // beats spent holding a grab. A slalom ribbon matches its flag.
        let beats = &line.chart.beats;
        let first_beat = beats.partition_point(|at| *at < line.time - 0.55);
        self.waves.fill(Vec4::ZERO);
        for (wave, &at) in self.waves.iter_mut().zip(&beats[first_beat..]) {
            let dt = at - line.time;
            if dt > PREVIEW {
                break;
            }
            let light = line.chart.light(at);
            let i = cues.partition_point(|a| a.at < at);
            let side = cues.get(i).filter(|a| a.at == at).and_then(|a| a.gate);
            let hue = side.map_or(light.bright, |side| (0.5 + 0.5 * side.sign()) as f32);
            *wave = Vec4::new(
                dt as f32,
                (dt * super::slope::PACE) as f32,
                0.73 + 0.27 * light.level,
                hue,
            );
        }
        // World-locked rows. Only the invisible row behind the camera
        // recycles as the skier passes. Each reads its own time on the song.
        for (i, row) in self.ridges.iter_mut().enumerate() {
            let at = ((z / 19.).floor() + 22. - i as f64) * 19.;
            let light = line
                .chart
                .light(at / super::slope::PACE - super::player::LEAD);
            *row = Vec4::new(
                at as f32,
                hill.height(15., at) as f32,
                if quiet { 0. } else { light.section },
                if quiet { 0. } else { light.pulse },
            );
        }
        if let Some(f) = hill
            .flights
            .iter()
            .find(|f| f.catch > z - 45. && f.lip < z + 250.)
        {
            self.flight = Vec4::new(
                f.lip as f32,
                hill.height(0., f.lip) as f32,
                f.catch as f32,
                hill.height(0., f.catch) as f32,
            );
            self.lip = Vec4::new(
                hill.arc.x(f.lip) as f32,
                f.lip as f32,
                8.5,
                -8.5 * hill.arc.tangent(f.lip) as f32,
            );
            for (i, arch) in self.arches.iter_mut().enumerate() {
                let at = f.lip - 23. * i as f64;
                *arch = Vec4::new(at as f32, hill.height(0., at) as f32, f.size as f32, 1.);
            }
        }
        if quiet {
            self.counts = Vec4::new(0., 0., stage.fade, self.counts.w);
            self.timing = Vec4::ZERO;
            self.music = Vec4::new(0., 0., self.music.z, self.music.w);
            self.along.z = 0.;
            self.waves.fill(Vec4::ZERO);
        }
    }

    pub fn vertices(&self) -> u32 {
        let geometry = if self.prism.x > 0. {
            // Four crystals per row. The wings and two curtains of
            // aurora have no geometry at all in reduced motion.
            let crystals = self.ridges.len() as u32 * 4 * 18;
            let arches = self.arches.len() as u32 * 32 * 6;
            let curtains = 2 * 100 * 6;
            let wind = 12 * 18 * 6;
            let flags = GATES as u32 * 6;
            crystals
                + flags
                + if self.prism.y > 0. {
                    arches + curtains + wind
                } else {
                    0
                }
        } else {
            0
        };
        if self.feet.w == 0. {
            return 3 + geometry;
        }
        3 + geometry + self.counts.x as u32 * 12 + self.counts.y as u32 * 6
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rhythm::{Chart, Stage, decode::Song, slalom};

    #[test]
    fn snow_markers_stay_put_when_the_player_moves() {
        let mut song = Song {
            rate: 8000,
            frames: vec![[0; 2]; 8000 * 6],
        };
        for i in 1..6 {
            song.frames[8000 * i] = [24000; 2];
        }
        let mut chart = Chart::read(&song);
        chart.beats = vec![0.5, 1.4, 2.3];
        chart.accents.clear();
        let (mut stage, mut line) = Stage::course(chart, 6.);
        line.time = 0.25;
        let mut lights = History::default().next(&stage.ride, &stage.snap, &line);
        lights.course(&stage, &line, false);
        let fixed = lights.gates;
        assert_eq!(fixed.iter().filter(|g| g.w != 0.).count(), 3);
        let one = fixed[GATES - 1];
        assert!((one.z as f64 - slalom::plane(0.5)).abs() < 1e-4);
        assert!((one.x as f64 - stage.hill.arc.x(one.z as f64) - slalom::INNER).abs() < 1e-4);
        stage.snap.com.x += 3.;
        stage.snap.com.z += 1.7;
        line.time += 0.15;
        lights.course(&stage, &line, true);
        assert_eq!(lights.gates, fixed);
        assert_eq!(lights.counts.w, (slalom::OUTER - slalom::INNER) as f32);
    }
}
