//! The whole simulation behind one small interface: input in, snapshot out.

mod cause;
mod contact;
mod crossing;
mod landing;

use alloc::vec::Vec;

pub use cause::FallCause;
use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::air::Air;
use crate::crash::{CrashStart, Ragdoll};
use crate::grind::Moment;
use crate::input::{Buttons, InputFrame};
use crate::math::{
    PI, Pcg32, Pose, TAU, clamp, cos, fabs, fmax, fmin, lerp, sin, smoothstep, sqrt,
};
use crate::ski::{Ski, SkiPreset, SkiShape, SolverTuning};
use crate::skier::{Landed, Scene, SkateTuning, Skier, SkierTuning};
use crate::snapshot::{ControlSnap, SKI_NODES, SimEvent, SkiNode, SkierMode, Snapshot};
use crate::snow::{Marks, Parcel, SkiMark, SnowTiles, SnowTuning, Spray, Thrown};
use crate::terrain::Terrain;
use crate::weather::{Now, Outlook, WeatherPreset};

/// Seconds per tick.
pub const TICK: f64 = 1.0e-3;

/// Choices made in the menus. All but `ski` may change during a run.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    pub ski: SkiPreset,
    /// World wind, m/s. The mean of it when it blows in gusts.
    pub wind: DVec3,
    /// How hard it gusts, 0 to 1. See [`Air::gusts`].
    pub gusts: f64,
    /// Seeds the crash motors, rail balance, gusts and squalls.
    pub seed: u64,
    /// What the weather does during the run.
    pub sky: Outlook,
    /// Share of the branches left bare by the weather before the run.
    pub branch_loss: f32,
    /// Moving equipment is solid. Replay must follow the recorded shift
    /// even when the viewer has chosen a different light.
    pub night_shift: bool,
    /// Whether a backpack is worn, which a fall can land on.
    pub pack: bool,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            ski: SkiPreset::default(),
            wind: DVec3::ZERO,
            gusts: 0.,
            seed: 0,
            sky: Outlook::default(),
            branch_loss: 0.,
            night_shift: false,
            pack: false,
        }
    }
}

impl Setup {
    /// A run in this weather.
    pub fn in_weather(ski: SkiPreset, weather: &WeatherPreset) -> Self {
        let air = Air::of(weather);
        // Snow on needles is lost to thaw and shaken off by wind. Count the
        // last two days of actual precipitation (mm water equivalent).
        let mut load = 0.;
        for h in weather.hours.iter().rev().take(48).rev() {
            let thaw = smoothstep(-3., 1., h.air);
            let wind = smoothstep(4., 17., h.wind);
            load = clamp(load + h.precip * (1. - thaw) / 12., 0., 1.)
                * (1. - 0.30 * thaw - 0.20 * wind);
        }
        Self {
            ski,
            wind: air.mean,
            gusts: air.gusts,
            seed: air.seed,
            sky: weather.sky,
            branch_loss: (1. - load) as f32,
            night_shift: false,
            pack: false,
        }
    }

    /// Loss of relief per second. The wind moves loose grains into the
    /// hollows, and fresh snow buries even a sheltered track.
    pub fn weather_rate(&self) -> f64 {
        let blowing = smoothstep(2.0, 15.0, self.wind.length());
        0.009 * blowing + 0.012 * clamp(self.sky.snow, 0., 1.)
    }

    /// The wind of this run, at any place and time.
    pub fn air(&self) -> Air {
        Air {
            mean: self.wind,
            gusts: self.gusts,
            change: self.sky.change,
            seed: self.seed,
        }
    }

    /// The weather of this run at a time.
    pub fn weather(&self, time: f64) -> Now {
        self.sky.at(self.seed, time)
    }
}

/// A place to stand, and how fast to be going.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Spawn {
    pub x: f64,
    pub z: f64,
    /// Direction the skis point. The slope tilts it.
    pub heading: DVec3,
    pub speed: f64,
}

/// When a fall starts and a binding opens (SPEC section 8.6).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FallTuning {
    /// Lowest pelvis and head heights above the level the skis ride at, m.
    pub hip_height: f64,
    pub head_height: f64,
    /// Hips deeper than this under the snow, m, for this many seconds are a
    /// fall at speed, however deep the skis ride.
    pub hip_under: [f64; 2],
    /// Twist and forward-lean torque that opens a binding, N·m. Real ones open
    /// far sooner. Skis thrown across at 60 mph on rough ice see 300, and a hard
    /// stop is there to be used (Playtest, 2026-12-24).
    pub twist: f64,
    pub lean: f64,
    /// Seconds at twice the setting that open it.
    pub time: f64,
    /// Size of a body part when it meets a tree or a rock, m.
    pub girth: f64,
    /// Landing harder than this, straight into the snow, is a crash, m/s. The player,
    /// 2026-12-24: "couldn't bail just from a straight drop but felt like I should have".
    pub landing: f64,
    /// The same for a flight over a lip that ends on the deck or on the flat floor
    /// instead of the wall, m/s.
    pub beside: f64,
    /// Slower than this, a skier pushes off a tree instead of falling, m/s.
    pub bump: f64,
    /// Seconds the restart button is held. A tap is enough after a fall.
    pub hold: f64,
    /// Gets up again without being asked to. Playtest, 2026-12-24: "you don't get up
    /// until you hit x to get up".
    pub get_up: bool,
    pub push: PushTuning,
}

/// Pushing off in alternating strides, with a double pole plant when equipped.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PushTuning {
    /// The hardest push of a stroke, N: on firm snow, and in snow so deep that
    /// the skis plough.
    pub force: [f64; 2],
    /// Sinkage from which snow counts as that deep, m.
    pub deep: f64,
    /// Seconds the poles push, and seconds from one stroke to the next.
    pub stroke: f64,
    pub every: f64,
    /// The skis outrun the poles at this speed, m/s. The push fades up to it.
    pub fastest: f64,
    /// Speed from which no new stroke starts, and the one a skier who still wants to go
    /// has to slow down to before the next, m/s.
    pub last: f64,
    pub again: f64,
    /// The same three with the legs pushing as well, where one can skate.
    pub skating: [f64; 3],
    /// Additional thrust from a loaded leg early in the acceleration, N.
    pub kick: f64,
    /// The most a skier has to give on the way up a hill, W.
    pub power: f64,
    pub skate: SkateTuning,
    /// Speed above which no push begins in a turn, m/s. At a carve's pace the poles would
    /// flick from edge to edge; below it a long turn with go held would come to a crawl.
    pub turning: f64,
}

impl Default for PushTuning {
    fn default() -> Self {
        Self {
            force: [750.0, 1200.0],
            deep: 0.2,
            stroke: 0.5,
            every: 0.85,
            fastest: 10.0,
            last: 8.5,
            again: 7.0,
            // On a firm runout the legs can carry a stroke to about 30 mph.
            // Hysteresis leaves space to glide before committing the next foot.
            skating: [16.1, 13.4, 12.1],
            kick: 410.,
            power: 700.0,
            skate: SkateTuning::default(),
            turning: 7.0,
        }
    }
}

impl Default for FallTuning {
    fn default() -> Self {
        Self {
            hip_height: 0.16,
            head_height: 0.30,
            hip_under: [0.05, 0.12],
            twist: 300.0,
            lean: 700.0,
            time: 0.03,
            girth: 0.20,
            landing: 9.0,
            beside: 6.0,
            bump: 1.5,
            hold: 0.35,
            get_up: false,
            push: PushTuning::default(),
        }
    }
}

/// How hard a touch on open snow is, m/s: for a skier who comes in like this, `speed` of
/// it straight into the face the ski has struck. Above [`FallTuning::landing`] they crash.
pub fn touch_load(s: &Skier, incoming: DVec3, speed: f64) -> f64 {
    // Both the broad landing the legs braced for and the actual face count.
    let flight = &s.control.flight;
    let felt = flight.through(&s.tune.flight, speed);
    // Above 27 m/s the same runout gives less time to turn the velocity into the
    // slope. From 31 m/s on that does not grow any more: a long steep landing holds.
    fmax(flight.hit(), felt) * clamp(incoming.length() / 27., 1., 1.15)
}

/// Change in velocity from another skier, m/s. Keep the same bounded
/// impulse for the live tick and for a recording played without the peer.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bump(DVec3);

impl Bump {
    pub fn between_skiers(normal: DVec3, closing: f64) -> Option<Self> {
        // Two equal masses with little bounce. Skis travelling alongside
        // each other share no speed. Limit what one contact can impart.
        if !closing.is_finite() || closing < 0.2 {
            return None;
        }
        Some(Self(normal.try_normalize()? * (closing * 0.55).min(10.)))
    }

    pub fn opposite(self) -> Self {
        Self(-self.0)
    }

    pub fn sound(self) -> bool {
        (0.01..=100.000001).contains(&self.0.length_squared())
    }
}

/// What one ski has reported to the renderer so far.
#[derive(Clone, Copy, Debug, Default)]
struct MarkState {
    backwards: bool,
    tail: Option<DVec3>,
    swept: DVec3,
}

#[derive(Clone, Debug)]
pub struct Sim {
    /// The trunk struck this tick. Even a fall which skips the brush
    /// response can shake off the load of snow.
    pub struck_tree: Option<crate::terrain::Obstacle>,
    pub tiles: SnowTiles,
    pub spray: Spray,
    pub marks: Marks,
    pub setup: Setup,
    pub falls: FallTuning,
    pub snow: SnowTuning,
    pub solver: SolverTuning,
    pub skier: Skier,
    fall: Option<Ragdoll>,
    /// How the latest one began.
    start: Option<CrashStart>,
    cause: Option<FallCause>,
    snapshot: Snapshot,
    /// A heap of loose snow behind a finish.
    pub heap: Option<crate::heap::Heap>,
    pin: Option<Spawn>,
    /// Selected run or lift exit, independent of pins and intermediate restarts.
    run_start: Spawn,
    /// The edge of the map threw the skier, who goes on from where they land.
    thrown: bool,
    /// Good places to restart, newest last.
    stable: [Spawn; 4],
    /// Where the skier last was on their feet or in the air, before a fall.
    upright: DVec3,
    /// Seconds each binding has been overloaded in twist and in lean.
    strain: [f64; 2],
    /// Seconds the hips have been under the snow.
    under: f64,
    air: f64,
    held: f64,
    poling: Option<f64>,
    /// The skis run faster than the poles can push.
    outrun: bool,
    /// The button was tapped again during a stroke.
    push_again: bool,
    last_buttons: Buttons,
    turning_right: Option<bool>,
    /// Time left before another fracture starts a new crack on each ski.
    cracking: [f64; 2],
    crossing: crossing::Crossing,
    /// Cooldown between contact sounds and haptic pulses, s.
    contact_cd: f64,
    trail: [MarkState; 2],
}

impl Sim {
    pub fn new(terrain: &dyn Terrain, spawn: Spawn, setup: Setup) -> Self {
        Self::with_tuning(terrain, spawn, setup, SkierTuning::default())
    }

    pub fn with_tuning(
        terrain: &dyn Terrain,
        spawn: Spawn,
        setup: Setup,
        tune: SkierTuning,
    ) -> Self {
        let solver = SolverTuning::default();
        let mut sim = Self {
            struck_tree: None,
            tiles: SnowTiles::default(),
            spray: Spray::default(),
            marks: Marks::default(),
            setup,
            falls: FallTuning::default(),
            snow: SnowTuning::default(),
            skier: Skier::new(&SkiShape::preset(setup.ski), tune, &solver),
            solver,
            fall: None,
            start: None,
            cause: None,
            snapshot: Snapshot::default(),
            heap: None,
            pin: None,
            run_start: spawn,
            thrown: false,
            stable: [spawn; 4],
            upright: DVec3::ZERO,
            strain: [0.0; 2],
            under: 0.0,
            air: 0.0,
            held: 0.0,
            poling: None,
            outrun: false,
            push_again: false,
            last_buttons: Buttons::default(),
            turning_right: None,
            cracking: [0.0; 2],
            crossing: crossing::Crossing::default(),
            contact_cd: 0.0,
            trail: [MarkState::default(); 2],
        };
        sim.stand(terrain, spawn);
        sim.publish(terrain);
        sim
    }

    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    pub fn pin(&self) -> Option<Spawn> {
        self.pin
    }

    pub fn set_pin(&mut self, pin: Option<Spawn>) {
        self.pin = pin;
    }

    /// A pin saves a bearing on the map. Placement projects its input
    /// onto the snow, which would shorten just the downhill component.
    /// Invert that projection so the skis keep the saved bearing.
    pub fn pin_start(&self, terrain: &dyn Terrain) -> Option<Spawn> {
        let pin = self.pin?;
        let ground = terrain.surface(pin.x, pin.z);
        let grade = DVec3::new(ground.dhdx, 0., ground.dhdz);
        let bearing = pin.heading.with_y(0.);
        Some(Spawn {
            heading: (bearing + grade * grade.dot(bearing)).normalize_or(DVec3::Z),
            ..pin
        })
    }

    /// Taking a lift changes which start a restart should return to.
    pub fn set_run_start(&mut self, spawn: Spawn) {
        self.run_start = spawn;
    }

    /// The crash in progress, for tests and debug drawing.
    pub fn fall(&self) -> Option<&Ragdoll> {
        self.fall.as_ref()
    }

    /// Seconds until a skier who fell into the water stands on the shore.
    pub fn ashore_in(&self) -> Option<f64> {
        self.fall.as_ref()?.left_in_water()
    }

    /// How the crash in progress began. Falling from it again with
    /// [`Self::topple`] gives the same crash on the same snow.
    pub fn toppled(&self) -> Option<CrashStart> {
        self.start
    }

    /// Why the latest fall was called.
    pub fn fall_cause(&self) -> Option<FallCause> {
        self.cause
    }

    /// Lets the skier fall, wherever they were.
    pub fn topple(&mut self, start: &CrashStart) {
        let s = &mut self.skier;
        (s.upper, s.pelvis, s.feet) = (start.upper, start.pelvis, start.feet);
        self.start = Some(*start);
        self.fall = Some(Ragdoll::equipped(start, &s.skis[0].shape).wearing(self.setup.pack));
    }

    /// Where the skier is now, as a place to come back to.
    pub fn here(&self) -> Spawn {
        let s = &self.snapshot;
        let flat = DVec3::new(s.velocity.x, 0.0, s.velocity.z);
        let ski = self.skier.feet[0].pose.forward() + self.skier.feet[1].pose.forward();
        let ski = DVec3::new(ski.x, 0.0, ski.z).normalize_or(DVec3::Z);
        let foot = (s.boots[0].p + s.boots[1].p) * 0.5;
        Spawn {
            x: foot.x,
            z: foot.z,
            heading: if flat.length() > 2.0 {
                flat.normalize()
            } else {
                ski
            },
            speed: 0.0,
        }
    }

    /// Starts again somewhere. Tracks, craters and flying snow stay.
    pub fn restart(&mut self, terrain: &dyn Terrain, spawn: Spawn) {
        self.stable = [spawn; 4];
        self.stand(terrain, spawn);
        self.publish(terrain);
        self.snapshot.events.push(SimEvent::Restart);
    }

    /// Past the edge of the map there is nothing to ski on. It blows the skier
    /// back over the mountain, high and far. Playtest, 2026-12-23: "a hard map edge
    /// that explodes the character through the air across the map".
    fn mind_the_edge(&mut self, terrain: &dyn Terrain) {
        let (map, at) = (terrain.bounds(), self.snapshot.com);
        if map.contains(at.x, at.z) {
            return;
        }
        let back = DVec3::new(
            clamp(at.x, map.min_x, map.max_x) - at.x,
            0.0,
            clamp(at.z, map.min_z, map.max_z) - at.z,
        )
        .normalize_or(DVec3::Z);
        // Still on the way back in from the last time.
        if self.fall.is_some() && self.snapshot.velocity.dot(back) > 5.0 {
            return;
        }
        // A small map would be crossed in one go, and the far edge is as bad.
        let across = fmin(
            50.0,
            0.045 * fmin(map.max_x - map.min_x, map.max_z - map.min_z),
        );
        let away = back * across + DVec3::Y * 42.0;
        let mut fall = self.fall.take().unwrap_or_else(|| self.tumble([true; 2]));
        fall.blast(away);
        self.fall = Some(fall);
        self.thrown = true;

        let mut rng = Pcg32::new(self.setup.seed ^ self.snapshot.tick, 77);
        // Three rings: a tall column, a fountain round it and a low skirt.
        for i in 0..144 {
            let ring = f64::from(i % 3);
            let turn = TAU * (f64::from(i) + 0.5 * rng.unit()) / 144.0;
            let out = DVec3::new(cos(turn), 0.0, sin(turn));
            let foot = at + out * (0.6 + 1.1 * ring);
            let foot = foot.with_y(terrain.height(foot.x, foot.z) + 0.4);
            let side = DVec3::new(-out.z, 0.0, out.x) * 0.5;
            let up = (27.0 - 10.0 * ring) * (0.35 + 0.65 * rng.unit());
            let wide = (2.0 + 6.0 * ring) * (0.6 + 0.4 * rng.unit());
            self.spray.throw(Thrown {
                parcel: Parcel {
                    position: foot,
                    velocity: out * wide + DVec3::Y * up + back * 4.0,
                    mass: 6.0,
                    density: 150.0,
                    age: 0.0,
                },
                edge: [foot - side, foot + side],
                previous_edge: [foot - side, foot + side],
                span: 0.05,
            });
        }
    }

    /// Where a thrown skier came down, facing downhill.
    fn landing(&self, terrain: &dyn Terrain) -> Spawn {
        let (map, at) = (terrain.bounds(), self.snapshot.com);
        let inside = |p: f64, low: f64, high: f64| {
            let room = fmin(60.0, 0.2 * (high - low));
            clamp(p, low + room, high - room)
        };
        let x = inside(at.x, map.min_x, map.max_x);
        let z = inside(at.z, map.min_z, map.max_z);
        let ground = terrain.surface(x, z);
        Spawn {
            x,
            z,
            heading: DVec3::new(-ground.dhdx, 0.0, -ground.dhdz).normalize_or(DVec3::Z),
            speed: 0.0,
        }
    }

    fn tumble(&mut self, attached: [bool; 2]) -> Ragdoll {
        for ski in &mut self.skier.skis {
            ski.settle_snow(&mut self.tiles);
        }
        let s = &self.skier;
        let start = CrashStart {
            upper: s.upper,
            pelvis: s.pelvis,
            feet: s.feet,
            attached,
            seed: self.setup.seed ^ self.snapshot.tick,
        };
        self.start = Some(start);
        Ragdoll::leaving(&start, &s.skis).wearing(self.setup.pack)
    }

    /// Fresh snow everywhere.
    pub fn clear_tracks(&mut self) {
        self.tiles.clear();
        self.crossing.reset();
        self.spray = Spray::default();
        self.marks = Marks::default();
        for ski in &mut self.skier.skis {
            ski.reset();
        }
    }

    fn stand(&mut self, terrain: &dyn Terrain, spawn: Spawn) {
        let heading = DVec3::new(spawn.heading.x, 0.0, spawn.heading.z).normalize_or(DVec3::Z);
        for ski in &mut self.skier.skis {
            ski.settle_snow(&mut self.tiles);
        }
        // A camera cut drops queued drawings, never the airborne mass.
        self.spray.drain_new();
        self.skier
            .place(terrain, spawn.x, spawn.z, heading, spawn.speed);
        self.fall = None;
        self.start = None;
        self.thrown = false;
        self.strain = [0.0; 2];
        self.under = 0.0;
        self.air = 0.0;
        self.held = 0.0;
        self.poling = None;
        self.outrun = false;
        self.push_again = false;
        self.turning_right = None;
        self.cracking = [0.0; 2];
        self.crossing.reset();
        self.contact_cd = 0.0;
        self.trail = [MarkState::default(); 2];
    }

    /// Advances one millisecond.
    pub fn step(&mut self, terrain: &dyn Terrain, input: &InputFrame) {
        self.step_with_bump(terrain, input, None);
    }

    /// As `step`, with at most one body contact at this tick.
    pub fn step_with_bump(
        &mut self,
        terrain: &dyn Terrain,
        input: &InputFrame,
        bump: Option<Bump>,
    ) {
        self.snapshot.events.clear();
        self.struck_tree = None;
        self.snapshot.tick += 1;
        self.snapshot.time = self.snapshot.tick as f64 * TICK;
        if self.snapshot.tick.is_multiple_of(16) {
            self.tiles
                .weather_by(self.setup.weather_rate() * 16. * TICK);
        }
        let pressed = |b: Buttons, old: Buttons| input.buttons.has(b) && !old.has(b);
        let old = core::mem::replace(&mut self.last_buttons, input.buttons);

        if self.fall.is_none() {
            self.upright = self.snapshot.com;
        }
        if pressed(Buttons::SET_PIN, old) && self.fall.is_none() {
            self.pin = Some(self.here());
        }
        if input.buttons.has(Buttons::RESTART) {
            let before = self.held;
            self.held += TICK;
            if self.fall.is_some() && pressed(Buttons::RESTART, old) {
                self.held = self.falls.hold;
            }
            if before < self.falls.hold && self.held >= self.falls.hold {
                let to = self.pin_start(terrain).unwrap_or_else(|| {
                    if input.buttons.has(Buttons::RUN_START) {
                        return self.run_start;
                    }
                    let (last, at) = if self.thrown {
                        let down = self.landing(terrain);
                        (down, DVec3::new(down.x, 0.0, down.z))
                    } else {
                        (self.stable[0], self.upright)
                    };
                    terrain
                        .again(at.x, at.z)
                        .unwrap_or_else(|| crate::way::clear(terrain, last))
                });
                self.restart(terrain, to);
                // Holding on does not restart again.
                self.held = self.falls.hold;
                return;
            }
        } else {
            self.held = 0.0;
        }

        self.mind_the_edge(terrain);
        if let Some(fall) = &mut self.fall {
            if pressed(Buttons::POLE_PUSH, old) {
                fall.ask();
            }
            fall.heap = self.heap;
            let events = &mut self.snapshot.events;
            fall.step_at(
                terrain,
                &mut self.tiles,
                &mut self.spray,
                TICK,
                self.snapshot.time,
                |e| {
                    events.push(e);
                },
            );
            for mark in fall.marks() {
                self.marks.push(mark);
            }
            if !self.leave_water(terrain) {
                self.get_up(terrain);
            }
        } else {
            if pressed(Buttons::SWITCH, old) {
                self.skier.begin_pivot(input.steer());
            }
            self.push_off(input, pressed(Buttons::POLE_PUSH, old));
            self.tiles.sluff.drag(&mut self.skier);
            self.ski(terrain, input, bump);
        }
        let wind = self.wind(terrain);
        self.spray.step(terrain, &mut self.tiles, wind, TICK);
        self.publish(terrain);
        self.tiles
            .advance_sluff(terrain, &self.snapshot, &mut self.marks);
    }

    /// Sets a skier who fell into the water on the shore once it is time. True while
    /// they are in the water, where nobody gets up.
    fn leave_water(&mut self, terrain: &dyn Terrain) -> bool {
        let Some(fall) = self.fall.as_ref().filter(|f| f.in_water().is_some()) else {
            return false;
        };
        if let Some(basin) = fall.ashore() {
            let at = fall.bodies()[0].pose.p;
            let far = |s: &Spawn| (s.x - at.x) * (s.x - at.x) + (s.z - at.z) * (s.z - at.z);
            let to = terrain
                .shore(basin)
                .iter()
                .copied()
                .min_by(|a, b| far(a).total_cmp(&far(b)))
                .or_else(|| {
                    let dry = |s: &&Spawn| terrain.water(s.x, s.z).is_none();
                    self.stable.iter().rev().find(dry).copied()
                })
                .unwrap_or(self.run_start);
            self.restart(terrain, Spawn { speed: 0., ..to });
        }
        true
    }

    /// Lets the fallen skier rise when they can, and ski on from there.
    fn get_up(&mut self, terrain: &dyn Terrain) {
        let Some(fall) = &mut self.fall else {
            return;
        };
        if let Some(spawn) = fall.up() {
            let sink = fall.settling();
            if self.thrown {
                self.stable = [spawn; 4];
            }
            self.stand(terrain, spawn);
            // The stance has already compressed the snow during the rise.
            self.skier.pelvis.pose.p.y -= sink;
            self.skier.upper.pose.p.y -= sink;
            for foot in &mut self.skier.feet {
                foot.pose.p.y -= sink;
            }
            self.snapshot.events.push(SimEvent::BackUp);
        } else if let Some(speed) = fall.ready(self.falls.get_up)
            && let Some(spawn) = fall.place_at(terrain, speed, self.snapshot.time)
        {
            let mut s = self.skier.clone();
            s.place(terrain, spawn.x, spawn.z, spawn.heading, spawn.speed);
            let stance = CrashStart {
                upper: s.upper,
                pelvis: s.pelvis,
                feet: s.feet,
                attached: [true; 2],
                seed: 0,
            };
            fall.begin_rise(terrain, spawn, &stance);
        }
    }

    /// Strokes with both poles while the button is held. A tap during a stroke
    /// asks for one more.
    fn push_off(&mut self, input: &InputFrame, tapped: bool) {
        let t = self.falls.push;
        if let Some(at) = &mut self.poling {
            *at += TICK;
            self.push_again |= tapped;
            if *at >= t.every {
                self.poling = None;
            }
        }
        let s = &self.skier;
        let speed = s.velocity().length();
        // Speed drops on the way up a wall, long before the airborne
        // timer notices takeoff. Go is still held for the run-in.
        // A deliberate pivot or a switch landing sets the direction. A
        // momentary slide back on an uphill start must not reverse Go.
        let backwards = s.tricks.in_switch();
        let direction = if backwards { -1. } else { 1. };
        let poles = !backwards && !input.buttons.has(Buttons::NO_POLES);
        let occupied = s.tricks.pivoting()
            || input.slide().abs() > 0.1
            || s.ride.up.is_some()
            || s.ride.on() && s.control.sense.normal.y < 0.75
            || s.grind.touching()
            || s.control.sense.speed * direction < -1.25;
        if self.air > 0.1 || occupied || input.slow() >= 0.5 {
            // Nothing to push against. The arms are for the flight.
            self.poling = None;
        }
        let c = &s.control;
        let sink = 0.5 * s.skis.iter().map(|k| k.report.depth_mid).sum::<f64>();
        let edge = fabs(c.edge());
        // The legs push as well where the snow bears a ski, nobody turns and the hill is
        // neither so steep that it does the work nor too steep to climb like that.
        let k = &t.skate;
        let past = |[from, to]: [f64; 2], x: f64| 1.0 - smoothstep(from, to, x);
        let line = c.sense.heading * direction;
        let slope = line.y;
        let skates = past(k.deep, sink)
            * past(k.down, -slope)
            * past(k.up, slope)
            * past(k.steep, 1.0 - c.sense.normal.y)
            * past(k.edge, edge)
            * past([0.2, 0.5], fabs(input.body()));
        let [fastest, last, again] =
            [0, 1, 2].map(|i| lerp([t.fastest, t.last, t.again][i], t.skating[i], skates));
        let wanted = input.go() > 0.5 || self.push_again;
        self.outrun = speed > last || self.outrun && wanted && speed > again;
        // Nobody reaches forward with both poles in the middle of a fast turn, or from
        // one to the next.
        let turning = fmax(edge / k.edge[1], fabs(c.turn()) / 0.5) > 1.0 && speed > t.turning;
        let able = !occupied && !self.outrun && !turning && self.air < 0.05 && input.slow() < 0.5;
        // Out of a tuck one stands up before the poles go in.
        let starts = wanted && able && (!backwards || skates > 0.15);
        let upright = s.tuck < 0.05;
        let mut skate = s.skate;
        if self.poling.is_none() {
            self.push_again &= starts && !upright;
            if starts && upright {
                self.push_again = false;
                self.poling = Some(0.0);
                if poles {
                    self.snapshot.events.push(SimEvent::PolePush);
                }
                skate.begin();
            }
        }
        skate.step(
            k,
            self.poling,
            skates,
            [t.stroke, t.every],
            speed * direction,
            TICK,
        );
        self.skier.skate = skate;
        self.skier.poling = self.poling.is_some() || starts;
        self.skier.poles = match self.poling {
            Some(at) if at < t.stroke && self.air < 0.05 => {
                let fade = 1.0 - clamp(speed / fastest, 0.0, 1.0);
                let deep = clamp(sink / t.deep, 0.0, 1.0);
                let force = t.force[0] + (t.force[1] - t.force[0]) * deep;
                let shape = sin(PI * at / t.stroke);
                // The extra kick comes from pushing against a loaded edge.
                // Lose it in a turn, in soft snow and as the skis run away
                // from the feet. The climbing power limit still applies.
                let lever = skates * (1. - smoothstep(3., 9., speed));
                let effort = if backwards {
                    0.70 * skates
                } else if poles {
                    1.
                } else {
                    // With no poles a short shuffling step still gets a
                    // skier out of soft snow on a flat runout.
                    lerp(0.52, 0.86, skates)
                };
                let push = (force + t.kick * lever) * effort * shape * sqrt(fade);
                // Averaged over a whole stroke that is this share of the most.
                let even = 2.0 / PI * t.stroke / t.every;
                let climbs = fmin(push, t.power / (fmax(speed, 1.0) * even) * shape);
                let push = lerp(push, climbs, smoothstep(0.0, 0.07, slope));
                line * push
            }
            _ => DVec3::ZERO,
        };
    }

    /// The wind on the skier now.
    fn wind(&self, terrain: &dyn Terrain) -> DVec3 {
        (self.setup.air()).over(terrain, self.snapshot.com, self.snapshot.time)
    }

    fn ski(&mut self, terrain: &dyn Terrain, input: &InputFrame, bump: Option<Bump>) {
        let [l, r] = &self.skier.feet;
        self.crossing
            .advance((l.pose.p + r.pose.p) * 0.5, &self.tiles);
        let wind = self.wind(terrain);
        let mut scene = Scene {
            terrain,
            tiles: &mut self.tiles,
            spray: &mut self.spray,
            marks: &mut self.marks,
            snow: &self.snow,
            solver: &self.solver,
            wind,
        };
        self.skier.step(input, &mut scene, TICK);
        if matches!(self.skier.grind.moment, Some(Moment::On { .. })) {
            self.skier
                .grind
                .land_balance(self.setup.seed ^ self.snapshot.tick);
        }
        for i in 0..2 {
            self.mark(terrain, i);
        }
        let mut knocked_down = false;
        if let Some(hit) = bump.filter(|hit| hit.sound()) {
            let speed = hit.0.length();
            self.snapshot.events.push(SimEvent::BodyImpact {
                position: self.skier.upper.pose.p,
                speed,
            });
            contact::shove(&mut self.skier, hit.0);
            // A skier yields more than a fixed post. A hard hit still
            // cuts a trick and enters the usual binding and fall path.
            knocked_down = speed > 2. * self.falls.bump;
        }
        let mut dug_in = false;
        if let Some(heap) = self.heap {
            let s = &mut self.skier;
            let feet = (s.feet[0].pose.p + s.feet[1].pose.p) * 0.5;
            let ground = terrain.height(feet.x, feet.z);
            let (slows, over) = heap.wade(feet, ground, s.velocity(), TICK);
            dug_in = over;
            contact::shove(s, slows);
        }
        self.notice(terrain, knocked_down, dug_in);
    }

    /// Raises events and decides whether the skier has fallen.
    fn notice(&mut self, terrain: &dyn Terrain, knocked_down: bool, dug_in: bool) {
        let s = &self.skier;
        let events = &mut self.snapshot.events;
        let touching = s.skis.iter().any(|k| k.report.load > 20.0) || s.grind.touching();
        if let Some(moment) = s.grind.moment {
            let matter = s.grind.snap(terrain).matter;
            events.push(match moment {
                Moment::On { speed } => SimEvent::RailOn { matter, speed },
                Moment::Off(exit) => SimEvent::RailOff { matter, exit },
            });
        }
        let n = s.control.sense.normal;
        let v = s.velocity();
        let mut slammed = s.ride.missed > self.falls.beside;
        if let Some((trick, landed)) = s.tricks.over {
            events.push(SimEvent::Trick { trick, landed });
        }
        if touching {
            if self.air > 0.12 {
                // In flight the controller's up vector follows the rotation.
                // Measure the impact into the rail or snow under the loaded ski.
                let normal = s.grind.contact_normal().unwrap_or_else(|| {
                    let i = usize::from(s.skis[1].report.load > s.skis[0].report.load);
                    terrain.touch(s.feet[i].pose.p).1
                });
                let incoming = self.snapshot.velocity;
                let speed = fmax(-incoming.dot(normal), 0.0);
                // A rail or a pipe wall has its own catch and miss rules.
                let load = if s.grind.touching() || s.ride.on() {
                    s.control.flight.hit()
                } else {
                    touch_load(s, incoming, speed)
                };
                slammed |= load > self.falls.landing;
                events.push(SimEvent::Landing { speed });
            }
            self.air = 0.0;
        } else {
            let before = self.air;
            self.air += TICK;
            if before < 0.12 && self.air >= 0.12 {
                events.push(SimEvent::Takeoff);
            }
        }
        let running = !s.grind.touching() && !s.ride.on() && s.velocity().length_squared() > 9.;
        // Each new strip under the shovel can break at 1 kHz. The contact
        // solver still marks every fracture. Sound, rumble and replay need
        // the onset of a crack, rearmed only after a quiet stretch.
        for (i, ski) in s.skis.iter().enumerate() {
            if let Some(strength) =
                self.crossing
                    .step(i, s.feet[i].pose.p, ski.report.load, running)
            {
                events.push(SimEvent::TrackCatch { ski: i, strength });
            }
            if ski.report.crust_broke {
                if self.cracking[i] == 0.0 {
                    events.push(SimEvent::CrustBreak { ski: i });
                }
                self.cracking[i] = 0.12;
            } else {
                self.cracking[i] = fmax(self.cracking[i] - TICK, 0.0);
            }
        }
        let edge = s.control.edge();
        if fabs(edge) > 0.06 {
            let right = edge > 0.0;
            if self.turning_right.is_some_and(|r| r != right) {
                events.push(SimEvent::EdgeChange { right });
            }
            self.turning_right = Some(right);
        }

        // Bindings. Shuffling round on the spot twists the skis hard too, but
        // nobody steps out of them that way.
        let moving = smoothstep(1.5, 4.0, v.length());
        let mut attached = [true; 2];
        for i in 0..2 {
            let pose = &s.feet[i].pose;
            let torque = s.skis[i].report.torque;
            let strain = fmax(
                fabs(torque.dot(pose.up())) / self.falls.twist,
                fabs(torque.dot(pose.left())) / self.falls.lean,
            ) * moving;
            // A binding gives before it opens, so a short knock passes: twice
            // the setting for `time`, or a little over it for longer.
            self.strain[i] = fmax(self.strain[i] + (strain - 1.0) * TICK, 0.0);
            if self.strain[i] > self.falls.time {
                attached[i] = false;
                events.push(SimEvent::BindingRelease { ski: i });
            }
        }

        // Body on the snow, or into something solid.
        let head = s.upper.pose.point(DVec3::new(0.0, 0.36, 0.04));
        let above = |p: DVec3| {
            let (at, normal) = terrain.touch(p);
            (p - at).dot(normal)
        };
        // A hip brushing through powder is good skiing. It only counts as down
        // when it is close to the level the skis ride at.
        let sunk = fmax(
            s.skis[0].report.depth_mid,
            fmax(s.skis[1].report.depth_mid, 0.0),
        );
        // A ski can shoot ahead during a skid. The stance servo can pull a
        // seated skier back out of a full split even though neither foot is
        // under them. Measure along the slope, including fore/aft separation.
        // Leave low carves, a wide step, grabs and rail poses alone.
        let split = touching && !s.grind.touching() && v.length() > 4.0 && {
            let (a, b) = (s.ankle(0), s.ankle(1));
            let reach = s.tune.leg_limits[1];
            (s.pelvis.pose.p - (a + b) * 0.5).dot(n) < 0.35 * reach
                && (a - b).reject_from(n).length() > 1.30 * reach
        };
        let folded = (s.grind.lost() || s.tricks.landing()) && folded_landing(s, n);
        // In a steep, deep turn the skis can sink further than the legs are
        // long. A brush of the hips passes, but nobody ploughs along on them.
        // Slow skiers can still stand up out of it.
        let hips = above(s.pelvis.pose.p);
        self.under = if hips < -self.falls.hip_under[0] && v.length() > 8.0 {
            self.under + TICK
        } else {
            0.0
        };
        let hips = hips + sunk < self.falls.hip_height || self.under > self.falls.hip_under[1];
        let head = above(head) + 0.5 * sunk < self.falls.head_height;
        let lean = s.control.sense.lean.abs() > 1.35;
        let contact = contact::collide(terrain, s, &self.falls, self.snapshot.time);
        self.struck_tree = contact.trunk;
        // Both skis in over the boots.
        let swamped = s.feet.iter().all(|f| {
            let p = f.pose.p;
            terrain
                .water(p.x, p.z)
                .is_some_and(|w| p.y < w.level - crate::crash::WADE)
        });
        let cause = [
            (knocked_down, FallCause::Skier),
            (swamped, FallCause::Water),
            (dug_in, FallCause::Heap),
            (slammed, FallCause::HardLanding),
            (split, FallCause::Split),
            (folded && s.grind.lost(), FallCause::LostRail),
            (folded, FallCause::Folded),
            (attached != [true; 2], FallCause::Binding),
            (hips, FallCause::Hips),
            (head, FallCause::Head),
            (lean, FallCause::Lean),
            (s.grind.blow > s.grind.tune.trip, FallCause::RailSide),
            (contact.fall, FallCause::Obstacle),
        ]
        .into_iter()
        .find_map(|(fell, cause)| fell.then_some(cause));
        if cause.is_some() {
            self.cause = cause;
            if let Some(trick) = s.tricks.cut(&s.tune.tricks) {
                let landed = Landed::Bail;
                events.push(SimEvent::Trick { trick, landed });
            }
            self.fall = Some(self.tumble(attached));
            return;
        }
        contact.apply(&mut self.skier, &mut self.contact_cd, events);
        if self.snapshot.tick.is_multiple_of(700)
            && touching
            && self.skier.control.sense.lean.abs() < 0.6
            && self.skier.control.effort < 0.95
        {
            let here = self.here();
            self.stable.rotate_left(1);
            self.stable[3] = here;
        }
    }

    /// Reports the snow slices a ski has just finished with.
    fn mark(&mut self, terrain: &dyn Terrain, i: usize) {
        let ski = &self.skier.skis[i];
        let pose = self.skier.feet[i].pose;
        let hardness = self.snapshot.skis[i].hardness as f32;
        let trail = &mut self.trail[i];
        if !ski.report.contact {
            trail.tail = None;
            return;
        }
        // The last part of the running length leaves the final groove.
        // Going switch that's the shovel. Keep the same end through the
        // small changes of direction in a sideslip or a stop.
        let speed = ski.report.forward_speed;
        if fabs(speed) > 1. && trail.backwards != (speed < 0.) {
            trail.backwards = speed < 0.;
            trail.tail = None;
        }
        let back = -ski.shape.rise_from_tail * 0.96;
        let front = ski.shape.rise_from_tip * 0.96;
        let tail = if trail.backwards { front } else { back };
        let at = pose.point(DVec3::new(0.0, 0.0, tail));
        let Some(last) = trail.tail else {
            trail.tail = Some(at);
            trail.swept = pose.p;
            return;
        };
        let mut print = |s: f64, length: f64| {
            let mut mark = slice(ski, &pose, terrain, s, length, hardness, i);
            // The end of a ski lifts a little now and then, over snow that the
            // middle has pressed before it.
            let pressed = ski.report.depth_mid.min(0.003) as f32;
            let lift = (pressed - mark.depth[0].max(mark.depth[1])).max(0.0);
            mark.depth = mark.depth.map(|d| d + lift);
            // The stroke goes in the direction of travel. Keep 'across'
            // with the ski so the depths still identify the loaded edge.
            if trail.backwards {
                mark.along = -mark.along;
            }
            self.marks.push(mark);
        };
        let moved = (at - last).length();
        if moved > 0.02 {
            print(tail, moved.min(0.08));
            trail.tail = Some(at);
        }
        // A ski that also moves sideways wipes the snow with all of its edge that
        // is in it, a finger's width further each time. So a drift of three degrees
        // leaves a narrow smear, and a stop one as wide as the ski is long.
        let since = pose.p - trail.swept;
        let slide = fabs(since.dot(pose.left()));
        if slide > 0.012 {
            trail.swept = pose.p;
            // Steering can turn the current ski across an old chord even
            // in a clean carve. Confirm actual sideways slip at the boot.
            if fabs(ski.report.slip_speed) > 0.02 * fabs(speed)
                && let Some([lo, hi]) = ski.contact_span()
            {
                let (a, b) = (fmax(lo, back), fmin(hi, front));
                if b - a > 0.1 {
                    print((a + b) * 0.5, b - a);
                }
            }
        }
    }

    fn publish(&mut self, terrain: &dyn Terrain) {
        let push = self.falls.push;
        let out = &mut self.snapshot;
        if let Some(fall) = &self.fall {
            fall.write_snapshot(out);
            out.grind = Default::default();
            out.trick = Default::default();
            for ski in &mut out.skis {
                ski.preset = Some(self.setup.ski);
                ski.load = 0.0;
                ski.side_force = 0.0;
                ski.spray_rate = 0.0;
                ski.grip_used = 0.0;
                ski.slip_speed = 0.0;
            }
            return;
        }
        let s = &self.skier;
        let c = &s.control;
        out.mode = if self.air > 0.12 {
            SkierMode::Airborne
        } else {
            SkierMode::Skiing
        };
        out.rise = 0.0;
        out.pelvis = s.pelvis.pose;
        out.upper = s.upper.pose;
        out.com = s.com();
        out.velocity = s.velocity();
        let [low, _, high] = s.tune.leg;
        for i in 0..2 {
            let (foot, ski) = (&s.feet[i], &s.skis[i]);
            out.boots[i] = Pose::new(s.ankle(i), foot.pose.q);
            let r = &ski.report;
            let k = &mut out.skis[i];
            k.preset = Some(self.setup.ski);
            k.pose = foot.pose;
            k.attached = true;
            for (j, node) in k.nodes.iter_mut().enumerate() {
                let at = ski.shape.tail() + ski.shape.length * j as f64 / (SKI_NODES - 1) as f64;
                let (height, twist) = ski.deflection(at);
                *node = SkiNode {
                    s: at,
                    height,
                    twist,
                };
            }
            k.edge_angle = c.sense.edge[i];
            k.load = r.load;
            k.side_force = r.side;
            k.slip_speed = r.slip_speed;
            k.slip_angle = crate::math::atan2(r.slip_speed, fmax(fabs(r.forward_speed), 0.3));
            k.sinkage = r.depth_mid;
            k.grip_used = r.grip_used;
            k.spray_rate = r.spray_rate;
            // The surface changes slowly, and nothing in the simulation reads it.
            if out.tick % 8 == i as u64 * 4 || out.tick == 0 {
                let look = terrain.appearance(foot.pose.p.x, foot.pose.p.z);
                k.surface = look.dominant();
                k.hardness = f64::from(look.hardness);
            }
            let length = (s.hip(i) - s.ankle(i)).length();
            out.control.leg_extension[i] = clamp((length - low) / (high - low), 0.0, 1.0);
        }
        out.control = ControlSnap {
            edge_target: c.edge(),
            stance: c.stance(),
            effort: c.effort,
            tuck: s.tuck,
            pole: c.pole(),
            stroke: match self.poling {
                _ if s.tricks.in_switch() || self.last_buttons.has(Buttons::NO_POLES) => 0.,
                Some(at) if at < push.stroke => at / push.stroke,
                Some(at) => 1.0 + (at - push.stroke) / fmax(push.every - push.stroke, TICK),
                None => 0.0,
            },
            stick: c.turn(),
            draw: c.draw(),
            side: c.side(),
            ..out.control
        };
        out.grind = s.grind.snap(terrain);
        if out.grind.on {
            for (i, leg) in s.legs.iter().enumerate() {
                if out.grind.load[i] == 0. {
                    continue;
                }
                let axis = s.feet[i].pose.left();
                out.grind.ankle[i] = leg.boot_torque.dot(axis);
                out.grind.hip[i] = leg.hip_torque.dot(axis);
            }
        }
        out.trick = s.tricks.snap();
    }
}

/// Is the stance past the point where the legs can absorb the landing?
/// Check the relative pose so a whole-body spin or flip never trips it.
fn folded_landing(s: &Skier, n: DVec3) -> bool {
    let hip = s.pelvis.pose.up();
    let chest = s.upper.pose.up();
    let rate = (s.upper.spin - s.pelvis.spin).dot(hip.cross(chest));
    let alignment = hip.dot(chest);
    // A 50° bend can be saved while the chest stays up and the bend
    // slows. Past 70° the stance servo cannot plausibly save it.
    if alignment < 0.34 || alignment < 0.65 && (s.grind.lost() || chest.dot(n) < 0.0 || rate > 7.0)
    {
        return true;
    }
    // Twist about the spine can leave both up vectors parallel even
    // as the shoulders turn backwards. tan(70°/2) is about 0.70.
    let relative = s.pelvis.pose.q.conjugate() * s.upper.pose.q;
    if fabs(relative.y) > 0.70 * fabs(relative.w) && !landing::brushing(s) {
        return true;
    }
    // One leg can catch a deep crouch. Lose both if the boots fold
    // back against the shins, or the hips pitch 30° past the toes
    // with the chest almost parallel to the skis.
    (0..2).all(|i| {
        let leg = s.hip(i) - s.ankle(i);
        let shoe = s.feet[i].pose;
        let up = shoe.up();
        let length = leg.length();
        let support = leg.dot(up);
        support < 0.30 * length
            || hip.dot(up) < 0.72 && support < 0.74 * length
            || alignment < 0.70 && chest.dot(up) < 0.42 && leg.dot(shoe.forward()) > 0.5 * length
    })
}

/// One slice of the ski base against the undisturbed surface.
fn slice(
    ski: &Ski,
    pose: &Pose,
    terrain: &dyn Terrain,
    s: f64,
    length: f64,
    hardness: f32,
    i: usize,
) -> SkiMark {
    let (height, twist) = ski.deflection(s);
    let half = ski.shape.half_width(s);
    let middle = pose.point(DVec3::new(0.0, height, s));
    let across = pose.q * DVec3::new(1.0, twist, 0.0).normalize();
    let depth = [1.0, -1.0].map(|side| {
        let p = middle + across * (side * half);
        let (at, normal) = terrain.touch(p);
        (at - p).dot(normal) as f32
    });
    let r = &ski.report;
    SkiMark {
        weather: 0.,
        position: middle,
        along: pose.forward(),
        across,
        half_width: half as f32,
        length: length as f32,
        depth,
        slip: r.slip_speed as f32,
        pressure: (r.load / (ski.shape.area() * 0.7)) as f32,
        hardness,
        ski: i as u8,
    }
}

/// Input recorded tick by tick. Running it again gives the same run.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Recording {
    pub setup: Setup,
    pub spawn: Spawn,
    /// Each input and how many ticks it lasted.
    runs: Vec<(InputFrame, u32)>,
}

impl Recording {
    pub fn new(spawn: Spawn, setup: Setup) -> Self {
        Self {
            setup,
            spawn,
            runs: Vec::new(),
        }
    }

    pub fn push(&mut self, input: InputFrame) {
        match self.runs.last_mut() {
            Some((last, n)) if *last == input && *n < u32::MAX => *n += 1,
            _ => self.runs.push((input, 1)),
        }
    }

    pub fn ticks(&self) -> impl Iterator<Item = InputFrame> + '_ {
        self.runs
            .iter()
            .flat_map(|(f, n)| core::iter::repeat_n(*f, *n as usize))
    }
}
