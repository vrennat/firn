//! Lift cars, tower wheels and the groomer engine.
//! Moving sources follow their drawn positions on the run clock.

use super::Listener;
use super::dsp::{OnePoleLp, Smoother, TakeRng};
use firn_world::{World, scenery::Rope};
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
        if let Some(t) = world.working_groomer(ear.x, ear.z, 68., time) {
            let hood = t.point(DVec3::new(0., 1.3, -1.1));
            ears(&mut self.engine, hood - ear, right, 65., 0.8);
        }
        for rope in world.ropes() {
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
                for &tower in &rope.posts {
                    let d2 = car.position.distance_squared(tower) - Rope::GAUGE.powi(2);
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

/// The frame thread supplies gains. The callback smooths them and keeps
/// the same vibration going when a camera turns or a frame is held.
pub(super) struct Machinery {
    sr: f32,
    noise: TakeRng,
    drive: OnePoleLp,
    grit: OnePoleLp,
    motor: f32,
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
            motor: 0.,
            target: [[0.; 2]; 3],
            gain: [0.042, 0.009, 0.05].map(|t| [Smoother::new(0., t, sr); 2]),
            awake: 0,
        }
    }

    pub fn update(&mut self, listener: &Listener) {
        self.target = [listener.cable, listener.rollers, listener.engine];
        if self.target.iter().flatten().any(|&g| g > 0.) {
            self.awake = self.sr as usize;
        }
    }

    pub fn next(&mut self) -> [f32; 2] {
        if self.awake == 0 {
            return [0.; 2];
        }
        self.awake = self.awake.saturating_sub(1);
        let noise = self.noise.unit() * 2. - 1.;
        let roll = self.drive.process(noise);
        let contact = self.grit.process(noise) - roll;
        // Low exhaust pulses and a little broadband track chatter.
        self.motor = (self.motor + 39. / self.sr).fract();
        let cycle = self.motor * std::f32::consts::TAU;
        let engine =
            0.015 * cycle.sin() + 0.009 * (2. * cycle).sin() + 0.044 * roll + 0.008 * contact;
        let sounds = [
            0.135 * roll + 0.012 * contact,
            0.25 * roll + 0.14 * contact,
            engine,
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
    fn moving_cabins_and_tower_wheels_follow_the_listener() {
        let world = World::build(firn_world::mountain(firn_world::HOME).unwrap()).unwrap();
        let (x, z) = world.mountain().drops[0].at;
        let at = DVec3::new(x, world.height(x, z) + 1.4, z);
        let listen = |p, right, time| {
            let mut ear = Listener::default();
            ear.lifts(&world, p, right, time);
            ear
        };
        let mut close = 0_f32;
        let mut rollers = 0_f32;
        for n in 0..60 * 45 {
            let time = n as f64 / 60.;
            let left = listen(at, -DVec3::X, time);
            let right = listen(at, DVec3::X, time);
            assert_eq!(left.cable, [right.cable[1], right.cable[0]]);
            assert_eq!(left.rollers, [right.rollers[1], right.rollers[0]]);
            close = close.max(left.cable[0]);
            rollers = rollers.max(left.rollers[0]);
        }
        assert!(close > 0.1 && rollers > 0.05);
        let quiet = listen(DVec3::new(20., 1900., 3000.), DVec3::X, 1.);
        assert_eq!(quiet, Listener::default());
    }

    #[test]
    fn groomer_engine_follows_the_hood_and_falls_silent_at_a_distance() {
        let mut world = World::build(firn_world::home()).unwrap();
        let listen = |w: &World, x, z, time| {
            let mut ear = Listener::default();
            ear.lifts(w, DVec3::new(x, w.height(x, z) + 1.4, z), DVec3::X, time);
            ear.engine
        };
        assert_eq!(listen(&world, 345., 1400., 0.), [0.; 2]);
        world.set_night_shift(true);
        let right = listen(&world, 345., 1400., 0.);
        let left = listen(&world, 345., 1400., 95.);
        assert!(right[1] > right[0] && left[0] > left[1]);
        assert_eq!(listen(&world, 345., 1400., 44.), [0.; 2]);
        let mut motor = Machinery::new(48000.);
        motor.update(&Listener {
            engine: right,
            ..Default::default()
        });
        let mut peak = 0f32;
        for _ in 0..24000 {
            peak = peak.max(motor.next()[1].abs());
        }
        assert!((0.005..0.05).contains(&peak), "{peak}");
    }

    #[test]
    fn rolling_lift_uses_the_ambience_bus_including_mute_and_pause() {
        let listener = Listener {
            cable: [0.42, 0.16],
            rollers: [0.14, 0.65],
            engine: [0.33, 0.52],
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
