//! Writes down every run the player makes: where each part of the body and the
//! skis were, what the skier was doing, and the exact input of every tick, so a
//! run that felt wrong can be measured and skied again.
//!
//! One text file per run. Lines starting with `#` hold RON: first a [`Header`],
//! then a [`Start`] wherever the skier was put on the snow. The rest is a table
//! with one row per drawn frame. Lines starting with `+` say before which tick
//! something changed, such as tracks, a pin, a collision or the shared sky clock.

pub(crate) mod compact;

use std::fmt::Write as _;
use std::io::{BufWriter, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use firn_sim::heap::Heap;
use firn_sim::input::InputFrame;
use firn_sim::sim::{Setup, Spawn, TICK};
use firn_sim::skier::SkierTuning;
use firn_sim::snapshot::{SimEvent, SkierMode, Snapshot};
use firn_sim::snow::SnowTuning;
use firn_world::Mountain;
use glam::DVec3;
use serde::{Deserialize, Serialize};

use crate::character::skeleton::Bone;
use crate::cuts::Strip;
use crate::game::{GameSession, Screen, WeatherKey};
use crate::ride::{Change as GuestChange, Ride};
use crate::version;

/// The oldest runs are deleted past this many.
const KEEP: usize = 40;
/// Limit automatic logs to 512 MiB including the run in progress.
const TOTAL: u64 = 512 << 20;
const LARGEST: usize = 128 << 20;

/// What the lines of a log mean. A log of any other format is refused.
const FORMAT: u32 = 5;

/// The parts that are written down.
pub const PARTS: [(&str, Bone); 22] = [
    ("head", Bone::Head),
    ("neck", Bone::Neck),
    ("chest", Bone::Spine3),
    ("pelvis", Bone::Pelvis),
    ("shoulder_l", Bone::UpperArmL),
    ("shoulder_r", Bone::UpperArmR),
    ("elbow_l", Bone::ForearmL),
    ("elbow_r", Bone::ForearmR),
    ("hand_l", Bone::HandL),
    ("hand_r", Bone::HandR),
    ("hip_l", Bone::ThighL),
    ("hip_r", Bone::ThighR),
    ("knee_l", Bone::ShankL),
    ("knee_r", Bone::ShankR),
    ("ankle_l", Bone::BootL),
    ("ankle_r", Bone::BootR),
    ("ski_tail_l", Bone::SkiL0),
    ("ski_tip_l", Bone::SkiL6),
    ("ski_tail_r", Bone::SkiR0),
    ("ski_tip_r", Bone::SkiR6),
    ("ski_mid_l", Bone::SkiL3),
    ("ski_mid_r", Bone::SkiR3),
];

/// Read before the rest of a header, which another format may spell differently.
#[derive(Deserialize)]
struct Format {
    version: u32,
}

/// Everything needed to set the run up again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Header {
    /// Always [`FORMAT`].
    pub version: u32,
    /// The build that wrote it, see [`version::build`].
    pub build: Option<String>,
    /// Where it was.
    pub place: String,
    /// Seed and weather of the mountain, or none on the test hill.
    pub mountain: Option<(u64, WeatherKey)>,
    pub drop_index: usize,
    pub setup: Setup,
    pub skier: SkierTuning,
    pub snow: SnowTuning,
    /// Whether a fallen skier got up without a press.
    pub gets_up: bool,
    pub picture: Option<Picture>,
}

/// How the run was drawn when it began, to tell why frames were slow.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    /// Refreshes of the screen a second.
    pub screen_hz: f64,
    pub vsync: bool,
    pub limit: crate::settings::FrameRate,
    pub resolution: crate::settings::Resolution,
    pub graphics: crate::settings::GraphicsTier,
    pub fullscreen: bool,
    /// Whether the Mac saves power, if it says.
    pub low_power: Option<bool>,
}

impl Picture {
    fn of(game: &GameSession) -> Option<Self> {
        let goal = game.pacing?.goal;
        let s = &game.settings;
        Some(Self {
            screen_hz: goal.refresh.recip(),
            vsync: goal.sync,
            limit: goal.limit,
            resolution: s.picture.resolution,
            graphics: s.picture.tier,
            fullscreen: s.window.fullscreen,
            #[cfg(target_os = "macos")]
            low_power: Some(objc2_foundation::NSProcessInfo::processInfo().isLowPowerModeEnabled()),
            #[cfg(not(target_os = "macos"))]
            low_power: None,
        })
    }
}

impl Header {
    /// The mountain and weather to ski it on again, or none for the Test Hill.
    pub fn mountain(&self) -> Result<Option<(Arc<Mountain>, &WeatherKey)>, String> {
        let Some((_, weather)) = &self.mountain else {
            return Ok(None);
        };
        match firn_world::mountain(&self.place) {
            Some(mountain) => Ok(Some((mountain.clone(), weather))),
            None => Err(format!(
                "this run was on {}, which is not in this game",
                self.place
            )),
        }
    }
}

/// The skier was put on the snow here.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Start {
    pub spawn: Spawn,
    /// With tracks from before still in the snow.
    pub again: bool,
    /// Those were cleared first.
    pub clean: bool,
    /// A lift can change the selected gate, and the skier may have saved
    /// a pin on this line before recording began.
    pub run_start: Option<Spawn>,
    pub pin: Option<Spawn>,
}

impl Start {
    fn restore(self, ride: &mut Ride) {
        if let Some(sim) = ride.sim_mut() {
            sim.heap = None;
        }
        // A retry can be a one-off teleport. Its spawn says nothing about
        // which gate or pin the skier selected.
        if let Some(gate) = self.run_start
            && let Some(sim) = ride.sim_mut()
        {
            sim.set_run_start(gate);
            sim.set_pin(self.pin);
        }
    }
}

pub struct RunLog {
    dir: PathBuf,
    out: Option<(u128, BufWriter<std::fs::File>)>,
    /// Which start of which ride the file is on.
    start: u64,
    /// The latest frame of the ride that was written down.
    frame: u64,
    size: usize,
    line: String,
    pin: Option<Spawn>,
    heap: Option<Heap>,
}

impl RunLog {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            out: None,
            start: 0,
            frame: 0,
            size: 0,
            line: String::new(),
            pin: None,
            heap: None,
        }
    }

    /// Call after every drawn frame. `at` finds a body part in the world.
    pub fn frame(&mut self, game: &GameSession, at: impl Fn(Bone) -> DVec3) {
        // Playback can finish on this frame. The remaining ticks still
        // belong to the tape, including any restart on the same snow.
        if game.screen != Screen::Skiing || game.ride.began_with_playback() {
            return;
        }
        let (start, spawn, again) = game.ride.start();
        let frame = std::mem::replace(&mut self.frame, game.ride.frame());
        if start == self.start && (frame == self.frame || self.size >= LARGEST) {
            // The ride stood still since, as in a menu, or the file is full.
            return;
        }
        if again && self.size >= LARGEST {
            self.start = start;
            return;
        }
        self.line.clear();
        let pin = game.ride.pin_at_frame_start();
        if self.start != start || self.out.is_none() {
            if !again || self.out.is_none() {
                self.open(game);
            }
            self.start = start;
            let clean = game.ride.clean();
            let start = Start {
                spawn,
                again,
                clean,
                run_start: Some(game.ride.spawn()),
                pin,
            };
            comment(&mut self.line, &start);
            self.pin = pin;
            self.heap = None;
        }
        if !game.ride.inputs().is_empty() {
            if let Some(&(at, phase)) = game.ride.sky.last() {
                let ticks: u64 = game.ride.inputs().iter().map(|&(_, n)| u64::from(n)).sum();
                if game.ride.snapshot().tick == at + ticks {
                    let _ = writeln!(self.line, "+0 sky {phase}");
                }
            }
            if self.pin != pin
                && let Ok(code) = ron::to_string(&pin)
            {
                let _ = writeln!(self.line, "+0 pin {code}");
            }
            self.pin = game.ride.pin();
            // It changes only between frames.
            let heap = game.ride.sim().and_then(|sim| sim.heap);
            if self.heap != heap
                && let Ok(code) = ron::to_string(&heap)
            {
                let _ = writeln!(self.line, "+0 heap {code}");
            }
            self.heap = heap;
        }
        for (tick, change) in game.ride.pressed() {
            let _ = match change {
                GuestChange::Track(strip) => writeln!(self.line, "+{tick} {}", strip.code()),
                GuestChange::Clear => writeln!(self.line, "+{tick} clear"),
                GuestChange::Bump(bump) => writeln!(
                    self.line,
                    "+{tick} bump {}",
                    ron::to_string(bump).expect("finite skier contact")
                ),
            };
        }
        row(&mut self.line, game, at);
        if self.line.len() > LARGEST.saturating_sub(self.size) {
            // Stop at the last complete frame so the file still replays.
            self.size = LARGEST;
            self.flush();
            return;
        }
        self.size += self.line.len();
        if let Some((_, out)) = &mut self.out
            && let Err(e) = out.write_all(self.line.as_bytes())
        {
            log::warn!("run log stopped: {e}");
            self.out = None;
        }
    }

    /// The file that received the current start, including retries on old tracks.
    /// A failed, full or as-yet unopened log cannot replay this frame.
    pub fn recording(&self, start: u64) -> Option<u128> {
        if start != self.start || self.size >= LARGEST {
            return None;
        }
        self.out.as_ref().map(|(stamp, _)| *stamp)
    }

    /// The file that is open, whatever is in it.
    pub(crate) fn current(&self) -> Option<u128> {
        self.out.as_ref().map(|(stamp, _)| *stamp)
    }

    /// Makes sure what was written so far survives.
    pub fn flush(&mut self) {
        if let Some((_, out)) = &mut self.out {
            let _ = out.flush();
        }
    }

    fn open(&mut self, game: &GameSession) {
        self.flush();
        self.out = None;
        self.size = 0;
        let Some(sim) = game.ride.sim() else { return };
        let header = Header {
            version: FORMAT,
            build: Some(version::build().into()),
            place: game.ride.place().into(),
            mountain: game.recorded_mountain(),
            drop_index: game.settings.run.drop_index,
            setup: sim.setup,
            skier: sim.skier.tune.clone(),
            snow: sim.snow.clone(),
            gets_up: sim.falls.get_up,
            picture: Picture::of(game),
        };
        let made = std::fs::create_dir_all(&self.dir).and_then(|()| {
            prune(&self.dir)?;
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |t| t.as_millis());
            std::fs::File::create_new(self.dir.join(format!("run-{now}.csv")))
                .map(|file| (now, file))
        });
        match made {
            Ok((stamp, file)) => {
                comment(&mut self.line, &header);
                columns(&mut self.line);
                self.out = Some((stamp, BufWriter::with_capacity(1 << 16, file)));
            }
            Err(e) => log::warn!("cannot write a run log in {}: {e}", self.dir.display()),
        }
    }
}

impl Drop for RunLog {
    fn drop(&mut self) {
        self.flush();
    }
}

fn prune(dir: &Path) -> std::io::Result<()> {
    let mut runs = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(stamp) = name
            .to_str()
            .and_then(|n| n.strip_prefix("run-"))
            .and_then(|n| n.strip_suffix(".csv"))
            .filter(|n| n.bytes().all(|c| c.is_ascii_digit()))
            .and_then(|n| n.parse::<u128>().ok())
        else {
            continue;
        };
        if entry.file_type()?.is_file() {
            runs.push((stamp, entry.path(), entry.metadata()?.len()));
        }
    }
    // Reserve a complete new file. Keep a continuous stretch of recent
    // history and leave player-named exports and links alone.
    runs.sort_unstable_by_key(|r| std::cmp::Reverse(r.0));
    let mut used = LARGEST as u64;
    for (index, (_, path, size)) in runs.into_iter().enumerate() {
        used = used.saturating_add(size);
        if index >= KEEP - 1 || used > TOTAL {
            std::fs::remove_file(path)?;
        }
    }
    Ok(())
}

fn comment(out: &mut String, value: &impl Serialize) {
    match ron::to_string(value) {
        Ok(text) => {
            let _ = writeln!(out, "# {text}");
        }
        Err(e) => log::warn!("run log: {e}"),
    }
}

/// Names of the numbers in front of the body parts. Angles are in degrees,
/// everything else in SI units; `side` and `right` count positive to the right.
const NUMBERS: &str = "tick,time,input,steer,stance,extend,flex,mode,events,\
    x,y,z,vx,vy,vz,speed,slope,ground_y,snow,\
    lean,lean_plan,edge_l,edge_r,edge_plan,skid,turn_rate,chest_turn,pelvis_turn,\
    load_l,load_r,sink_l,sink_r,grip,effort,\
    hand_side,hand_fore,hand_pelvis,hand_chest,hand_skis,hand_hold";

fn columns(out: &mut String) {
    out.push_str(NUMBERS);
    // Body parts are measured from the centre of mass, in world axes.
    for (name, _) in PARTS {
        let _ = write!(out, ",{name}_x,{name}_y,{name}_z");
    }
    out.push_str(FRAMES);
    out.push('\n');
}

/// The last columns say how the picture before this one came about: the real time it
/// stood, which `time` evens out, the work of the processor and the graphics chip, the
/// time the game stood still until a picture was free to draw into, the time there was,
/// all in ms, its size as a share of the width of the window, and the
/// portion of CPU time spent waiting for local skiers, in ms.
const FRAMES: &str = ",frame_ms,cpu_ms,gpu_ms,wait_ms,room_ms,size,pilot_wait_ms";

fn row(out: &mut String, game: &GameSession, at: impl Fn(Bone) -> DVec3) {
    let s = &game.last_snapshot;
    let Some(sim) = game.ride.sim() else { return };
    let inputs = game.ride.inputs();
    if inputs.is_empty() {
        return;
    }
    let k = &sim.skier;
    let (f, c) = (&k.control.sense, &k.control);
    let hand = &k.outside.hand;
    let deg = f64::to_degrees;
    let turned = |v: DVec3| deg(v.dot(f.right).atan2(v.dot(f.heading)));
    let ground = game.ride.hill.surface(s.com.x, s.com.z);
    let _ = write!(out, "{},{:.3},", s.tick, s.time);
    for (i, (input, n)) in inputs.iter().enumerate() {
        let _ = write!(
            out,
            "{}{n}*{}/{}/{}/{}/{}/{}/{}",
            if i > 0 { ";" } else { "" },
            input.steer,
            input.stance,
            input.go,
            input.slow,
            input.buttons.0,
            input.body,
            input.side
        );
        if input.pressure != 0 {
            let _ = write!(out, "/{}", input.pressure);
        }
    }
    let last = inputs[inputs.len() - 1].0;
    let _ = write!(
        out,
        ",{:.2},{:.2},{:.2},{:.2},{},",
        last.steer(),
        last.stance(),
        last.go(),
        last.slow(),
        match s.mode {
            SkierMode::Skiing => "ski",
            SkierMode::Airborne => "air",
            SkierMode::Crashed => "down",
        }
    );
    events(out, s);
    let v = s.velocity;
    let _ = write!(
        out,
        ",{:.3},{:.3},{:.3},{:.2},{:.2},{:.2},{:.2},{:.1},{:.3},{:?}",
        s.com.x,
        s.com.y,
        s.com.z,
        v.x,
        v.y,
        v.z,
        v.length(),
        deg(ground.normal().y.clamp(-1.0, 1.0).acos()),
        ground.height,
        s.skis[0].surface,
    );
    for n in [
        deg(f.lean),
        deg(c.lean()),
        deg(f.edge[0]),
        deg(f.edge[1]),
        deg(c.edge()),
        deg(f.skid),
        deg(f.yaw_rate),
        turned(k.upper.pose.forward()),
        turned(k.pelvis.pose.forward()),
        k.skis[0].report.load,
        k.skis[1].report.load,
    ] {
        let _ = write!(out, ",{n:.1}");
    }
    for n in [
        s.skis[0].sinkage,
        s.skis[1].sinkage,
        f.grip,
        s.control.effort,
    ] {
        let _ = write!(out, ",{n:.2}");
    }
    for n in [
        hand.push.dot(f.right),
        hand.push.dot(f.heading),
        hand.pelvis.length(),
        hand.upper.length(),
        -hand.skis.dot(f.normal),
        hand.hold.length(),
    ] {
        let _ = write!(out, ",{n:.0}");
    }
    for (_, bone) in PARTS {
        let p = at(bone) - s.com;
        let _ = write!(out, ",{:.3},{:.3},{:.3}", p.x, p.y, p.z);
    }
    let p = game.pacing.as_ref();
    let times = p.map_or([0.0; 5], |p| {
        [p.frame, p.work[0], p.work[1], p.waited, p.room]
    });
    for t in times {
        let _ = write!(out, ",{:.2}", t * 1e3);
    }
    let _ = write!(
        out,
        ",{:.3},{:.3}",
        p.map_or(1.0, |p| p.size),
        game.pilot_wait * 1e3
    );
    out.push('\n');
}

fn events(out: &mut String, s: &Snapshot) {
    for (i, e) in s.events.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let _ = match e {
            SimEvent::Landing { speed } => write!(out, "landing:{speed:.1}"),
            SimEvent::Takeoff => write!(out, "takeoff"),
            SimEvent::PolePush => write!(out, "push"),
            SimEvent::EdgeChange { .. } => write!(out, "edge"),
            SimEvent::BindingRelease { ski } => write!(out, "release:{ski}"),
            SimEvent::BindingLatch { ski } => write!(out, "latch:{ski}"),
            SimEvent::Crash { .. } => write!(out, "crash"),
            SimEvent::ObstacleHit { speed, .. } => write!(out, "hit:{speed:.1}"),
            SimEvent::BranchBrush { intensity, .. } => write!(out, "brush:{intensity:.2}"),
            SimEvent::CrustBreak { .. } => write!(out, "crust"),
            SimEvent::TrackCatch { ski, strength } => write!(out, "rut:{ski}:{strength:.2}"),
            SimEvent::BodyImpact { speed, .. } => write!(out, "body:{speed:.1}"),
            SimEvent::RailOn { speed, .. } => write!(out, "rail:{speed:.1}"),
            SimEvent::RailOff { exit, .. } => write!(out, "off:{exit:?}"),
            SimEvent::Trick { trick, landed } => {
                write!(out, "trick:{}/{}:{landed:?}", trick.spins, trick.flips).and_then(|()| {
                    match trick.grab {
                        Some(grab) => write!(out, ":{grab:?}"),
                        None => Ok(()),
                    }
                })
            }
            SimEvent::WaterEntry { velocity, .. } => write!(out, "water:{:.1}", velocity.length()),
            SimEvent::Restart => write!(out, "restart"),
            SimEvent::BackUp => write!(out, "up"),
        };
    }
}

/// More ticks or tracks than this in one frame, or ticks in one run, only a damaged
/// log has: a frame is at most 50 ticks, and a log ends after some hours.
const MOST_OF_FRAME: usize = 1000;
const MOST_TICKS: usize = 50_000_000;

/// Whether every number in this is one to reckon with.
fn finite(what: &impl Serialize) -> bool {
    let name = |c: char| c.is_alphanumeric() || c == '_';
    ron::to_string(what)
        .is_ok_and(|text| !text.split(|c| !name(c)).any(|w| w == "NaN" || w == "inf"))
}

#[derive(Clone, Copy, Debug)]
enum Change {
    Guest(GuestChange),
    Pin(Option<Spawn>),
    Heap(Option<Heap>),
    Sky(u32),
}

/// A run read back.
#[derive(Debug)]
pub struct Run {
    pub header: Header,
    /// Each start, with the input that followed.
    pub legs: Vec<(Start, Vec<InputFrame>)>,
    /// What changed between ticks of each leg.
    changes: Vec<Vec<(usize, Change)>>,
}

impl Run {
    pub fn parse(text: &str) -> Result<Self, String> {
        Self::parse_with_frames(text, |_| {})
    }

    /// The input counts are what actually advance the simulation. Retain their
    /// frame boundaries on request, even if a restart reset the clock column.
    pub fn parse_with_frames(text: &str, mut end: impl FnMut(usize)) -> Result<Self, String> {
        let mut header = None;
        let mut legs: Vec<(Start, Vec<InputFrame>)> = Vec::new();
        let mut changes: Vec<Vec<(usize, Change)>> = Vec::new();
        let mut coming: Vec<(usize, Change)> = Vec::new();
        let mut contact_at = None;
        let mut length = 0;
        for (n, line) in text.lines().enumerate() {
            let bad = |what: &str| format!("line {}: {what}", n + 1);
            if let Some(ron) = line.strip_prefix("# ") {
                if contact_at.is_some() {
                    return Err(bad("skier contact before a new start"));
                }
                if header.is_none() {
                    let format: Format = ron::from_str(ron).map_err(|e| bad(&e.to_string()))?;
                    if format.version != FORMAT {
                        return Err(format!(
                            "This run is in format {}, and this build reads only format {FORMAT}.",
                            format.version
                        ));
                    }
                    let h: Header = ron::from_str(ron).map_err(|e| bad(&e.to_string()))?;
                    if !h.snow.sound() {
                        return Err(bad("no snow is like that"));
                    }
                    if !finite(&h.skier) || !finite(&h.setup) {
                        return Err(bad("no skier is like that"));
                    }
                    if let Some(note) = version::recorded_by(h.build.as_deref()) {
                        eprintln!("{note}");
                    }
                    header = Some(h);
                } else {
                    let start: Start = ron::from_str(ron).map_err(|e| bad(&e.to_string()))?;
                    if !finite(&start) {
                        return Err(bad("no place is like that"));
                    }
                    legs.push((start, Vec::new()));
                    changes.push(Vec::new());
                }
                continue;
            }
            if let Some(change) = line.strip_prefix('+') {
                let (tick, code) = change.split_once(' ').ok_or_else(|| bad("track"))?;
                let tick = tick.parse().map_err(|_| bad("track"))?;
                if coming.last().is_some_and(|(last, _)| *last > tick) {
                    return Err(bad("track out of turn"));
                }
                let change = if let Some(raw) = code.strip_prefix("pin ") {
                    let pin = ron::from_str(raw).map_err(|_| bad("pin"))?;
                    if !finite(&pin) {
                        return Err(bad("invalid pin"));
                    }
                    Change::Pin(pin)
                } else if let Some(raw) = code.strip_prefix("heap ") {
                    let heap = ron::from_str(raw).map_err(|_| bad("heap"))?;
                    if !finite(&heap) {
                        return Err(bad("invalid heap"));
                    }
                    Change::Heap(heap)
                } else if let Some(raw) = code.strip_prefix("bump ") {
                    let bump: firn_sim::sim::Bump = ron::from_str(raw).map_err(|_| bad("bump"))?;
                    // Changes are in tick order, with at most one contact per tick.
                    if !bump.sound() || contact_at == Some(tick) {
                        return Err(bad("invalid skier contact"));
                    }
                    contact_at = Some(tick);
                    Change::Guest(GuestChange::Bump(bump))
                } else if let Some(ms) = code.strip_prefix("sky ") {
                    let phase = ms
                        .parse::<u32>()
                        .ok()
                        .filter(|&p| p < crate::ride::sky::PERIOD)
                        .ok_or_else(|| bad("sky phase"))?;
                    Change::Sky(phase)
                } else if code == "clear" {
                    Change::Guest(GuestChange::Clear)
                } else {
                    Change::Guest(GuestChange::Track(
                        Strip::from_code(code).ok_or_else(|| bad("track"))?,
                    ))
                };
                coming.push((tick, change));
                if coming.len() > MOST_OF_FRAME {
                    return Err(bad("too many tracks for a frame"));
                }
                continue;
            }
            if line.starts_with("tick,") {
                continue;
            }
            // A start in the middle of a frame leaves the input of the ticks
            // before it on the first row, where the clock still says 0.
            let mut cells = line.split(',');
            let fresh = cells.next() == Some("0");
            let input = cells.nth(1).ok_or_else(|| bad("too short"))?;
            let coming = std::mem::take(&mut coming);
            if fresh {
                if contact_at.is_some() {
                    return Err(bad("skier contact without a tick"));
                }
                continue;
            }
            contact_at = None;
            let (_, ticks) = legs.last_mut().ok_or_else(|| bad("no start yet"))?;
            let before = ticks.len();
            for part in input.split(';') {
                let (n, frame) = read_input(part).ok_or_else(|| bad("input"))?;
                if ticks.len() - before + n > MOST_OF_FRAME {
                    return Err(bad("too long for a frame"));
                }
                ticks.extend(std::iter::repeat_n(frame, n));
            }
            length += ticks.len() - before;
            if length > MOST_TICKS {
                return Err(bad("too long for a run"));
            }
            // Each came before a tick of this very frame.
            if coming
                .last()
                .is_some_and(|(at, _)| *at >= ticks.len() - before)
            {
                return Err(bad("track after its frame"));
            }
            if let Some(changes) = changes.last_mut() {
                changes.extend(coming.into_iter().map(|(at, c)| (before + at, c)));
            }
            if ticks.len() > before {
                end(length);
            }
        }
        if contact_at.is_some() {
            return Err("skier contact after the last frame".into());
        }
        Ok(Self {
            header: header.ok_or("no header")?,
            legs,
            changes,
        })
    }

    /// The mountain of the run with `skier` at the first start.
    pub fn ride(&self, skier: &SkierTuning) -> Result<Ride, String> {
        let h = &self.header;
        let first = self.legs.first().ok_or("the run is empty")?.0.spawn;
        let (setup, skier, snow) = (h.setup, skier.clone(), h.snow.clone());
        let mut ride = match h.mountain()? {
            Some((place, key)) => {
                let world = key.recorded_world(&place)?;
                Ride::real_mountain(world, first, setup, skier.clone(), snow.clone())
            }
            None => {
                let lane = firn_sim::test_hill::Lane::Groomed;
                Ride::real_test_hill(lane, setup, skier.clone(), snow.clone())
            }
        };
        ride.reset_sim(first, setup, skier, snow);
        self.legs[0].0.restore(&mut ride);
        if let Some(sim) = ride.sim_mut() {
            sim.falls.get_up = h.gets_up;
        }
        Ok(ride)
    }

    /// A lift or a retry on existing tracks keeps the same clock and snow.
    pub(crate) fn begin_leg(&self, ride: &mut Ride, skier: &SkierTuning, start: &Start) {
        if start.again {
            restart(ride, start);
        } else {
            let h = &self.header;
            ride.reset_sim(start.spawn, h.setup, skier.clone(), h.snow.clone());
            start.restore(ride);
            if let Some(sim) = ride.sim_mut() {
                sim.falls.get_up = h.gets_up;
            }
        }
    }

    pub(crate) fn apply_changes(&self, ride: &mut Ride, leg: usize, tick: usize) {
        change(ride, &self.changes[leg], tick);
    }

    /// The input from the first start on, over every restart that went on with the
    /// same clock.
    pub fn tape(&self) -> Tape {
        let mut tape = Tape::default();
        for (n, (start, ticks)) in self.legs.iter().enumerate() {
            if n > 0 {
                if !start.again {
                    break;
                }
                tape.starts.push((tape.inputs.len(), *start));
            }
            let before = tape.inputs.len();
            let changes = self.changes[n].iter();
            tape.changes
                .extend(changes.map(|(at, c)| (before + at, *c)));
            tape.inputs.extend(ticks);
        }
        tape
    }
}

/// See [`Run::tape`].
#[derive(Default)]
pub struct Tape {
    pub inputs: Vec<InputFrame>,
    /// Restarts: before which tick, and where.
    starts: Vec<(usize, Start)>,
    /// What changed the snow, and before which tick.
    changes: Vec<(usize, Change)>,
}

impl Tape {
    /// Skis tick number `tick`, a millisecond.
    pub fn step(&self, ride: &mut Ride, tick: usize) {
        for (_, start) in self.starts.iter().filter(|(at, _)| *at == tick) {
            restart(ride, start);
        }
        change(ride, &self.changes, tick);
        ride.advance(TICK, self.inputs[tick]);
    }
}

fn restart(ride: &mut Ride, start: &Start) {
    if start.clean {
        ride.clear_tracks();
    }
    ride.restart(Some(start.spawn));
    start.restore(ride);
}

/// Changes the snow as it was changed before this tick.
fn change(ride: &mut Ride, changes: &[(usize, Change)], tick: usize) {
    let first = changes.partition_point(|(at, _)| *at < tick);
    for (_, change) in changes[first..].iter().take_while(|(at, _)| *at == tick) {
        match change {
            Change::Guest(GuestChange::Track(strip)) => ride.press(strip),
            Change::Guest(GuestChange::Clear) => ride.clear_tracks(),
            Change::Guest(GuestChange::Bump(hit)) => {
                ride.bump(*hit);
            }
            Change::Sky(ms) => ride.mark_sky(ride.snapshot().tick, *ms),
            Change::Heap(heap) => {
                if let Some(sim) = ride.sim_mut() {
                    sim.heap = *heap;
                }
            }
            Change::Pin(pin) => {
                if let Some(sim) = ride.sim_mut() {
                    sim.set_pin(*pin);
                }
            }
        }
    }
}

/// Skis a logged run again on `ride`, which must already hold its mountain.
/// `skier` stands in for the gains of the day. Calls `each` after every tick.
pub fn ski_again(run: &Run, ride: &mut Ride, skier: &SkierTuning, mut each: impl FnMut(&Snapshot)) {
    for (leg, (start, ticks)) in run.legs.iter().enumerate() {
        run.begin_leg(ride, skier, start);
        for (tick, input) in ticks.iter().enumerate() {
            run.apply_changes(ride, leg, tick);
            // The returned state is blended for drawing. Take the tick itself.
            ride.advance(TICK, *input);
            each(ride.snapshot());
        }
    }
}

/// What a player would notice in one leg of a run.
#[derive(Clone, Debug, Default)]
struct Seen {
    time: f64,
    falls: u32,
    /// Seconds to the first fall.
    stood: Option<f64>,
    fastest: f64,
    /// Most the skis pointed off the path, and the chest off the skis, degrees.
    skid: f64,
    twist: f64,
    /// Each flight of a third of a second or more: when, how long, how far turned to
    /// the right and forward, degrees, and what became of it.
    flights: Vec<String>,
    air: f64,
    turned: [f64; 2],
}

impl Seen {
    fn report(&self, name: &str, leg: usize) {
        println!(
            "{name:5} start {}: {:5.1} s, falls {}, first after {}, top speed {:.0} m/s, skid {:.0}, chest off skis {:.0}",
            leg,
            self.time,
            self.falls,
            self.stood.map_or("-".into(), |t| format!("{t:.1} s")),
            self.fastest,
            self.skid,
            self.twist
        );
        for flight in &self.flights {
            println!("  {flight}");
        }
    }

    fn note(&mut self, s: &Snapshot) {
        self.time += TICK;
        if s.events.iter().any(|e| matches!(e, SimEvent::Crash { .. })) {
            self.falls += 1;
            self.stood.get_or_insert(self.time);
        }
        if s.mode == SkierMode::Airborne {
            self.air += TICK;
            if s.trick.on {
                self.turned = s.trick.turned;
            }
            return;
        }
        if self.air > 0.23 {
            let [spin, flip] = self.turned.map(f64::to_degrees);
            let how = s.events.iter().find_map(|e| match e {
                SimEvent::Trick { trick, landed } => Some(format!("{} {landed:?}", trick.name())),
                _ => None,
            });
            self.flights.push(format!(
                "{:6.1} s air {:.2} turned {spin:5.0} {flip:5.0} {} {:?}",
                s.time,
                self.air + 0.12,
                how.unwrap_or_default(),
                s.mode
            ));
        }
        (self.air, self.turned) = (0.0, [0.0; 2]);
        if s.mode != SkierMode::Skiing {
            return;
        }
        let flat = |v: DVec3| DVec3::new(v.x, 0.0, v.z);
        let off = |a: DVec3, b: DVec3| flat(a).angle_between(flat(b)).to_degrees();
        let skis = s.boots[0].forward() + s.boots[1].forward();
        self.fastest = self.fastest.max(s.velocity.length());
        self.twist = self.twist.max(off(s.upper.forward(), skis));
        if s.velocity.length() > 3.0 {
            self.skid = self.skid.max(off(s.velocity, skis));
        }
    }
}

/// Plays an F1 input tape by itself, away from any live session.
fn manual_ride(text: &str) -> Result<Ride, String> {
    let (tape, note) = crate::ride::RecordedRun::read(text)?;
    let (setup, spawn) = (tape.recording.setup, tape.recording.spawn);
    if !finite(&(setup, spawn, tape.pin, &tape.skier, &tape.mountain)) || !tape.snow.sound() {
        return Err("Invalid recorded setup".into());
    }
    if let Some(note) = note {
        eprintln!("{note}");
    }
    let skier = tape.skier.clone();
    let snow = tape.snow.clone();
    let mut ride = if let Some((seed, weather)) = &tape.mountain {
        let place = firn_world::mountain(&tape.place)
            .filter(|m| m.seed == *seed)
            .ok_or("Unknown recorded mountain")?;
        Ride::real_mountain(weather.recorded_world(place)?, spawn, setup, skier, snow)
    } else {
        Ride::real_test_hill(firn_sim::test_hill::Lane::Groomed, setup, skier, snow)
    };
    ride.start_playback(tape)?;
    Ok(ride)
}

/// Skis a logged run again: with the gains written down in it, and with the
/// stock ones if those differ.
pub fn review(path: &Path) -> Result<(), String> {
    let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if size > LARGEST as u64 {
        return Err("the log is too large".into());
    }
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    if text.trim_start().starts_with('(') {
        let mut ride = manual_ride(&text)?;
        let mut seen = Seen::default();
        while ride.is_playing_back() {
            ride.advance(TICK, InputFrame::default());
            seen.note(ride.snapshot());
        }
        seen.report("log", 1);
        return Ok(());
    }
    let run = Run::parse(&text)?;
    let logged = &run.header.skier;
    let stock = SkierTuning::default();
    let mut ways = vec![("log", logged)];
    if *logged != stock {
        ways.push(("stock", &stock));
    }
    for (name, skier) in ways {
        let mut ride = run.ride(skier)?;
        let mut seen = vec![Seen::default(); run.legs.len()];
        let ends: Vec<usize> = run
            .legs
            .iter()
            .scan(0, |n, leg| {
                *n += leg.1.len();
                Some(*n)
            })
            .collect();
        let mut tick = 0;
        ski_again(&run, &mut ride, skier, |s| {
            let leg = ends.partition_point(|end| *end <= tick);
            seen[leg].note(s);
            tick += 1;
        });
        for (i, s) in seen.iter().enumerate() {
            s.report(name, i + 1);
        }
    }
    Ok(())
}

fn read_input(text: &str) -> Option<(usize, InputFrame)> {
    let (n, rest) = text.split_once('*')?;
    let numbers: Option<Vec<i64>> = rest.split('/').map(|v| v.parse().ok()).collect();
    let frame = InputFrame::from_log(&numbers?)?;
    Some((n.parse().ok().filter(|n| *n <= 1000)?, frame))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controls::MenuActions;
    use crate::game::UiCommand;
    use crate::settings::{TEST_HILL, UserSettings};
    use firn_sim::input::Buttons;
    use firn_sim::test_hill::Lane;
    use glam::DVec2;

    /// Every digit counts: a replay only ends where the run did if it is skied
    /// with the very same numbers.
    #[test]
    fn tuning_survives_being_written_down() {
        let tune = SkierTuning::default();
        let read: SkierTuning = ron::from_str(&ron::to_string(&tune).unwrap()).unwrap();
        assert_eq!(read, tune);
    }

    #[test]
    fn a_damaged_log_is_refused_not_skied() {
        let log = |skier: SkierTuning, z: f64, rest: &str| {
            let header = Header {
                version: FORMAT,
                build: None,
                place: TEST_HILL.into(),
                mountain: None,
                drop_index: 0,
                setup: Setup::default(),
                skier,
                snow: SnowTuning::default(),
                gets_up: true,
                picture: None,
            };
            let mut start = Start {
                spawn: crate::net::tests::start(8.0),
                again: false,
                clean: false,
                run_start: None,
                pin: None,
            };
            start.spawn.z = z;
            let mut text = String::new();
            comment(&mut text, &header);
            comment(&mut text, &start);
            Run::parse(&(text + rest)).map(|run| run.legs[0].1.len())
        };
        let good = SkierTuning::default;
        let row = "2,0.002,2*0/0/0/0/0/0/0\n";
        assert_eq!(log(good(), 70.0, row), Ok(2));
        assert!(log(good(), f64::NAN, row).is_err());
        let mut bad = good();
        bad.stance_width[0] = f64::INFINITY;
        assert!(log(bad, 70.0, row).is_err());
        let long = ["1000*0/0/0/0/0/0/0"; 64].join(";");
        assert!(log(good(), 70.0, &format!("2,0.002,{long}\n")).is_err());
        let clears = "+0 clear\n".repeat(1024);
        assert!(log(good(), 70.0, &(clears + row)).is_err());
    }

    /// The copy for a bug report holds the same run, also when a crash cut the
    /// log short in the middle of a frame.
    fn copies_for_a_report(text: &str) {
        let copy = |text: &str| {
            let mut tape = compact::Tape::default();
            for line in text.lines() {
                tape.push(line).unwrap_or_else(|| panic!("{line}"));
            }
            tape.finish().unwrap()
        };
        let small = copy(text);
        let mut run = Run::parse(text).unwrap();
        run.header.picture = None;
        assert_eq!(
            format!("{run:?}"),
            format!("{:?}", Run::parse(&small).unwrap())
        );
        assert_eq!(copy(&format!("{text}+0 clear\n")), small);
        assert!(!small.contains("picture:Some"));
        assert!(small.len() < text.len());
    }

    /// A log is only worth keeping if the run can be skied again from it.
    #[test]
    fn shared_sky_is_the_same_in_the_log_and_on_rewind() {
        let dir = std::env::temp_dir().join(format!("firn-sky-{}", std::process::id()));
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        game.apply_command(UiCommand::DropTestHill);
        let mut log = RunLog::new(dir.clone());
        for i in 0..100 {
            if i == 0 || i == 50 {
                game.ride.mark_sky(
                    game.ride.snapshot().tick,
                    if i == 0 { 650_000 } else { 2_040_000 },
                );
            }
            game.step_frame(
                0.016,
                InputFrame::default(),
                DVec2::ZERO,
                MenuActions::default(),
            );
            log.frame(&game, |_| DVec3::ZERO);
        }
        drop(log);
        let file = std::fs::read_dir(&dir)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let text = std::fs::read_to_string(file).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(text.matches("+0 sky ").count(), 2);
        copies_for_a_report(&text);
        assert!(Run::parse(&text.replace("sky 650000", "sky 31200000")).is_err());
        let run = Run::parse(&text).unwrap();
        let mut ride = run.ride(&run.header.skier).unwrap();
        let tape = run.tape();
        for tick in 0..tape.inputs.len() {
            tape.step(&mut ride, tick);
        }
        assert_eq!(ride.sky, game.ride.sky);
        assert_eq!(ride.snapshot(), game.ride.snapshot());
        game.enter_replay();
        for t in [1.25, 0.3, 1.] {
            let saved = crate::game::movie::Bookmark::start(&mut game, t).unwrap();
            let at = game.last_snapshot.time;
            assert!((at - t).abs() < 0.03);
            assert_eq!(
                game.ride.public_light(at).unwrap().1,
                if t > 0.8 { 1. } else { 0. }
            );
            saved.restore(&mut game);
        }
    }

    #[test]
    fn a_logged_run_skis_again_exactly() {
        let dir = std::env::temp_dir().join(format!("firn-runlog-{}", std::process::id()));
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        game.apply_command(UiCommand::DropTestHill);
        let mut log = RunLog::new(dir.clone());
        let mut ends = Vec::new();
        game.pilot_wait = 0.00125;
        for i in 0..400 {
            if i == 220 {
                ends.push(game.ride.snapshot().com);
                game.apply_command(UiCommand::RestartRun);
                // A frame may be drawn before the first tick.
                log.frame(&game, |_| DVec3::ZERO);
            }
            // Uneven frames, some too short for a tick, and a stick in motion.
            let dt = [0.0167, 0.0083, 0.0004, 0.031][i % 4];
            let steer = (i as f64 * 0.05).sin();
            let buttons = if (255..300).contains(&i) {
                Buttons::LOAD
            } else if i == 300 {
                Buttons::RELEASE_LOAD
            } else if (315..350).contains(&i) {
                Buttons::SLIDE
            } else if i % 50 == 6 {
                Buttons::POLE_PUSH
            } else {
                Buttons::default()
            };
            // Crouch, flick up and shift sideways in the air before the restart.
            let (body, side) = match i {
                80..110 => (-1., 0.),
                110..118 => (1., 0.),
                128..146 => (0., 0.5),
                315..350 => (0., -0.73),
                _ => (0., 0.),
            };
            let input = InputFrame::from_axes(steer, 0.1, 0.3, 0.0, buttons).with_body(body, side);
            let input = if (255..300).contains(&i) {
                input.with_pressure(-0.54)
            } else {
                input
            };
            game.step_frame(dt, input, DVec2::ZERO, MenuActions::default());
            let com = game.last_snapshot.com;
            log.frame(&game, |_| com);
        }
        ends.push(game.ride.snapshot().com);
        drop(log);

        let files: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
        assert_eq!(files.len(), 1);
        let text = std::fs::read_to_string(files[0].as_ref().unwrap().path()).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        copies_for_a_report(&text);
        assert!(text.lines().any(|line| line.ends_with(",pilot_wait_ms")));
        assert!(text.lines().any(|line| line.ends_with(",1.250")));
        let widths: std::collections::HashSet<_> = text
            .lines()
            .filter(|l| !l.starts_with('#'))
            .map(|l| l.split(',').count())
            .collect();
        assert_eq!(widths.len(), 1, "every row fits the columns: {widths:?}");

        let mut frames = Vec::new();
        let run = Run::parse_with_frames(&text, |end| frames.push(end)).unwrap();
        assert_eq!(run.legs.len(), 2);
        assert!(frames.windows(2).all(|f| f[1] > f[0]));
        assert!(frames.contains(&run.legs[0].1.len()));
        assert_eq!(
            frames.last().copied(),
            Some(run.legs.iter().map(|l| l.1.len()).sum())
        );
        let h = &run.header;
        assert_eq!(h.version, 5);
        assert_eq!(h.place, TEST_HILL);
        assert!(h.mountain().unwrap().is_none());
        assert_eq!(h.build.as_deref(), Some(version::build()));
        let mut ride =
            Ride::real_test_hill(Lane::Groomed, h.setup, h.skier.clone(), h.snow.clone());
        let mut path = Vec::new();
        ski_again(&run, &mut ride, &h.skier, |s| path.push(s.clone()));
        let first = run.legs[0].1.len();
        assert!(path[..first].iter().any(|s| s.mode == SkierMode::Airborne));
        assert_eq!(path[first - 1].com, ends[0]);
        assert_eq!(path[path.len() - 1].com, ends[1]);
    }

    /// Somebody else's tracks are in the way all the time.
    #[test]
    fn a_logged_run_through_the_tracks_of_a_friend_skis_again_bit_for_bit() {
        let dir = std::env::temp_dir().join(format!("firn-runlog-2-{}", std::process::id()));
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        game.apply_command(UiCommand::DropTestHill);
        let mut log = RunLog::new(dir.clone());
        let mut ride = |with: bool, game: &mut GameSession| {
            let mut ends = vec![];
            for i in 0..500_usize {
                if with && i % 3 == 0 {
                    // Right across the way, a little ahead.
                    let s = game.ride.snapshot();
                    let at = s.com
                        + s.velocity.normalize_or(DVec3::Z) * s.velocity.length().max(8.) * 0.5;
                    let across = DVec3::new(0.7, 0., 0.7);
                    let strips = crate::cuts::tests::line(at - across, at + across);
                    game.ride.follow(strips.into_iter().map(|s| (s, true)));
                }
                if i == 220 {
                    game.apply_command(UiCommand::RestartRun);
                }
                if with && i == 250 {
                    let hit = firn_sim::sim::Bump::between_skiers(DVec3::X, 2.).unwrap();
                    assert!(game.ride.bump(hit));
                }
                let dt = [0.0167, 0.0083, 0.0004, 0.031][i % 4];
                let steer = (i as f64 * 0.05).sin();
                let input = InputFrame::from_axes(steer, 0.1, 0.3, 0.0, Buttons::default());
                game.step_frame(dt, input, DVec2::ZERO, MenuActions::default());
                if with {
                    log.frame(game, |_| DVec3::ZERO);
                }
                ends.push(game.ride.snapshot().clone());
            }
            ends
        };
        let with = ride(true, &mut game);
        let mut clean = GameSession::new_sync(UserSettings::default(), false).unwrap();
        clean.apply_command(UiCommand::DropTestHill);
        let without = ride(false, &mut clean);
        drop(log);
        assert_ne!(with[200].com, without[200].com, "the tracks are felt");
        let file = std::fs::read_dir(&dir).unwrap().next().unwrap().unwrap();
        let text = std::fs::read_to_string(file.path()).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        copies_for_a_report(&text);
        let run = Run::parse(&text).unwrap();
        let count: usize = run.changes.iter().map(Vec::len).sum();
        assert!(count > 100, "{count} tracks");
        let hit = text
            .lines()
            .find(|l| l.starts_with('+') && l.contains(" bump "))
            .unwrap();
        assert!(Run::parse(&text.replace(hit, &format!("{hit}\n{hit}"))).is_err());
        let invalid = format!("{} bump ((999.,0.,0.))", hit.split_once(' ').unwrap().0);
        assert!(Run::parse(&text.replace(hit, &invalid)).is_err());
        // A contact belongs to one input row in one leg. It cannot drift
        // into a later start, or disappear at the end of a short file.
        let start = text.lines().filter(|s| s.starts_with("# ")).nth(2).unwrap();
        let pending = format!("+0 bump {}", hit.split_once(" bump ").unwrap().1);
        assert!(Run::parse(&text.replacen(start, &format!("{pending}\n{start}"), 1)).is_err());
        assert!(Run::parse(&format!("{}\n{pending}", text.trim_end())).is_err());
        let h = &run.header;
        let again =
            || Ride::real_test_hill(Lane::Groomed, h.setup, h.skier.clone(), h.snow.clone());
        let mut one = again();
        let mut path = Vec::new();
        ski_again(&run, &mut one, &h.skier, |s| path.push(s.clone()));
        let first = run.legs[0].1.len();
        assert_eq!(path[first - 1].com, with[219].com);
        let last = with.last().unwrap();
        assert_eq!(path.last().unwrap().com, last.com);
        assert_eq!(path.last().unwrap().skis, last.skis);
        let snow = |ride: &Ride| crate::cuts::tests::cells(&ride.sim().unwrap().tiles);
        assert!(snow(&one) == snow(&game.ride), "the same snow");
        // The other way to ski it, tick by tick.
        let (mut two, tape) = (again(), run.tape());
        (0..tape.inputs.len()).for_each(|tick| tape.step(&mut two, tick));
        assert_eq!(two.snapshot().com, last.com);
        // A track nobody can read is an error and not a run without it.
        assert!(Run::parse(&text.replacen("\n+", "\n+x", 1)).is_err());
        // Nor is one that belongs to no tick of its frame, or to one before the last.
        for far in ["60", "18446744073709551615"] {
            let at = text.find("\n+").unwrap() + 2;
            let end = at + text[at..].find(' ').unwrap();
            let bad = format!("{}{far}{}", &text[..at], &text[end..]);
            assert!(Run::parse(&bad).unwrap_err().contains("track"));
        }
    }

    #[test]
    fn a_run_says_which_mountain_and_which_build_it_was_on() {
        let (key, setup, skier, snow) = (
            ron::to_string(&WeatherKey::default()).unwrap(),
            ron::to_string(&Setup::default()).unwrap(),
            ron::to_string(&SkierTuning::default()).unwrap(),
            ron::to_string(&SnowTuning::default()).unwrap(),
        );
        let header = |version: u32, more: &str| {
            let text = format!(
                "# (version:{version},{more},mountain:Some((27,{key})),drop_index:2,\
                 setup:{setup},skier:{skier},snow:{snow},gets_up:true)"
            );
            Run::parse(&text).map(|run| run.header)
        };
        let home = header(5, "place:\"alderhorn\",build:Some(\"1234abcd\")").unwrap();
        let mountain = home.mountain().unwrap().unwrap().0;
        assert!(Arc::ptr_eq(
            &mountain,
            firn_world::mountain(firn_world::HOME).unwrap()
        ));
        assert_eq!(home.build.as_deref(), Some("1234abcd"));
        let gone = header(5, "place:\"atlantis\"").unwrap();
        assert_eq!(gone.build, None);
        assert!(gone.mountain().err().unwrap().contains("atlantis"));
        for version in [4, 6] {
            let refused = header(version, "layout:\"unknown\"").unwrap_err();
            assert_eq!(
                refused,
                format!("This run is in format {version}, and this build reads only format 5.")
            );
        }
    }

    #[test]
    fn a_log_from_another_build_reads_with_the_numbers_of_today() {
        let header = Header {
            version: FORMAT,
            build: None,
            place: TEST_HILL.into(),
            mountain: None,
            drop_index: 0,
            setup: Setup::default(),
            skier: SkierTuning {
                most_edge: 0.5,
                ..Default::default()
            },
            snow: SnowTuning::default(),
            gets_up: true,
            picture: None,
        };
        let mut text = String::new();
        comment(&mut text, &header);
        assert_eq!(Run::parse(&text).unwrap().header, header);
        // One number it did not know, and one that is gone since.
        let grace = format!("steer_grace:{:?}", header.skier.tricks.steer_grace);
        assert!(text.contains(&grace) && header.skier.tricks.steer_grace > 0.);
        let other = text.replace(&grace, "gone_since:(true,3.0)");
        assert_eq!(Run::parse(&other).unwrap().header, header);
    }

    #[test]
    fn a_nearby_restart_keeps_the_gate_unless_the_log_records_a_change() {
        let first = crate::net::tests::start(0.);
        let nearby = Spawn {
            z: first.z + 80.,
            ..first
        };
        let held = Buttons::RESTART.with(Buttons::RUN_START).0;
        for gate in [first, nearby] {
            let mut csv = String::new();
            comment(
                &mut csv,
                &Header {
                    version: FORMAT,
                    build: None,
                    place: TEST_HILL.into(),
                    mountain: None,
                    drop_index: 0,
                    setup: Setup::default(),
                    skier: SkierTuning::default(),
                    snow: SnowTuning::default(),
                    gets_up: true,
                    picture: None,
                },
            );
            // Ride Nearby moves the skier without changing the selected start.
            // A lift can instead explicitly select the new gate.
            for (spawn, again, selected) in [(first, false, first), (nearby, true, gate)] {
                let start = Start {
                    spawn,
                    again,
                    clean: false,
                    run_start: Some(selected),
                    pin: None,
                };
                comment(&mut csv, &start);
                csv.push_str("1,0.001,1*0/0/0/0/0/0/0\n");
            }
            writeln!(csv, "402,0.402,400*0/0/0/0/{held}/0/0").unwrap();
            let run = Run::parse(&csv).unwrap();
            let mut ride = run.ride(&run.header.skier).unwrap();
            let tape = run.tape();
            for tick in 0..tape.inputs.len() {
                tape.step(&mut ride, tick);
            }
            let taped = ride.snapshot().com.z;
            ski_again(&run, &mut ride, &run.header.skier, |_| {});
            let replayed = ride.snapshot().com.z;
            assert!(
                (taped - gate.z).abs() < 1. && (replayed - gate.z).abs() < 1.,
                "gate {}, tape {taped}, ski_again {replayed}",
                gate.z
            );
        }
    }

    #[test]
    fn a_saved_pin_then_a_new_gate_are_replayed_on_both_log_paths() {
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        game.apply_command(UiCommand::DropTestHill);
        let mut gate = game.ride.spawn();
        let pin = Spawn {
            speed: 0.,
            z: gate.z + 90.,
            ..gate
        };
        let dir = std::env::temp_dir().join(format!("firn-log-pins-{}", std::process::id()));
        let mut log = RunLog::new(dir.clone());
        let mut expected = Vec::new();
        for saved in [Some(pin), None] {
            if saved.is_none() {
                gate.z += 20.;
                game.ride.restart_at_drop(gate);
            }
            game.ride.sim_mut().unwrap().set_pin(saved);
            let mut restarted = false;
            for i in 0..15 {
                let input = InputFrame {
                    buttons: if i == 0 {
                        Buttons::default()
                    } else {
                        Buttons::RESTART.with(Buttons::RUN_START)
                    },
                    ..Default::default()
                };
                game.step_frame(0.05, input, DVec2::ZERO, Default::default());
                restarted |= game.last_snapshot.events.contains(&SimEvent::Restart);
                log.frame(&game, |_| DVec3::ZERO);
            }
            assert!(restarted);
            if saved.is_some() {
                game.apply_command(UiCommand::Pause);
                game.apply_command(UiCommand::ClearPin);
                game.apply_command(UiCommand::Resume);
                game.step_frame(0.01, InputFrame::default(), DVec2::ZERO, Default::default());
                log.frame(&game, |_| DVec3::ZERO);
            }
            expected.push(game.ride.snapshot().clone());
        }
        drop(log);
        let file = std::fs::read_dir(&dir).unwrap().next().unwrap().unwrap();
        let text = std::fs::read_to_string(file.path()).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        copies_for_a_report(&text);
        let run = Run::parse(&text).unwrap();
        assert_eq!(run.legs[0].0.pin, Some(pin));
        assert_eq!(run.legs[1].0.pin, None);
        assert_eq!(run.legs[1].0.run_start, Some(gate));
        let mut ride = run.ride(&run.header.skier).unwrap();
        let tape = run.tape();
        for tick in 0..tape.inputs.len() {
            tape.step(&mut ride, tick);
            if tick + 1 == run.legs[0].1.len() {
                assert_eq!(ride.snapshot(), &expected[0]);
                assert!(ride.pin().is_none());
            }
        }
        assert_eq!(ride.snapshot(), &expected[1]);
        ski_again(&run, &mut ride, &run.header.skier, |_| {});
        assert_eq!(ride.snapshot(), &expected[1]);
    }

    #[test]
    fn a_manual_tape_replays_with_its_own_tuning() {
        let home = firn_world::mountain(firn_world::HOME).unwrap();
        let mut rec = firn_sim::sim::Recording::new(
            Spawn {
                x: home.drops[0].at.0,
                z: home.drops[0].at.1,
                heading: DVec3::Z,
                speed: 0.,
            },
            Setup::default(),
        );
        rec.push(InputFrame::default());
        let mut tape = crate::ride::RecordedRun {
            build: Some(version::build().into()),
            place: firn_world::HOME.into(),
            pin: Some(rec.spawn),
            heap: None,
            recording: rec,
            skier: SkierTuning {
                most_edge: 0.5,
                ..Default::default()
            },
            snow: SnowTuning::default(),
            mountain: Some((home.seed, WeatherKey::default())),
            strips: vec![],
            bumps: vec![],
            sky: vec![],
            length: 1,
        };
        let mut ride = manual_ride(&ron::to_string(&tape).unwrap()).unwrap();
        assert_eq!(ride.pin(), tape.pin);
        assert_eq!(ride.sim().unwrap().skier.tune, tape.skier);
        ride.advance(TICK, InputFrame::default());
        assert!(!ride.is_playing_back());
        ride.restart(None);
        assert_eq!(ride.sim().unwrap().skier.tune, tape.skier);
        let unnamed = crate::ride::RecordedRun {
            build: None,
            ..tape.clone()
        };
        let refused = manual_ride(&ron::to_string(&unnamed).unwrap())
            .err()
            .unwrap();
        assert!(refused.contains("which build"), "{refused}");
        let other = crate::ride::RecordedRun {
            build: Some("0badcafe".into()),
            ..tape.clone()
        };
        let read = crate::ride::RecordedRun::read(&ron::to_string(&other).unwrap());
        assert!(read.unwrap().1.unwrap().contains("0badcafe"));
        tape.place = "atlantis".into();
        assert!(manual_ride(&ron::to_string(&tape).unwrap()).is_err());
        assert!(ride.start_playback(tape).is_err());
    }

    #[test]
    fn large_automatic_logs_leave_room_for_the_next_run() {
        let dir = std::env::temp_dir().join(format!("firn-log-budget-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let entries = ["run-9.csv", "run-10.csv", "run-11.csv", "run-12.csv"];
        for name in entries {
            std::fs::File::create_new(dir.join(name))
                .unwrap()
                .set_len(128 << 20)
                .unwrap();
        }
        let custom = dir.join("run-my-favourite.csv");
        std::fs::write(&custom, "saved").unwrap();
        prune(&dir).unwrap();
        let retained = entries.map(|name| dir.join(name).exists());
        let saved = std::fs::read_to_string(custom).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(retained, [false, true, true, true]);
        assert_eq!(saved, "saved");
    }

    #[test]
    fn old_runs_make_room() {
        let dir = std::env::temp_dir().join(format!("firn-prune-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..KEEP + 5 {
            std::fs::write(dir.join(format!("run-{i:04}.csv")), "").unwrap();
        }
        std::fs::write(dir.join("notes.txt"), "mine").unwrap();
        prune(&dir).unwrap();
        let left = std::fs::read_dir(&dir).unwrap().count();
        assert!(dir.join("notes.txt").exists() && !dir.join("run-0005.csv").exists());
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(left, KEEP);
    }

    /// The player skis into their own tracks, clears them, and looks at the menu.
    fn told(clears: Option<bool>, pauses: bool) {
        let name = format!("firn-runlog-{clears:?}-{pauses}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        game.apply_command(UiCommand::DropTestHill);
        let mut log = RunLog::new(dir.clone());
        let mut path = vec![];
        let quiet = |game: &mut GameSession, log: &mut RunLog, actions: MenuActions| {
            game.step_frame(0.0167, InputFrame::default(), DVec2::ZERO, actions);
            log.frame(game, |_| DVec3::ZERO);
        };
        for i in 0..700 {
            if i % 200 == 199 {
                if clears == Some(true) {
                    game.apply_command(UiCommand::ClearTracks);
                }
                game.apply_command(UiCommand::RestartRun);
                if clears == Some(false) {
                    game.apply_command(UiCommand::ClearTracks);
                }
            }
            if pauses && i % 70 == 50 {
                let pause = MenuActions {
                    pause: true,
                    ..Default::default()
                };
                quiet(&mut game, &mut log, pause);
                assert_eq!(game.screen, Screen::Pause);
                quiet(&mut game, &mut log, MenuActions::default());
                quiet(&mut game, &mut log, pause);
                assert_eq!(game.screen, Screen::Skiing);
            }
            let steer = (i as f64 * 0.05).sin();
            let input = InputFrame::from_axes(steer, 0.1, 0.3, 0.0, Buttons::default());
            game.step_frame(0.0167, input, DVec2::ZERO, MenuActions::default());
            log.frame(&game, |_| DVec3::ZERO);
            path.push(game.ride.snapshot().com);
        }
        drop(log);
        let file = std::fs::read_dir(&dir).unwrap().next().unwrap().unwrap();
        let text = std::fs::read_to_string(file.path()).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let run = Run::parse(&text).unwrap();
        let h = &run.header;
        let again =
            || Ride::real_test_hill(Lane::Groomed, h.setup, h.skier.clone(), h.snow.clone());
        let snow = |ride: &Ride| crate::cuts::tests::cells(&ride.sim().unwrap().tiles);
        let mut one = again();
        ski_again(&run, &mut one, &h.skier, |_| ());
        let (mut two, tape) = (again(), run.tape());
        (0..tape.inputs.len()).for_each(|tick| tape.step(&mut two, tick));
        for ride in [&one, &two] {
            assert_eq!(ride.snapshot().com, *path.last().unwrap());
            assert!(snow(ride) == snow(&game.ride), "the same snow");
        }
    }

    #[test]
    fn a_run_whose_tracks_were_cleared_skis_again_exactly() {
        told(None, false);
        told(Some(true), false);
        told(Some(false), false);
    }

    #[test]
    fn a_run_with_pauses_skis_again_exactly() {
        told(None, true);
    }

    #[test]
    fn damaged_snow_tables_in_a_tracked_log_return_an_error() {
        let damages: [fn(&mut SnowTuning); 6] = [
            |s| s.stiffness.clear(),
            |s| s.shear.clear(),
            |s| s.stiffness[1].0 = s.stiffness[0].0,
            |s| s.shear[2].1 = -1.,
            |s| s.pressure_reach = 0.,
            |s| s.mu_new = f64::NAN,
        ];
        for damage in damages {
            let mut header = Header {
                version: FORMAT,
                build: None,
                place: TEST_HILL.into(),
                mountain: None,
                drop_index: 0,
                setup: Setup::default(),
                skier: SkierTuning::default(),
                snow: SnowTuning::default(),
                gets_up: true,
                picture: None,
            };

            damage(&mut header.snow);

            let start = Start {
                spawn: crate::net::tests::start(8.),
                again: false,
                clean: false,
                run_start: None,
                pin: None,
            };

            let mut text = String::new();
            comment(&mut text, &header);
            comment(&mut text, &start);

            let p = DVec3::new(20., 0., 70.);
            let code = crate::cuts::tests::line(p, p + DVec3::Z)[0].code();

            text.push_str(&format!("+0 {code}\n1,0.001,1*0/0/0/0/0/0/0\n"));

            let result = Run::parse(&text).and_then(|run| run.ride(&run.header.skier));

            assert!(result.is_err(), "damaged snow tuning was accepted");
        }
    }
}
