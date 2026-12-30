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
    // Landing (xz), age and power. The next edge can score before
    // the impact has cleared the camera.
    touchdown: Vec4,
    // Position and direction across the nearest actual lip.
    lip: Vec4,
    rail: [Vec4; 2],
    // Time to arrival, distance, strength, timbre (negative for a playable air cue).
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
    // The valley's ice formations.
    ridges: [Vec4; 28],
    // Glass, low rims, warm panels and beat curtains in song time.
    cue: Vec4,
    // Base of each slalom post in world space, then requested direction.
    gates: [Vec4; GATES],
    // Side hit alongside the next box. Lip, end and signed side.
    fork: Vec4,
    // Scoring centres and turn signs. Last collection xz, age, strength.
    ice: [Vec4; 4],
    ripple: Vec4,
    // Colours of the current musical section with travel and local lift.
    sky: [Vec4; 2],
    // Snow gradient, height and strength of the last physical contact.
    snow: Vec4,
    spectrum: [Vec4; 3],
    spectrogram: super::chart::Window,
    // Beat plane and three snow heights beneath the outer ribbons.
    fans: [Vec4; WAVES],
    // Airborne velocity and time to snow while a grab is possible.
    velocity: Vec4,
    // Smoothed low, middle and high bands, then attack density.
    balance: Vec4,
    // Time since the hit, strength and relative bass and treble.
    strokes: [Vec4; 4],
}

// Keep the whole light show in one portable uniform binding.
const _: () = assert!(size_of::<Lights>() <= 16 * 1024);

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

// Give each detected change a full dissolve, in step with the palette.
// In a long section take a new look every sixteen measured beats, leaving
// room for the next cut. A rest without beats holds the current scene.
fn cue(changes: impl Iterator<Item = f64>, beats: &[f64], duration: f64, now: f64) -> Vec4 {
    let looks = [Vec4::X, Vec4::Y, Vec4::Z, Vec4::W];
    let mut index = 0;
    let mut start = 0;
    for end in changes.chain([duration]) {
        let stop = beats.partition_point(|&at| at < end);
        let phrases = beats[start..stop]
            .iter()
            .copied()
            .skip(16)
            .step_by(16)
            .take_while(|&at| at + 4. < end);
        for at in phrases.chain([end]) {
            if at >= duration || now <= at - 1.32 {
                return looks[index];
            }
            let next = (index + 1) % looks.len();
            if now < at + 1.32 {
                let t = smooth(0.5 + ((now - at) / 2.64) as f32);
                return looks[index].lerp(looks[next], t);
            }
            index = next;
        }
        start = stop;
    }
    looks[index]
}

fn pair(s: &Snapshot, t: f32, rail: f32, accent: Vec4) -> Pair {
    let tail = |i: usize| {
        let ski = &s.skis[i];
        let forward = ski.pose.forward();
        let switch = forward.dot(s.velocity) < 0. && s.mode != SkierMode::Airborne;
        let node = ski.nodes[if switch { ski.nodes.len() - 1 } else { 0 }];
        let along = if switch {
            node.s.max(0.6)
        } else {
            node.s.min(-0.6)
        };
        let p = ski.pose.p + forward * along + ski.pose.up() * (node.height + 0.065);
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
        // Trail the outside end of the ski when riding switch. Blend
        // through the boot as a pivot or board slide turns it across
        // the slope. Keep the same physical tail through an air trick.
        let travel = glam::Vec3::new(lights.along.x, 0., lights.along.y);
        let trail = |[tail, _, tip]: [glam::Vec3; 3]| {
            let along = (tip - tail).dot(travel);
            let flip = smooth(0.5 - along) * (1. - self.air);
            tail.lerp(tip, flip) + raise
        };
        sample.left = trail(skis[0]).extend(sample.left.w);
        sample.right = trail(skis[1]).extend(sample.right.w);
        lights.tails[0] = sample;
        if let Some(first) = self.samples.front_mut()
            && first.left.w == sample.left.w
        {
            *first = sample;
            lights.tails[1] = sample;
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
        let power = |age: f32| (1. - smooth(age / 0.85)) * smooth(age / 0.10);
        let touchdown = line
            .last
            .filter(|link| matches!(link.action, Move::Land | Move::Trick(_)))
            .map_or(Vec4::ZERO, |link| {
                let elapsed = (line.time - link.at) as f32;
                link.point.as_vec2().extend(elapsed).extend(power(elapsed))
            });
        let mut reward = Vec4::ZERO;
        if let Some(link) = line.last {
            let age = (line.time - link.at) as f32;
            reward = link.point.as_vec2().extend(age).extend(chain);
            along.z = power(age);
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
            touchdown,
            lip,
            rail,
            waves,
            tails,
            counts: Vec4::new(segments as f32, count as f32, 0., 0.),
            chips,
            prism: Vec4::ZERO,
            bend: Vec4::ZERO,
            flight: Vec4::ZERO,
            ridges: [Vec4::ZERO; 28],
            cue: Vec4::ZERO,
            gates: [Vec4::ZERO; GATES],
            fork: Vec4::ZERO,
            ice: [Vec4::ZERO; 4],
            ripple: Vec4::ZERO,
            sky: [Vec4::ZERO; 2],
            snow: Vec4::ZERO,
            spectrum: [Vec4::ZERO; 3],
            spectrogram: bytemuck::Zeroable::zeroed(),
            fans: [Vec4::ZERO; WAVES],
            velocity: Vec4::ZERO,
            balance: Vec4::ZERO,
            strokes: [Vec4::ZERO; 4],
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
        self.prism = Vec4::new(
            1.,
            f32::from(!quiet),
            stage.seed,
            hill.height(stage.snap.com.x, z) as f32,
        );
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
        self.touchdown = Vec4::ZERO;
        if !quiet && let Some(hit) = line.impact {
            let age = (line.time - hit.at) as f32;
            let strength = hit.strength;
            let life = 0.42 + 0.36 * strength;
            let glow = smooth(age / 0.055) * (1. - smooth((age - 0.11) / (life - 0.11)));
            self.touchdown = hit.point.as_vec2().extend(age).extend(glow);
            self.snow.w = strength;
        }
        let [ice, hem] = line.chart.palette(if quiet { 0. } else { line.time });
        let motion = if quiet {
            Default::default()
        } else {
            line.chart.light(line.time)
        };
        self.sky = [ice.extend(motion.phase), hem.extend(motion.gust)];
        self.spectrum = motion.spectrum;
        if quiet || self.timing.y == 0. {
            self.cue = Vec4::ZERO;
            self.spectrogram = bytemuck::Zeroable::zeroed();
            self.balance = Vec4::ZERO;
            self.strokes.fill(Vec4::ZERO);
        } else {
            self.cue = cue(
                line.chart.changes(),
                &line.chart.beats,
                line.duration,
                line.time,
            );
            line.chart.spectrogram(line.time, &mut self.spectrogram);
            self.balance = line.chart.balance(line.time);
            self.strokes = line.chart.strokes(line.time);
        }
        self.velocity = if !quiet && stage.snap.mode == SkierMode::Airborne && !stage.let_go() {
            let room = stage.ride.sim().unwrap().skier.control.flight.left;
            stage.snap.velocity.as_vec3().extend(room as f32)
        } else {
            Vec4::ZERO
        };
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
        // The gem marks the existing scoring opening. Spent gates stay
        // on the ridge for the camera, but their crystals disappear on hit.
        self.ice.fill(Vec4::ZERO);
        self.ripple = Vec4::ZERO;
        if !quiet {
            let targets = line
                .upcoming()
                .filter_map(|a| Some((plane(a.at), a.gate?.sign())));
            for (slot, (at, side)) in self.ice.iter_mut().rev().zip(targets) {
                let x = hill.arc.x(at) - side * (INNER + OUTER) * 0.5;
                *slot = Vec4::new(
                    x as f32,
                    hill.height(x, at) as f32 + 0.93,
                    at as f32,
                    side as f32,
                );
            }
            if let Some(link) = line.last
                && matches!(link.action, Move::Gate(_))
            {
                let age = (line.time - link.at) as f32;
                // Chips mark the beat. Let the two edges open over a few frames.
                let glow = smooth(age / 0.055) * (1. - smooth((age - 0.115) / 0.46));
                self.ripple = link.point.as_vec2().extend(age).extend(glow);
            }
        }
        // The curtain and playable air cues share the same beat planes.
        let beats = &line.chart.beats;
        let first_beat = beats.partition_point(|at| *at < line.time - 0.55);
        self.waves.fill(Vec4::ZERO);
        self.fans.fill(Vec4::ZERO);
        for ((wave, fan), &at) in self
            .waves
            .iter_mut()
            .zip(&mut self.fans)
            .zip(&beats[first_beat..])
        {
            let dt = at - line.time;
            if dt > PREVIEW {
                break;
            }
            let light = line.chart.light(at);
            if !quiet {
                let z = plane(at);
                let mid = hill.arc.x(z);
                let h = |d| hill.height(mid + d, z) as f32;
                *fan = Vec4::new(z as f32, h(6.8), h(17.3), h(27.8));
            }
            let i = cues.partition_point(|a| a.at < at);
            let cue = cues.get(i).filter(|a| a.at == at);
            let hue = match cue {
                Some(a) if a.gate.is_none() && self.velocity.w > 0. => -1. - light.bright,
                Some(a) => a
                    .gate
                    .map_or(light.bright, |side| (0.5 + 0.5 * side.sign()) as f32),
                None => light.bright,
            };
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
                hill.height(hill.arc.x(at), at) as f32,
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
            // Keep the same ranges and order as emit in afterglow.wgsl.
            let crystals = self.ridges.len() as u32 * 4 * 18;
            let wind = 12 * 18 * 6;
            let curtains = u32::from(self.cue.w > 0.) * WAVES as u32 * 2 * 3 * 6;
            let rings = WAVES as u32 * 2 * 6;
            let flags = GATES as u32 * 6;
            let animated = u32::from(self.prism.y > 0.) * (wind + curtains + rings);
            crystals + animated + flags + self.ice.len() as u32 * 24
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
    use crate::rhythm::{Chart, Stage, decode::Song, line::Impact, slalom};

    #[test]
    fn afterglow_shader_matches_lights() {
        use std::mem::offset_of;
        use wgpu::naga::{
            TypeInner,
            front::wgsl::parse_str,
            valid::{Capabilities, ValidationFlags, Validator},
        };

        // Pass::new plus the lens prepended by render::shader. Validate
        // the entire module, including helpers unused by the current show.
        let source = concat!(
            include_str!("../lens.wgsl"),
            include_str!("../light.wgsl"),
            include_str!("../render/afterglow.wgsl"),
            include_str!("../render/prism.wgsl"),
            include_str!("../render/spectrum.wgsl"),
            include_str!("../render/frost.wgsl")
        );
        let module = parse_str(source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
        Validator::new(ValidationFlags::all(), Capabilities::all())
            .validate(&module)
            .unwrap();
        let global = |name: &str| {
            module
                .global_variables
                .iter()
                .find(|(_, g)| g.name.as_deref() == Some(name))
                .unwrap()
                .1
        };
        for (slot, name) in ["frame", "original", "mountainDepth", "song"]
            .iter()
            .enumerate()
        {
            let binding = global(name).binding.unwrap();
            assert_eq!((binding.group, binding.binding), (0, slot as u32));
        }
        let TypeInner::Struct { members, span } = &module.types[global("song").ty].inner else {
            panic!("expected a Lights uniform");
        };
        assert_eq!(*span as usize, size_of::<Lights>());
        for (name, offset) in [
            ("cue", offset_of!(Lights, cue)),
            ("gates", offset_of!(Lights, gates)),
            ("spectrogram", offset_of!(Lights, spectrogram)),
            ("strokes", offset_of!(Lights, strokes)),
        ] {
            let field = members
                .iter()
                .find(|m| m.name.as_deref() == Some(name))
                .unwrap();
            assert_eq!(field.offset as usize, offset, "{name}");
        }
    }

    #[test]
    fn lighting_holds_through_rests_and_anticipates_section_changes() {
        let beats = (0..40).map(|i| i as f64 * 0.5).collect::<Vec<_>>();
        let at = |now| cue([18., 26., 33.].into_iter(), &beats, 41., now);
        assert_eq!(at(1.), Vec4::X);
        assert_eq!(at(8.), (Vec4::X + Vec4::Y) * 0.5);
        assert_eq!(at(16.), Vec4::Y); // Too close to the cut for a new phrase.
        assert_eq!(at(18.), (Vec4::Y + Vec4::Z) * 0.5);
        assert_eq!(at(22.), Vec4::Z);
        assert_eq!(at(30.), Vec4::W);
        assert_eq!(at(39.), Vec4::X);
        assert!(at(17.).z > 0.);
    }

    #[test]
    fn scenery_ends_at_the_first_ski_vertex() {
        let mut lights: Lights = bytemuck::Zeroable::zeroed();
        let still = 3 + 28 * 4 * 18 + 8 * 6 + 4 * 24;
        let live = still + 12 * 18 * 6 + 9 * 12;
        assert_eq!(lights.vertices(), 3);
        lights.prism.x = 1.;
        assert_eq!(lights.vertices(), still);
        lights.prism.y = 1.;
        assert_eq!(lights.vertices(), live);
        lights.cue.w = 0.01;
        assert_eq!(lights.vertices(), live + 9 * 36);
        lights.feet.w = 36.;
        lights.counts = Vec4::new(71., 128., 0., 0.);
        assert_eq!(lights.vertices(), live + 9 * 36 + 71 * 12 + 128 * 6);
    }

    #[test]
    fn a_gate_crystal_bursts_once_only_on_a_scored_crossing() {
        use glam::DVec3;
        for deliberate in [true, false] {
            let mut chart = Chart::read(&Song {
                rate: 8000,
                frames: vec![[0; 2]; 6 * 8000],
            });
            chart.beats = vec![0.5, 1.4];
            let (mut stage, mut line) = Stage::course(chart, 6.);
            let arc = stage.hill.arc;
            let mut history = History::default();
            let mut preview = history.next(&stage.ride, &stage.snap, &line);
            line.time = 0.15;
            preview.course(&stage, &line, false);
            let crystal = preview.ice[3];
            let flag = preview.gates[GATES - 1];
            assert_eq!(crystal.z, flag.z);
            assert!((crystal.x - flag.x + flag.w * preview.counts.w * 0.5).abs() < 1e-4);
            assert_ne!(crystal.w, 0.);
            let side = f64::from(crystal.w);
            let s = &mut stage.snap;
            s.mode = SkierMode::Skiing;
            s.velocity = DVec3::Z * 36.;
            s.events.clear();
            for (at, across) in [(0.2, 0.), (0.499, 2.4), (0.5, 2.4)] {
                let z = slalom::plane(at);
                let p = DVec3::new(arc.x(z) - side * across, 0., z);
                s.com = p + DVec3::Y;
                for ski in &mut s.skis {
                    ski.pose.p = p;
                    ski.load = 350.;
                }
                line.riding(at, s, Some((if deliberate { side } else { 0. }, arc)));
            }
            assert_eq!(line.gates_hit, usize::from(deliberate));
            line.time = 0.51;
            let mut lights = history.next(&stage.ride, &stage.snap, &line);
            lights.course(&stage, &line, false);
            if deliberate {
                assert!(lights.ice.iter().all(|gem| gem.z != crystal.z));
                assert!((0.05..0.15).contains(&lights.ripple.w));
                assert_eq!(lights.counts.y, 76.);
                let again = history.next(&stage.ride, &stage.snap, &line);
                assert_eq!(again.counts.y, lights.counts.y);
                assert_eq!(
                    bytemuck::bytes_of(&again.chips),
                    bytemuck::bytes_of(&lights.chips)
                );
                line.time = 0.57;
                lights.course(&stage, &line, false);
                assert!(lights.ripple.w > 0.99);
                lights.course(&stage, &line, true);
                assert_eq!(lights.counts.y, 0.);
                assert_eq!(lights.ripple, Vec4::ZERO);
                assert_eq!(lights.ice, [Vec4::ZERO; 4]);
            } else {
                assert_eq!(lights.counts.y, 0.);
                assert_eq!(lights.ripple, Vec4::ZERO);
            }
        }
    }

    #[test]
    fn a_harder_landing_lasts_longer_but_never_lights_up_reduced_motion() {
        let (stage, mut line) = Stage::course(
            Chart::read(&Song {
                rate: 8000,
                frames: vec![[0; 2]; 32000],
            }),
            4.,
        );
        let mut lights = History::default().next(&stage.ride, &stage.snap, &line);
        for (strength, glowing) in [(0.1, false), (1., true)] {
            line.impact = Some(Impact {
                point: DVec2::new(7., 32.),
                at: 1.,
                strength,
            });
            line.time = 1.1;
            lights.course(&stage, &line, false);
            assert_eq!(lights.snow.w, strength);
            assert_eq!(lights.touchdown.x, 7.);
            assert_eq!(lights.touchdown.y, 32.);
            assert!(lights.touchdown.w > 0.9);
            line.time = 1.54;
            lights.course(&stage, &line, false);
            assert_eq!(lights.touchdown.w > 0., glowing);
            lights.course(&stage, &line, true);
            assert_eq!(lights.touchdown, Vec4::ZERO);
            assert_eq!(lights.snow.w, 0.);
        }
    }

    #[test]
    fn reduced_motion_clears_the_whole_spectrogram() {
        let mut song = Song {
            rate: 8000,
            frames: vec![[0; 2]; 8000 * 5],
        };
        song.frames[2 * 8000] = [24000, -24000];
        let (stage, mut line) = Stage::course(Chart::read(&song), 5.);
        let mut history = History::default();
        history.next(&stage.ride, &stage.snap, &line);
        line.time = 2.12;
        let mut lights = history.next(&stage.ride, &stage.snap, &line);
        lights.course(&stage, &line, false);
        assert!(lights.spectrogram.iter().flatten().any(|&v| v > 0));
        assert!(lights.balance.max_element() > 0.);
        assert!(lights.strokes[0].y > 0.);
        assert_eq!(lights.cue, Vec4::X);
        lights.course(&stage, &line, true);
        assert_eq!(lights.cue, Vec4::ZERO);
        assert_eq!(lights.balance, Vec4::ZERO);
        assert_eq!(lights.strokes, [Vec4::ZERO; 4]);
        assert!(lights.spectrogram.iter().flatten().all(|&v| v == 0));
    }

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
        let roots = lights.fans;
        let active = lights.vertices();
        assert!(roots.iter().any(|root| root.x > 0.));
        line.time = 1.01;
        lights.course(&stage, &line, false);
        assert!(lights.spectrum.iter().any(|band| band.max_element() > 0.));
        line.time = 0.25;
        assert_eq!(fixed.iter().filter(|g| g.w != 0.).count(), 3);
        let one = fixed[GATES - 1];
        assert!((one.z as f64 - slalom::plane(0.5)).abs() < 1e-4);
        assert!((one.x as f64 - stage.hill.arc.x(one.z as f64) - slalom::INNER).abs() < 1e-4);
        stage.snap.com.x += 3.;
        stage.snap.com.z += 1.7;
        line.time += 0.15;
        lights.course(&stage, &line, true);
        assert_eq!(lights.gates, fixed);
        assert_eq!(lights.spectrum, [Vec4::ZERO; 3]);
        assert_eq!(lights.fans, [Vec4::ZERO; WAVES]);
        assert_eq!(lights.vertices() + 12 * 18 * 6 + 9 * 12, active);
        assert_eq!(lights.counts.w, (slalom::OUTER - slalom::INNER) as f32);
    }
}
