//! Public Alderhorn has one sky over the same snow. Only the live game
//! reads the clock. A replay or movie looks up the sky by simulation time.
use super::{Now, Ride};
use crate::render::{Hour, TimeOfDay};

const DAY: u32 = 40 * 60 * 1000;
const WEATHER: u32 = 13 * 60 * 1000;
pub(crate) const PERIOD: u32 = 13 * DAY;

// A gentle sunrise and sunset, with no change of direction for the shadows.
const LIGHTS: [(u32, TimeOfDay); 7] = [
    (0, TimeOfDay::Dawn),
    (350, TimeOfDay::Morning),
    (800, TimeOfDay::Midday),
    (1340, TimeOfDay::LowSun),
    (1620, TimeOfDay::Alpenglow),
    (1900, TimeOfDay::Night),
    (2190, TimeOfDay::Night),
];

fn light(ms: u32) -> (TimeOfDay, Hour, f32) {
    let at = ms % DAY;
    let i = LIGHTS.partition_point(|&(t, _)| t * 1000 <= at);
    let (start, a) = LIGHTS[i - 1];
    let (end, b) = LIGHTS
        .get(i)
        .copied()
        .unwrap_or((DAY / 1000, TimeOfDay::Dawn));
    let t = (at - start * 1000) as f32 / ((end - start) * 1000) as f32;
    let t = t * t * (3. - 2. * t);
    let blend = |x: f32, y: f32| x + (y - x) * t;
    let rgb = |x: [f32; 3], y: [f32; 3]| std::array::from_fn(|k| blend(x[k], y[k]));
    let (_, d0, a0, e0) = a.lighting();
    let (_, d1, a1, e1) = b.lighting();
    let night = blend(
        f32::from(a == TimeOfDay::Night),
        f32::from(b == TimeOfDay::Night),
    );
    let hour = Hour {
        night: night >= 0.5,
        sun: TimeOfDay::Midday.lighting().0,
        direct: rgb(d0, d1),
        ambient: rgb(a0, a1),
        exposure: blend(e0, e1),
    };
    (if t < 0.5 { a } else { b }, hour, night)
}

fn weather(ms: u32) -> Now {
    // A cloud bank arrives before the flakes and clears after them.
    let t = (ms % WEATHER) as f64 / f64::from(WEATHER);
    let distance = (t - 0.25).abs();
    let distance = distance.min(1. - distance);
    let clouds = firn_sim::math::smoothstep(0.42, 0.04, distance);
    let snow = firn_sim::math::smoothstep(0.22, 0.035, distance);
    Now {
        cloud: 0.15 + 0.8 * clouds,
        murk: 0.04 + 0.38 * clouds + 0.42 * snow,
        snow: 0.65 * snow,
        sea: 0.,
    }
}

impl Ride {
    fn phase(&self, time: f64) -> Option<u32> {
        let tick = (time * 1000.).round() as u64;
        let n = self.sky.partition_point(|&(at, _)| at <= tick);
        let &(start, phase) = self.sky.get(n.checked_sub(1)?)?;
        Some((phase + ((tick - start) % u64::from(PERIOD)) as u32) % PERIOD)
    }

    pub fn public_light(&self, time: f64) -> Option<(Hour, f32)> {
        let (_, hour, night) = light(self.phase(time)?);
        Some((hour, night))
    }

    pub(super) fn public_weather(&self, time: f64) -> Option<Now> {
        self.phase(time).map(weather)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn sync_sky(&mut self, ms: u32) {
        if self.began_with_playback() || self.place() != firn_world::HOME {
            return;
        }
        let tick = self.snapshot().tick;
        // Let the sim clock carry a run. Re-anchor after pauses, slow
        // frames and other interruptions, without recording a wall date.
        if let Some(phase) = self.phase(self.snapshot().time) {
            let gap = phase.abs_diff(ms);
            if gap.min(PERIOD - gap) < 100 {
                return;
            }
        }
        let ticks: u64 = self.inputs.iter().map(|&(_, n)| u64::from(n)).sum();
        let start = tick.saturating_sub(ticks);
        let phase = (ms + PERIOD - (tick - start) as u32) % PERIOD;
        self.mark_sky(start, phase);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn mark_sky(&mut self, tick: u64, ms: u32) {
        let mark = |sky: &mut Vec<(u64, u32)>| {
            if let Some((_, phase)) = sky.last_mut().filter(|(at, _)| *at == tick) {
                *phase = ms;
            } else {
                sky.push((tick, ms));
            }
        };
        mark(&mut self.sky);
        if let Some(rec) = &mut self.recording {
            mark(&mut rec.sky);
        }
    }

    pub(crate) fn sky_now(&self) -> Option<(&'static str, &'static str)> {
        let ms = self.phase(self.snapshot().time)?;
        Some(labels(ms))
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn cycle_ms(seconds: f64) -> u32 {
    ((seconds * 1000.).round() as u64 % u64::from(PERIOD)) as u32
}

pub(crate) fn labels(ms: u32) -> (&'static str, &'static str) {
    let sky = weather(ms);
    let conditions = if sky.snow > 0.45 {
        "Snowstorm"
    } else if sky.snow > 0.03 {
        "Snow flurries"
    } else if sky.cloud > 0.5 {
        "Cloudy"
    } else {
        "Clear"
    };
    (light(ms).0.label(), conditions)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::{game::GameSession, settings::UserSettings};
    use firn_sim::input::InputFrame;

    #[test]
    fn shared_sky_blends_across_every_boundary_with_one_shadow_direction() {
        let (_, noon, _) = light(800_000);
        let mut previous = light(DAY - 16);
        for at in (0..DAY).step_by(16) {
            let (_, hour, night) = light(at);
            assert_eq!(hour.sun, noon.sun);
            let old = previous.1;
            let channels =
                |h: Hour, n| h.direct.into_iter().chain(h.ambient).chain([h.exposure, n]);
            for (a, b) in channels(hour, night).zip(channels(old, previous.2)) {
                assert!((a - b).abs() < 0.0002, "{at} {a} {b}");
            }
            previous = light(at);
        }
        assert_eq!(light(2_040_000).2, 1.);
        assert_eq!(weather(975_000).snow, 0.65);
        assert_eq!(weather(650_000).snow, 0.);
        assert_eq!(weather(0), weather(WEATHER));
        assert_eq!(light(0).1.direct, light(DAY).1.direct);
        assert_eq!(cycle_ms(31_200.), 0);
    }

    #[test]
    fn shared_sky_late_join_pause_seek_and_input_playback() {
        let mut settings = UserSettings::default();
        settings.choose_place(firn_world::HOME);
        settings.run.time_of_day = TimeOfDay::Night;
        let mut g = GameSession::new_sync(settings, true).unwrap();
        g.lobby.shared = true;
        g.drop_in_sync().unwrap();
        let ride = &mut g.ride;
        assert!(!ride.sim().unwrap().setup.night_shift);
        assert!(ride.public_light(0.).is_none());
        ride.start_recording(None);
        let epoch = 1_800_000_000.;
        for n in 1..=100 {
            ride.advance(0.016, InputFrame::default());
            let now = epoch + n as f64 * 0.016 + if n > 50 { 75. } else { 0. };
            ride.sync_sky(cycle_ms(now));
            assert_eq!(ride.phase(ride.snapshot().time), Some(cycle_ms(now)));
        }
        assert_eq!(ride.sky.len(), 2);
        let copy = ride.stop_recording().unwrap();
        assert_eq!(copy.sky, ride.sky);
        let reread = super::super::RecordedRun::read(&ron::to_string(&copy).unwrap())
            .unwrap()
            .0;
        ride.start_playback(reread).unwrap();
        ride.sync_sky(1);
        for t in [1.5, 0.25, 1., 0.1] {
            let ms = cycle_ms(epoch + t + if t > 0.8 { 75. } else { 0. });
            assert_eq!(ride.phase(t), Some(ms));
            assert_eq!(ride.weather(t), weather(ms));
        }
        let mut old = copy;
        old.sky.clear();
        let text = ron::to_string(&old).unwrap();
        assert!(!text.contains("sky:["));
        ride.start_playback(super::super::RecordedRun::read(&text).unwrap().0)
            .unwrap();
        assert!(ride.public_light(0.).is_none());
        g.lobby.shared = false;
        g.drop_in_sync().unwrap();
        assert!(g.ride.sim().unwrap().setup.night_shift);
        assert!(g.ride.public_light(0.).is_none());
    }
}
