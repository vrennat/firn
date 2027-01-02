//! One summit-to-valley trip. A seed chooses forks and gates. The current
//! line determines the next fork, so a retry never rerolls the choices.
use super::carried::{self, Carried};
use super::*;
use firn_sim::{
    math::Pcg32,
    sim::{Spawn, TICK},
    ski::SkiShape,
};

pub const LEGS: usize = 6;
// Each band spans at least 800 m of a southbound line. The forks
// move down through Bell House and into the two wooded valley runs.
const SECTIONS: [(f64, f64); LEGS] = [
    (2302., 3238.),
    (2509., 3448.),
    (2749., 3668.),
    (3328., 4438.),
    (3638., 4688.),
    (3878., 4998.),
];
// Indices refer to Alderhorn's drops. Both the forks and the map read
// their names from the mountain. Keep flags off the race and pipe lines.
const BELL: usize = 0;
const BOWL: usize = 1;
const NOTCH: usize = 2;
const PINES: usize = 3;
const ICE: usize = 4;
const COPPER: usize = 5;
const FOX: usize = 6;
const THROUGH: usize = 11;
pub const GATES: usize = 12;
pub const REQUIRED: usize = 9;
/// Gate half-width tightens leg by leg from open summit bowls to the valley gale.
const HALF_WIDTHS: [f64; LEGS] = [11.5, 10.8, 10.2, 9.6, 9.0, 8.5];
/// The weather of each leg, worse and worse: the first of these presets that there is, and
/// the least wind, m/s. From leg four one no longer sees the ground, and the last leg goes
/// down through the thickest snow in a gale.
const WEATHER: [(&[&str], f64); LEGS] = [
    (&["Bluebird powder"], 0.),
    (&["Spring corn"], 0.),
    (&["Boilerplate"], 0.),
    (&["Flat light", "Storm day"], 0.),
    (&["Storm day"], 12.5),
    (&["Heavy snowfall", "Storm day"], 14.),
];

pub fn leg_weather(leg: usize) -> WeatherPreset {
    let (names, wind) = WEATHER[leg.min(LEGS - 1)];
    let mut all = firn_sim::weather::presets();
    let index = names
        .iter()
        .find_map(|name| all.iter().position(|p| p.name == *name));
    let mut weather = all.swap_remove(index.expect("a leg names weather there is"));
    if let Some(now) = weather.hours.last_mut().filter(|now| now.wind < wind) {
        now.wind = wind;
        // From the side, as the legs run south.
        now.wind_from = 4.71;
    }
    weather
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Fork,
    Riding,
    Hut,
    Recover,
    Won,
    Lost,
}

/// A decided leg continues in the live camera before the next stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Fall,
    Missed,
    Clear,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Line(usize),
    Equip(SkiPreset),
    Retry,
}

/// The next screen after a finish waits until the skier has been on the skis or lain
/// still for this long, s, but not for ever.
const STEADY: f64 = 0.8;
const LONGEST: f64 = 7.;

#[derive(Debug)]
pub struct Expedition {
    pub seed: u32,
    pub phase: Phase,
    pub cleared: usize,
    pub recoveries: u8,
    pub ski: SkiPreset,
    pub focus: usize,
    pub seconds: f64,
    pub top_speed: f64,
    pub vertical: f64,
    pub crashes: u8,
    pub outcome: Option<Outcome>,
    pub passed: usize,
    pub flags: [[DVec3; 2]; GATES],
    gates: [DVec3; GATES],
    pub finish: Option<firn_world::FinishGoal>,
    prev_com: Option<DVec3>,
    carried: Carried,
    /// Went through the arch on the skis, but has not landed yet.
    flew: bool,
    /// The leg was cleared in a fall.
    pub tumbled: bool,
    pub next: usize,
    runout: f64,
    /// Seconds on the skis, or lying still, without a break.
    steady: f64,
    /// The player wants to go on after the finish.
    pressed: bool,
    line: usize,
    start: DVec3,
    branch: u64,
    weather_leg: Option<usize>,
}

pub fn mountain() -> &'static Arc<Mountain> {
    firn_world::mountain(firn_world::HOME).expect("the home mountain ships with the game")
}

impl Expedition {
    pub fn new(seed: u32, ski: SkiPreset) -> Self {
        Self {
            seed,
            ski,
            phase: Phase::Fork,
            cleared: 0,
            recoveries: 3,
            focus: 0,
            seconds: 0.,
            top_speed: 0.,
            vertical: 0.,
            crashes: 0,
            outcome: None,
            passed: 0,
            flags: [[DVec3::ZERO; 2]; GATES],
            gates: [DVec3::ZERO; GATES],
            finish: None,
            prev_com: None,
            carried: Carried::default(),
            flew: false,
            tumbled: false,
            next: 0,
            runout: 0.,
            steady: 0.,
            pressed: false,
            line: 0,
            start: DVec3::ZERO,
            branch: 1,
            weather_leg: None,
        }
    }

    pub fn weather(&self) -> WeatherPreset {
        leg_weather(self.cleared)
    }

    pub fn gate_half_width(&self) -> f64 {
        HALF_WIDTHS[self.cleared.min(LEGS - 1)]
    }

    pub fn line_name(&self) -> &'static str {
        &mountain().drops[self.line].name
    }

    pub fn remaining(&self, z: f64) -> f64 {
        let target = SECTIONS[self.cleared.min(LEGS - 1)].1;
        let end_z = self
            .finish
            .as_ref()
            .map_or(target, |f| f.center.z.min(target));
        (end_z - z).max(0.)
    }

    pub fn finish_goal(&self) -> Option<&firn_world::FinishGoal> {
        self.finish.as_ref()
    }

    /// The loose snow behind the finish of this leg.
    pub fn heap(&self) -> Option<firn_sim::heap::Heap> {
        let goal = self.finish.as_ref()?;
        let arch = glam::DVec2::new(goal.center.x, goal.center.z);
        Some(firn_sim::heap::Heap::behind(arch, goal.forward))
    }

    pub fn fraction(&self, z: f64) -> f32 {
        (1. - self.remaining(z) / self.remaining(self.start.z).max(1.)).clamp(0., 1.) as f32
    }

    fn fork(&self) -> Vec<usize> {
        let mut rng = Pcg32::new(self.seed.into(), self.branch);
        let pick = |rng: &mut Pcg32, list: &[usize]| {
            let mut choices = list.iter().copied().filter(|&line| {
                self.cleared == 0 || (line != self.line && !(self.line == THROUGH && line == BELL))
            });
            let index = rng.next_u32() as usize % choices.clone().count();
            choices.nth(index).unwrap()
        };
        let (open, technical): (&[usize], &[usize]) = match self.cleared {
            0 | 1 => (&[BOWL, COPPER], &[NOTCH, ICE]),
            // Cross Bell House on the old moraine or follow the creek.
            2 => (&[THROUGH, COPPER], &[PINES]),
            3 => (&[THROUGH, COPPER], &[PINES, FOX]),
            4 => (&[BELL, COPPER], &[PINES, FOX]),
            _ => return vec![pick(&mut rng, &[BELL, PINES, FOX])],
        };
        vec![pick(&mut rng, open), pick(&mut rng, technical)]
    }

    fn gear(&self, settings: &UserSettings) -> Vec<SkiPreset> {
        let mut pool: Vec<_> = SkiPreset::ALL
            .into_iter()
            .filter(|&s| s != self.ski && settings.progress.ski(s))
            .collect();
        let mut rng = Pcg32::new(self.seed.into(), self.branch + 10000);
        let mut offered = vec![];
        while !pool.is_empty() && offered.len() < 2 {
            offered.push(pool.swap_remove(rng.next_u32() as usize % pool.len()));
        }
        offered.push(self.ski);
        offered
    }

    // Use the same metre samples for the drop heading and the route markers.
    fn spawn(&self, world: &World, line: usize) -> Spawn {
        let mut route = world
            .mountain()
            .route(line)
            .skip_while(|&(_, z)| z < SECTIONS[self.cleared].0);
        let (x, z) = route.next().expect("expedition line crosses this band");
        let (next_x, next_z) = route.nth(24).unwrap_or((x, z + 1.));
        Spawn {
            x,
            z,
            heading: DVec3::new(next_x - x, 0., next_z - z).normalize_or(DVec3::Z),
            speed: 2.5,
        }
    }

    fn begin(
        &mut self,
        mountain: &Mountain,
        start: DVec3,
        height: impl Fn(f64, f64) -> f64,
        safe: impl Fn(f64, f64, f64) -> bool,
    ) {
        self.start = start;
        self.outcome = None;
        self.finish = None;
        self.runout = 0.;
        self.steady = 0.;
        self.pressed = false;
        self.next = 0;
        self.passed = 0;
        let hw = self.gate_half_width();
        let distance = self.remaining(start.z);
        let route: Vec<_> = mountain.route(self.line).collect();
        let mut rng = Pcg32::new(self.seed.into(), self.branch ^ 0x4741_5445);
        let first_side = if rng.next_u32() & 1 == 0 { 1. } else { -1. };
        // Gates sit off the centre line on alternating sides so a straight tuck
        // misses them, while staying inside the skiable corridor on clean snow.
        let line_cap = match self.line {
            BOWL | BELL | THROUGH => 15.5,
            COPPER | ICE => 14.0,
            _ => 13.0,
        };
        let base_offset = (12.8 + 0.65 * (self.cleared as f64)).min(line_cap);
        let jump_zs: Vec<f64> = mountain
            .jumps()
            .iter()
            .filter(|j| j.line == self.line)
            .map(|j| mountain.lip(j).0.1)
            .collect();
        let mut previous = start.z;
        self.gates = std::array::from_fn(|i| {
            let target = start.z + (i + 1) as f64 * distance / (GATES + 1) as f64;
            let base_idx = route
                .partition_point(|&(_, z)| z < target)
                .min(route.len() - 1);
            let side = if i % 2 == 0 { first_side } else { -first_side };
            let want = side * base_offset * rng.range(0.92, 1.08);
            // Search along the descent as well as across it. A jump or
            // a rock can close an entire row. Leave room for the next turn
            // and reserve one approach per remaining gate before the arch.
            let latest = start.z + distance - 32. - (GATES - 1 - i) as f64 * 49.;
            let mut rows = std::iter::once(0)
                .chain((1..=100).flat_map(|n| [n * 2, -n * 2]))
                .filter_map(|d| {
                    let k = base_idx.checked_add_signed(d)?;
                    let &(x, z) = route.get(k)?;
                    (z > previous + 48.
                        && z < latest
                        && jump_zs.iter().all(|&jz| (z - jz).abs() > 28.))
                    .then_some((x, z))
                });
            let limit = mountain.size as f64 - hw - 12.;
            let (gx, gz) = rows
                .find_map(|(x, z)| {
                    [1., 0.86, 0.72, -1., -0.86, -0.72, 0.55, -0.55, 0.]
                        .into_iter()
                        .map(|scale| (x + want * scale).clamp(hw + 12., limit))
                        .find(|&sx| safe(sx, z, hw))
                        .map(|sx| (sx, z))
                })
                .unwrap_or(route[base_idx]);
            previous = gz;
            DVec3::new(gx, height(gx, gz), gz)
        });
        self.flags = self.gates.map(|gate| {
            [gate.x - hw, gate.x + hw].map(|x| DVec3::new(x, height(x, gate.z), gate.z))
        });
        let end_z = SECTIONS[self.cleared.min(LEGS - 1)].1;
        let finish_hw = (hw + 4.0).clamp(12.5, 15.5);
        let label = if self.cleared + 1 == LEGS {
            "Valley Finish".to_owned()
        } else {
            format!("Leg {} Finish", self.cleared + 1)
        };
        self.finish = Some(firn_world::FinishGoal::expedition(
            mountain, self.line, end_z, finish_hw, label, &height, safe,
        ));
        self.prev_com = Some(start);
        self.carried = Carried::default();
        self.flew = false;
        self.tumbled = false;
        self.set(Phase::Riding);
    }

    pub fn next_gate(&self) -> Option<DVec3> {
        self.gates.get(self.next).copied()
    }

    pub fn gate_number(&self) -> usize {
        self.next + 1
    }

    fn set(&mut self, phase: Phase) {
        self.phase = phase;
        self.focus = 0;
    }

    fn retry(&mut self) {
        if self.recoveries == 0 {
            self.set(Phase::Lost);
        } else {
            self.set(Phase::Recover);
        }
    }

    pub(super) fn observe(&mut self, snap: &Snapshot) {
        if self.phase != Phase::Riding {
            return;
        }
        self.carried.follow(snap);
        let still = carried::down(snap) && snap.velocity.length() < 0.5;
        if still || snap.mode == SkierMode::Skiing {
            self.steady += TICK;
        } else {
            self.steady = 0.;
        }
        if self.outcome == Some(Outcome::Fall) {
            self.tumble(snap);
        }
        if let Some(outcome) = self.outcome {
            self.runout += TICK;
            // Show the tumble and slide, including the last fall of a trip.
            // A long slide on a steep face must still lead to a retry.
            let ready = match outcome {
                Outcome::Fall => {
                    let longest = match &self.finish {
                        Some(goal) if self.carried.near(goal) => firn_world::finishes::FALL_LASTS,
                        _ => 4.,
                    };
                    self.runout >= longest
                        || (self.runout >= 1.8 && (snap.velocity.length() < 1.5 || snap.rise > 0.))
                }
                Outcome::Missed => self.runout >= 1.8,
                // Let a jump land and a tumble end before the next screen covers it.
                Outcome::Clear => {
                    let least = if self.cleared + 1 == LEGS { 2.6 } else { 1.8 };
                    self.pressed
                        || self.runout >= LONGEST
                        || (self.runout >= least && self.steady >= STEADY)
                }
            };
            if ready {
                if outcome == Outcome::Clear {
                    self.advance();
                } else {
                    self.retry();
                }
            }
            return;
        }
        self.seconds += TICK;
        if carried::down(snap) {
            self.crashes += 1;
            self.outcome = Some(Outcome::Fall);
            self.tumble(snap);
            return;
        }
        self.top_speed = self.top_speed.max(snap.velocity.length());
        // A jump through the opening counts, but the finish still requires weight on
        // a ski, or a fall on landing.
        self.pass_gates(snap.com);
        if self.passed + GATES - self.next < REQUIRED {
            self.outcome = Some(Outcome::Missed);
            return;
        }
        let prev = self.prev_com.replace(snap.com).unwrap_or(self.start);
        self.flew |= self
            .finish
            .as_ref()
            .is_some_and(|goal| goal.crossed(prev, snap.com));
        if self.passed < REQUIRED
            || (!self.flew && self.remaining(snap.com.z) > 0.)
            || snap.mode != SkierMode::Skiing
            || !snap.skis.iter().any(|s| s.load > 20.)
        {
            return;
        }
        self.clear(snap);
    }

    /// A button after the finish goes on at once. One pressed as the skier crosses the
    /// line was still meant for the skis.
    pub(super) fn go_on(&mut self) {
        self.pressed |= self.outcome == Some(Outcome::Clear) && self.runout >= 0.5;
    }

    /// Checks the first southbound crossing of each gate only.
    fn pass_gates(&mut self, at: DVec3) {
        let hw = self.gate_half_width();
        while let Some(gate) = self.next_gate().filter(|gate| at.z >= gate.z) {
            self.next += 1;
            self.passed += usize::from((at.x - gate.x).abs() <= hw);
        }
    }

    /// A fall in the last stretch that goes on through the arch clears the leg, and so
    /// does one on landing from a jump through it.
    fn tumble(&mut self, snap: &Snapshot) {
        let Some(goal) = &self.finish else { return };
        let through = self.flew || self.carried.through(goal);
        if self.flew || self.carried.near(goal) {
            self.pass_gates(snap.com);
        }
        if through && self.passed >= REQUIRED {
            self.tumbled = true;
            self.clear(snap);
        }
    }

    fn clear(&mut self, snap: &Snapshot) {
        self.vertical += (self.start.y - snap.com.y).max(0.);
        self.runout = 0.;
        self.outcome = Some(Outcome::Clear);
    }

    fn advance(&mut self) {
        self.cleared += 1;
        self.finish = None;
        self.branch = self.branch * 13 + self.line as u64 + 1;
        self.set(match self.cleared {
            LEGS => Phase::Won,
            2 | 4 => Phase::Hut,
            _ => Phase::Fork,
        });
    }

    pub fn heading(&self) -> &'static str {
        match self.phase {
            Phase::Fork if self.cleared + 1 == LEGS => "Final descent",
            Phase::Fork => "Choose a line",
            Phase::Hut => "Mountain hut",
            Phase::Recover => "Take a breather",
            Phase::Won => "Valley reached",
            Phase::Lost => "Expedition over",
            Phase::Riding => "Expedition",
        }
    }

    /// A leg of the trip that `seed` leads to if one always takes the open line, and a
    /// start above its second gate from which the gate is as far as in play. For pictures.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn preview(seed: u32, leg: usize, world: &World) -> (Self, Spawn) {
        let mut e = Self::new(seed, SkiPreset::AllMountain);
        loop {
            e.line = e.fork()[0];
            if e.cleared == leg {
                break;
            }
            e.advance();
        }
        let start = e.spawn(world, e.line);
        e.begin(
            world.mountain(),
            DVec3::new(start.x, world.height(start.x, start.z), start.z),
            |x, z| world.height(x, z),
            |x, z, hw| gate_is_clear(world, x, z, hw),
        );
        e.next = 1;
        let above = e.gates[1].z - 125.;
        let mut route = world.mountain().route(e.line);
        let (x, z) = route.find(|p| p.1 >= above).unwrap();
        let spawn = Spawn {
            x,
            z,
            heading: (e.gates[1] - DVec3::new(x, 0., z)).with_y(0.).normalize(),
            speed: 10.,
        };
        (e, spawn)
    }
}

impl GameSession {
    pub(super) fn new_expedition(&mut self) {
        if self.company.is_some() {
            return;
        }
        let seed = self.expedition.as_ref().map_or_else(
            || {
                #[cfg(not(target_arch = "wasm32"))]
                let time = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos() as u64;
                #[cfg(target_arch = "wasm32")]
                let time = (crate::shell::now() * 1e6) as u64;
                Pcg32::new(time, 27).next_u32()
            },
            |e| e.seed.wrapping_add(0x9e3779b9),
        );
        self.expedition = Some(Expedition::new(seed, self.settings.ski));
        self.reload_title_world();
    }

    pub(super) fn reload_title_world(&mut self) {
        self.menus.title_focus = 0;
        self.load_error = None;
        self.attract = AttractPilot::default();
        self.queued.start_over();
        self.sync_settings_to_subsystems();
        self.load_place(PostLoadTarget::Title);
    }

    pub fn expedition_items(&self) -> Vec<MenuItem> {
        let Some(e) = &self.expedition else {
            return vec![];
        };
        let mut items = vec![];
        let units = self.settings.ui.units;
        let option = |label, detail: String, choice| {
            MenuItem::new(label, UiCommand::ExpeditionChoice(choice), Tone::Normal).detail(detail)
        };
        match e.phase {
            Phase::Fork => {
                let world = self.ride.hill.world().expect("expedition loaded");
                for line in e.fork() {
                    let spawn = e.spawn(world, line);
                    let style = match line {
                        BOWL => "Open bowl",
                        NOTCH => "Tight chute",
                        PINES => "Pillows and trees",
                        ICE => "Glacier shoulder",
                        FOX => "Wooded hollow",
                        THROUGH => "Moraine crossing",
                        _ => "Groomed piste",
                    };
                    let grade = world.surface(spawn.x, spawn.z);
                    let pitch = grade.dhdx.hypot(grade.dhdz).atan().to_degrees();
                    items.push(option(
                        mountain().drops[line].name.as_str(),
                        format!(
                            "{style}   /   {pitch:.0}° entry   /   {} south",
                            units.distance_text(e.remaining(spawn.z))
                        ),
                        Choice::Line(line),
                    ));
                }
            }
            Phase::Hut => {
                for ski in e.gear(&self.settings) {
                    let shape = SkiShape::preset(ski);
                    let description = if ski == e.ski {
                        "Keep current skis"
                    } else {
                        "Switch skis"
                    };
                    items.push(option(
                        ski.name(),
                        format!(
                            "{description}   /   {:.0} cm   /   {:.0} mm waist",
                            shape.length * 100.,
                            shape.waist * 1000.
                        ),
                        Choice::Equip(ski),
                    ));
                }
            }
            Phase::Recover => items.push(option(
                "Retry this line",
                "Spend one recovery to return to the start".into(),
                Choice::Retry,
            )),
            Phase::Won | Phase::Lost => items.push(
                MenuItem::new("New expedition", UiCommand::NewExpedition, Tone::Warm)
                    .detail("New route and three recoveries"),
            ),
            Phase::Riding => return items,
        }
        let done = matches!(e.phase, Phase::Won | Phase::Lost);
        items.push(MenuItem::new(
            if done {
                "Back to title"
            } else {
                "End expedition"
            },
            if done {
                UiCommand::QuitToTitle
            } else {
                UiCommand::Ask(Confirm::Leave)
            },
            Tone::Normal,
        ));
        items
    }

    pub(super) fn step_expedition(&mut self, actions: MenuActions) {
        if actions.back {
            if let Some(last) = self.expedition_items().last() {
                self.apply_command(last.command.clone());
            }
            return;
        }
        let items = self.expedition_items();
        let mut focus = self.expedition.as_ref().unwrap().focus;
        let cmd = self.step_list(&items, &mut focus, actions);
        self.expedition.as_mut().unwrap().focus = focus;
        self.apply_command(cmd);
    }

    pub(super) fn choose_expedition(&mut self, choice: Choice) {
        let items = match self.screen {
            Screen::Pause if self.expedition.is_some() => self.pause_items(),
            Screen::Expedition => self.expedition_items(),
            _ => return,
        };
        if !items
            .iter()
            .any(|m| m.command == UiCommand::ExpeditionChoice(choice))
        {
            return;
        }
        let weather = self.active_weather();
        let (ski, line, needs_weather) = {
            let e = self.expedition.as_mut().unwrap();
            match choice {
                Choice::Equip(ski) => {
                    e.ski = ski;
                    e.set(Phase::Fork);
                    self.play_ui(UiSound::Select);
                    return;
                }
                Choice::Retry => e.recoveries -= 1,
                Choice::Line(line) => e.line = line,
            }
            let needs = e.weather_leg != Some(e.cleared);
            e.weather_leg = Some(e.cleared);
            (e.ski, e.line, needs)
        };
        if needs_weather && let Some(world) = self.ride.world_mut() {
            world.apply_conditions(&weather, &self.snow_tune);
        }
        let spawn = self
            .expedition
            .as_ref()
            .unwrap()
            .spawn(self.ride.hill.world().unwrap(), line);
        let mut setup = Setup::in_weather(ski, &weather);
        setup.pack = crate::character::people::has_pack(&self.settings.look);
        self.ride.reset_sim(
            spawn,
            setup,
            self.skier_tune.clone(),
            self.snow_tune.clone(),
        );
        let world = self.ride.hill.world().unwrap();
        let e = self.expedition.as_mut().unwrap();
        e.begin(
            world.mountain(),
            self.ride.snapshot().com,
            |x, z| world.height(x, z),
            |x, z, hw| gate_is_clear(world, x, z, hw),
        );
        self.play_ui(UiSound::Drop);
        self.finish_enter_skiing();
    }

    pub(super) fn check_expedition(&mut self) {
        if self
            .expedition
            .as_ref()
            .is_some_and(|e| e.phase != Phase::Riding)
        {
            self.sync_settings_to_subsystems();
            self.set_screen(Screen::Expedition);
        }
    }
}

/// Keeps offset gates out of trees, rocks, steep cliffs, side banks and blind roll-overs.
fn gate_is_clear(world: &World, x: f64, z: f64, hw: f64) -> bool {
    // Station arches have solid supports outside the tree and rock index.
    // Leave a ski length outside the opening on both sides of the turn.
    if world.finishes().iter().any(|goal| {
        [goal.left_foot, goal.right_foot]
            .iter()
            .any(|p| (p.z - z).abs() < 28. && (p.x - x).abs() < hw + 2.5)
    }) {
        return false;
    }
    let slope_deg = |px: f64, pz: f64| {
        let s = world.surface(px, pz);
        s.dhdx.hypot(s.dhdz).atan().to_degrees()
    };
    let s = world.surface(x, z);
    let here = s.dhdx.hypot(s.dhdz).atan().to_degrees();
    let uphill = slope_deg(x, (z - 22.).max(4.));
    let downhill = slope_deg(x, z + 16.);
    // The sustained headwalls are steeper than the lower groomers. Require
    // a consistent approach and exit on those pitches. Keep flags off the
    // cross banks and the blind side of convex rolls throughout the trip.
    let steepest = here.max(uphill).max(downhill);
    let change = if steepest > 33. { 8. } else { 14. };
    if steepest > 43. || here - uphill > change || downhill - here > change || s.dhdx.abs() > 0.42 {
        return false;
    }
    let mut blocked = false;
    for px in [x - hw, x - hw * 0.5, x, x + hw * 0.5, x + hw] {
        let r = hw * 0.25 + 0.9;
        world.obstacles(px, z, r, &mut |_| blocked = true);
        if blocked {
            return false;
        }
    }
    true
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use firn_sim::pilot::{Pilot, Plan};

    fn load(game: &mut GameSession) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(180);
        while matches!(game.screen, Screen::Loading { .. }) {
            assert!(std::time::Instant::now() < deadline);
            game.step_frame(
                0.016,
                InputFrame::default(),
                DVec2::ZERO,
                Default::default(),
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(game.load_error.is_none(), "{:?}", game.load_error);
    }

    #[test]
    fn an_expedition_is_on_the_home_mountain_and_keeps_the_chosen_place() {
        let mut game = GameSession::new_sync(Default::default(), false).unwrap();
        game.settings.choose_place(TEST_HILL);
        game.apply_command(UiCommand::NewExpedition);
        load(&mut game);
        assert_eq!(game.screen, Screen::Expedition);
        assert_eq!(game.ride.place(), firn_world::HOME);
        assert_eq!(game.mapped_place().id, firn_world::HOME);
        assert_eq!(game.settings.run.place, TEST_HILL);
        let item = game.expedition_items().remove(0);
        game.apply_command(item.command);
        let trip = game.expedition.as_ref().unwrap();
        assert_eq!(game.ride.place(), firn_world::HOME);
        assert_eq!(trip.line_name(), game.mapped_place().lines[trip.line].0);
        assert_eq!(trip.phase, Phase::Riding);
        game.apply_command(UiCommand::QuitToTitle);
        load(&mut game);
        assert_eq!(game.screen, Screen::Title);
        assert!(game.expedition.is_none());
        assert_eq!(game.ride.place(), firn_world::HOME);
        assert_eq!(game.settings.run.place, TEST_HILL);
    }

    #[test]
    fn a_dive_into_the_heap_behind_the_finish_skis_again_from_its_log() {
        use crate::runlog::{Run, RunLog, ski_again};
        let mut game = GameSession::new_sync(Default::default(), false).unwrap();
        game.apply_command(UiCommand::NewExpedition);
        load(&mut game);
        let item = game.expedition_items().remove(0);
        game.apply_command(item.command);
        let trip = game.expedition.as_mut().unwrap();
        trip.next = trip.flags.len();
        trip.passed = trip.next;
        let goal = trip.finish_goal().unwrap().clone();
        let heap = trip.heap().unwrap();
        let heading = DVec3::new(goal.forward.x, 0., goal.forward.y);
        let start = goal.center - heading * 15.;
        game.ride.restart(Some(Spawn {
            x: start.x,
            z: start.z,
            heading,
            speed: 16.,
        }));
        let dir = std::env::temp_dir().join(format!("firn-log-heap-{}", std::process::id()));
        let mut log = RunLog::new(dir.clone());
        let mut expected = Snapshot::default();
        let mut fell = false;
        for _ in 0..60 * 5 {
            let input = InputFrame::default();
            game.step_frame(1. / 60., input, DVec2::ZERO, Default::default());
            if game.screen != Screen::Skiing {
                break;
            }
            log.frame(&game, |_| DVec3::ZERO);
            expected = game.ride.snapshot().clone();
            fell |= expected.mode == SkierMode::Crashed;
        }
        drop(log);
        assert!(fell, "the heap stops the skis");
        assert!(heap.depth(expected.com.x, expected.com.z) > 0.5);
        let file = std::fs::read_dir(&dir).unwrap().next().unwrap().unwrap();
        let text = std::fs::read_to_string(file.path()).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        let run = Run::parse(&text).unwrap();
        let mut ride = run.ride(&run.header.skier).unwrap();
        ski_again(&run, &mut ride, &run.header.skier, |_| {});
        let s = ride.snapshot();
        assert_eq!((s.mode, s.com), (expected.mode, expected.com));
    }

    #[test]
    fn nobody_is_held_by_the_heap_and_a_slow_finisher_can_steer_past_it() {
        let (mut bad, mut dives) = (vec![], 0);
        for leg in 0..LEGS {
            let weather = leg_weather(leg);
            let mut world = World::build(mountain()).unwrap();
            let snow = firn_sim::snow::SnowTuning::default();
            world.apply_conditions(&weather, &snow);
            let (_, spawn) = Expedition::preview(42, leg, &world);
            let setup = Setup::in_weather(SkiPreset::AllMountain, &weather);
            let mut game = GameSession::new_sync(Default::default(), false).unwrap();
            game.ride =
                crate::ride::Ride::real_mountain(world, spawn, setup, Default::default(), snow);
            // Straight on with hands off at 30 and 50 mph, and past it on both
            // sides at 30.
            for (speed, aside) in [(13.4, 0.), (22.4, 0.), (13.4, 11.), (13.4, -11.)] {
                let (mut trip, _) = Expedition::preview(42, leg, game.ride.hill.world().unwrap());
                trip.next = trip.flags.len();
                trip.passed = trip.next;
                let goal = trip.finish_goal().unwrap().clone();
                let heap = trip.heap().unwrap();
                let way = DVec3::new(goal.forward.x, 0., goal.forward.y);
                let start = goal.center - way * 25.;
                game.expedition = Some(trip);
                game.screen = Screen::Skiing;
                game.ride.restart(Some(Spawn {
                    x: start.x,
                    z: start.z,
                    heading: way,
                    speed,
                }));
                let left = way.cross(DVec3::Y);
                let mut pilot = Pilot::new(Plan::Glide, 7);
                let (mut time, mut into, mut fell) = (0., 0_f64, false);
                while game.screen == Screen::Skiing && time < 20. {
                    let at = goal.center + way * 26. + left * aside;
                    let at = if goal.signed_along(game.last_snapshot.com) > 20. {
                        at + way * 40.
                    } else {
                        at
                    };
                    pilot.plan = Plan::Reach {
                        x: at.x,
                        z: at.z,
                        speed,
                    };
                    let input = if aside == 0. {
                        Default::default()
                    } else {
                        pilot.drive(game.ride.sim().unwrap(), &*game.ride.hill)
                    };
                    game.step_frame(1. / 60., input, DVec2::ZERO, Default::default());
                    let s = &game.last_snapshot;
                    into = into.max(heap.depth(s.com.x, s.com.z));
                    fell |= s.mode == SkierMode::Crashed;
                    time += 1. / 60.;
                }
                let line = format!(
                    "leg {} at {speed} m/s, {aside} m aside: on after {time:.1} s, {into:.1} m of snow, fell {fell}",
                    leg + 1
                );
                println!("HEAP {line}");
                let met = into > 0.5;
                dives += i32::from(met);
                if time >= 20. || (aside != 0. && (met || fell)) {
                    bad.push(line);
                }
            }
        }
        assert!(bad.is_empty(), "{}", bad.join("\n"));
        assert!(dives >= 8, "only {dives} of 12 went into the heap");
    }

    #[test]
    fn forks_have_room_for_the_flags_and_the_approach() {
        let m = mountain();
        let world = World::build(m).unwrap();
        // The west post at Bell House stood four metres before the last
        // Top to Town gate on seed 42, inside the pair of flags.
        assert!(!gate_is_clear(&world, 2674.82, 3598., 10.2));
        assert!(gate_is_clear(&world, 2688., 3598., 10.2));
        let lips: Vec<_> = m.jumps().iter().map(|j| (j.line, m.lip(j).0.1)).collect();
        let mut checks = 0;
        let mut unsafe_gates = Vec::new();
        // Include the technical choices at every stop, including stop
        // combinations not reached by a pilot who always takes the first line.
        for seed in [1, 42, 7777, 314159] {
            for route in 0..32 {
                let mut trip = Expedition::new(seed, SkiPreset::AllMountain);
                for leg in 0..LEGS {
                    trip.cleared = leg;
                    let choices = trip.fork();
                    trip.line = choices[(route >> leg) & 1];
                    let spawn = trip.spawn(&world, trip.line);
                    trip.begin(
                        m,
                        DVec3::new(spawn.x, world.height(spawn.x, spawn.z), spawn.z),
                        |x, z| world.height(x, z),
                        |x, z, hw| gate_is_clear(&world, x, z, hw),
                    );
                    let mut last = spawn.z;
                    for gate in trip.gates {
                        assert!(gate.z > last + 48.);
                        assert!(
                            lips.iter()
                                .all(|&(line, z)| line != trip.line || (gate.z - z).abs() > 28.)
                        );
                        last = gate.z;
                        checks += 1;
                        if !gate_is_clear(&world, gate.x, gate.z, trip.gate_half_width()) {
                            unsafe_gates.push((
                                leg + 1,
                                trip.line,
                                gate.x.round() as i32,
                                gate.z.round() as i32,
                            ));
                        }
                    }
                    assert!(last + 24. < SECTIONS[leg].1);
                    trip.advance();
                }
            }
        }
        assert!(
            unsafe_gates.is_empty(),
            "{} gates out of {checks} with a poor approach at {:?}",
            unsafe_gates.len(),
            &unsafe_gates[..unsafe_gates.len().min(10)]
        );
    }

    #[test]
    fn seeded_forks_cover_the_mountain_and_respect_unlocks() {
        let mut settings = UserSettings::default();
        settings.progress.mode = crate::progression::Mode::Earn;
        let m = mountain();
        let mut first = std::collections::HashSet::new();
        for seed in 0..64 {
            let mut e = Expedition::new(seed, settings.ski);
            first.insert(e.fork());
            for (i, &(start, end)) in SECTIONS.iter().enumerate() {
                e.cleared = i;
                assert_eq!(e.fork().len(), if i + 1 == LEGS { 1 } else { 2 });
                for line in e.fork() {
                    assert!(i == 0 || e.line != line);
                    let mut path = m.route(line).skip_while(|&(_, z)| z < start);
                    assert!(path.next().unwrap().1 < end - 800.);
                    assert!(path.last().unwrap().1 > end);
                }
                e.line = e.fork()[0];
                let offers = e.gear(&settings);
                assert_eq!(offers.last(), Some(&settings.ski));
                assert!(!offers.contains(&SkiPreset::Float));
                assert_eq!(offers, e.gear(&settings));
            }
        }
        assert_eq!(first.len(), 4);
    }

    #[test]
    fn finish_requires_contact_or_a_fall_through_the_arch() {
        let game = GameSession::new_sync(Default::default(), false).unwrap();
        let mut snap = game.last_snapshot.clone();
        let mut e = Expedition::new(1, game.settings.ski);
        let m = mountain();
        e.line = BOWL;
        e.begin(
            m,
            DVec3::new(2352., 0., SECTIONS[0].0),
            |_, _| 0.,
            |_, _, _| true,
        );
        for gate in e.gates {
            snap.com = gate;
            e.observe(&snap);
        }
        snap.com.z = SECTIONS[0].1;
        snap.mode = SkierMode::Airborne;
        e.observe(&snap);
        assert_eq!(e.outcome, None);
        snap.mode = SkierMode::Skiing;
        snap.skis[0].load = 100.;
        e.observe(&snap);
        assert_eq!((e.phase, e.outcome), (Phase::Riding, Some(Outcome::Clear)));
        let seconds = e.seconds;
        for _ in 0..1900 {
            e.observe(&snap);
        }
        assert_eq!(e.seconds, seconds);
        assert_eq!(e.phase, Phase::Fork);
        e.begin(
            m,
            DVec3::new(2271., 0., SECTIONS[1].0),
            |_, _| 0.,
            |_, _, _| true,
        );
        for gate in e.gates {
            snap.com = gate;
            e.observe(&snap);
        }
        // A fall beside the arch is a fall, however far it slides.
        let arch = e.finish.clone().unwrap();
        let forward = DVec3::new(arch.forward.x, 0., arch.forward.y);
        let left = DVec3::new(arch.left.x, 0., arch.left.y);
        snap.com = arch.center - forward + left * (arch.half_width + 8.);
        e.observe(&snap);
        snap.com += forward * 0.5;
        snap.mode = SkierMode::Crashed;
        e.observe(&snap);
        snap.com += forward * 2.;
        snap.velocity = DVec3::Z * 12.;
        for _ in 0..2000 {
            e.observe(&snap);
        }
        assert_eq!(
            (e.phase, e.outcome, e.crashes),
            (Phase::Riding, Some(Outcome::Fall), 1)
        );
        snap.velocity = DVec3::ZERO;
        e.observe(&snap);
        assert_eq!((e.phase, e.cleared, e.crashes), (Phase::Recover, 1, 1));

        // In the arch it clears the leg, in the tick of the fall or later in the tumble,
        // and costs no recovery. So does a bad landing after a jump through it.
        for (upright, fall, end) in [(-0.5, 0.5, 0.5), (-40., -39.5, 1.), (1., 2., 3.)] {
            let start = DVec3::new(2271., 0., SECTIONS[1].0);
            e.begin(m, start, |_, _| 0., |_, _, _| true);
            let recoveries = e.recoveries;
            snap.mode = SkierMode::Airborne;
            for gate in e.gates {
                snap.com = gate;
                e.observe(&snap);
            }
            snap.com = arch.center - forward * 45.;
            e.observe(&snap);
            snap.com = arch.center + forward * upright;
            e.observe(&snap);
            assert_eq!(e.outcome, None);
            snap.mode = SkierMode::Crashed;
            snap.com = arch.center + forward * fall;
            e.observe(&snap);
            snap.com = arch.center + forward * end;
            e.observe(&snap);
            assert_eq!((e.outcome, e.tumbled), (Some(Outcome::Clear), true));
            assert_eq!(e.recoveries, recoveries);
            for _ in 0..2000 {
                e.observe(&snap);
            }
            assert_eq!(e.cleared, 2);
            (e.cleared, e.phase) = (1, Phase::Fork);
        }
    }

    #[test]
    fn the_next_screen_waits_for_the_end_of_a_tumble_or_a_press() {
        let m = mountain();
        // Seconds until the screen comes, for a skier who tumbles on for so long.
        let wait = |tumble: f64, press: Option<f64>| {
            let mut e = Expedition::new(7, SkiPreset::AllMountain);
            let start = DVec3::new(2352., 0., SECTIONS[0].0);
            e.begin(m, start, |_, _| 0., |_, _, _| true);
            let mut snap = Snapshot {
                mode: SkierMode::Crashed,
                ..Snapshot::default()
            };
            e.clear(&snap);
            let mut t = 0.;
            while e.phase == Phase::Riding {
                let speed = if t < tumble { 9. } else { 0. };
                snap.velocity = DVec3::Z * speed;
                if press.is_some_and(|p| (p..p + TICK).contains(&t)) {
                    e.go_on();
                }
                e.observe(&snap);
                t += TICK;
                assert!(t < 9.);
            }
            assert_eq!(e.cleared, 1);
            t
        };
        let near = |t: f64, want: f64| assert!((t - want).abs() < 0.01, "{t} for {want}");
        near(wait(0., None), 1.8);
        near(wait(4., None), 4. + STEADY);
        near(wait(20., None), LONGEST);
        near(wait(4., Some(1.)), 1.);
        // That press was for the skis.
        near(wait(4., Some(0.2)), 4. + STEADY);
    }

    #[test]
    fn expedition_counts_all_twelve_gates_and_ends_on_the_fourth_miss() {
        let game = GameSession::new_sync(Default::default(), false).unwrap();
        let mut snap = game.last_snapshot.clone();
        snap.mode = SkierMode::Skiing;
        snap.skis[0].load = 100.;
        let mut e = Expedition::new(389255672, game.settings.ski);
        e.line = COPPER;
        for misses in 0..=4 {
            e.begin(
                mountain(),
                DVec3::new(0., 0., SECTIONS[0].0),
                |_, _| 0.,
                |_, _, _| true,
            );
            assert_eq!((e.flags.len(), e.passed, e.next), (12, 0, 0));
            for (i, gate) in e.gates.into_iter().enumerate() {
                snap.com = gate;
                if i < misses {
                    snap.com.x += e.gate_half_width() + 1.;
                }
                e.observe(&snap);
                if misses == 4 && i == 3 {
                    assert_eq!(e.outcome, Some(Outcome::Missed));
                    break;
                }
                assert_eq!(e.outcome, None);
                assert_eq!(e.passed, (i + 1).saturating_sub(misses));
            }
            if misses < 4 {
                snap.com.z = SECTIONS[0].1;
                e.observe(&snap);
                assert_eq!(e.outcome, Some(Outcome::Clear));
                assert_eq!(e.passed, 12 - misses);
            }
        }
    }

    #[test]
    fn a_missed_gate_can_be_saved_but_straight_lining_white_pines_cannot() {
        let game = GameSession::new_sync(Default::default(), false).unwrap();
        let mut snap = game.last_snapshot.clone();
        snap.mode = SkierMode::Skiing;
        snap.skis[0].load = 100.;
        let mut e = Expedition::new(0xDDF35331, game.settings.ski);
        e.cleared = 2;
        e.line = PINES;
        let m = mountain();
        let mut path = m.route(e.line).skip_while(|&(_, z)| z < SECTIONS[2].0);
        let (x, z) = path.next().unwrap();
        let (ahead, south) = path.nth(24).unwrap();
        let start = DVec3::new(x, 0., z);
        e.begin(m, start, |_, _| 0., |_, _, _| true);
        for gate in e.gates {
            snap.com = DVec3::new(
                start.x + (ahead - x) * (gate.z - start.z) / (south - z),
                0.,
                gate.z,
            );
            e.observe(&snap);
        }
        assert_eq!(e.outcome, Some(Outcome::Missed));
        assert_eq!(e.crashes, 0);
        for _ in 0..1900 {
            e.observe(&snap);
        }
        assert_eq!(e.phase, Phase::Recover);
        e.begin(m, start, |_, _| 0., |_, _, _| true);
        let hw = e.gate_half_width();
        for (i, gate) in e.gates.into_iter().enumerate() {
            snap.com = gate;
            if i == 0 {
                snap.com.x += hw + 1.;
            }
            e.observe(&snap);
            e.observe(&snap);
            assert_eq!(e.passed, i);
        }
        snap.com.z = SECTIONS[2].1;
        e.observe(&snap);
        assert_eq!(e.outcome, Some(Outcome::Clear));
    }

    #[test]
    #[ignore = "generates full mountain and skis six descents"]
    fn expedition_pilot() {
        let mut game = GameSession::new_sync(Default::default(), false).unwrap();
        let original_ski = game.settings.ski;
        let pins = game.settings.run.pins.clone();
        game.apply_command(
            game.title_items()
                .into_iter()
                .find(|item| item.command == UiCommand::NewExpedition)
                .unwrap()
                .command,
        );
        game.expedition.as_mut().unwrap().seed = 42;
        load(&mut game);
        let state = |g: &GameSession| g.expedition.as_ref().unwrap().phase;
        for leg in 0..LEGS {
            if state(&game) == Phase::Hut {
                game.apply_command(game.expedition_items()[0].command.clone());
            }
            assert_eq!(state(&game), Phase::Fork);
            game.apply_command(game.expedition_items()[0].command.clone());
            let e = game.expedition.as_ref().unwrap();
            let line = e.line;
            assert_eq!(game.ride.sim().unwrap().setup.ski, e.ski);
            assert_eq!(game.settings.ski, original_ski);
            if leg == 0 {
                let spawn = game.ride.spawn();
                let held = InputFrame {
                    buttons: Buttons(Buttons::SET_PIN.0 | Buttons::RESTART.0),
                    ..Default::default()
                };
                for _ in 0..40 {
                    game.step_frame(0.02, held, DVec2::ZERO, Default::default());
                }
                assert!(game.ride.pin().is_none());
                assert_eq!(game.segment.restart_hold_progress, 0.);
                assert!(game.ride.snapshot().time > 0.75);
                assert!(game.pause());
                game.apply_command(game.pause_items()[1].command.clone());
                assert_eq!(game.screen, Screen::Skiing);
                assert_eq!(game.ride.spawn(), spawn);
                assert_eq!(game.expedition.as_ref().unwrap().recoveries, 2);
            }
            let mountain = game.ride.hill.world().unwrap().mountain();
            let path: Vec<_> = mountain.route(line).collect();
            // Take the banked turns on the piste more slowly than the open lines.
            let speed = if mountain.drops[line].is_groomed() {
                11.
            } else {
                13.5
            };
            let mut pilot = Pilot::new(Plan::Glide, 2);
            for _ in 0..7500 {
                let sim = game.ride.sim().unwrap();
                let (x, z) = aim_for_gate(
                    &path,
                    sim.snapshot().com,
                    game.expedition.as_ref().unwrap().next_gate(),
                );
                pilot.plan = Plan::Reach { x, z, speed };
                let input = pilot.drive(sim, &*game.ride.hill);
                game.step_frame(0.02, input, DVec2::ZERO, Default::default());
                if game.screen != Screen::Skiing {
                    break;
                }
            }
            eprintln!(
                "leg {} {:?} {:?}",
                leg + 1,
                game.expedition,
                game.last_snapshot.com
            );
            assert_eq!(game.expedition.as_ref().unwrap().cleared, leg + 1);
        }
        assert_eq!(state(&game), Phase::Won);
        game.apply_command(game.expedition_items()[0].command.clone());
        assert_ne!(game.expedition.as_ref().unwrap().seed, 42);
        assert_eq!(game.expedition.as_ref().unwrap().ski, game.settings.ski);
        load(&mut game);
        assert_eq!(state(&game), Phase::Fork);
        game.apply_command(game.expedition_items()[1].command.clone());
        let spawn = game.ride.spawn();
        for left in (0..=3).rev() {
            assert_eq!(game.ride.spawn(), spawn);
            assert_eq!(game.expedition.as_ref().unwrap().recoveries, left);
            game.ride.sim_mut().unwrap().falls.hip_height = 20.;
            for _ in 0..260 {
                game.step_frame(0.02, InputFrame::default(), DVec2::ZERO, Default::default());
                if game.screen == Screen::Expedition {
                    break;
                }
            }
            if left > 0 {
                assert_eq!(state(&game), Phase::Recover);
                game.apply_command(game.expedition_items()[0].command.clone());
            }
        }
        assert_eq!(state(&game), Phase::Lost);
        assert_eq!(game.expedition.as_ref().unwrap().crashes, 4);
        game.apply_command(game.expedition_items()[1].command.clone());
        load(&mut game);
        assert_eq!(game.screen, Screen::Title);
        assert_eq!(game.ride.place(), firn_world::HOME);
        game.apply_command(UiCommand::DropIn);
        assert_eq!(game.screen, Screen::Skiing);
        assert_eq!(game.ride.sim().unwrap().setup.ski, original_ski);
        assert_eq!(game.settings.run.pins, pins);
        assert!(game.expedition.is_none());
    }

    const AUDIT_SEEDS: [u32; 10] = [
        3723703601,
        42,
        101,
        2026,
        7777,
        12345,
        99999,
        314159,
        8675309,
        0xCAFE_BABE,
    ];

    fn aim_for_gate(path: &[(f64, f64)], pos: DVec3, next_gate: Option<DVec3>) -> (f64, f64) {
        let look_z = pos.z + 32.;
        let idx = path
            .partition_point(|&(_, z)| z < look_z)
            .min(path.len() - 1);
        let (rx, rz) = path[idx];
        let Some(gate) = next_gate else {
            return (rx, rz);
        };
        let ahead = gate.z - pos.z;
        if ahead <= 16. {
            // Look through the gate as it comes within a turn. Switching
            // straight from its centre to the route beyond used to move
            // the aim dozens of metres sideways in a single frame.
            let t = (ahead / 16.).clamp(0., 1.);
            let w = t * t * (3. - 2. * t);
            (rx + (gate.x - rx) * w, rz + (gate.z - rz) * w)
        } else if ahead <= 135. {
            let g_idx = path
                .partition_point(|&(_, z)| z < gate.z)
                .min(path.len() - 1);
            let gate_offset = gate.x - path[g_idx].0;
            let t = ((135. - ahead) / 119.).clamp(0., 1.);
            let smooth = t * t * (3. - 2. * t);
            // Take both coordinates from the same point on a bend.
            let (x, z) = path[idx.min(g_idx)];
            (x + gate_offset * smooth, z)
        } else {
            (rx, rz)
        }
    }

    #[test]
    fn pilot_looks_through_an_offset_gate_on_a_traverse() {
        // Metre samples, with a gate 14 m either side of the line.
        let path: Vec<_> = (0..=250)
            .map(|i| (0.6 * i as f64, 0.8 * i as f64))
            .collect();
        for offset in [-14., 14.] {
            let gate = DVec3::new(120. + offset, 0., 160.);
            let aim = |z: f64| {
                let (x, z) = aim_for_gate(&path, DVec3::Z * z, (z < gate.z).then_some(gate));
                DVec2::new(x, z)
            };
            assert_eq!(aim(144.), DVec2::new(gate.x, gate.z));
            let mut prev = aim(20.);
            // Sample a quarter metre at a time across both handoffs.
            for step in 1..=564 {
                let next = aim(20. + step as f64 * 0.25);
                assert!(next.distance(prev) < 2., "{prev} to {next}");
                prev = next;
            }
        }
    }

    #[test]
    fn every_leg_is_harder_than_the_one_before() {
        // No leg has the weather of another, and the last two blow the most.
        let weathers: Vec<_> = (0..LEGS).map(leg_weather).collect();
        let wind = |leg: usize| weathers[leg].hours.last().unwrap().wind;
        assert!((0..4).all(|leg| wind(leg) < wind(4)) && wind(4) < wind(5));
        assert_ne!(weathers[3].name, weathers[2].name);
        for leg in 0..LEGS - 1 {
            assert!(HALF_WIDTHS[leg + 1] < HALF_WIDTHS[leg]);
        }
        let m = mountain();
        let mut e = Expedition::new(3723703601, SkiPreset::AllMountain);
        e.line = BOWL;
        let start = DVec3::new(2352., 0., SECTIONS[0].0);
        e.begin(m, start, |_, _| 0., |_, _, _| true);
        let route: Vec<_> = m.route(e.line).collect();
        let mut sides = Vec::new();
        for gate in e.gates {
            let idx = route
                .partition_point(|&(_, z)| z < gate.z)
                .min(route.len() - 1);
            let off = gate.x - route[idx].0;
            assert!(
                off.abs() > e.gate_half_width(),
                "gate too close to center: {off}"
            );
            sides.push(off.signum());
        }
        // Alternating left/right forces turns instead of one straight line.
        assert!(sides.windows(2).all(|s| s[0] != s[1]), "{sides:?}");
    }

    #[derive(Clone, Copy, Debug)]
    enum RobotKind {
        Tuck,
        Glide,
        Steer,
    }

    fn run_leg(
        world: &World,
        weather: &WeatherPreset,
        e_template: &Expedition,
        line: usize,
        kind: RobotKind,
    ) -> Option<Outcome> {
        let mut e = Expedition::new(e_template.seed, e_template.ski);
        e.cleared = e_template.cleared;
        e.branch = e_template.branch;
        e.line = line;
        let spawn = e.spawn(world, line);
        let setup = Setup::in_weather(e.ski, weather);
        let mut sim = firn_sim::sim::Sim::new(world, spawn, setup);
        e.begin(
            world.mountain(),
            sim.snapshot().com,
            |x, z| world.height(x, z),
            |x, z, hw| gate_is_clear(world, x, z, hw),
        );
        let path: Vec<_> = world.mountain().route(line).collect();
        let mut pilot = Pilot::new(Plan::Glide, u64::from(e.seed) ^ (line as u64 + 1));
        let tuck = InputFrame::from_axes(0., 0., 1., 0., Buttons::default());
        let glide = InputFrame::default();
        let mut slow = 0usize;
        // The longest valley exit is over a kilometre through the storm.
        // Record old timeouts separately from a skier stuck in the snow.
        for tick in 0..180_000 {
            let input = match kind {
                RobotKind::Tuck => tuck,
                RobotKind::Glide => glide,
                RobotKind::Steer => {
                    if tick % 20 == 0 {
                        let pos = sim.snapshot().com;
                        let (tx, tz) = aim_for_gate(&path, pos, e.next_gate());
                        let s = world.surface(pos.x, pos.z);
                        let pitch = s.dhdx.hypot(s.dhdz).atan().to_degrees();
                        let calm = if e.cleared >= 2 { 1.0 } else { 0.0 };
                        let speed = if pitch > 25. {
                            10.5 - calm * 0.5
                        } else if pitch > 18. {
                            12.2 - calm * 0.6
                        } else {
                            14.2 - calm * 0.5
                        };
                        pilot.plan = Plan::Reach {
                            x: tx,
                            z: tz,
                            speed,
                        };
                    }
                    pilot.drive(&sim, world)
                }
            };
            sim.step(world, &input);
            let snap = sim.snapshot();
            e.observe(snap);
            if e.outcome.is_some() {
                if tick >= 120_000 {
                    eprintln!(
                        "seed {} leg {} line {line} {kind:?} reached {:?} after {} ms",
                        e.seed,
                        e.cleared + 1,
                        e.outcome,
                        tick + 1
                    );
                }
                return e.outcome;
            }
            if snap.velocity.length() < 0.5 && tick > 4_000 {
                slow += 1;
                if slow > 3_000 {
                    eprintln!(
                        "seed {} leg {} line {line} {kind:?} stuck at {:.1?}",
                        e.seed,
                        e.cleared + 1,
                        snap.com
                    );
                    return None;
                }
            } else {
                slow = 0;
            }
        }
        eprintln!(
            "seed {} leg {} line {line} {kind:?} timed out at {:.1?}",
            e.seed,
            e.cleared + 1,
            sim.snapshot().com
        );
        None
    }

    #[test]
    fn holding_forward_cannot_clear_expedition_legs() {
        let seed = 3723703601;
        let m = mountain();
        let mut world = World::build(m).unwrap();
        let mut e = Expedition::new(seed, SkiPreset::AllMountain);
        for leg in 0..LEGS {
            e.cleared = leg;
            let weather = e.weather();
            world.apply_conditions(&weather, &SnowTuning::default());
            let forks = e.fork();
            let check = |line| {
                let out =
                    run_leg(&world, &weather, &e, line, RobotKind::Tuck).unwrap_or_else(|| {
                        panic!("leg {}, line {line}: stalled or timed out", leg + 1)
                    });
                if leg > 0 {
                    assert_ne!(
                        out,
                        Outcome::Clear,
                        "straight tuck cleared leg {}, line {line}",
                        leg + 1
                    );
                }
            };
            // The two lines share the weather, but each has its own skier.
            std::thread::scope(|scope| {
                for &line in &forks[1..] {
                    scope.spawn(move || check(line));
                }
                check(forks[0]);
            });
            e.line = forks[0];
            e.advance();
        }
    }

    #[test]
    #[ignore = "measures straight-tuck, glide and gate-steering robots across 10 seeds and all forks"]
    fn expedition_robot_audit() {
        let next_idx = std::sync::atomic::AtomicUsize::new(0);
        let results: Vec<_> = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..4)
                .map(|_| {
                    scope.spawn(|| {
                        let mut out = Vec::new();
                        loop {
                            let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let Some(&seed) = AUDIT_SEEDS.get(idx) else {
                                return out;
                            };
                            let m = mountain();
                            let mut world = World::build(m).unwrap();
                            let mut e = Expedition::new(seed, SkiPreset::AllMountain);
                            let mut rows = Vec::new();
                            for leg in 0..LEGS {
                                e.cleared = leg;
                                let weather = e.weather();
                                world.apply_conditions(&weather, &SnowTuning::default());
                                let forks = e.fork();
                                for &line in &forks {
                                    let tuck_out =
                                        run_leg(&world, &weather, &e, line, RobotKind::Tuck);
                                    let glide_out =
                                        run_leg(&world, &weather, &e, line, RobotKind::Glide);
                                    let steer_out =
                                        run_leg(&world, &weather, &e, line, RobotKind::Steer);
                                    rows.push((leg, line, tuck_out, glide_out, steer_out));
                                }
                                e.line = forks[0];
                                e.advance();
                            }
                            let st = rows.iter().filter(|r| r.2 == Some(Outcome::Clear)).count();
                            let sg = rows.iter().filter(|r| r.3 == Some(Outcome::Clear)).count();
                            let ss = rows.iter().filter(|r| r.4 == Some(Outcome::Clear)).count();
                            eprintln!(
                                "seed {seed:10}: tuck {st:2}/{}  glide {sg:2}/{}  steer {ss:2}/{}",
                                rows.len(),
                                rows.len(),
                                rows.len(),
                            );
                            out.push((idx, seed, rows));
                        }
                    })
                })
                .collect();
            workers
                .into_iter()
                .flat_map(|w| w.join().unwrap())
                .collect()
        });
        let mut tuck_clear = [0usize; LEGS];
        let mut tuck_missed = [0usize; LEGS];
        let mut tuck_fall = [0usize; LEGS];
        let mut glide_clear = [0usize; LEGS];
        let mut steer_clear = [0usize; LEGS];
        let mut steer_missed = [0usize; LEGS];
        let mut steer_fall = [0usize; LEGS];
        let mut total = [0usize; LEGS];
        for (_, _, rows) in &results {
            for &(leg, _, tuck_out, glide_out, steer_out) in rows {
                total[leg] += 1;
                match tuck_out {
                    Some(Outcome::Clear) => tuck_clear[leg] += 1,
                    Some(Outcome::Missed) => tuck_missed[leg] += 1,
                    Some(Outcome::Fall) => tuck_fall[leg] += 1,
                    None => {}
                }
                if glide_out == Some(Outcome::Clear) {
                    glide_clear[leg] += 1;
                }
                match steer_out {
                    Some(Outcome::Clear) => steer_clear[leg] += 1,
                    Some(Outcome::Missed) => steer_missed[leg] += 1,
                    Some(Outcome::Fall) => steer_fall[leg] += 1,
                    None => {}
                }
            }
        }
        let n_all: usize = total.iter().sum();
        let tc_all: usize = tuck_clear.iter().sum();
        let gc_all: usize = glide_clear.iter().sum();
        let sc_all: usize = steer_clear.iter().sum();
        for leg in 0..LEGS {
            eprintln!(
                "leg {} ({:15}): tuck {:2}/{:2} (m {:2} f {:2}) | glide {:2}/{:2} | steer {:2}/{:2} (m {:2} f {:2})",
                leg + 1,
                leg_weather(leg).name,
                tuck_clear[leg],
                total[leg],
                tuck_missed[leg],
                tuck_fall[leg],
                glide_clear[leg],
                total[leg],
                steer_clear[leg],
                total[leg],
                steer_missed[leg],
                steer_fall[leg],
            );
        }
        eprintln!(
            "TOTAL: tuck {tc_all}/{n_all} ({:.1}%) | glide {gc_all}/{n_all} ({:.1}%) | steer {sc_all}/{n_all} ({:.1}%)",
            100. * tc_all as f64 / n_all as f64,
            100. * gc_all as f64 / n_all as f64,
            100. * sc_all as f64 / n_all as f64,
        );
    }

    #[test]
    fn seeded_journeys_build_clear_reachable_finish_portals() {
        let m = mountain();
        let mut world = World::build(m).unwrap();
        world.apply_conditions(&leg_weather(0), &SnowTuning::default());
        for seed in [42, 7777, 314_159, 3_723_703_601] {
            for fork_mask in [0usize, 0b111111] {
                let mut trip = Expedition::new(seed, SkiPreset::AllMountain);
                for leg in 0..LEGS {
                    trip.cleared = leg;
                    let choices = trip.fork();
                    trip.line = choices[(fork_mask >> leg) & (choices.len() - 1)];
                    let spawn = trip.spawn(&world, trip.line);
                    trip.begin(
                        m,
                        DVec3::new(spawn.x, world.height(spawn.x, spawn.z), spawn.z),
                        |x, z| world.height(x, z),
                        |x, z, hw| gate_is_clear(&world, x, z, hw),
                    );
                    let goal = trip
                        .finish_goal()
                        .expect("every expedition leg has a finish portal");
                    assert_eq!(goal.kind, firn_world::GoalKind::Expedition);
                    assert!(
                        goal.center.z > trip.gates[GATES - 1].z + 18.0,
                        "seed {seed} leg {}: finish too close to the last gate",
                        leg + 1
                    );
                    assert!(goal.half_width >= 12.0);
                    assert!(goal.beam_y - goal.center.y >= firn_world::finishes::CLEARANCE - 0.01);
                    // On seed 42 (open fork), physically ski the final approach through every leg's finish portal.
                    if seed == 42 && fork_mask == 0 {
                        let goal = goal.clone();
                        trip.next = GATES;
                        trip.passed = GATES;
                        let start_at =
                            goal.center - DVec3::new(goal.forward.x, 0.0, goal.forward.y) * 65.0;
                        let approach_spawn = Spawn {
                            x: start_at.x,
                            z: start_at.z,
                            heading: DVec3::new(goal.forward.x, 0.0, goal.forward.y),
                            speed: 12.5,
                        };
                        let mut sim = firn_sim::sim::Sim::new(
                            &world,
                            approach_spawn,
                            Setup::in_weather(trip.ski, &leg_weather(0)),
                        );
                        trip.prev_com = Some(sim.snapshot().com);
                        let mut pilot = Pilot::new(Plan::Glide, seed as u64 + leg as u64);
                        for tick in 0..12_000 {
                            if tick % 20 == 0 {
                                let aim =
                                    DVec2::new(goal.center.x, goal.center.z) + goal.forward * 25.0;
                                pilot.plan = Plan::Reach {
                                    x: aim.x,
                                    z: aim.y,
                                    speed: 13.0,
                                };
                            }
                            let input = pilot.drive(&sim, &world);
                            sim.step(&world, &input);
                            trip.observe(sim.snapshot());
                            if trip.outcome.is_some() {
                                break;
                            }
                        }
                        assert_eq!(
                            trip.outcome,
                            Some(Outcome::Clear),
                            "seed {seed} leg {} failed to clear finish portal",
                            leg + 1
                        );
                    }
                    trip.advance();
                }
            }
        }
    }
}
