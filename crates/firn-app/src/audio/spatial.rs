//! Optional fixed headphone rendering on macOS. Skiing uses the camera as
//! the listener. Music, menu sounds, recordings and other outputs stay stereo.

use super::{SoundState, Synth, engine::CALLBACK_CHUNK_FRAMES as N};
use std::{
    ffi::c_void,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering},
    },
};

const CHANNELS: usize = 8;

unsafe extern "C" {
    fn firn_space_headphones() -> bool;
    fn firn_space_new(rate: f64, channels: u32, stride: u32) -> *mut c_void;
    fn firn_space_mix(
        mixer: *mut c_void,
        frames: u32,
        input: *const [f32; N],
        azimuth: *const f32,
        output: *mut [f32; N],
    ) -> i32;
    fn firn_space_drop(mixer: *mut c_void);
}

// The device callback never waits. During the worker's pointer exchange it
// can always use the stereo samples. Only a worker may reclaim an old unit.
#[derive(Default)]
struct Slot {
    unit: AtomicPtr<c_void>,
    occupied: AtomicBool,
    published: AtomicUsize,
}

impl Slot {
    fn enter(&self) -> Option<Access<'_>> {
        self.occupied
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()
            .map(|_| Access(self))
    }
}

struct Access<'a>(&'a Slot);

impl Drop for Access<'_> {
    fn drop(&mut self) {
        self.0.occupied.store(false, Ordering::Release);
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let unit = *self.unit.get_mut();
        if !unit.is_null() {
            // SAFETY: the last owner has exclusive access after all renders.
            unsafe { firn_space_drop(unit) };
        }
    }
}

#[derive(Clone)]
struct Prepare {
    slot: Arc<Slot>,
    route: Arc<AtomicUsize>,
    rate: u32,
}

impl Prepare {
    fn run(self, revision: usize, headphones: impl FnOnce() -> bool) {
        if self.route.load(Ordering::Acquire) != revision || !headphones() {
            return;
        }
        // SAFETY: the constructor retains no Rust memory. It checks both
        // dimensions before creating the mixer, and returns null on failure.
        let mut unit = unsafe { firn_space_new(self.rate.into(), CHANNELS as u32, N as u32) };
        if unit.is_null() {
            return;
        }
        // Wait only on this preparation thread, outside the device callback.
        // A delayed open must never revive a route that has gone away.
        while self.route.load(Ordering::Acquire) == revision {
            if let Some(_access) = self.slot.enter() {
                if self.route.load(Ordering::Acquire) == revision {
                    unit = self.slot.unit.swap(unit, Ordering::Relaxed);
                    self.slot.published.store(revision, Ordering::Relaxed);
                }
                break;
            }
            std::thread::yield_now();
        }
        if !unit.is_null() {
            // SAFETY: this is either a superseded, unpublished unit or the
            // old one taken under exclusive access after its last render.
            unsafe { firn_space_drop(unit) };
        }
    }
}

// Game thread and stream owner meet at stream open or a preference change.
// The route can also change in place without CPAL reopening the stream.
#[derive(Default)]
pub(super) struct Setup {
    request: Mutex<Request>,
    route: Arc<AtomicUsize>,
    changed: AtomicBool,
}

#[derive(Default)]
struct Request {
    enabled: bool,
    stereo: Option<Prepare>,
}

impl Request {
    fn next(&self) -> Option<(Prepare, usize)> {
        if !self.enabled {
            return None;
        }
        let job = self.stereo.clone()?;
        let revision = job.route.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        Some((job, revision))
    }
}

fn start(request: Option<(Prepare, usize)>) {
    if let Some((job, revision)) = request {
        let _ = std::thread::Builder::new()
            .name("firn-headphones".into())
            .spawn(move || {
                job.run(revision, || {
                    // SAFETY: reads only the default output's terminal type.
                    unsafe { firn_space_headphones() }
                })
            });
    }
}

// Keep the output dry until CPAL has installed the default-device listener.
// A device change before registration has no corresponding notification.
pub(super) struct Connection<'a> {
    setup: &'a Setup,
    stereo: Option<Prepare>,
}

impl Connection<'_> {
    pub fn opened(self) {
        start(self.attach());
    }

    fn attach(self) -> Option<(Prepare, usize)> {
        let mut r = self.setup.request.lock().ok()?;
        r.stereo = self.stereo;
        r.next()
    }
}

impl Setup {
    // Device notifications may come from a real-time thread. Revert to
    // stereo immediately, defer the device query to a worker on next update.
    pub fn rerouted(&self) {
        self.route.fetch_add(1, Ordering::AcqRel);
        self.changed.store(true, Ordering::Release);
    }

    pub fn update(&self, enabled: bool, toggled: bool) {
        start(self.change(enabled, toggled));
    }

    fn change(&self, enabled: bool, toggled: bool) -> Option<(Prepare, usize)> {
        if !self.changed.swap(false, Ordering::Acquire) && !toggled {
            return None;
        }
        let mut r = self.request.lock().ok()?;
        r.enabled = enabled;
        r.next()
    }

    pub fn allocate(&self, rate: u32, channels: usize) -> (Output, Connection<'_>) {
        let slot = Arc::default();
        let connection = Connection {
            setup: self,
            stereo: (channels == 2).then(|| Prepare {
                slot: Arc::clone(&slot),
                route: self.route.clone(),
                rate,
            }),
        };
        let out = Output {
            slot,
            route: self.route.clone(),
            last: 0,
            failed: false,
            blend: 0.,
            step: 1. / (rate as f32 * 0.02).max(1.),
            sources: Box::new(Sources::default()),
            ears: Box::new([[0.; N]; 2]),
        };
        (out, connection)
    }
}

pub(super) struct Sources {
    mono: [[f32; N]; CHANNELS],
    direct: [[f32; 2]; N],
    gain: [f32; N],
}

impl Default for Sources {
    fn default() -> Self {
        Self {
            mono: [[0.; N]; CHANNELS],
            direct: [[0.; 2]; N],
            gain: [0.; N],
        }
    }
}

impl Sources {
    pub fn put(&mut self, i: usize, samples: [f32; CHANNELS], direct: [f32; 2], gain: f32) {
        for (bus, sample) in self.mono.iter_mut().zip(samples) {
            bus[i] = sample;
        }
        self.direct[i] = direct;
        self.gain[i] = gain;
    }
}

// Left/right powers already follow the lens. Keep the two voices on
// their own sides as skiers pass us or the wind changes from head to tail.
fn bearings(state: &SoundState) -> [f32; CHANNELS] {
    let [left, right] = state.listener.ahead;
    let gust = 90. - 36. * state.wind_azimuth.cos();
    [
        -38.,
        38.,
        -90. + 68. * left,
        90. - 68. * right,
        -gust,
        gust,
        -116.,
        116.,
    ]
}

pub(super) struct Output {
    slot: Arc<Slot>,
    route: Arc<AtomicUsize>,
    last: usize,
    failed: bool,
    blend: f32,
    step: f32,
    sources: Box<Sources>,
    ears: Box<[[f32; N]; 2]>,
}

impl Output {
    pub fn render(&mut self, synth: &mut Synth, out: &mut [f32]) {
        self.mix(synth, out);
        synth.finish(out);
    }

    // A route change replaces the input of the master bus. Its lookahead,
    // limiter and filter history continue to belong to this stream.
    fn mix(&mut self, synth: &mut Synth, out: &mut [f32]) {
        let state = synth.perspective();
        let on = state.volumes.spatial;
        let n = out.len() / 2;
        let revision = self.route.load(Ordering::Acquire);
        if revision != self.last {
            self.last = revision;
            self.blend = 0.;
            self.failed = false;
        }
        if (!on && self.blend == 0.) || self.failed || !(1..=N).contains(&n) {
            return synth.sources(out, None);
        }
        let Some(access) = self.slot.enter() else {
            return synth.sources(out, None);
        };
        let unit = self.slot.unit.load(Ordering::Relaxed);
        if unit.is_null() || self.slot.published.load(Ordering::Relaxed) != revision {
            drop(access);
            return synth.sources(out, None);
        }
        let angles = bearings(state);
        // A block can end with a fully paused menu, which has no world samples.
        *self.sources = Sources::default();
        synth.sources(out, Some(&mut self.sources));
        // SAFETY: this stream is the sole renderer. Its slot stays alive
        // during the synchronous pull and the mixer retains no slice. The
        // constructor verified the layouts, and n fits each channel.
        let result = unsafe {
            firn_space_mix(
                unit,
                n as u32,
                self.sources.mono.as_ptr(),
                angles.as_ptr(),
                self.ears.as_mut_ptr(),
            )
        };
        drop(access);
        if result != 0
            || self
                .ears
                .iter()
                .any(|ear| ear[..n].iter().any(|v| !v.is_finite()))
        {
            // Keep the dry samples from this very block. Never replay a
            // contact, pop an event twice or dispose the unit in a callback.
            self.failed = true;
            self.blend = 0.;
        } else if self.route.load(Ordering::Acquire) == revision {
            let step = if on { self.step } else { -self.step };
            for (i, pair) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                self.blend = (self.blend + step).clamp(0., 1.);
                let gain = self.sources.gain[i];
                if gain == 0. {
                    continue;
                }
                for (side, dry) in pair.iter_mut().enumerate() {
                    let wet = (self.ears[side][i] + self.sources.direct[i][side]) * gain;
                    *dry += self.blend * (wet - *dry);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
