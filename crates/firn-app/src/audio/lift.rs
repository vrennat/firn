//! Sound from the moving lifts. The skier hears a car at its drawn
//! location, the wheels at a tower, and a single strike at the bell
//! overlooking the arrival platform. All three follow the run clock.

use super::Listener;
use super::dsp::{OnePoleLp, Smoother, TakeRng, flush_denormal};
use firn_world::{
    World,
    scenery::{LiftKind, Model},
};
use glam::{DVec3, Vec3Swizzles};

fn ears(out: &mut [f32; 2], delta: DVec3, right: DVec3, range: f64, level: f64) {
    let d = delta.length();
    if d >= range {
        return;
    }
    let pan = delta.dot(right) / d.max(1.);
    let gain = level * (1. - d / range) / (1. + (d / 31.).powi(2)).sqrt();
    for (ear, side) in out.iter_mut().zip([-1., 1.]) {
        *ear = ear.max((gain * (0.54 + 0.45 * pan * side).sqrt()) as f32);
    }
}

impl Listener {
    pub(super) fn lifts(&mut self, world: &World, ear: DVec3, right: DVec3, time: f64) {
        if !world.ropes().iter().any(|r| r.kind == LiftKind::Gondola) {
            return;
        }
        let mut bell = None;
        world.things(ear.x, ear.z, 115., &mut |thing| {
            if thing.model == Model::Bell {
                let at = thing.position + DVec3::Y * thing.size * 2.;
                if bell.is_none_or(|p: DVec3| p.distance_squared(ear) > at.distance_squared(ear)) {
                    bell = Some(at);
                }
            }
        });
        if let Some(at) = bell {
            ears(&mut self.bell, at - ear, right, 115., 1.);
        }
        for rope in world.ropes().iter().filter(|r| r.kind == LiftKind::Gondola) {
            let (Some(&bottom), Some(&top)) = (rope.posts.first(), rope.posts.last()) else {
                continue;
            };
            // Skip a distant cable before evaluating the moving cabins.
            let along = rope.along();
            let delta = (ear - bottom).xz();
            let to_line = delta - along * delta.dot(along).clamp(0., (top - bottom).xz().length());
            if to_line.length_squared() > 110. * 110. {
                continue;
            }
            for car in rope.carriers(time) {
                let offset = car.position - ear;
                if offset.length_squared() > 108. * 108. {
                    continue;
                }
                ears(&mut self.cable, offset, right, 76., 1.);
                if let Some(at) = bell {
                    let terminal = if car.front.dot(along) > 0. {
                        top
                    } else {
                        bottom
                    };
                    self.arrival |= terminal.distance_squared(at) < 70. * 70.
                        && car.position.distance_squared(terminal)
                            < rope.gauge().powi(2) + 1.2 * 1.2;
                }
                for &tower in &rope.posts {
                    let d2 = car.position.distance_squared(tower) - rope.gauge().powi(2);
                    if d2 > 9. {
                        continue;
                    }
                    // Two banks of wheels, one on each side of a tower.
                    let wheel = (d2.max(0.).sqrt() - 1.25).abs();
                    let pressure = (1. - wheel / 0.72).clamp(0., 1.);
                    ears(
                        &mut self.rollers,
                        tower - ear,
                        right,
                        88.,
                        pressure * pressure,
                    );
                }
            }
        }
    }
}

/// Damped vibration of a piece of metal after a strike.
struct Mode {
    feedback: f32,
    loss: f32,
    gain: f32,
    state: [f32; 2],
}

impl Mode {
    fn new(sr: f32, hz: f32, decay: f32, gain: f32) -> Self {
        let pole = (-1. / (sr * decay)).exp();
        let (sin, cos) = (std::f32::consts::TAU * hz / sr).sin_cos();
        Self {
            feedback: 2. * pole * cos,
            loss: pole * pole,
            gain: sin * gain,
            state: [0.; 2],
        }
    }

    fn ring(&mut self, hit: f32) -> f32 {
        let [a, b] = self.state;
        let y = flush_denormal(self.feedback * a - self.loss * b + self.gain * hit);
        self.state = [y, a];
        y
    }
}

/// The frame thread supplies gains. The callback smooths them and keeps
/// the same vibration going when a camera turns or a frame is held.
pub(super) struct Machinery {
    sr: f32,
    noise: TakeRng,
    drive: OnePoleLp,
    grit: OnePoleLp,
    metal: [Mode; 4],
    strike: f32,
    waiting: usize,
    was_at_station: bool,
    target: [[f32; 2]; 3],
    gain: [[Smoother; 2]; 3],
    awake: usize,
}

impl Machinery {
    pub fn new(sr: f32) -> Self {
        Self {
            sr,
            noise: TakeRng::new(31, 662),
            drive: OnePoleLp::new(132., sr),
            grit: OnePoleLp::new(1280., sr),
            metal: [
                Mode::new(sr, 274.7, 0.83, 0.47),
                Mode::new(sr, 531.2, 0.60, 0.83),
                Mode::new(sr, 675.3, 0.37, 0.44),
                Mode::new(sr, 1464.8, 0.12, 0.35),
            ],
            strike: 0.,
            waiting: 0,
            was_at_station: false,
            target: [[0.; 2]; 3],
            gain: [0.042, 0.009, 0.032].map(|t| [Smoother::new(0., t, sr); 2]),
            awake: 0,
        }
    }

    pub fn update(&mut self, listener: &Listener) {
        self.target = [listener.cable, listener.rollers, listener.bell];
        if listener.arrival && !self.was_at_station && self.waiting == 0 {
            self.strike = 1.;
            // Adjacent platforms can open their doors together.
            self.waiting = (self.sr * 5.) as usize;
        }
        self.was_at_station = listener.arrival;
        if self.target.iter().flatten().any(|&g| g > 0.) {
            self.awake = self.sr as usize;
        }
    }

    pub fn next(&mut self) -> [f32; 2] {
        if self.awake == 0 && self.waiting == 0 {
            return [0.; 2];
        }
        self.awake = self.awake.saturating_sub(1);
        self.waiting = self.waiting.saturating_sub(1);
        let noise = self.noise.unit() * 2. - 1.;
        let roll = self.drive.process(noise);
        let contact = self.grit.process(noise) - roll;
        let hit = std::mem::take(&mut self.strike);
        let bell: f32 = self.metal.iter_mut().map(|m| m.ring(hit)).sum();
        let sounds = [
            0.135 * roll + 0.012 * contact,
            0.25 * roll + 0.14 * contact,
            0.066 * bell,
        ];
        std::array::from_fn(|ear| {
            let mut sample = 0.;
            for (i, source) in sounds.iter().enumerate() {
                sample += source * self.gain[i][ear].step(self.target[i][ear]);
            }
            sample
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{SoundState, Synth, channel::StateTripleBuffer};
    use firn_sim::terrain::Terrain;

    #[test]
    fn cabin_passes_both_ears_and_the_arrival_bell_stays_at_its_lodge() {
        let world = World::build(firn_world::mountain(firn_world::HOME).unwrap()).unwrap();
        let (x, z) = world.mountain().drops[0].at;
        let at = DVec3::new(x, world.height(x, z) + 1.4, z);
        let listen = |p, right, time| {
            let mut ear = Listener::default();
            ear.lifts(&world, p, right, time);
            ear
        };
        let mut first = None;
        let mut synth = Machinery::new(48_000.);
        let mut strikes = 0;
        let mut close = 0_f32;
        let mut rollers = 0_f32;
        for n in 0..60 * 45 {
            let time = n as f64 / 60.;
            let left = listen(at, -DVec3::X, time);
            let right = listen(at, DVec3::X, time);
            assert_eq!(left.bell, [right.bell[1], right.bell[0]]);
            assert_eq!(left.cable, [right.cable[1], right.cable[0]]);
            assert_eq!(left.rollers, [right.rollers[1], right.rollers[0]]);
            assert!(left.bell[0] > left.bell[1]);
            // Multiple lifts can reach the lodge within seconds. Count
            // strikes at the speaker, including the five-second lockout.
            synth.update(&left);
            if synth.strike > 0. {
                assert!(left.arrival);
                first.get_or_insert(time);
                strikes += 1;
            }
            for _ in 0..800 {
                synth.next();
            }
            close = close.max(left.cable[0]);
            rollers = rollers.max(left.rollers[0]);
        }
        eprintln!(
            "Bell House: {strikes} strikes in 45 s, first at {first:?}, cabin {close:.3}, wheel {rollers:.3}"
        );
        assert!((2..=5).contains(&strikes));
        assert!(close > 0.1 && rollers > 0.05);
        let quiet = listen(DVec3::new(20., 1900., 3000.), DVec3::X, 1.);
        assert_eq!(quiet, Listener::default());
    }

    #[test]
    fn bell_is_a_single_decaying_strike_at_each_output_rate() {
        for sr in [8000, 44100, 48000, 96000, 192000] {
            let mut bank = Machinery::new(sr as f32);
            let here = Listener {
                bell: [1., 0.1],
                arrival: true,
                ..Default::default()
            };
            let mut energy = [0.; 2];
            let mut tail = 0.;
            for i in 0..sr * 6 {
                if i % 32 == 0 {
                    bank.update(&here);
                }
                let out = bank.next();
                assert!(out.iter().all(|v| v.is_finite() && v.abs() < 0.2));
                if i < sr / 2 {
                    for j in 0..2 {
                        energy[j] += out[j].powi(2);
                    }
                } else if i > sr * 5 {
                    tail += out[0].powi(2);
                }
            }
            assert!(energy[0] > 0.001 && energy[0] > energy[1] * 80.);
            assert!(
                tail < energy[0] * 0.0001,
                "{sr} Hz tail {tail} first {:?}",
                energy
            );
        }
    }

    #[test]
    fn rolling_lift_uses_the_ambience_bus_including_mute_and_pause() {
        let listener = Listener {
            cable: [0.42, 0.16],
            rollers: [0.14, 0.65],
            bell: [0.8, 0.1],
            arrival: true,
            ..Default::default()
        };
        let mut s = SoundState {
            listener,
            ..Default::default()
        };
        s.volumes.wind = 0.;
        s.volumes.snow = 0.;
        s.volumes.ambience = 1.;
        let tb = StateTripleBuffer::default();
        let (mut send, mut receive) = (0, 1);
        tb.publish(&mut send, &s);
        let heard = tb.fetch(&mut receive).unwrap();
        assert_eq!(heard.listener, listener);
        let mut synth = Synth::new(48000., Default::default());
        let mut buf = vec![0.; 96000];
        synth.set_state(heard);
        synth.render(&mut buf);
        assert!(buf.iter().any(|v| v.abs() > 0.005));
        for paused in [false, true] {
            s.volumes.ambience = if paused { 1. } else { 0. };
            s.volumes.paused = paused;
            synth.set_state(s);
            synth.render(&mut buf);
            assert!(buf[80000..].iter().all(|&x| x.abs() < 1e-6));
        }
    }
}
