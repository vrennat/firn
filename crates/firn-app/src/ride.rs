//! Session driver bridging [`firn_sim::sim::Sim`] (and the `DemoSim` fixture)
//! to the renderer, camera, audio, haptics, and replay subsystems.

#[cfg(not(target_arch = "wasm32"))]
use firn_sim::demo::DemoSim;
use firn_sim::{
    air::Air,
    input::InputFrame,
    sim::{Recording, Setup, Sim, Spawn, TICK},
    skier::SkierTuning,
    snapshot::Snapshot,
    snow::{SkiMark, SnowTiles, SnowTuning, Spray},
    terrain::Terrain,
    test_hill::{Lane, TestHill},
    weather::Now,
};
#[cfg(not(target_arch = "wasm32"))]
use firn_world::Mountain;
use firn_world::World;
use glam::DVec3;
use std::sync::Arc;

mod guest;
#[cfg(not(target_arch = "wasm32"))]
pub use guest::Change;

use crate::{groundwork::Groundwork, settings::TEST_HILL};

/// Local skiers share read access only while a frame is being simulated.
/// Their threads return it before a weather change or mountain swap.
#[derive(Clone)]
pub enum Hill {
    Fixture(Arc<TestHill>),
    Mountain(Arc<World>),
    #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
    Descent(Arc<crate::rhythm::Slope>),
}

impl std::ops::Deref for Hill {
    type Target = dyn Terrain;
    fn deref(&self) -> &Self::Target {
        match self {
            Self::Fixture(h) => &**h,
            #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
            Self::Descent(h) => &**h,
            Self::Mountain(w) => &**w,
        }
    }
}

impl Hill {
    pub fn replay_surface(&self, _time: f64) -> &dyn Terrain {
        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        if let Self::Descent(hill) = self {
            hill.seek(_time);
        }
        &**self
    }

    /// Which way the groomer went past here.
    pub fn grain(&self, x: f64, z: f64) -> glam::DVec2 {
        match self {
            Self::Fixture(_) => glam::DVec2::Y,
            #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
            Self::Descent(_) => glam::DVec2::Y,
            Self::Mountain(w) => w.mountain().grain(x, z).into(),
        }
    }

    pub fn world(&self) -> Option<&World> {
        match self {
            Self::Mountain(w) => Some(w),
            Self::Fixture(_) => None,
            #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
            Self::Descent(_) => None,
        }
    }
}

enum Driver {
    /// Real physics simulation at 1,000 Hz.
    Sim(Box<Sim>),
    /// Kinematic fixture kept only for tests and renderer captures.
    #[cfg(not(target_arch = "wasm32"))]
    Demo(Box<DemoSim>),
}

impl Driver {
    fn real(&mut self) -> Option<&mut Sim> {
        match self {
            Self::Sim(s) => Some(s),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Demo(_) => None,
        }
    }

    fn snapshot(&self) -> &Snapshot {
        match self {
            Self::Sim(s) => s.snapshot(),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Demo(d) => d.snapshot(),
        }
    }

    fn step(&mut self, hill: &dyn Terrain, input: InputFrame) {
        match self {
            Self::Sim(s) => s.step(hill, &input),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Demo(d) => d.step(hill),
        }
    }
}

/// Builds a [`Spawn`] at one of the mountain's drop points, facing down the
/// fall line with a small initial push so the skier starts rolling cleanly.
/// A race course starts in its own gate.
pub fn drop_spawn(world: &World, drop_index: usize) -> Result<Spawn, String> {
    let courses = &world.mountain().courses;
    if let Some(course) = courses.iter().find(|c| c.plan.drop == drop_index) {
        return Ok(course.spawn());
    }
    let dp = world
        .drop_points()
        .get(drop_index)
        .ok_or_else(|| format!("invalid drop point {drop_index}"))?;
    let flat = DVec3::new(dp.facing.x, 0.0, dp.facing.z).normalize_or(DVec3::Z);
    Ok(Spawn {
        x: dp.position.x,
        z: dp.position.z,
        heading: flat,
        speed: 2.5,
    })
}

/// The place written down with a run. While there was one mountain there was no
/// name, only whether the run was on it.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn place_of(name: &str, mountain: bool) -> &str {
    match name {
        "" if mountain => &firn_world::mountains()[0].id,
        "" => TEST_HILL,
        name => name,
    }
}

/// The simulation recording deliberately contains only setup, spawn and inputs.
/// Live tuning and the baked mountain are also needed for exact app playback.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct RecordedRun {
    #[serde(default)]
    pub place: String,
    pub recording: Recording,
    #[serde(default)]
    pub pin: Option<Spawn>,
    pub skier: SkierTuning,
    pub snow: SnowTuning,
    pub mountain: Option<(u64, crate::game::WeatherKey)>,
    /// Tracks of another player, and before which tick they were pressed.
    #[serde(default)]
    pub strips: Vec<(usize, crate::cuts::Strip)>,
    /// Ticks so far.
    #[serde(skip)]
    pub length: usize,
}

/// Active input playback state for exact tick-by-tick recording replay.
struct PlaybackState {
    frames: Vec<InputFrame>,
    cursor: usize,
    strips: std::collections::VecDeque<(usize, crate::cuts::Strip)>,
}

pub struct Ride {
    pub hill: Hill,
    /// What was worked out about the hill to draw it, if somebody has.
    pub groundwork: Option<Box<Groundwork>>,
    sim: Driver,
    previous: Snapshot,
    remainder: f64,
    restart_ticks: u64,
    pending_buttons: firn_sim::input::Buttons,
    spawn: Spawn,
    /// Marks tapped when drained for the renderer, so the replay buffer receives
    /// them without starving the groove stamp pass.
    replay_marks: Vec<SkiMark>,
    /// Pending times mirror the simulation's bounded mark queue, even
    /// when a capture or another skier goes several ticks between draws.
    live_prints: crate::trails::PrintTimes,
    /// Times attached to the next batch of live or replay marks for drawing.
    pub(crate) replay_prints: crate::trails::PrintTimes,
    pub(crate) canopy: crate::branches::Canopy,
    recording: Option<RecordedRun>,
    #[cfg(not(target_arch = "wasm32"))]
    last_recording: Option<RecordedRun>,
    playback: Option<PlaybackState>,
    // Playback input is skipped by the live CSV. Its tail and any same-file
    // retries stay incomplete until the next fresh simulation.
    #[cfg(not(target_arch = "wasm32"))]
    began_with_playback: bool,
    /// A menu can remove a pin between frames, outside the recorded inputs.
    #[cfg(not(target_arch = "wasm32"))]
    pin_before_frame: Option<Spawn>,
    /// Input of each tick in the latest frame, and how many ticks it lasted.
    inputs: Vec<(InputFrame, u32)>,
    /// Counts how often the skier was put on the snow, across all rides.
    start: u64,
    /// Which hill, under which snow, across all rides.
    ground: u64,
    /// Where that was.
    spawned: Spawn,
    /// Whether the latest start kept the tracks of the one before.
    again: bool,
    /// Counts how often the snow was made fresh, across all rides.
    snow_age: u64,
    guest: guest::Guest,
    /// The tracks were cleared since the latest tick.
    cleared: bool,
    /// And that was before the latest start.
    clean: bool,
    /// There was a tick since the latest start.
    stepped: bool,
    /// Another number for every frame that went on, across all rides.
    frame: u64,
}

/// A new number for every hill that is built or gets new snow.
fn next_ground() -> u64 {
    static GROUNDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    GROUNDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

fn next_start() -> u64 {
    static STARTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    STARTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl Ride {
    /// Kinematic Test Hill fixture (used by renderer captures and unit tests).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new(lane: Lane) -> Self {
        let hill = TestHill::default();
        let mut sim = DemoSim::new(
            if lane == Lane::Groomed {
                1.8
            } else {
                lane.centre() - 5.
            },
            40.,
            14.,
        );
        sim.step(&hill);
        let spawn = Spawn {
            x: lane.centre(),
            z: 40.,
            heading: DVec3::Z,
            speed: 2.5,
        };
        Self {
            hill: Hill::Fixture(Arc::new(hill)),
            groundwork: None,
            previous: sim.snapshot().clone(),
            sim: Driver::Demo(Box::new(sim)),
            remainder: 0.,
            restart_ticks: 0,
            pending_buttons: Default::default(),
            spawn,
            replay_marks: Vec::new(),
            live_prints: Default::default(),
            replay_prints: Default::default(),
            canopy: Default::default(),
            recording: None,
            last_recording: None,
            playback: None,
            began_with_playback: false,
            #[cfg(not(target_arch = "wasm32"))]
            pin_before_frame: None,
            inputs: Vec::new(),
            start: next_start(),
            ground: next_ground(),
            spawned: spawn,
            again: false,
            snow_age: next_start(),
            guest: Default::default(),
            cleared: false,
            clean: false,
            stepped: false,
            frame: next_start(),
        }
    }

    /// Kinematic mountain fixture (used by `capture.rs` and camera tests).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn mountain(
        place: &std::sync::Arc<Mountain>,
        drop: usize,
        start: Option<(f64, f64)>,
    ) -> Result<Self, String> {
        let preset = &firn_sim::weather::presets()[0];
        let world = crate::game::loader::load_or_build(place, preset, &Default::default())?;
        let p = world
            .drop_points()
            .get(drop)
            .ok_or("invalid drop")?
            .position;
        let (x, z) = start.unwrap_or((p.x, p.z));
        let mut sim = DemoSim::new(x, z, 14.);
        sim.step(&world);
        let spawn = Spawn {
            x,
            z,
            heading: DVec3::Z,
            speed: 2.5,
        };
        Ok(Self {
            hill: Hill::Mountain(Arc::new(world)),
            groundwork: None,
            previous: sim.snapshot().clone(),
            sim: Driver::Demo(Box::new(sim)),
            remainder: 0.,
            restart_ticks: 0,
            pending_buttons: Default::default(),
            spawn,
            replay_marks: Vec::new(),
            live_prints: Default::default(),
            replay_prints: Default::default(),
            canopy: Default::default(),
            recording: None,
            last_recording: None,
            playback: None,
            began_with_playback: false,
            #[cfg(not(target_arch = "wasm32"))]
            pin_before_frame: None,
            inputs: Vec::new(),
            start: next_start(),
            ground: next_ground(),
            spawned: spawn,
            again: false,
            snow_age: next_start(),
            guest: Default::default(),
            cleared: false,
            clean: false,
            stepped: false,
            frame: next_start(),
        })
    }

    /// Real physics simulation on a pre-built mountain [`World`].
    pub fn real_mountain(
        mut world: World,
        spawn: Spawn,
        setup: Setup,
        skier_tune: SkierTuning,
        snow_tune: SnowTuning,
    ) -> Self {
        world.select_siding(setup.original_siding);
        let mut sim = Sim::with_tuning(&world, spawn, setup, skier_tune);
        sim.snow = snow_tune;
        let previous = sim.snapshot().clone();
        Self {
            hill: Hill::Mountain(Arc::new(world)),
            groundwork: None,
            previous,
            sim: Driver::Sim(Box::new(sim)),
            remainder: 0.,
            restart_ticks: 0,
            pending_buttons: Default::default(),
            spawn,
            replay_marks: Vec::new(),
            live_prints: Default::default(),
            replay_prints: Default::default(),
            canopy: crate::branches::Canopy::new(setup, 0),
            recording: None,
            #[cfg(not(target_arch = "wasm32"))]
            last_recording: None,
            playback: None,
            #[cfg(not(target_arch = "wasm32"))]
            began_with_playback: false,
            #[cfg(not(target_arch = "wasm32"))]
            pin_before_frame: None,
            inputs: Vec::new(),
            start: next_start(),
            ground: next_ground(),
            spawned: spawn,
            again: false,
            snow_age: next_start(),
            guest: Default::default(),
            cleared: false,
            clean: false,
            stepped: false,
            frame: next_start(),
        }
    }

    /// Real physics simulation on the Test Hill.
    pub fn real_test_hill(
        lane: Lane,
        setup: Setup,
        skier_tune: SkierTuning,
        snow_tune: SnowTuning,
    ) -> Self {
        let hill = TestHill::new(&snow_tune);
        let spawn = Spawn {
            x: lane.centre(),
            z: 35.0,
            heading: DVec3::Z,
            speed: 3.0,
        };
        Self::on_hill(
            Hill::Fixture(Arc::new(hill)),
            spawn,
            setup,
            skier_tune,
            snow_tune,
        )
    }

    pub(crate) fn on_hill(
        hill: Hill,
        spawn: Spawn,
        setup: Setup,
        skier_tune: SkierTuning,
        snow_tune: SnowTuning,
    ) -> Self {
        let mut sim = Sim::with_tuning(&*hill, spawn, setup, skier_tune);
        sim.snow = snow_tune;
        let previous = sim.snapshot().clone();
        Self {
            hill,
            groundwork: None,
            previous,
            sim: Driver::Sim(Box::new(sim)),
            remainder: 0.,
            restart_ticks: 0,
            pending_buttons: Default::default(),
            spawn,
            replay_marks: Vec::new(),
            live_prints: Default::default(),
            replay_prints: Default::default(),
            canopy: crate::branches::Canopy::new(setup, 0),
            recording: None,
            #[cfg(not(target_arch = "wasm32"))]
            last_recording: None,
            playback: None,
            #[cfg(not(target_arch = "wasm32"))]
            began_with_playback: false,
            #[cfg(not(target_arch = "wasm32"))]
            pin_before_frame: None,
            inputs: Vec::new(),
            start: next_start(),
            ground: next_ground(),
            spawned: spawn,
            again: false,
            snow_age: next_start(),
            guest: Default::default(),
            cleared: false,
            clean: false,
            stepped: false,
            frame: next_start(),
        }
    }

    pub fn sim(&self) -> Option<&Sim> {
        match &self.sim {
            Driver::Sim(s) => Some(s),
            #[cfg(not(target_arch = "wasm32"))]
            Driver::Demo(_) => None,
        }
    }

    pub fn sim_mut(&mut self) -> Option<&mut Sim> {
        self.sim.real()
    }

    pub fn spawn(&self) -> Spawn {
        self.spawn
    }

    /// The latest start: its number, where, and whether old tracks were kept.
    pub fn start(&self) -> (u64, Spawn, bool) {
        (self.start, self.spawned, self.again)
    }

    /// Whether the tracks were cleared right before the latest start.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn clean(&self) -> bool {
        self.clean
    }

    /// The number of the latest frame that went on. In a menu it stays the same.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn frame(&self) -> u64 {
        self.frame
    }

    /// What the latest frame fed the skier, tick by tick.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn inputs(&self) -> &[(InputFrame, u32)] {
        &self.inputs
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn pin_at_frame_start(&self) -> Option<Spawn> {
        if self.inputs.is_empty() {
            self.pin()
        } else {
            self.pin_before_frame
        }
    }

    pub fn snapshot(&self) -> &Snapshot {
        self.sim.snapshot()
    }

    pub fn pin(&self) -> Option<Spawn> {
        self.sim().and_then(Sim::pin)
    }

    /// Unloading changes the start without clearing the snow. The session
    /// then selects the destination run's pin.
    pub(crate) fn restart_at_drop(&mut self, drop: Spawn) {
        self.spawn = drop;
        if let Some(sim) = self.sim_mut() {
            sim.set_run_start(drop);
        }
        self.restart(None);
    }

    /// Restarts the real simulation at `spawn` (or the run's drop spawn if `None`).
    /// Preserves existing tracks and snow deformation.
    pub fn restart(&mut self, spawn: Option<Spawn>) {
        let target = spawn.unwrap_or(self.spawn);
        // A menu restart is not a recorded tick. End the tape before teleporting.
        #[cfg(not(target_arch = "wasm32"))]
        self.end_input_session();
        self.replay_marks.clear();
        self.live_prints = Default::default();
        match &mut self.sim {
            Driver::Sim(sim) => {
                sim.restart(&*self.hill, target);
                self.previous.clone_from(sim.snapshot());
                self.inputs.clear();
                self.guest.begin_frame();
                self.clean = std::mem::take(&mut self.cleared) || self.clean && !self.stepped;
                self.stepped = false;
                self.remainder = 0.0;
                self.restart_ticks = 0;
                self.pending_buttons = Default::default();
                self.spawned = target;
                self.start = next_start();
                self.again = true;
            }
            #[cfg(not(target_arch = "wasm32"))]
            Driver::Demo(_) => {}
        }
    }

    /// Rebuilds the skier from scratch (e.g. after changing ski preset or tuning
    /// slot) at `spawn`, preserving the mountain terrain.
    pub fn reset_sim(&mut self, spawn: Spawn, setup: Setup, tune: SkierTuning, snow: SnowTuning) {
        self.spawn = spawn;
        // A manual playback can reuse the live hill, and vice versa.
        if self
            .hill
            .world()
            .is_some_and(|w| w.siding_needs_update(setup.original_siding))
        {
            self.world_mut()
                .unwrap()
                .select_siding(setup.original_siding);
        }
        // Test Hill bakes its contact profiles from the tune at construction.
        // Record and playback must both start from that same profile.
        if let Hill::Fixture(hill) = &mut self.hill {
            *hill = Arc::new(TestHill::new(&snow));
            self.ground = next_ground();
            self.groundwork = None;
        }
        self.replay_marks.clear();
        self.live_prints = Default::default();
        let mut sim = Sim::with_tuning(&*self.hill, spawn, setup, tune);
        sim.snow = snow;
        self.previous = sim.snapshot().clone();
        self.sim = Driver::Sim(Box::new(sim));
        self.inputs.clear();
        self.remainder = 0.0;
        self.restart_ticks = 0;
        self.pending_buttons = Default::default();
        self.playback = None;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.began_with_playback = false;
        }
        self.recording = None;
        self.spawned = spawn;
        self.start = next_start();
        self.again = false;
        self.snow_age = next_start();
        self.canopy = crate::branches::Canopy::new(setup, 0);
        self.guest.clear();
        self.guest.begin_frame();
        (self.cleared, self.clean, self.stepped) = (false, false, false);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn end_input_session(&mut self) {
        self.stop_recording();
        self.stop_playback();
    }

    /// Clears all snow deformation, spray and tracks for fresh snow.
    pub fn clear_tracks(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        self.end_input_session();
        self.replay_marks.clear();
        self.live_prints = Default::default();
        self.snow_age = next_start();
        self.canopy = self
            .sim()
            .map(|sim| crate::branches::Canopy::new(sim.setup, sim.snapshot().tick))
            .unwrap_or_default();
        self.guest.clear();
        self.cleared = true;
        if let Some(sim) = self.sim_mut() {
            sim.clear_tracks();
        }
    }

    /// The mountain or park under the skier, or [`TEST_HILL`].
    pub fn place(&self) -> &str {
        self.hill.world().map_or(TEST_HILL, |w| &w.mountain().id)
    }

    /// Changes whenever the renderer has to draw the hill afresh.
    pub fn ground(&self) -> u64 {
        self.ground
    }

    /// The mountain, for giving it new snow.
    pub fn world_mut(&mut self) -> Option<&mut World> {
        match &mut self.hill {
            Hill::Mountain(w) => {
                self.ground = next_ground();
                self.groundwork = None;
                Some(Arc::get_mut(w).expect("all skiers finished this frame"))
            }
            Hill::Fixture(_) => None,
            #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
            Hill::Descent(_) => None,
        }
    }

    /// Consumes this `Ride` and returns its [`World`] if it owns one, so the
    /// mountain never needs to be regenerated when switching drops or weather.
    pub fn into_world(self) -> Option<World> {
        match self.hill {
            Hill::Mountain(w) => Some(Arc::into_inner(w).expect("all skiers finished this frame")),
            Hill::Fixture(_) => None,
            #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
            Hill::Descent(_) => None,
        }
    }

    /// Drains ski marks for the renderer while keeping a copy for the replay buffer.
    pub fn marks(&mut self) -> Vec<SkiMark> {
        let drained = match &mut self.sim {
            Driver::Sim(s) => {
                let mut marks = s.marks.drain();
                for m in &mut marks {
                    m.weather = s.tiles.weather() as f32;
                }
                marks
            }
            #[cfg(not(target_arch = "wasm32"))]
            Driver::Demo(d) => d.marks.drain(),
        };
        self.replay_prints = std::mem::take(&mut self.live_prints);
        self.keep_marks(&drained);
        drained
    }

    /// Keeps marks for the replay buffer.
    pub fn keep_marks(&mut self, marks: &[SkiMark]) {
        self.replay_marks.extend_from_slice(marks);
        let extra = self.replay_marks.len().saturating_sub(4096);
        self.replay_marks.drain(..extra);
    }

    /// Takes marks accumulated since the last call for recording into [`ReplayBuffer`].
    pub fn take_replay_marks(&mut self) -> Vec<SkiMark> {
        std::mem::take(&mut self.replay_marks)
    }

    pub fn snow(&mut self) -> (&Hill, &mut SnowTiles, &mut Spray) {
        match &mut self.sim {
            Driver::Sim(s) => (&self.hill, &mut s.tiles, &mut s.spray),
            #[cfg(not(target_arch = "wasm32"))]
            Driver::Demo(d) => (&self.hill, &mut d.tiles, &mut d.spray),
        }
    }

    /// The wind of this run. Ask it for the place and time of what is drawn, which
    /// in a replay are not those of the skier who waits.
    pub fn air(&self) -> Air {
        match &self.sim {
            Driver::Sim(s) => s.setup.air(),
            #[cfg(not(target_arch = "wasm32"))]
            Driver::Demo(_) => Air::default(),
        }
    }

    /// The wind close to the ground at a place and time.
    pub fn wind(&self, at: DVec3, time: f64) -> DVec3 {
        self.air().over(&*self.hill, at, time)
    }

    /// The weather of this run at a time, which in a replay is that of the replay.
    pub fn weather(&self, time: f64) -> Now {
        match &self.sim {
            Driver::Sim(s) => s.setup.weather(time),
            #[cfg(not(target_arch = "wasm32"))]
            Driver::Demo(_) => Now::default(),
        }
    }

    // ---- Exact input recording & playback (SPEC 5.4, 14) ----

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn recording_place(&self) -> &str {
        let place = self.place();
        if place == firn_world::HOME && self.hill.world().is_some_and(|w| w.mountain().size == 3328)
        {
            return place;
        }
        crate::settings::saved_place(place)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn start_recording(&mut self, mountain: Option<(u64, crate::game::WeatherKey)>) {
        let Some(sim) = self.sim() else { return };
        let spawn = sim.here();
        let pin = sim.pin();
        let setup = sim.setup;
        let tune = sim.skier.tune.clone();
        let snow = sim.snow.clone();
        self.reset_sim(spawn, setup, tune.clone(), snow.clone());
        if let Some(sim) = self.sim_mut() {
            sim.set_pin(pin);
        }
        self.recording = Some(RecordedRun {
            place: self.recording_place().into(),
            pin,
            recording: Recording::new(spawn, setup),
            skier: tune,
            snow,
            mountain,
            strips: Vec::new(),
            length: 0,
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn stop_recording(&mut self) -> Option<RecordedRun> {
        let rec = self.recording.take();
        if let Some(r) = &rec {
            self.last_recording = Some(r.clone());
        }
        rec
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn last_recording(&self) -> Option<&RecordedRun> {
        self.recording.as_ref().or(self.last_recording.as_ref())
    }

    /// Begins exact tick-by-tick playback of a [`Recording`], resetting the sim
    /// to the recording's exact `spawn` and `setup`.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn start_playback(&mut self, run: RecordedRun) -> Result<(), &'static str> {
        if place_of(&run.place, run.mountain.is_some()) != self.recording_place() {
            return Err("Input recording belongs to another mountain");
        }
        let recording = &run.recording;
        // A tiny RON run count can otherwise expand to billions of ticks.
        const MAX_TICKS: usize = 3_600_000;
        if recording.ticks().nth(MAX_TICKS).is_some() {
            return Err("Input recording exceeds one hour");
        }
        let frames: Vec<InputFrame> = recording.ticks().collect();
        if frames.is_empty() {
            return Err("Empty input recording");
        }
        let in_turn = run.strips.is_sorted_by_key(|(tick, _)| *tick);
        let ticks = frames.len();
        if !in_turn || !(run.strips.iter()).all(|(tick, s)| *tick < ticks && s.sound()) {
            return Err("Damaged tracks in the input recording");
        }
        self.reset_sim(
            recording.spawn,
            recording.setup,
            run.skier.clone(),
            run.snow.clone(),
        );
        if let Some(sim) = self.sim_mut() {
            sim.set_pin(run.pin);
        }
        self.began_with_playback = true;
        self.playback = Some(PlaybackState {
            frames,
            cursor: 0,
            strips: run.strips.iter().copied().collect(),
        });
        self.last_recording = Some(run);
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn stop_playback(&mut self) {
        self.playback = None;
    }

    pub fn is_playing_back(&self) -> bool {
        self.playback.is_some()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn began_with_playback(&self) -> bool {
        self.began_with_playback
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn playback_progress(&self) -> Option<(usize, usize)> {
        self.playback.as_ref().map(|p| (p.cursor, p.frames.len()))
    }

    // Sim latches a completed hold until the button is released.
    pub(crate) fn restart_progress(&self) -> f32 {
        let seconds = self.restart_ticks as f64 * TICK;
        let limit = self.sim().map_or(0.35, |sim| sim.falls.hold);
        if seconds < limit {
            (seconds / limit) as f32
        } else {
            0.0
        }
    }

    /// Steps one tick. Returns `true` if a recording playback just reached its end.
    fn step(&mut self, input: InputFrame) -> bool {
        let mut playback_finished = false;
        self.stepped = true;
        self.press_due();
        let tick_input = if let Some(pb) = &mut self.playback {
            let f = pb.frames[pb.cursor];
            pb.cursor += 1;
            if pb.cursor >= pb.frames.len() {
                self.playback = None;
                playback_finished = true;
            }
            f
        } else {
            if let Some(rec) = &mut self.recording {
                rec.recording.push(input);
                rec.length += 1;
            }
            input
        };
        match self.inputs.last_mut() {
            Some((last, n)) if *last == tick_input => *n += 1,
            _ => self.inputs.push((tick_input, 1)),
        }
        if tick_input.buttons.has(firn_sim::input::Buttons::RESTART) {
            self.restart_ticks += 1;
        } else {
            self.restart_ticks = 0;
        }
        self.previous.clone_from(self.sim.snapshot());
        #[cfg(all(feature = "rhythm", not(target_arch = "wasm32")))]
        let tick_input = match (&self.hill, &mut self.sim) {
            (Hill::Descent(slope), Driver::Sim(sim)) => slope.drive(sim, tick_input),
            _ => tick_input,
        };
        self.sim.step(&*self.hill, tick_input);
        let count = match &self.sim {
            Driver::Sim(s) => s.marks.pending(),
            #[cfg(not(target_arch = "wasm32"))]
            Driver::Demo(d) => d.marks.pending(),
        };
        self.live_prints.tick(count, self.sim.snapshot().time);
        if let Some(sim) = self.sim.real() {
            self.canopy.tick(&*self.hill, sim);
        }
        if self
            .sim
            .snapshot()
            .events
            .iter()
            .any(|e| matches!(e, firn_sim::snapshot::SimEvent::Restart))
        {
            // Never interpolate across a restart/pin teleport.
            self.previous.clone_from(self.sim.snapshot());
            // After a fall a tap was enough. Holding on starts no new ring.
            self.restart_ticks = 1 << 20;
        }
        playback_finished
    }

    pub(crate) fn clear_pending_buttons(&mut self) {
        self.pending_buttons = Default::default();
    }

    /// Advances the simulation by `dt` seconds (capped at 50 ms) at 1,000 Hz,
    /// collecting every event raised across all ticks and returning an
    /// interpolated snapshot for rendering.
    pub fn advance(&mut self, dt: f64, input: InputFrame) -> Snapshot {
        self.advance_observed(dt, input, |_| {})
    }

    /// Same as [`Self::advance`], calling `after_tick` with the state after each
    /// 1 ms tick.
    pub fn advance_observed(
        &mut self,
        dt: f64,
        input: InputFrame,
        after_tick: impl FnMut(&Snapshot),
    ) -> Snapshot {
        self.advance_driven(dt, |_| input, after_tick)
    }

    /// Asks `drive` for the controls before each tick, so that a pilot reads the
    /// latest state even within a frame. In a frame too short for a tick, `drive`
    /// is asked once and its buttons are kept for the next one.
    pub fn advance_driven(
        &mut self,
        dt: f64,
        mut drive: impl FnMut(&Self) -> InputFrame,
        mut after_tick: impl FnMut(&Snapshot),
    ) -> Snapshot {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.pin_before_frame = self.pin();
        }
        self.inputs.clear();
        self.guest.begin_frame();
        self.frame = next_start();
        let clamped = dt.clamp(0., 0.05);
        if !clamped.is_finite() || clamped == 0.0 {
            let mut s = self
                .previous
                .mix(self.sim.snapshot(), self.remainder / TICK);
            s.events.clear();
            return s;
        }
        self.remainder += clamped;
        // Round only sub-picosecond errors at whole tick boundaries.
        let ticks = ((self.remainder + 1e-13) / TICK).floor() as usize;
        self.remainder = (self.remainder - ticks as f64 * TICK).max(0.0);
        if ticks == 0 && self.playback.is_none() {
            let buttons = drive(self).buttons;
            self.pending_buttons = self.pending_buttons.with(buttons);
        }
        let mut events = Vec::new();
        for _ in 0..ticks {
            let input = drive(self);
            let buttons = input
                .buttons
                .with(std::mem::take(&mut self.pending_buttons));
            let finished = self.step(InputFrame { buttons, ..input });
            events.extend_from_slice(&self.sim.snapshot().events);
            after_tick(self.sim.snapshot());
            if finished {
                // With no next playback tick, draw the actual end pose.
                self.previous.clone_from(self.sim.snapshot());
                self.remainder = 0.0;
                self.pending_buttons = Default::default();
                break;
            }
        }
        let mut s = self
            .previous
            .mix(self.sim.snapshot(), self.remainder / TICK);
        s.events = events;
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use firn_sim::input::Buttons;

    #[test]
    fn capped_and_interpolated() {
        let mut r = Ride::new(Lane::Powder);
        let s = r.advance(10., InputFrame::default());
        assert_eq!(s.tick, 51);
        assert!((r.advance(0.0005, InputFrame::default()).time - 0.0505).abs() < 1e-8);
    }

    #[test]
    fn demo_carve_has_no_half_metre_wobble() {
        use glam::Vec3Swizzles;
        let mut ride = Ride::new(Lane::Groomed);
        for _ in 0..64 {
            ride.advance(0.05, Default::default());
        }
        let marks = ride.marks();
        for ski in 0..2 {
            let points: Vec<_> = marks
                .iter()
                .filter(|m| m.ski == ski)
                .map(|m| m.position.xz())
                .collect();
            assert!(points.len() > 1800);
            let worst = points
                .windows(26)
                .map(|w| {
                    let chord = w[25] - w[0];
                    chord.perp_dot(w[12] - w[0]).abs() / chord.length()
                })
                .fold(0., f64::max);
            assert!(worst < 0.006, "peak departure {worst} m");
        }
    }

    #[test]
    fn real_sim_pause_is_exact_and_catchup_is_capped() {
        let setup = Setup {
            wind: DVec3::new(-2.0, 0.0, 1.5),
            ..Setup::default()
        };
        let mut a = Ride::real_test_hill(
            Lane::Groomed,
            setup,
            SkierTuning::default(),
            SnowTuning::default(),
        );
        let mut b = Ride::real_test_hill(
            Lane::Groomed,
            setup,
            SkierTuning::default(),
            SnowTuning::default(),
        );

        let inp = InputFrame::from_axes(0.35, 0.1, 0.2, 0.0, Buttons::default());
        for _ in 0..20 {
            a.advance(1.0 / 60.0, inp);
            b.advance(1.0 / 60.0, inp);
        }
        // Pause `b` for 100 frames (dt = 0) with arbitrary input: must not alter state.
        let noise = InputFrame::from_axes(-1.0, 1.0, 1.0, 1.0, Buttons::RESTART);
        for _ in 0..100 {
            b.advance(0.0, noise);
        }
        for _ in 0..20 {
            let sa = a.advance(1.0 / 60.0, inp);
            let sb = b.advance(1.0 / 60.0, inp);
            assert_eq!(sa.tick, sb.tick);
            assert_eq!(sa.pelvis, sb.pelvis);
            assert_eq!(sa.velocity, sb.velocity);
        }

        // Catch-up cap: 10 seconds advances at most 50 ticks (50 ms).
        let before = a.snapshot().tick;
        a.advance(10.0, InputFrame::default());
        assert!(a.snapshot().tick - before <= 51);
    }

    #[test]
    fn an_old_recording_gets_the_original_siding_until_the_next_drop() {
        let mut w = World::build(firn_world::mountain("alderhorn").unwrap()).unwrap();
        w.apply_conditions(&firn_sim::weather::presets()[3], &SnowTuning::default());
        let spawn = drop_spawn(&w, 7).unwrap();
        let mut ride = Ride::real_mountain(
            w,
            spawn,
            Setup::default(),
            SkierTuning::default(),
            SnowTuning::default(),
        );
        let rail = ride
            .hill
            .rails()
            .iter()
            .find(|r| r.plan.name == "Siding")
            .unwrap();
        let lip = rail.lip();
        let point = lip.top - lip.along * 1.5 - rail.at(0.).left * 2.2;
        let shoulder = |ride: &Ride| ride.hill.surface(point.x, point.z).height;
        let broad = shoulder(&ride);
        ride.start_recording(None);
        ride.advance(TICK, InputFrame::default());
        let recording = ride.stop_recording().unwrap();
        let encoded = ron::to_string(&recording).unwrap();
        let old = encoded.replace(",original_siding:false", "");
        assert_ne!(old, encoded);
        let ground = ride.ground();
        ride.start_playback(ron::from_str(&old).unwrap()).unwrap();
        assert_ne!(ride.ground(), ground);
        assert!(broad > shoulder(&ride) + 0.15);
        ride.stop_playback();
        ride.reset_sim(
            spawn,
            Setup::default(),
            SkierTuning::default(),
            SnowTuning::default(),
        );
        assert_eq!(shoulder(&ride), broad);
    }

    #[test]
    fn pin_and_hold_restart_go_through_input_frame_and_replay_exact() {
        let mut ride = Ride::real_test_hill(
            Lane::Groomed,
            Setup::default(),
            SkierTuning::default(),
            SnowTuning::default(),
        );
        ride.start_recording(None);
        // Ski for 0.25 s, then set pin.
        for _ in 0..15 {
            ride.advance(1.0 / 60.0, InputFrame::default());
        }
        let pin_input = InputFrame::from_axes(0.0, 0.0, 0.0, 0.0, Buttons::SET_PIN);
        ride.advance(1.0 / 60.0, pin_input);
        let pin = ride.pin().expect("pin must be set via InputFrame");

        // Ski further downhill, then hold restart for 0.45 s (> hold threshold 0.35 s).
        for _ in 0..30 {
            ride.advance(1.0 / 60.0, InputFrame::default());
        }
        let restart_input = InputFrame::from_axes(0.0, 0.0, 0.0, 0.0, Buttons::RESTART);
        let mut saw_restart = false;
        for _ in 0..30 {
            let snap = ride.advance(1.0 / 60.0, restart_input);
            if snap
                .events
                .iter()
                .any(|e| matches!(e, firn_sim::snapshot::SimEvent::Restart))
            {
                saw_restart = true;
            }
        }
        assert!(
            saw_restart,
            "holding RESTART must trigger SimEvent::Restart"
        );
        let after_pos = ride.snapshot().com;
        assert!((after_pos.x - pin.x).abs() < 1.5);
        assert!((after_pos.z - pin.z).abs() < 1.5);

        let rec = ride.stop_recording().unwrap();
        let final_snap = ride.snapshot().clone();
        // Exact playback must reproduce the exact final tick and pelvis pose.
        ride.start_playback(rec).unwrap();
        while ride.is_playing_back() {
            ride.advance(1.0 / 60.0, InputFrame::default());
        }
        assert_eq!(ride.snapshot().tick, final_snap.tick);
        assert_eq!(ride.snapshot().pelvis, final_snap.pelvis);
    }

    #[test]
    fn whole_seconds_have_the_same_tick_count_at_common_refresh_rates() {
        for hz in [30, 60, 90, 120, 144, 240] {
            let mut r = Ride::new(Lane::Groomed);
            let start = r.snapshot().tick;
            for _ in 0..hz {
                r.advance(1.0 / f64::from(hz), InputFrame::default());
            }
            assert_eq!(r.snapshot().tick - start, 1000, "{hz} Hz");
        }
    }

    #[test]
    fn pin_tap_between_ticks_survives_until_next_tick() {
        let mut ride = Ride::real_test_hill(
            Lane::Groomed,
            Default::default(),
            Default::default(),
            Default::default(),
        );
        ride.advance(
            0.0004,
            InputFrame {
                buttons: Buttons::SET_PIN,
                ..Default::default()
            },
        );
        ride.advance(0.0006, InputFrame::default());
        assert!(ride.pin().is_some());
    }
}
