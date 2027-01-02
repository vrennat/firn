//! Lock-free, `unsafe`-free single-producer single-consumer channels between the
//! game thread and the real-time audio callback.
//!
//! - [`StateTripleBuffer`]: wait-free triple buffer of `AtomicU32` words carrying
//!   [`SoundState`] snapshots without torn reads or spinning.
//! - [`EventRing`]: bounded lock-free SPSC ring buffer carrying [`SoundEvent`]s.

use std::sync::atomic::{AtomicU8, AtomicU32, AtomicUsize, Ordering};

use firn_sim::grind::Matter;
use firn_sim::snow::SurfaceKind;

use crate::audio::params::{Ambience, MixVolumes, SkiSoundState, SoundEvent, SoundState, UiSound};

const STATE_WORDS: usize = 59;
const DIRTY_BIT: u8 = 0x04;
const IDX_MASK: u8 = 0x03;

fn surface_to_u32(kind: SurfaceKind) -> u32 {
    kind as u32
}

fn u32_to_surface(v: u32) -> SurfaceKind {
    match v {
        0 => SurfaceKind::Powder,
        1 => SurfaceKind::Groomed,
        2 => SurfaceKind::WindPack,
        3 => SurfaceKind::Ice,
        4 => SurfaceKind::Crust,
        5 => SurfaceKind::Wet,
        6 => SurfaceKind::Hoar,
        7 => SurfaceKind::Rock,
        _ => SurfaceKind::Powder,
    }
}

fn matter_to_u32(kind: Matter) -> u32 {
    kind as u32
}

fn u32_to_matter(v: u32) -> Matter {
    match v {
        1 => Matter::Plastic,
        2 => Matter::Wood,
        _ => Matter::Steel,
    }
}

/// Two bits: 0 off a rail, else 1 more than what it is made of.
fn rail_bits(rail: Option<Matter>) -> u32 {
    rail.map_or(0, |m| 1 + matter_to_u32(m))
}

fn pack_state(state: &SoundState) -> [u32; STATE_WORDS] {
    let s = state.sanitized();
    let flags: u32 = u32::from(s.airborne)
        | (u32::from(s.crashed) << 1)
        | (u32::from(s.volumes.paused) << 2)
        | (u32::from(s.skis[0].attached) << 3)
        | (u32::from(s.skis[1].attached) << 4)
        | (u32::from(s.listener.support) << 5)
        | (u32::from(s.rising) << 6)
        | ((surface_to_u32(s.skis[0].surface) & 0x0F) << 8)
        | ((surface_to_u32(s.skis[1].surface) & 0x0F) << 12)
        | (rail_bits(s.skis[0].rail) << 16)
        | (rail_bits(s.skis[1].rail) << 18)
        | (u32::from(s.volumes.spatial) << 20);

    [
        flags,
        s.speed.to_bits(),
        s.airspeed.to_bits(),
        s.wind_azimuth.to_bits(),
        s.head_yaw.to_bits(),
        s.ambience.wind_speed.to_bits(),
        s.ambience.murk.to_bits(),
        s.ambience.altitude.to_bits(),
        s.ambience.trees_nearby.to_bits(),
        s.volumes.master.to_bits(),
        s.volumes.snow.to_bits(),
        s.volumes.wind.to_bits(),
        s.volumes.ambience.to_bits(),
        s.volumes.ui.to_bits(),
        // Ski 0
        s.skis[0].speed.to_bits(),
        s.skis[0].load.to_bits(),
        s.skis[0].side_force.to_bits(),
        s.skis[0].slip_speed.to_bits(),
        s.skis[0].slip_angle.to_bits(),
        s.skis[0].edge_angle.to_bits(),
        s.skis[0].sinkage.to_bits(),
        s.skis[0].grip_used.to_bits(),
        s.skis[0].spray_rate.to_bits(),
        s.skis[0].hardness.to_bits(),
        s.skis[0].pan.to_bits(),
        // Ski 1
        s.skis[1].speed.to_bits(),
        s.skis[1].load.to_bits(),
        s.skis[1].side_force.to_bits(),
        s.skis[1].slip_speed.to_bits(),
        s.skis[1].slip_angle.to_bits(),
        s.skis[1].edge_angle.to_bits(),
        s.skis[1].sinkage.to_bits(),
        s.skis[1].grip_used.to_bits(),
        s.skis[1].spray_rate.to_bits(),
        s.skis[1].hardness.to_bits(),
        s.skis[1].pan.to_bits(),
        s.listener.worn.to_bits(),
        s.listener.tuck.to_bits(),
        s.listener.passing[0].to_bits(),
        s.listener.passing[1].to_bits(),
        s.listener.rustle[0].to_bits(),
        s.listener.rustle[1].to_bits(),
        s.listener.sluff[0].to_bits(),
        s.listener.sluff[1].to_bits(),
        s.listener.clearance.to_bits(),
        s.listener.glide[0].to_bits(),
        s.listener.glide[1].to_bits(),
        s.listener.scrape[0].to_bits(),
        s.listener.scrape[1].to_bits(),
        s.listener.cable[0].to_bits(),
        s.listener.cable[1].to_bits(),
        s.listener.rollers[0].to_bits(),
        s.listener.rollers[1].to_bits(),
        s.listener.body_contact.to_bits(),
        s.listener.body_hardness.to_bits(),
        s.listener.ahead[0].to_bits(),
        s.listener.ahead[1].to_bits(),
        s.listener.engine[0].to_bits(),
        s.listener.engine[1].to_bits(),
    ]
}

fn unpack_state(w: &[u32; STATE_WORDS]) -> SoundState {
    let flags = w[0];
    let rail = |shift: u32| {
        let bits = (flags >> shift) & 0x03;
        bits.checked_sub(1).map(u32_to_matter)
    };
    let ski = |base: usize, attached: bool, surface: SurfaceKind, rail| SkiSoundState {
        attached,
        speed: f32::from_bits(w[base]),
        load: f32::from_bits(w[base + 1]),
        side_force: f32::from_bits(w[base + 2]),
        slip_speed: f32::from_bits(w[base + 3]),
        slip_angle: f32::from_bits(w[base + 4]),
        edge_angle: f32::from_bits(w[base + 5]),
        sinkage: f32::from_bits(w[base + 6]),
        grip_used: f32::from_bits(w[base + 7]),
        spray_rate: f32::from_bits(w[base + 8]),
        hardness: f32::from_bits(w[base + 9]),
        surface,
        rail,
        pan: f32::from_bits(w[base + 10]),
    };

    SoundState {
        airborne: (flags & 1) != 0,
        crashed: (flags & (1 << 1)) != 0,
        rising: (flags & (1 << 6)) != 0,
        speed: f32::from_bits(w[1]),
        airspeed: f32::from_bits(w[2]),
        wind_azimuth: f32::from_bits(w[3]),
        head_yaw: f32::from_bits(w[4]),
        listener: super::Listener {
            worn: f32::from_bits(w[36]),
            tuck: f32::from_bits(w[37]),
            passing: [f32::from_bits(w[38]), f32::from_bits(w[39])],
            rustle: [f32::from_bits(w[40]), f32::from_bits(w[41])],
            sluff: [f32::from_bits(w[42]), f32::from_bits(w[43])],
            clearance: f32::from_bits(w[44]),
            glide: [f32::from_bits(w[45]), f32::from_bits(w[46])],
            scrape: [f32::from_bits(w[47]), f32::from_bits(w[48])],
            cable: [f32::from_bits(w[49]), f32::from_bits(w[50])],
            rollers: [f32::from_bits(w[51]), f32::from_bits(w[52])],
            body_contact: f32::from_bits(w[53]),
            body_hardness: f32::from_bits(w[54]),
            ahead: [f32::from_bits(w[55]), f32::from_bits(w[56])],
            engine: [f32::from_bits(w[57]), f32::from_bits(w[58])],
            support: (flags & (1 << 5)) != 0,
        },
        ambience: Ambience {
            wind_speed: f32::from_bits(w[5]),
            murk: f32::from_bits(w[6]),
            altitude: f32::from_bits(w[7]),
            trees_nearby: f32::from_bits(w[8]),
        },
        volumes: MixVolumes {
            master: f32::from_bits(w[9]),
            snow: f32::from_bits(w[10]),
            wind: f32::from_bits(w[11]),
            ambience: f32::from_bits(w[12]),
            ui: f32::from_bits(w[13]),
            paused: (flags & (1 << 2)) != 0,
            spatial: flags & (1 << 20) != 0,
        },
        skis: [
            ski(
                14,
                (flags & (1 << 3)) != 0,
                u32_to_surface((flags >> 8) & 0x0F),
                rail(16),
            ),
            ski(
                25,
                (flags & (1 << 4)) != 0,
                u32_to_surface((flags >> 12) & 0x0F),
                rail(18),
            ),
        ],
    }
    .sanitized()
}

/// Shared storage for the wait-free triple buffer.
pub struct StateTripleBuffer {
    slots: [[AtomicU32; STATE_WORDS]; 3],
    /// Low 2 bits hold the middle slot index (0..=2); bit 2 (`DIRTY_BIT`) is set
    /// when a newly published snapshot awaits the consumer.
    middle: AtomicU8,
}

impl Default for StateTripleBuffer {
    fn default() -> Self {
        Self::new(SoundState::default())
    }
}

impl StateTripleBuffer {
    pub fn new(initial: SoundState) -> Self {
        let packed = pack_state(&initial);
        let make_slot = || std::array::from_fn(|i| AtomicU32::new(packed[i]));
        Self {
            slots: [make_slot(), make_slot(), make_slot()],
            middle: AtomicU8::new(2 | DIRTY_BIT),
        }
    }

    /// Writes `state` into `write_idx`, publishes it to the middle slot, and returns
    /// the new exclusive `write_idx` for the producer.
    pub fn publish(&self, write_idx: &mut usize, state: &SoundState) {
        let packed = pack_state(state);
        let slot = &self.slots[*write_idx];
        for (atom, &word) in slot.iter().zip(packed.iter()) {
            atom.store(word, Ordering::Relaxed);
        }
        let next_mid = (*write_idx as u8) | DIRTY_BIT;
        let prev = self.middle.swap(next_mid, Ordering::AcqRel);
        *write_idx = (prev & IDX_MASK) as usize;
    }

    /// If a newer snapshot has been published, swaps it into `read_idx` and returns it.
    pub fn fetch(&self, read_idx: &mut usize) -> Option<SoundState> {
        let cur = self.middle.load(Ordering::Acquire);
        if (cur & DIRTY_BIT) == 0 {
            return None;
        }
        let prev = self.middle.swap(*read_idx as u8, Ordering::AcqRel);
        *read_idx = (prev & IDX_MASK) as usize;
        Some(self.retained(*read_idx))
    }

    /// The replacement consumer inherits the old reader's exclusive slot.
    pub(super) fn retained(&self, read_idx: usize) -> SoundState {
        let slot = &self.slots[read_idx];
        let words: [u32; STATE_WORDS] = std::array::from_fn(|i| slot[i].load(Ordering::Relaxed));
        unpack_state(&words)
    }
}

/// Power-of-two capacity for the lock-free event ring.
const EVENT_RING_CAP: usize = 64;
const EVENT_RING_MASK: usize = EVENT_RING_CAP - 1;

/// The most that a splash says of speed, m/s, or depth, m.
const SPLASH: f32 = 50.;

/// Two shares from 0 to 1 in one word.
fn pair(a: f32, b: f32) -> u32 {
    let [a, b] = [a, b].map(|x| (x.clamp(0., 1.) * 65_535.).round() as u32);
    a << 16 | b
}

fn shares(word: u32) -> [f32; 2] {
    [word >> 16, word & 0xffff].map(|x| x as f32 / 65_535.)
}

fn pack_event(ev: SoundEvent) -> [u32; 4] {
    match ev {
        SoundEvent::Landing { speed, softness } => [1, speed.to_bits(), softness.to_bits(), 0],
        SoundEvent::Takeoff => [2, 0, 0, 0],
        SoundEvent::PolePush => [3, 0, 0, 0],
        SoundEvent::RaceGate { speed, pan, panel } => {
            [15, speed.to_bits(), pan.to_bits(), u32::from(panel)]
        }
        SoundEvent::EdgeChange { right, load } => [4, u32::from(right), load.to_bits(), 0],
        SoundEvent::BindingRelease { ski } => [5, u32::from(ski), 0, 0],
        SoundEvent::BindingLatch { ski } => [13, u32::from(ski), 0, 0],
        SoundEvent::Crash { energy } => [6, energy.to_bits(), 0, 0],
        SoundEvent::ObstacleHit { speed, rock, pan } => {
            [7, speed.to_bits(), u32::from(rock), pan.to_bits()]
        }
        SoundEvent::CrustBreak { ski, load } => [8, u32::from(ski), load.to_bits(), 0],
        SoundEvent::TrackCatch { ski, strength } => [14, u32::from(ski), strength.to_bits(), 0],
        SoundEvent::BodyImpact {
            speed,
            softness,
            pan,
        } => [9, speed.to_bits(), softness.to_bits(), pan.to_bits()],
        SoundEvent::Ui(ui) => [10, u32::from(ui as u8), 0, 0],
        SoundEvent::Rail { matter, speed, off } => {
            [11, speed.to_bits(), matter_to_u32(matter), u32::from(off)]
        }
        SoundEvent::BranchBrush { intensity, pan } => [12, intensity.to_bits(), pan.to_bits(), 0],
        SoundEvent::BodyOnRock { speed, pan } => [17, speed.to_bits(), pan.to_bits(), 0],
        SoundEvent::Splash {
            along,
            down,
            depth,
            flat,
            pan,
        } => [
            18,
            pair(along / SPLASH, down / SPLASH),
            pair(depth / SPLASH, flat),
            pan.to_bits(),
        ],
        SoundEvent::Ashore => [19, 0, 0, 0],
    }
}

fn unpack_event(w: [u32; 4]) -> Option<SoundEvent> {
    match w[0] {
        1 => Some(SoundEvent::Landing {
            speed: f32::from_bits(w[1]),
            softness: f32::from_bits(w[2]),
        }),
        2 => Some(SoundEvent::Takeoff),
        3 => Some(SoundEvent::PolePush),
        4 => Some(SoundEvent::EdgeChange {
            right: w[1] != 0,
            load: f32::from_bits(w[2]),
        }),
        5 => Some(SoundEvent::BindingRelease {
            ski: (w[1] as u8).min(1),
        }),
        6 => Some(SoundEvent::Crash {
            energy: f32::from_bits(w[1]),
        }),
        7 => Some(SoundEvent::ObstacleHit {
            speed: f32::from_bits(w[1]),
            rock: w[2] != 0,
            pan: f32::from_bits(w[3]),
        }),
        8 => Some(SoundEvent::CrustBreak {
            ski: (w[1] as u8).min(1),
            load: f32::from_bits(w[2]),
        }),
        9 => Some(SoundEvent::BodyImpact {
            speed: f32::from_bits(w[1]),
            softness: f32::from_bits(w[2]),
            pan: f32::from_bits(w[3]),
        }),
        10 => UiSound::from_u8(w[1] as u8).map(SoundEvent::Ui),
        11 => Some(SoundEvent::Rail {
            matter: u32_to_matter(w[2]),
            speed: f32::from_bits(w[1]),
            off: w[3] != 0,
        }),
        12 => Some(SoundEvent::BranchBrush {
            intensity: f32::from_bits(w[1]),
            pan: f32::from_bits(w[2]),
        }),
        13 => Some(SoundEvent::BindingLatch {
            ski: w[1].min(1) as u8,
        }),
        14 => Some(SoundEvent::TrackCatch {
            ski: w[1].min(1) as u8,
            strength: f32::from_bits(w[2]),
        }),
        15 => Some(SoundEvent::RaceGate {
            speed: f32::from_bits(w[1]),
            pan: f32::from_bits(w[2]),
            panel: w[3] != 0,
        }),
        17 => Some(SoundEvent::BodyOnRock {
            speed: f32::from_bits(w[1]),
            pan: f32::from_bits(w[2]),
        }),
        18 => Some(SoundEvent::Splash {
            along: shares(w[1])[0] * SPLASH,
            down: shares(w[1])[1] * SPLASH,
            depth: shares(w[2])[0] * SPLASH,
            flat: shares(w[2])[1],
            pan: f32::from_bits(w[3]),
        }),
        19 => Some(SoundEvent::Ashore),
        _ => None,
    }
}

/// Bounded lock-free SPSC event queue backed purely by `std::sync::atomic`.
pub struct EventRing {
    slots: [[AtomicU32; 4]; EVENT_RING_CAP],
    head: AtomicUsize,
    tail: AtomicUsize,
}

impl Default for EventRing {
    fn default() -> Self {
        Self::new()
    }
}

impl EventRing {
    pub fn new() -> Self {
        Self {
            slots: std::array::from_fn(|_| std::array::from_fn(|_| AtomicU32::new(0))),
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
        }
    }

    /// Producer side: enqueues an event, returning `false` if full.
    pub fn push(&self, event: SoundEvent) -> bool {
        let head = self.head.load(Ordering::Relaxed);
        let tail = self.tail.load(Ordering::Acquire);
        if head.wrapping_sub(tail) >= EVENT_RING_CAP {
            return false;
        }
        let words = pack_event(event);
        let slot = &self.slots[head & EVENT_RING_MASK];
        for (atom, &w) in slot.iter().zip(words.iter()) {
            atom.store(w, Ordering::Relaxed);
        }
        self.head.store(head.wrapping_add(1), Ordering::Release);
        true
    }

    /// Consumer side: dequeues the next pending event, if any.
    pub fn pop(&self) -> Option<SoundEvent> {
        let tail = self.tail.load(Ordering::Relaxed);
        let head = self.head.load(Ordering::Acquire);
        if head == tail {
            return None;
        }
        let slot = &self.slots[tail & EVENT_RING_MASK];
        let words = [
            slot[0].load(Ordering::Relaxed),
            slot[1].load(Ordering::Relaxed),
            slot[2].load(Ordering::Relaxed),
            slot[3].load(Ordering::Relaxed),
        ];
        self.tail.store(tail.wrapping_add(1), Ordering::Release);
        unpack_event(words)
    }
}
