//! Visual score in mountain coordinates. The history records both actual
//! ski tails, including crossings, inverts and slides over a box.
mod ending;

use super::{
    Line,
    line::{Gate, Move},
};
use crate::game::places::places;
use firn_sim::snapshot::{SkierMode, Snapshot};
use glam::{DVec2, Vec3Swizzles, Vec4};
use std::collections::VecDeque;

mod shards;
mod signs;
const N: usize = 72;
const WAVES: usize = 9;

#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Pair {
    left: Vec4,
    right: Vec4,
    // Local attack, signed edge pressure, flight and chain at the instant of emission.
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
    // Centre of mass.
    body: Vec4,
    // Travel direction (xz), power of last link, link type.
    along: Vec4,
    // Last link (xz, age, chain) or ridge crossing (xz, age, power).
    reward: Vec4,
    // Landing (xz), age and power. The next edge can score before
    // the impact has cleared the camera.
    touchdown: Vec4,
    // Position and direction across the nearest actual lip.
    lip: Vec4,
    rail: [Vec4; 2],
    // A short history of sound for the distant sky.
    waves: [Vec4; WAVES],
    tails: [Pair; N],
    // History segments, chips, rejoin fade and trail visibility.
    counts: Vec4,
    chips: [shards::Shard; shards::COUNT],
    // Generated course only. Mode, animation, seed, ground beneath subject.
    prism: Vec4,
    // Width and spatial frequency of the bend, width of a valley, tangent.
    bend: Vec4,
    // The valley's ice formations.
    ridges: [Vec4; 28],
    // Glass, low rims, evening glow and beat curtains in song time.
    cue: Vec4,
    // Colours of the current musical section with travel and local lift.
    sky: [Vec4; 2],
    // Snow gradient, height and strength of the last physical contact.
    snow: Vec4,
    // Actual displaced bank (xz, height and inverse radius squared).
    swell: Vec4,
    spectrum: [Vec4; 3],
    spectrogram: super::chart::Window,
    // World anchors for the northern lights beyond the ridge.
    fans: [Vec4; WAVES],
    // Smoothed low, middle and high bands, then attack density.
    balance: Vec4,
    // Time since the hit, strength and relative bass and treble.
    strokes: [Vec4; 4],
    // Time since the last snare hit and its strength.
    snare: Vec4,
    // Opening (x, z, half-width, signed visibility), two snow heights and beat,
    // then the arrow on both flags: below zero to the right.
    gates: [[Vec4; 3]; Gate::CAPACITY],
    // Walls, crystals, moon and mood of this hill. See scenery.rs.
    scene: [Vec4; 4],
    // The lines at the lip and the landing ahead.
    signs: [signs::Sign; 2],
}

// Keep the whole light show in one portable uniform binding.
const _: () = assert!(size_of::<Lights>() <= 16 * 1024);

#[derive(Default)]
pub(super) struct History {
    samples: VecDeque<Pair>,
    spray: shards::Spray,
    signs: signs::Signs,
    rail: f32,
    air: f32,
    time: f32,
    start: Option<f32>,
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0., 1.);
    x * x * (3. - 2. * x)
}

// Light the snow under the bindings on the contact frame, then
// ease up to the existing peak as the skier clears the mark.
fn contact(rise: f32, initial: f32) -> f32 {
    if rise < 0. {
        return 0.;
    }
    initial + (1. - initial) * smooth(rise)
}

/// From the snow to the top of a gate's flag, m.
const FLAG: f64 = 1.98;

// How far to lay a flag over so that it rests along the snow below it, just
// clear of it, rad. The snow falls this much over the length of the flag, m.
fn flat(drop: f64) -> f64 {
    std::f64::consts::FRAC_PI_2 + (drop / FLAG).atan() - 0.12
}

// How far down a flag is after the skier went through it, from 0 to 1. It goes
// down at once, stays down while they pass and swings back up.
fn bend(age: f32) -> f32 {
    smooth(age / 0.05) * (1. - smooth((age - 0.16) / 0.6))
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
    pub fn cut(&mut self) {
        self.samples.clear();
        self.spray = shards::Spray::default();
        self.rail = 0.;
        self.air = 0.;
    }

    fn sample(&mut self, s: &Snapshot, t: f32, pulse: f32, pressure: f32, chain: f32) -> [Pair; N] {
        let dt = t - self.time;
        self.time = t;
        let last = self.samples.front();
        if !(0. ..0.24).contains(&dt)
            || s.mode == SkierMode::Crashed
            || last.is_some_and(|p| p.left.truncate().distance(s.com.as_vec3()) > 8.)
        {
            self.cut();
        }
        let dt = dt.clamp(0., 0.08);
        let rate = 1. - (-dt * 9.).exp();
        self.rail += (u8::from(s.grind.on) as f32 - self.rail) * rate;
        self.air += (u8::from(s.mode == SkierMode::Airborne) as f32 - self.air) * rate;
        // Interpolate at display rate but retain enough history at 144 Hz.
        let accent = Vec4::new(pulse, pressure, self.air, chain);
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

    pub fn signs(&mut self, stage: &super::Stage, line: &Line, lights: &mut Lights) {
        lights.signs = self.signs.next(stage, line);
    }

    pub fn fit(&mut self, lights: &mut Lights, skis: [[glam::Vec3; 2]; 2]) {
        lights.attach(skis);
        let sample = lights.tails[0];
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
        let tails = self.sample(s, time, energy.pulse, line.pressure(), chain);
        let (chips, count) = self.spray.tick(dt, line, s);
        let segments = self
            .samples
            .iter()
            .take(N - 1)
            .take_while(|p| time - p.left.w < 1.12)
            .count();
        let foot = (s.skis[0].pose.p + s.skis[1].pose.p) * 0.5;
        let origin = foot.xz();
        let visibility = smooth(age / 1.2) * smooth((line.duration as f32 - time) / 0.85);
        let opacity = visibility * smooth(energy.presence);
        let mut along = line.direction.as_vec2().extend(0.).extend(0.);
        let power = |age: f32| (1. - smooth(age / 0.85)) * smooth(age / 0.10);
        let touchdown = line.last_landing.map_or(Vec4::ZERO, |link| {
            let elapsed = (line.time - link.at) as f32;
            link.point.as_vec2().extend(elapsed).extend(power(elapsed))
        });
        let mut reward = Vec4::ZERO;
        if let Some(link) = line.last {
            let age = (line.time - link.at) as f32;
            reward = link.point.as_vec2().extend(age).extend(chain);
            along.z = power(age);
            along.w = match link.action {
                Move::Carve { .. } => 0.,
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
            body: s.com.as_vec3().extend(0.),
            along,
            reward,
            touchdown,
            lip,
            rail,
            waves: [Vec4::ZERO; WAVES],
            tails,
            counts: Vec4::new(segments as f32, count as f32, 0., visibility),
            chips,
            prism: Vec4::ZERO,
            bend: Vec4::ZERO,
            ridges: [Vec4::ZERO; 28],
            cue: Vec4::ZERO,
            sky: [Vec4::ZERO; 2],
            snow: Vec4::ZERO,
            swell: Vec4::ZERO,
            spectrum: [Vec4::ZERO; 3],
            spectrogram: bytemuck::Zeroable::zeroed(),
            fans: [Vec4::ZERO; WAVES],
            balance: Vec4::ZERO,
            strokes: [Vec4::ZERO; 4],
            snare: Vec4::ZERO,
            gates: Default::default(),
            scene: [Vec4::ONE; 4],
            signs: Default::default(),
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
    pub fn without_trails(mut self) -> Self {
        self.counts.x = 0.;
        self.counts.y = 0.;
        self.touchdown = Vec4::ZERO;
        self.reward = Vec4::ZERO;
        self.snow.w = 0.;
        self.along.z = 0.;
        self
    }

    // Only the live path writes this sample back to the recording history.
    pub fn attach(&mut self, skis: [[glam::Vec3; 2]; 2]) {
        let mut sample = self.tails[0];
        let raise = glam::Vec3::Y * (0.062 * (1. - self.music.w));
        // Trail the outside end of the ski when riding switch. Blend
        // through the boot as a pivot or board slide turns it across
        // the slope. Keep the same physical tail through an air trick.
        let travel = glam::Vec3::new(self.along.x, 0., self.along.y);
        let trail = |[tail, tip]: [glam::Vec3; 2]| {
            let along = (tip - tail).dot(travel);
            let flip = smooth(0.5 - along) * (1. - self.music.w);
            tail.lerp(tip, flip) + raise
        };
        sample.left = trail(skis[0]).extend(sample.left.w);
        sample.right = trail(skis[1]).extend(sample.right.w);
        self.tails[0] = sample;
    }

    // The replay camera samples the skier and snow between recorded exposures.
    // Keep the recorded beats, chips and old tracks on their own timeline.
    pub fn locate(&mut self, hill: &super::Slope, s: &Snapshot) {
        use firn_sim::terrain::Terrain;
        let z = s.com.z;
        self.body = s.com.as_vec3().extend(0.);
        let foot = (s.skis[0].pose.p + s.skis[1].pose.p) * 0.5;
        self.feet = foot.as_vec3().extend(self.feet.w);
        self.prism.w = hill.height(s.com.x, z) as f32;
        self.bend = Vec4::new(
            hill.arc.width as f32,
            hill.arc.frequency as f32,
            firn_afterglow::slope::WIDE as f32,
            hill.arc.tangent(z) as f32,
        );
        let floor = hill.surface(self.feet.x as f64, self.feet.z as f64);
        self.snow = Vec4::new(
            floor.dhdx as f32,
            floor.dhdz as f32,
            floor.height as f32,
            self.snow.w,
        );
        self.swell = if self.prism.y == 0. {
            Vec4::ZERO
        } else {
            hill.wave()
        };
    }

    // A still ridge keeps the geometry and directions from this instant.
    // Use the same treatment live and when reviewing a previously lit run.
    pub fn reduce_motion(&mut self, sky: [glam::Vec3; 2]) {
        self.prism.y = 0.;
        self.sky = sky.map(|c| c.extend(0.));
        self.snow.w = 0.;
        self.along.z = 0.;
        self.music = Vec4::new(0., 0., self.music.z, self.music.w);
        self.counts = Vec4::new(0., 0., self.counts.z, 0.);
        self.timing = Vec4::ZERO;
        self.touchdown = Vec4::ZERO;
        self.reward = Vec4::ZERO;
        self.swell = Vec4::ZERO;
        self.cue = Vec4::ZERO;
        self.spectrum.fill(Vec4::ZERO);
        self.spectrogram = bytemuck::Zeroable::zeroed();
        self.balance = Vec4::ZERO;
        self.strokes.fill(Vec4::ZERO);
        self.snare = Vec4::ZERO;
        self.waves.fill(Vec4::ZERO);
        self.fans.fill(Vec4::ZERO);
        for row in &mut self.ridges {
            row.z = 0.;
            row.w = 0.;
        }
        for gate in &mut self.gates {
            gate[1].z = 0.;
        }
    }

    pub fn course(&mut self, stage: &super::Stage, line: &Line, quiet: bool) {
        use firn_sim::terrain::Terrain;
        let hill = &*stage.hill;
        let z = stage.snap.com.z;
        self.prism = Vec4::new(1., f32::from(!quiet), super::scenery::grain(hill.seed), 0.);
        self.scene = super::scenery::scene(hill.seed);
        self.counts.z = stage.fade;
        self.snow.w = 0.;
        self.locate(hill, &stage.snap);
        self.gates = Default::default();
        for (slot, gate) in self.gates.iter_mut().zip(line.gates().iter().rev()) {
            let [x, z] = gate.center.to_array();
            let left = hill.height(x + gate.half, z);
            let right = hill.height(x - gate.half, z);
            let lead = (gate.at - line.time) as f32;
            let fade = smooth((lead + Gate::TAIL as f32) / 0.18)
                * smooth((line.time - gate.opened) as f32 / 0.22);
            let beat = smooth(1. - lead.abs() / 0.24);
            let side = if gate.right { -1. } else { 1. };
            slot[0] = Vec4::new(x as f32, z as f32, gate.half as f32, side * fade);
            let bend = gate.knock.map_or(0., |k| {
                let pole = x + k.side * gate.half;
                let down = flat(hill.height(pole, z) - hill.height(pole, z + FLAG));
                (k.side * down) as f32 * bend((line.time - k.at) as f32)
            });
            slot[1] = Vec4::new(left as f32, right as f32, beat, bend);
            slot[2].x = line.onward(gate).map_or(0., |way| {
                let shown = smooth((line.time - way.since) as f32 / 0.22);
                if way.right { -shown } else { shown }
            });
        }
        // Let a phrase approach at the rider's downhill speed. Behind
        // the bindings, that same row carries the sound just played.
        let ahead = |at| {
            line.chart
                .light(line.time + (at - z) / stage.snap.velocity.z.max(12.))
        };
        for (i, row) in self.ridges.iter_mut().enumerate() {
            let at = ((z / 19.).floor() + 22. - i as f64) * 19.;
            let light = ahead(at);
            *row = Vec4::new(
                at as f32,
                hill.height(hill.arc.x(at), at) as f32,
                light.section,
                light.pulse,
            );
        }
        if quiet {
            self.reduce_motion(stage.recording.still_sky);
            return;
        }
        // On the ridge reserve the reward for a successful crossing.
        // Fade it before the next opening, independently of the combo.
        self.reward = Vec4::ZERO;
        if let Some(hit) = line.last_gate {
            let age = (line.time - hit.at) as f32;
            let gain = contact(age / 0.05, 0.38) * (1. - smooth((age - 0.10) / 0.27));
            self.reward = hit.point.as_vec2().extend(age).extend(gain);
        }
        self.touchdown = Vec4::ZERO;
        if let Some(hit) = line.impact {
            let age = (line.time - hit.at) as f32;
            let strength = hit.strength;
            let life = 0.42 + 0.36 * strength;
            let glow = contact(age / 0.055, 0.19 + 0.23 * strength)
                * (1. - smooth((age - 0.11) / (life - 0.11)));
            self.touchdown = hit.point.as_vec2().extend(age).extend(glow);
            self.snow.w = strength;
        }
        let [ice, hem] = line.chart.palette(line.time);
        let motion = line.chart.light(line.time);
        self.sky = [ice.extend(motion.phase), hem.extend(motion.gust)];
        self.spectrum = motion.spectrum;
        if self.timing.y == 0. {
            self.cue = Vec4::ZERO;
            self.spectrogram = bytemuck::Zeroable::zeroed();
            self.balance = Vec4::ZERO;
            self.strokes.fill(Vec4::ZERO);
            self.snare = Vec4::ZERO;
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
            self.snare = line
                .chart
                .snare(line.time)
                .map_or(Vec4::ZERO, |(age, hit)| Vec4::new(age, hit, 0., 0.));
        }
        self.waves.fill(Vec4::ZERO);
        self.fans.fill(Vec4::ZERO);
        if self.cue.w > 0. {
            // The skier keeps to one valley, also where it bends.
            let body = stage.snap.com.x - hill.arc.x(z);
            for (i, (wave, fan)) in self.waves.iter_mut().zip(&mut self.fans).enumerate() {
                let at = ((z / 38.).floor() + WAVES as f64 - i as f64) * 38.;
                let x = hill.arc.near(body + hill.arc.x(at), at);
                let light = ahead(at);
                *wave = Vec4::new((at - z) as f32, light.level, light.pulse, light.bright);
                *fan = Vec4::new(x as f32, hill.height(x, at) as f32, at as f32, 0.);
            }
        }
        self.last_glow((line.duration - line.time) as f32, z as f32);
    }

    pub fn ridge(&self) -> bool {
        self.prism.x > 0.
    }

    pub fn vertices(&self) -> u32 {
        let geometry = if self.prism.x > 0. {
            // Keep the same ranges and order as emit in afterglow.wgsl.
            let crystals = self.ridges.len() as u32 * 4 * 18;
            let wind = 12 * 18 * 6;
            let curtains = u32::from(self.cue.w > 0.) * WAVES as u32 * 2 * 6;
            let flags = self.gates.len() as u32 * 2 * 6;
            let arches = self.gates.len() as u32 * 6;
            crystals + flags + u32::from(self.prism.y > 0.) * (wind + curtains + arches)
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
    use crate::rhythm::{Chart, Stage, decode::Song, line::Impact};

    #[test]
    fn a_nearby_restart_cuts_the_trail_before_the_next_exposure() {
        use crate::{
            game::{GameSession, UiCommand},
            replay::ReplayPlayer,
            rhythm::{Show, player::LEAD},
        };
        use firn_sim::{
            input::{Buttons, InputFrame},
            snapshot::SimEvent,
        };

        let (mut stage, mut line) = Stage::course(
            Chart::read(&Song {
                rate: 8000,
                frames: vec![[0; 2]; 24000],
            }),
            3.,
        );
        let mut show = Show::default();
        for i in 1..=90 {
            let mut input = InputFrame::default();
            if i == 61 {
                input.buttons = Buttons::RESTART;
            }
            stage.advance(&mut line, f64::from(i) / 30. - LEAD, input, false);
            if (59..=60).contains(&i) {
                line.impact = Some(Impact {
                    point: DVec2::X,
                    at: line.time - 0.1,
                    strength: 1.,
                });
            }
            show.stage(&stage, &line, false);
            show.record(&mut stage.recording);
            if i == 61 {
                let first = stage.recording.lights.at(f64::INFINITY).unwrap();
                assert!(first.tails.iter().all(|s| s.left.w == first.timing.x));
            }
        }
        let mut game = GameSession::new_sync(Default::default(), false).unwrap();
        game.apply_command(UiCommand::DropTestHill);
        game.apply_command(UiCommand::Pause);
        game.paused_ridge = Some(Box::new(stage));
        game.enter_replay();
        let clip = game.replay.player.as_ref().unwrap().clip();
        let cut = clip
            .events
            .iter()
            .find(|e| matches!(e.event, SimEvent::Restart))
            .unwrap()
            .record_time;
        let mut trimmed = clip.clone();
        trimmed.snapshots.retain(|s| s.record_time >= cut);
        let mut seek = |game: &mut GameSession, dt: f64| {
            game.apply_command(UiCommand::ReplayScrub(cut + dt));
            let ridge = game.paused_ridge.as_ref().unwrap();
            show.review(game, &ridge.recording);
            show.fit_replay(&ridge.hill, &game.last_snapshot, [[glam::Vec3::X; 2]; 2]);
            let lights: Lights = bytemuck::pod_read_unaligned(show.exposure().unwrap());
            assert_eq!(lights.body.truncate(), game.last_snapshot.com.as_vec3());
            assert_eq!(lights.tails[0].left.x, 1.);
            (lights.counts.x > 0., lights.touchdown.w > 0.)
        };
        assert_eq!(seek(&mut game, -0.002), (true, true));
        let between = seek(&mut game, 0.01);
        assert!(seek(&mut game, 0.25).0);
        assert_eq!(seek(&mut game, 0.01), between);
        game.replay.player = Some(ReplayPlayer::new(
            trimmed,
            &*game.ride.hill,
            Default::default(),
        ));
        let oldest = seek(&mut game, 0.01);
        assert_eq!([between, oldest], [(false, false); 2]);
    }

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
            include_str!("../render/arch.wgsl"),
            include_str!("../render/prism.wgsl"),
            include_str!("../render/signs.wgsl"),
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
            ("swell", offset_of!(Lights, swell)),
            ("fans", offset_of!(Lights, fans)),
            ("spectrogram", offset_of!(Lights, spectrogram)),
            ("strokes", offset_of!(Lights, strokes)),
            ("snare", offset_of!(Lights, snare)),
            ("gates", offset_of!(Lights, gates)),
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
        // Two panels per pair even in reduced motion. The arch over them only moves.
        let still = 3 + 28 * 4 * 18 + crate::rhythm::line::Gate::CAPACITY as u32 * 2 * 6;
        let live = still + 12 * 18 * 6 + crate::rhythm::line::Gate::CAPACITY as u32 * 6;
        assert_eq!(lights.vertices(), 3);
        lights.prism.x = 1.;
        assert_eq!(lights.vertices(), still);
        lights.prism.y = 1.;
        assert_eq!(lights.vertices(), live);
        lights.cue.w = 0.01;
        assert_eq!(lights.vertices(), live + 9 * 12);
        lights.feet.w = 36.;
        lights.counts = Vec4::new(71., 128., 0., 0.);
        assert_eq!(lights.vertices(), live + 9 * 12 + 71 * 12 + 128 * 6);
    }

    #[test]
    fn a_gate_strikes_once_and_keeps_its_crossing_through_the_next_edge() {
        use crate::rhythm::{line::Link, pulse::Pulse};
        use glam::Vec4Swizzles;

        let (stage, mut line) = Stage::course(
            Chart::read(&Song {
                rate: 8000,
                frames: vec![[0; 2]; 32000],
            }),
            4.,
        );
        let gate = Link {
            at: 1.,
            offset: 0.02,
            action: Move::Gate,
            points: 300,
            point: DVec2::new(-3., 85.),
            rail_spin: None,
            transfer: 0.,
        };
        line.time = gate.at;
        line.last_gate = Some(gate);
        let mut lights = History::default().next(&stage.ride, &stage.snap, &line);
        lights.course(&stage, &line, false);
        assert!((0.2..0.6).contains(&lights.reward.w));
        line.time = 1.06;
        line.last = Some(Link {
            action: Move::Carve { right: false },
            at: 1.03,
            point: DVec2::ZERO,
            ..gate
        });
        lights.course(&stage, &line, false);
        assert_eq!(lights.reward.xy(), gate.point.as_vec2());
        assert_eq!(lights.reward.w, 1.);
        assert_eq!(lights.without_trails().reward, Vec4::ZERO);
        lights.course(&stage, &line, true);
        assert_eq!(lights.reward, Vec4::ZERO);
        let mut pulse = Pulse::default();
        pulse.listen(0.99, 1.06, &[], &line, false);
        let hit = pulse.frame(1.06, 1.);
        assert!(!hit.is_silent());
        assert_eq!(hit.left, hit.right);
        assert!(pulse.frame(1.06, 0.).is_silent());
        line.time = 1.38;
        lights.course(&stage, &line, false);
        assert_eq!(lights.reward.w, 0.);
        pulse.listen(1.06, line.time, &[], &line, false);
        assert!(pulse.frame(line.time, 1.).is_silent());
    }

    #[test]
    fn replay_can_quiet_a_recorded_frame_without_losing_gates_or_overwriting_it() {
        use crate::{game::GameSession, rhythm::Show};
        let (mut stage, line) = Stage::course(
            Chart::read(&Song {
                rate: 8000,
                frames: vec![[0; 2]; 24000],
            }),
            3.,
        );
        let mut frame = History::default().next(&stage.ride, &stage.snap, &line);
        frame.course(&stage, &line, false);
        frame.gates[0] = [Vec4::ONE, Vec4::new(4., 5., 1., 0.), Vec4::ZERO];
        frame.touchdown = Vec4::ONE;
        frame.timing = Vec4::ONE;
        frame.counts = Vec4::new(6., 3., 0.2, 1.);
        stage.recording.lights.expose(1., frame);
        let mut game = GameSession::new_sync(Default::default(), false).unwrap();
        let mut show = Show::default();
        for reduced in [false, true, false] {
            game.settings.ui.reduced_motion = reduced;
            show.review(&game, &stage.recording);
            let lights: Lights = bytemuck::pod_read_unaligned(show.exposure().unwrap());
            assert_eq!(lights.prism.y, f32::from(!reduced));
            assert_eq!(lights.gates[0][0], frame.gates[0][0]);
            assert_eq!(
                lights.gates[0][1],
                Vec4::new(4., 5., f32::from(!reduced), 0.)
            );
            if reduced {
                assert_eq!(lights.timing, Vec4::ZERO);
                assert_eq!(lights.touchdown, Vec4::ZERO);
                assert_eq!(lights.counts, Vec4::new(0., 0., 0.2, 0.));
            } else {
                assert!(bytemuck::bytes_of(&lights) == bytemuck::bytes_of(&frame));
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
        let mut initial = 0.;
        for (strength, glowing) in [(0.1, false), (1., true)] {
            line.impact = Some(Impact {
                point: DVec2::new(7., 32.),
                at: 1.,
                strength,
            });
            line.time = 1.;
            lights.course(&stage, &line, false);
            assert!(lights.touchdown.w > initial && lights.touchdown.w < 0.6);
            initial = lights.touchdown.w;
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
    fn downhill_light_previews_the_sound_at_arrival_and_does_not_echo_behind() {
        let mut song = Song {
            rate: 8000,
            frames: vec![[0; 2]; 8000 * 5],
        };
        song.frames[3 * 8000] = [32000, -32000];
        let (mut stage, mut line) = Stage::course(Chart::read(&song), 5.);
        stage.snap.com.z = 38.;
        stage.snap.velocity.z = 19.;
        let mut history = History::default();
        line.time = 2.02;
        let mut lights = history.next(&stage.ride, &stage.snap, &line);
        lights.course(&stage, &line, false);
        let ahead = lights.ridges.iter().find(|r| r.x == 57.).unwrap().w;
        let behind = lights.ridges.iter().find(|r| r.x == 19.).unwrap().w;
        assert!(
            ahead > behind && ahead == line.chart.light(3.02).pulse,
            "{ahead} {behind}"
        );
        stage.snap.velocity.z = 38.;
        lights.course(&stage, &line, false);
        assert_eq!(
            lights.ridges.iter().find(|r| r.x == 57.).unwrap().w,
            line.chart.light(2.52).pulse
        );
        lights.course(&stage, &line, true);
        assert!(lights.ridges.iter().all(|r| r.w == 0.));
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
    fn the_trail_keeps_the_load_and_position_of_each_edge() {
        let mut history = History::default();
        let mut s = Snapshot::default();
        let first = history.sample(&s, 0., 0.4, -0.7, 0.)[0];
        s.skis[0].pose.p.x += 2.;
        s.skis[1].pose.p.x += 2.;
        let trail = history.sample(&s, 0.05, 0., 0.6, 0.25);
        assert_eq!(trail[0].accent.y, 0.6);
        assert_eq!(trail[0].left.x, first.left.x + 2.);
        assert_eq!(trail[2].left, first.left);
        assert_eq!(trail[2].accent.y, -0.7);
        // Rejoining cannot draw a strand across the cut.
        s.com.z += 30.;
        let fresh = history.sample(&s, 0.1, 0., 0., 0.);
        assert!(fresh.iter().all(|sample| sample.left.w == 0.1));
    }

    #[test]
    fn a_flag_that_is_down_lies_on_the_snow_and_not_in_it() {
        // Level, gentle, steep, and up the far side of a roll.
        for slope in [0_f64, 4., 15., 38., -8.] {
            let fall = slope.to_radians().tan();
            let down = flat(FLAG * fall);
            for up in [0.9, 1.72, FLAG] {
                let above = up * down.cos() + up * down.sin() * fall;
                assert!((0.05..0.35).contains(&above), "{slope} {up}: {above:.2}");
            }
        }
    }
}
