//! Frame-rate audio parameters computed on the game thread from simulation snapshots.
//!
//! [`SoundState`] is a small `Copy` value designed for zero-allocation, lock-free
//! transport to the audio thread. One-shot events from [`Snapshot::events`] and UI
//! actions travel through a bounded [`EventQueue`].

use firn_sim::glam::DVec3;
use firn_sim::grind::Matter;
use firn_sim::snapshot::{SimEvent, SkiSnap, SkierMode, Snapshot};
use firn_sim::snow::SurfaceKind;

/// Sanitizes any incoming float so NaN/Inf never enter the mixer.
#[inline]
pub fn finite_or_zero(x: f32) -> f32 {
    if x.is_finite() { x } else { 0.0 }
}

/// Clamps a finite float to `[lo, hi]`, returning `lo` for non-finite inputs.
#[inline]
pub fn clamp_finite(x: f32, lo: f32, hi: f32) -> f32 {
    if x.is_finite() { x.clamp(lo, hi) } else { lo }
}

/// Environmental ambience inputs from weather and mountain location.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ambience {
    /// Ambient wind speed in m/s.
    pub wind_speed: f32,
    /// Fog/storm intensity, `0.0..=1.0`.
    pub murk: f32,
    /// Normalised altitude on the mountain, `0.0` (valley) to `1.0` (summit).
    pub altitude: f32,
    /// Density of nearby trees, `0.0..=1.0`.
    pub trees_nearby: f32,
}

impl Ambience {
    #[inline]
    pub fn sanitized(self) -> Self {
        Self {
            wind_speed: clamp_finite(self.wind_speed, 0.0, 60.0),
            murk: clamp_finite(self.murk, 0.0, 1.0),
            altitude: clamp_finite(self.altitude, 0.0, 1.0),
            trees_nearby: clamp_finite(self.trees_nearby, 0.0, 1.0),
        }
    }
}

/// User-facing mix volumes and pause flag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixVolumes {
    pub master: f32,
    pub snow: f32,
    pub wind: f32,
    pub ambience: f32,
    pub ui: f32,
    pub paused: bool,
    pub spatial: bool,
}

impl Default for MixVolumes {
    fn default() -> Self {
        Self {
            master: 1.0,
            snow: 1.0,
            wind: 1.0,
            ambience: 1.0,
            ui: 1.0,
            paused: false,
            spatial: false,
        }
    }
}

impl MixVolumes {
    #[inline]
    pub fn sanitized(self) -> Self {
        Self {
            master: clamp_finite(self.master, 0.0, 2.0),
            snow: clamp_finite(self.snow, 0.0, 2.0),
            wind: clamp_finite(self.wind, 0.0, 2.0),
            ambience: clamp_finite(self.ambience, 0.0, 2.0),
            ui: clamp_finite(self.ui, 0.0, 2.0),
            paused: self.paused,
            spatial: self.spatial,
        }
    }
}

/// Acoustic state of a single ski.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SkiSoundState {
    pub attached: bool,
    /// Forward/total ski speed over the snow, m/s.
    pub speed: f32,
    /// Normal force on the ski, N.
    pub load: f32,
    /// Magnitude of sideways snow force, N.
    pub side_force: f32,
    /// Magnitude of sideways slip velocity, m/s.
    pub slip_speed: f32,
    /// Magnitude of slip angle, rad.
    pub slip_angle: f32,
    /// Magnitude of edge angle, rad.
    pub edge_angle: f32,
    /// Penetration depth below undisturbed snow, m.
    pub sinkage: f32,
    /// Share of sideways grip capacity in use, `0.0..=1.0`.
    pub grip_used: f32,
    /// Snow spray mass rate, kg/s.
    pub spray_rate: f32,
    /// Snow hardness, `0.0` (bottomless powder) to `1.0` (boilerplate ice).
    pub hardness: f32,
    pub surface: SurfaceKind,
    /// It slides on a rail made of this, and `load` is the push of the rail.
    pub rail: Option<Matter>,
    /// Stereo pan, `-1.0` (left) to `+1.0` (right).
    pub pan: f32,
}

impl SkiSoundState {
    #[inline]
    pub fn sanitized(self) -> Self {
        Self {
            attached: self.attached,
            speed: clamp_finite(self.speed, 0.0, 120.0),
            load: clamp_finite(self.load, 0.0, 8000.0),
            side_force: clamp_finite(self.side_force, 0.0, 8000.0),
            slip_speed: clamp_finite(self.slip_speed, 0.0, 60.0),
            slip_angle: clamp_finite(self.slip_angle, 0.0, std::f32::consts::PI),
            edge_angle: clamp_finite(self.edge_angle, 0.0, std::f32::consts::FRAC_PI_2),
            sinkage: clamp_finite(self.sinkage, 0.0, 2.0),
            grip_used: clamp_finite(self.grip_used, 0.0, 1.5),
            spray_rate: clamp_finite(self.spray_rate, 0.0, 100.0),
            hardness: clamp_finite(self.hardness, 0.0, 1.0),
            surface: self.surface,
            rail: self.rail,
            pan: clamp_finite(self.pan, -1.0, 1.0),
        }
    }
}

/// The acoustic perspective at the skier, independent of the volume sliders.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Listener {
    /// 1 on the helmet, 0 in chase, blended as the camera pulls out.
    pub worn: f32,
    /// How far the skier is sheltering behind their hands and shoulders.
    pub tuck: f32,
    /// Proximity to passing scenery on the left and right, 0 to 1 per ear.
    pub passing: [f32; 2],
    /// Wind in the trees on the left and right, 0 to 1 per ear.
    pub rustle: [f32; 2],
    /// Level of moving loose snow in each ear, separate from the skis.
    pub sluff: [f32; 2],
    /// Other skiers, summed as energy per ear. The hiss of travelling
    /// and a ski scraping across the hill have different envelopes.
    pub glide: [f32; 2],
    pub scrape: [f32; 2],
    /// Energy-weighted bearing of nearby skiers on each side, +1 in front.
    pub ahead: [f32; 2],
    /// Moving cabins and roller banks at the towers, per ear.
    pub cable: [f32; 2],
    pub rollers: [f32; 2],
    pub engine: [f32; 2],
    /// Predicted clearance above the slope in flight, m.
    pub clearance: f32,
    /// Share of body slide and hardness at the largest contact in a fall.
    pub body_contact: f32,
    pub body_hardness: f32,
    /// The sliding contact is passing over a support beneath the rail.
    pub support: bool,
}

impl Listener {
    fn sanitized(self) -> Self {
        let unit = |x| clamp_finite(x, 0., 1.);
        Self {
            worn: unit(self.worn),
            tuck: unit(self.tuck),
            passing: self.passing.map(unit),
            rustle: self.rustle.map(unit),
            sluff: self.sluff.map(unit),
            glide: self.glide.map(unit),
            scrape: self.scrape.map(unit),
            ahead: self.ahead.map(|v| finite_or_zero(v).clamp(-1., 1.)),
            cable: self.cable.map(unit),
            rollers: self.rollers.map(unit),
            engine: self.engine.map(unit),
            clearance: clamp_finite(self.clearance, 0., 100.),
            body_contact: unit(self.body_contact),
            body_hardness: unit(self.body_hardness),
            support: self.support,
        }
    }
}

/// Complete frame-rate state consumed by [`crate::audio::synth::Synth`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SoundState {
    pub airborne: bool,
    pub crashed: bool,
    /// Getting up after a fall, including the first push off the snow.
    pub rising: bool,
    /// Skier speed, m/s.
    pub speed: f32,
    /// Apparent airspeed past the helmet, m/s.
    pub airspeed: f32,
    /// Apparent wind azimuth relative to head forward, rad (`+` = right ear, `-` = left ear).
    pub wind_azimuth: f32,
    /// Head yaw in world space, rad.
    pub head_yaw: f32,
    pub listener: Listener,
    pub skis: [SkiSoundState; 2],
    pub ambience: Ambience,
    pub volumes: MixVolumes,
}

impl SoundState {
    /// Builds a [`SoundState`] from a simulation [`Snapshot`], environment [`Ambience`],
    /// and listener `head_yaw` (radians around `+Y`, `0` facing `+Z`, `+` rotating east/`+X`).
    pub fn from_snapshot(snap: &Snapshot, ambience: Ambience, head_yaw: f32) -> Self {
        // Offline scenes without a wind bearing use a crosswind for level.
        let mut state = Self::from_flow(snap, ambience, head_yaw, snap.velocity);
        state.airspeed = state
            .speed
            .hypot(state.ambience.wind_speed * 0.55)
            .min(120.);
        state
    }

    pub(super) fn from_flow(
        snap: &Snapshot,
        ambience: Ambience,
        head_yaw: f32,
        air: DVec3,
    ) -> Self {
        let amb = ambience.sanitized();
        let yaw = finite_or_zero(head_yaw);
        let speed = clamp_finite(snap.velocity.length() as f32, 0.0, 120.0);

        // Head forward and right unit vectors in XZ (+Z forward, +X left when yaw = 0).
        let (sy, cy) = yaw.sin_cos();
        let head_fwd_x = sy;
        let head_fwd_z = cy;
        let head_right_x = -cy;
        let head_right_z = sy;

        let vx = finite_or_zero(air.x as f32);
        let vz = finite_or_zero(air.z as f32);

        // Direction from which the air hits this listener.
        let v_fwd = vx * head_fwd_x + vz * head_fwd_z;
        let v_right = vx * head_right_x + vz * head_right_z;
        let wind_azimuth = if (v_fwd * v_fwd + v_right * v_right) > 0.04 {
            v_right.atan2(v_fwd)
        } else {
            0.0
        };

        let airspeed = clamp_finite(air.length() as f32, 0., 120.);

        let airborne = snap.mode == SkierMode::Airborne;
        let crashed = snap.mode == SkierMode::Crashed;

        // Separate the two skis without sending both into one ear when
        // the body banks a long way from the boots on a pipe wall.
        let middle = (snap.skis[0].pose.p + snap.skis[1].pose.p) * 0.5;
        let listener = if snap.skis.iter().all(|k| k.attached) {
            snap.com.lerp(middle, 0.75)
        } else {
            snap.com
        };
        let mut skis = [SkiSoundState::default(); 2];
        for (i, ski_snap) in snap.skis.iter().enumerate() {
            skis[i] = ski_state_from_snap(
                ski_snap,
                i,
                speed,
                listener,
                head_right_x,
                head_right_z,
                airborne,
            );
            let push = snap.grind.load[i] as f32;
            if snap.grind.on && ski_snap.attached && !crashed {
                skis[i].rail = Some(snap.grind.matter);
                skis[i].load = clamp_finite(push, 0.0, 8000.0);
                skis[i].speed = clamp_finite(snap.grind.speed.abs() as f32, 0., 120.);
            }
        }

        Self {
            airborne,
            crashed,
            rising: snap.rise > 0.,
            speed,
            airspeed,
            wind_azimuth,
            head_yaw: yaw,
            listener: Listener {
                tuck: clamp_finite(snap.control.tuck as f32, 0., 1.),
                body_contact: if crashed { 1. } else { 0. },
                body_hardness: 0.5 * (skis[0].hardness + skis[1].hardness),
                ..Listener::default()
            },
            skis,
            ambience: amb,
            volumes: MixVolumes::default(),
        }
    }

    #[inline]
    pub fn sanitized(self) -> Self {
        Self {
            airborne: self.airborne,
            crashed: self.crashed,
            rising: self.rising,
            speed: clamp_finite(self.speed, 0.0, 120.0),
            airspeed: clamp_finite(self.airspeed, 0.0, 120.0),
            wind_azimuth: clamp_finite(
                self.wind_azimuth,
                -std::f32::consts::PI,
                std::f32::consts::PI,
            ),
            head_yaw: finite_or_zero(self.head_yaw),
            listener: self.listener.sanitized(),
            skis: [self.skis[0].sanitized(), self.skis[1].sanitized()],
            ambience: self.ambience.sanitized(),
            volumes: self.volumes.sanitized(),
        }
    }
}

fn ski_state_from_snap(
    ski: &SkiSnap,
    index: usize,
    skier_speed: f32,
    listener: DVec3,
    head_right_x: f32,
    head_right_z: f32,
    airborne: bool,
) -> SkiSoundState {
    let default_pan = if index == 0 { -0.38 } else { 0.38 };
    let dx = finite_or_zero((ski.pose.p.x - listener.x) as f32);
    let dz = finite_or_zero((ski.pose.p.z - listener.z) as f32);
    let lateral = dx * head_right_x + dz * head_right_z;
    let pan = if dx.abs() + dz.abs() > 1e-4 {
        // The same boot can be on either side of the lens when riding switch.
        (lateral * 2.1).clamp(-0.73, 0.73)
    } else {
        default_pan
    };

    let load = if airborne {
        0.0
    } else {
        clamp_finite(ski.load as f32, 0.0, 8000.0)
    };

    SkiSoundState {
        attached: ski.attached,
        speed: skier_speed,
        load,
        side_force: clamp_finite((ski.side_force as f32).abs(), 0.0, 8000.0),
        slip_speed: clamp_finite((ski.slip_speed as f32).abs(), 0.0, 60.0),
        slip_angle: clamp_finite((ski.slip_angle as f32).abs(), 0.0, std::f32::consts::PI),
        edge_angle: clamp_finite(
            (ski.edge_angle as f32).abs(),
            0.0,
            std::f32::consts::FRAC_PI_2,
        ),
        sinkage: clamp_finite(ski.sinkage as f32, 0.0, 2.0),
        grip_used: clamp_finite(ski.grip_used as f32, 0.0, 1.5),
        spray_rate: clamp_finite(ski.spray_rate as f32, 0.0, 100.0),
        hardness: clamp_finite(ski.hardness as f32, 0.0, 1.0),
        surface: ski.surface,
        rail: None,
        pan,
    }
}

/// Physical menu cues.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum UiSound {
    Move = 0,
    Select = 1,
    Back = 2,
    Drop = 3,
}

impl UiSound {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Move),
            1 => Some(Self::Select),
            2 => Some(Self::Back),
            3 => Some(Self::Drop),
            _ => None,
        }
    }
}

/// One-shot sound triggers sent from simulation events or UI.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SoundEvent {
    /// Touchdown scaled by vertical impact speed (m/s) and snow softness (`0` ice .. `1` deep powder).
    Landing {
        speed: f32,
        softness: f32,
    },
    Takeoff,
    PolePush,
    /// A slalom wand, with a second slap if it carries a fabric panel.
    RaceGate {
        speed: f32,
        pan: f32,
        panel: bool,
    },
    EdgeChange {
        right: bool,
        load: f32,
    },
    BindingRelease {
        ski: u8,
    },
    BindingLatch {
        ski: u8,
    },
    Crash {
        energy: f32,
    },
    ObstacleHit {
        speed: f32,
        rock: bool,
        pan: f32,
    },
    /// Soft rustle & snow shed from brushing tree boughs.
    BranchBrush {
        intensity: f32,
        pan: f32,
    },
    CrustBreak {
        ski: u8,
        load: f32,
    },
    TrackCatch {
        ski: u8,
        strength: f32,
    },
    BodyImpact {
        speed: f32,
        softness: f32,
        pan: f32,
    },
    /// A tumble onto exposed stone without snow cover.
    BodyOnRock {
        speed: f32,
        pan: f32,
    },
    /// A fall into a lake: speed over the surface and down into it, m/s, the depth
    /// there, m, and how flat the body lies, 0 upright to 1.
    Splash {
        along: f32,
        down: f32,
        depth: f32,
        flat: f32,
        pan: f32,
    },
    /// The skier is set down somewhere, after a fall into water on its shore.
    Ashore,
    /// Skis or a body against a rail, or skis leaving one.
    Rail {
        matter: Matter,
        speed: f32,
        off: bool,
    },
    Ui(UiSound),
}

impl SoundEvent {
    pub(crate) fn gate(
        knock: firn_world::course::poles::Knock,
        snap: &Snapshot,
        head_yaw: f32,
    ) -> Self {
        let (sy, cy) = finite_or_zero(head_yaw).sin_cos();
        let offset = knock.at - snap.com;
        let lateral = offset.z as f32 * sy - offset.x as f32 * cy;
        Self::RaceGate {
            speed: finite_or_zero(knock.speed as f32).max(0.),
            pan: clamp_finite(lateral * 0.78, -0.85, 0.85),
            panel: knock.panel,
        }
    }

    /// Resolve the surface on the game thread before queuing the sound.
    pub fn from_sim_event(
        event: &SimEvent,
        snap: &Snapshot,
        head_yaw: f32,
        hill: &dyn firn_sim::terrain::Terrain,
    ) -> Option<Self> {
        let yaw = finite_or_zero(head_yaw);
        let (sy, cy) = yaw.sin_cos();
        let head_right_x = -cy;
        let head_right_z = sy;

        let pan_for = |pos: firn_sim::glam::DVec3| -> f32 {
            let dx = finite_or_zero((pos.x - snap.com.x) as f32);
            let dz = finite_or_zero((pos.z - snap.com.z) as f32);
            let lateral = dx * head_right_x + dz * head_right_z;
            (lateral * 0.35).clamp(-0.9, 0.9)
        };

        let avg_hardness = 0.5
            * (clamp_finite(snap.skis[0].hardness as f32, 0.0, 1.0)
                + clamp_finite(snap.skis[1].hardness as f32, 0.0, 1.0));
        let avg_sink = 0.5
            * (clamp_finite(snap.skis[0].sinkage as f32, 0.0, 1.0)
                + clamp_finite(snap.skis[1].sinkage as f32, 0.0, 1.0));
        let softness =
            ((1.0 - avg_hardness) * 0.75 + (avg_sink * 2.5).min(1.0) * 0.25).clamp(0.0, 1.0);

        match *event {
            // The knock of the rail takes the place of a landing in snow.
            SimEvent::Landing { .. } if snap.grind.on => None,
            SimEvent::Landing { speed } => Some(Self::Landing {
                speed: clamp_finite(speed as f32, 0.0, 40.0),
                softness,
            }),
            SimEvent::Takeoff => Some(Self::Takeoff),
            SimEvent::PolePush => Some(Self::PolePush),
            SimEvent::EdgeChange { right } => {
                let load = clamp_finite(
                    0.5 * (snap.skis[0].load + snap.skis[1].load) as f32,
                    0.0,
                    4000.0,
                );
                Some(Self::EdgeChange { right, load })
            }
            SimEvent::BindingRelease { ski } => Some(Self::BindingRelease {
                ski: (ski.min(1)) as u8,
            }),
            SimEvent::BindingLatch { ski } => Some(Self::BindingLatch {
                ski: ski.min(1) as u8,
            }),
            SimEvent::Crash { energy } => Some(Self::Crash {
                energy: clamp_finite(energy as f32, 0.0, 50_000.0),
            }),
            SimEvent::ObstacleHit {
                position,
                speed,
                rock,
            } => Some(Self::ObstacleHit {
                speed: clamp_finite(speed as f32, 0.0, 60.0),
                rock,
                pan: pan_for(position),
            }),
            SimEvent::BranchBrush {
                position,
                intensity,
                side,
            } => {
                let pan = clamp_finite(0.5 * pan_for(position) + 0.5 * (side as f32), -0.9, 0.9);
                Some(Self::BranchBrush {
                    intensity: clamp_finite(intensity as f32, 0.05, 1.0),
                    pan,
                })
            }
            SimEvent::TrackCatch { ski, strength } => Some(Self::TrackCatch {
                ski: ski.min(1) as u8,
                strength: clamp_finite(strength as f32, 0., 1.),
            }),
            SimEvent::CrustBreak { ski } => {
                let idx = ski.min(1);
                let load = clamp_finite(snap.skis[idx].load as f32, 0.0, 4000.0);
                Some(Self::CrustBreak {
                    ski: idx as u8,
                    load,
                })
            }
            SimEvent::BodyImpact { position, speed } => {
                // Released skis can be hundreds of metres away.
                let speed = clamp_finite(speed as f32, 0., 50.);
                let pan = pan_for(position);
                let ground = hill.appearance(position.x, position.z);
                if ground.weight(SurfaceKind::Rock) > 0.5 && ground.depth < 0.04 {
                    Some(Self::BodyOnRock { speed, pan })
                } else {
                    Some(Self::BodyImpact {
                        speed,
                        softness: clamp_finite(1. - ground.hardness, 0., 1.),
                        pan,
                    })
                }
            }
            SimEvent::WaterEntry {
                position,
                velocity,
                depth,
                flat,
            } => Some(Self::Splash {
                along: clamp_finite(velocity.x.hypot(velocity.z) as f32, 0., 50.),
                down: clamp_finite(-velocity.y as f32, 0., 50.),
                depth: clamp_finite(depth as f32, 0., 50.),
                flat: clamp_finite(flat as f32, 0., 1.),
                pan: pan_for(position),
            }),
            SimEvent::Restart => Some(Self::Ashore),
            SimEvent::RailOn { matter, speed } => Some(Self::Rail {
                matter,
                speed: clamp_finite(speed as f32, 0.0, 40.0),
                off: false,
            }),
            // The end of a rail is heard as the slide stops, a push off it too.
            SimEvent::RailOff { matter, .. } => Some(Self::Rail {
                matter,
                speed: 0.0,
                off: true,
            }),
            SimEvent::Trick { .. } | SimEvent::BackUp => None,
        }
    }
}

/// Fixed-capacity bounded queue for offline or single-threaded event buffering.
pub const EVENT_QUEUE_CAPACITY: usize = 64;

#[derive(Clone, Debug)]
pub struct EventQueue {
    buf: [Option<SoundEvent>; EVENT_QUEUE_CAPACITY],
    head: usize,
    tail: usize,
    len: usize,
}

impl Default for EventQueue {
    fn default() -> Self {
        Self::new()
    }
}

impl EventQueue {
    pub const fn new() -> Self {
        Self {
            buf: [None; EVENT_QUEUE_CAPACITY],
            head: 0,
            tail: 0,
            len: 0,
        }
    }

    /// Pushes an event, returning `false` if the queue is full.
    pub fn push(&mut self, event: SoundEvent) -> bool {
        if self.len >= EVENT_QUEUE_CAPACITY {
            return false;
        }
        self.buf[self.head] = Some(event);
        self.head = (self.head + 1) % EVENT_QUEUE_CAPACITY;
        self.len += 1;
        true
    }

    pub fn pop(&mut self) -> Option<SoundEvent> {
        if self.len == 0 {
            return None;
        }
        let item = self.buf[self.tail].take();
        self.tail = (self.tail + 1) % EVENT_QUEUE_CAPACITY;
        self.len -= 1;
        item
    }
}
