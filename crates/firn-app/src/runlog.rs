//! Writes down every run the player makes: where each part of the body and the
//! skis were, what the skier was doing, and the exact input of every tick, so a
//! run that felt wrong can be measured and skied again.
//!
//! One text file per run. Lines starting with `#` hold RON: first a [`Header`],
//! then a [`Start`] wherever the skier was put on the snow. The rest is a table
//! with one row per drawn frame. A line that starts with `+` in front of a row is a
//! track of another player that was pressed into the snow in that frame: before which
//! of its ticks, and the [`Strip`].

use std::fmt::Write as _;
use std::io::{BufWriter, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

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
use crate::ride::{Ride, place_of};

/// Older runs are deleted past this many.
const KEEP: usize = 40;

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

/// Everything needed to set the run up again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Header {
    pub version: u32,
    /// Where it was. Left out while there was one mountain and the Test Hill.
    #[serde(default)]
    pub place: String,
    /// Seed and weather of the mountain, or none on the test hill.
    pub mountain: Option<(u64, WeatherKey)>,
    pub drop_index: usize,
    pub setup: Setup,
    pub skier: SkierTuning,
    pub snow: SnowTuning,
    /// Whether a fallen skier got up without a press. They did in older logs.
    #[serde(default = "by_themselves")]
    pub gets_up: bool,
}

fn by_themselves() -> bool {
    true
}

impl Header {
    /// The mountain and weather to ski it on again, or none for the Test Hill.
    pub fn mountain(&self) -> Result<Option<(&'static Arc<Mountain>, &WeatherKey)>, String> {
        let Some((_, weather)) = &self.mountain else {
            return Ok(None);
        };
        let place = place_of(&self.place, true);
        match firn_world::mountain(place) {
            Some(mountain) => Ok(Some((mountain, weather))),
            None => Err(format!(
                "this run was on {place}, which is not in this game"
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
}

pub struct RunLog {
    dir: PathBuf,
    out: Option<BufWriter<std::fs::File>>,
    /// Which start of which ride the file is on.
    start: u64,
    line: String,
}

impl RunLog {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            out: None,
            start: 0,
            line: String::new(),
        }
    }

    /// Call after every drawn frame. `at` finds a body part in the world.
    pub fn frame(&mut self, game: &GameSession, at: impl Fn(Bone) -> DVec3) {
        if game.screen != Screen::Skiing || game.ride.is_playing_back() {
            return;
        }
        let (start, spawn, again) = game.ride.start();
        self.line.clear();
        if self.start != start || self.out.is_none() {
            if !again || self.out.is_none() {
                self.open(game);
            }
            self.start = start;
            comment(&mut self.line, &Start { spawn, again });
        }
        for (tick, strip) in game.ride.pressed() {
            let _ = writeln!(self.line, "+{tick} {}", strip.code());
        }
        row(&mut self.line, game, at);
        if let Some(out) = &mut self.out
            && let Err(e) = out.write_all(self.line.as_bytes())
        {
            log::warn!("run log stopped: {e}");
            self.out = None;
        }
    }

    /// Makes sure what was written so far survives.
    pub fn flush(&mut self) {
        if let Some(out) = &mut self.out {
            let _ = out.flush();
        }
    }

    fn open(&mut self, game: &GameSession) {
        self.flush();
        self.out = None;
        let Some(sim) = game.ride.sim() else { return };
        let header = Header {
            version: 3,
            place: game.ride.place().into(),
            mountain: game.recorded_mountain(),
            drop_index: game.settings.drop_index,
            setup: sim.setup,
            skier: sim.skier.tune.clone(),
            snow: sim.snow.clone(),
            gets_up: sim.falls.get_up,
        };
        let made = std::fs::create_dir_all(&self.dir).and_then(|()| {
            prune(&self.dir)?;
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |t| t.as_millis());
            std::fs::File::create(self.dir.join(format!("run-{now}.csv")))
        });
        match made {
            Ok(file) => {
                comment(&mut self.line, &header);
                columns(&mut self.line);
                self.out = Some(BufWriter::with_capacity(1 << 16, file));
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
    let mut runs: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            name.starts_with("run-") && name.ends_with(".csv")
        })
        .collect();
    runs.sort();
    let extra = (runs.len() + 1).saturating_sub(KEEP);
    for old in &runs[..extra] {
        std::fs::remove_file(old)?;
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
    out.push('\n');
}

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
        deg(c.lean),
        deg(f.edge[0]),
        deg(f.edge[1]),
        deg(c.edge),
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
            SimEvent::Crash { .. } => write!(out, "crash"),
            SimEvent::ObstacleHit { speed, .. } => write!(out, "hit:{speed:.1}"),
            SimEvent::CrustBreak { .. } => write!(out, "crust"),
            SimEvent::BodyImpact { speed, .. } => write!(out, "body:{speed:.1}"),
            SimEvent::RailOn { speed, .. } => write!(out, "rail:{speed:.1}"),
            SimEvent::RailOff { exit, .. } => write!(out, "off:{exit:?}"),
            SimEvent::Trick { trick, landed } => {
                write!(out, "trick:{}/{}:{landed:?}", trick.spins, trick.flips)
            }
            SimEvent::Restart => write!(out, "restart"),
            SimEvent::BackUp => write!(out, "up"),
        };
    }
}

/// A run read back.
#[derive(Debug)]
pub struct Run {
    pub header: Header,
    /// Each start, with the input that followed.
    pub legs: Vec<(Start, Vec<InputFrame>)>,
    /// Tracks of another player in each leg, and before which tick they came.
    pub strips: Vec<Vec<(usize, Strip)>>,
}

impl Run {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut header = None;
        let mut legs: Vec<(Start, Vec<InputFrame>)> = Vec::new();
        let mut strips: Vec<Vec<(usize, Strip)>> = Vec::new();
        let mut coming: Vec<(usize, Strip)> = Vec::new();
        for (n, line) in text.lines().enumerate() {
            let bad = |what: &str| format!("line {}: {what}", n + 1);
            if let Some(ron) = line.strip_prefix("# ") {
                if header.is_none() {
                    let h: Header = ron::from_str(ron).map_err(|e| bad(&e.to_string()))?;
                    header = Some(h);
                } else {
                    let start: Start = ron::from_str(ron).map_err(|e| bad(&e.to_string()))?;
                    legs.push((start, Vec::new()));
                    strips.push(Vec::new());
                }
                continue;
            }
            if let Some(strip) = line.strip_prefix('+') {
                let (tick, code) = strip.split_once(' ').ok_or_else(|| bad("track"))?;
                let tick = tick.parse().map_err(|_| bad("track"))?;
                coming.push((tick, Strip::from_code(code).ok_or_else(|| bad("track"))?));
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
                continue;
            }
            let (_, ticks) = legs.last_mut().ok_or_else(|| bad("no start yet"))?;
            if let Some(strips) = strips.last_mut() {
                strips.extend(coming.into_iter().map(|(at, s)| (ticks.len() + at, s)));
            }
            for part in input.split(';') {
                let (n, frame) = read_input(part).ok_or_else(|| bad("input"))?;
                ticks.extend(std::iter::repeat_n(frame, n));
            }
        }
        Ok(Self {
            header: header.ok_or("no header")?,
            legs,
            strips,
        })
    }

    /// The mountain of the run with `skier` at the first start.
    pub fn ride(&self, skier: &SkierTuning) -> Result<Ride, String> {
        let h = &self.header;
        let first = self.legs.first().ok_or("the run is empty")?.0.spawn;
        let (setup, skier, snow) = (h.setup, skier.clone(), h.snow.clone());
        let mut ride = match h.mountain()? {
            Some((place, key)) => {
                let world = crate::game::loader::load_or_build(place, &key.preset(), &h.snow)?;
                Ride::real_mountain(world, first, setup, skier.clone(), snow.clone())
            }
            None => {
                let lane = firn_sim::test_hill::Lane::Groomed;
                Ride::real_test_hill(lane, setup, skier.clone(), snow.clone())
            }
        };
        ride.reset_sim(first, setup, skier, snow);
        Ok(ride)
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
                tape.starts.push((tape.inputs.len(), start.spawn));
            }
            let before = tape.inputs.len();
            let strips = self.strips[n].iter();
            tape.strips.extend(strips.map(|(at, s)| (before + at, *s)));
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
    starts: Vec<(usize, Spawn)>,
    /// Tracks of another player, and before which tick they came.
    strips: Vec<(usize, Strip)>,
}

impl Tape {
    /// Skis tick number `tick`, a millisecond.
    pub fn step(&self, ride: &mut Ride, tick: usize) {
        if let Some((_, spawn)) = self.starts.iter().find(|(at, _)| *at == tick) {
            ride.restart(Some(*spawn));
        }
        press(ride, &self.strips, tick);
        ride.advance(TICK, self.inputs[tick]);
    }
}

/// Presses the tracks that came before this tick.
fn press(ride: &mut Ride, strips: &[(usize, Strip)], tick: usize) {
    let first = strips.partition_point(|(at, _)| *at < tick);
    for (_, strip) in strips[first..].iter().take_while(|(at, _)| *at == tick) {
        ride.press(strip);
    }
}

/// Skis a logged run again on `ride`, which must already hold its mountain.
/// `skier` stands in for the gains of the day. Calls `each` after every tick.
pub fn ski_again(run: &Run, ride: &mut Ride, skier: &SkierTuning, mut each: impl FnMut(&Snapshot)) {
    for ((start, ticks), strips) in run.legs.iter().zip(&run.strips) {
        if start.again {
            ride.restart(Some(start.spawn));
        } else {
            let h = &run.header;
            ride.reset_sim(start.spawn, h.setup, skier.clone(), h.snow.clone());
            if let Some(sim) = ride.sim_mut() {
                sim.falls.get_up = h.gets_up;
            }
        }
        for (tick, input) in ticks.iter().enumerate() {
            press(ride, strips, tick);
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

/// Skis a logged run again, as it was and with the gains of this build.
pub fn review(path: &Path) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let run = Run::parse(&text)?;
    let h = &run.header;
    let now = SkierTuning::default();
    for (name, skier) in [("then", &h.skier), ("now", &now)] {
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
            println!(
                "{name:4} start {}: {:5.1} s, falls {}, first after {}, top speed {:.0} m/s, skid {:.0}, chest off skis {:.0}",
                i + 1,
                s.time,
                s.falls,
                s.stood.map_or("-".into(), |t| format!("{t:.1} s")),
                s.fastest,
                s.skid,
                s.twist
            );
            for flight in &s.flights {
                println!("  {flight}");
            }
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

    #[test]
    fn old_runs_keep_recorded_gains_and_get_the_new_limits() {
        let old: SkierTuning =
            ron::from_str("(course:(0.9,0.5),steady:(brake:(0.6,0.7)))").unwrap();
        let defaults = SkierTuning::default();
        assert_eq!(old.course, [0.9, 0.5, defaults.course[2]]);
        assert_eq!(old.steady.brake, [0.6, 0.7, defaults.steady.brake[2]]);
        let new: SkierTuning =
            ron::from_str("(course:(0.9,0.5,1.0),steady:(brake:(0.6,0.7,0.3)))").unwrap();
        assert_eq!(new.course, [0.9, 0.5, 1.0]);
        assert_eq!(new.steady.brake, [0.6, 0.7, 0.3]);
        assert!(ron::from_str::<SkierTuning>("(course:(0.5,))").is_err());
    }

    /// Every digit counts: a replay only ends where the run did if it is skied
    /// with the very same numbers.
    #[test]
    fn tuning_survives_being_written_down() {
        let tune = SkierTuning::default();
        let read: SkierTuning = ron::from_str(&ron::to_string(&tune).unwrap()).unwrap();
        assert_eq!(read, tune);
    }

    /// A log is only worth keeping if the run can be skied again from it.
    #[test]
    fn a_logged_run_skis_again_exactly() {
        let dir = std::env::temp_dir().join(format!("firn-runlog-{}", std::process::id()));
        let mut game = GameSession::new_sync(UserSettings::default(), false).unwrap();
        game.apply_command(UiCommand::DropTestHill);
        let mut log = RunLog::new(dir.clone());
        let mut ends = Vec::new();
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
            let buttons = if i % 50 == 6 {
                Buttons::POLE_PUSH
            } else {
                Buttons::default()
            };
            let input = InputFrame::from_axes(steer, 0.1, 0.3, 0.0, buttons);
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
        let widths: std::collections::HashSet<_> = text
            .lines()
            .filter(|l| !l.starts_with('#'))
            .map(|l| l.split(',').count())
            .collect();
        assert_eq!(widths.len(), 1, "every row fits the columns: {widths:?}");

        let run = Run::parse(&text).unwrap();
        assert_eq!(run.legs.len(), 2);
        let h = &run.header;
        assert_eq!(h.place, TEST_HILL);
        assert!(h.mountain().unwrap().is_none());
        let mut ride =
            Ride::real_test_hill(Lane::Groomed, h.setup, h.skier.clone(), h.snow.clone());
        let mut path = Vec::new();
        ski_again(&run, &mut ride, &h.skier, |s| path.push(s.clone()));
        let first = run.legs[0].1.len();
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
                    game.ride.follow(strips, true);
                }
                if i == 220 {
                    game.apply_command(UiCommand::RestartRun);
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
        let run = Run::parse(&text).unwrap();
        let count: usize = run.strips.iter().map(Vec::len).sum();
        assert!(count > 100, "{count} tracks");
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
    }

    #[test]
    fn a_run_says_which_mountain_it_was_on() {
        let key = ron::to_string(&WeatherKey::default()).unwrap();
        let header = |place: &str| {
            let (setup, skier) = (Setup::default(), SkierTuning::default());
            let text = format!(
                "# (version:1,{place}mountain:Some((27,{key})),drop_index:2,setup:{},skier:{},snow:{})",
                ron::to_string(&setup).unwrap(),
                ron::to_string(&skier).unwrap(),
                ron::to_string(&SnowTuning::default()).unwrap(),
            );
            Run::parse(&text).unwrap().header
        };
        // Written while there was one mountain.
        let old = header("");
        assert_eq!(old.mountain().unwrap().unwrap().0.id, "firn");
        let new = header("place:\"firn\",");
        assert_eq!(new.mountain().unwrap().unwrap().0.id, "firn");
        let gone = header("place:\"atlantis\",");
        assert!(gone.mountain().err().unwrap().contains("atlantis"));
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
}
