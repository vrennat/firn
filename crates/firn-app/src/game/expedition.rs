//! One summit-to-valley trip. A seed chooses terrain and forks. The current
//! line determines the next fork, so a retry never rerolls the choices.
use super::*;
use firn_sim::{
    math::Pcg32,
    sim::{Spawn, TICK},
    ski::SkiShape,
};

pub const LEGS: usize = 6;
// Traverse to a different line at each stop. The elevation ranges overlap
// so there's room for a proper descent between stops on Firn's 3.2 km map.
const SECTIONS: [(f64, f64); LEGS] = [
    (0., 1180.),
    (700., 1580.),
    (980., 1900.),
    (1190., 2190.),
    (1430., 2530.),
    (1610., 2830.),
];
const GATES: [f64; 4] = [0.20, 0.45, 0.72, 0.90];
pub const REQUIRED: usize = 3;
/// Gate half-width tightens leg by leg from open summit bowls to the valley gale.
const HALF_WIDTHS: [f64; LEGS] = [11.5, 10.8, 10.2, 9.6, 9.0, 8.5];
const LINES: [&str; 6] = [
    "BELLWETHER",
    "NEEDLE GATE",
    "KESTREL COMB",
    "BLUE AMPHITHEATRE",
    "CHALK FLUTE",
    "LANTERN ROAD",
];

/// Preferred weather preset names per leg. When `work/sky` merges its extra presets
/// (`Flat light`, `Heavy snowfall`), legs 4 and 6 automatically pick them by name;
/// until then they fall back to `Storm day`.
pub const LEG_WEATHER_PREFS: [&[&str]; LEGS] = [
    &["Bluebird powder"],
    &["Spring corn"],
    &["Boilerplate"],
    &["Flat light", "Storm day"],
    &["Storm day"],
    &["Heavy snowfall", "Storm day"],
];

fn preset_first_of(names: &[&str]) -> WeatherPreset {
    let all = firn_sim::weather::presets();
    for &name in names {
        if let Some(p) = all.iter().find(|p| p.name == name) {
            return p.clone();
        }
    }
    panic!("expedition requires one of weather presets {names:?}")
}

/// Progressive worsening weather across the six legs, looking up presets by name.
pub fn leg_weather(leg: usize) -> WeatherPreset {
    let idx = leg.min(LEGS - 1);
    let mut p = preset_first_of(LEG_WEATHER_PREFS[idx]);
    match idx {
        4 => {
            if let Some(last) = p.hours.last_mut() {
                last.wind = last.wind.max(12.5);
                last.wind_from = 4.71;
            }
            p.falling_snow = p.falling_snow.max(0.85);
            p.murk = p.murk.max(0.85);
        }
        5 => {
            if let Some(last) = p.hours.last_mut() {
                last.wind = last.wind.max(14.0);
                last.wind_from = 4.71;
            }
            // Match `work/sky`'s `Heavy snowfall` whiteout when falling back to `Storm day`.
            if p.name != "Heavy snowfall" {
                p.falling_snow = 1.0;
                p.murk = 0.97;
            }
        }
        _ => {}
    }
    p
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
    pub flags: [[DVec3; 2]; GATES.len()],
    gates: [DVec3; GATES.len()],
    next: usize,
    runout: f64,
    line: usize,
    start: DVec3,
    branch: u64,
    weather_leg: Option<usize>,
}

#[cfg(not(target_arch = "wasm32"))]
pub fn mountain(seed: u32) -> Arc<Mountain> {
    // Reuse Firn's sculpted ridgeline, pistes and jumps. The terrain builder
    // uses the new seed for the relief, snow features and obstacle placement.
    // Add seeded cross-slope rollers and wind lips along the centerlines so
    // carving gate to gate feels lively while straight-tucking gets bucked off.
    let mut m = mountains()[0].as_ref().clone();
    m.seed = u64::from(seed);
    m.id = format!("expedition-{seed}");
    m.name = format!("Expedition {seed}");
    let mut rng = Pcg32::new(u64::from(seed), 0xE571_D107);
    let mut extra = Vec::new();
    for line in 0..m.drops.len() {
        let route: Vec<_> = m.route(line).collect();
        let jump_ats: Vec<usize> = m
            .jumps()
            .iter()
            .filter(|j| j.line == line)
            .map(|j| j.at)
            .collect();
        let mut at = 280 + (rng.next_u32() as usize % 120);
        while at + 160 < route.len() {
            if jump_ats.iter().all(|&ja| at.abs_diff(ja) > 65) {
                let (x, z) = route[at];
                let jitter_x = rng.range(-4.0, 4.0);
                let width = rng.range(26.0, 34.0);
                let length = rng.range(26.0, 34.0);
                let height = rng.range(0.75, 1.15);
                if rng.next_u32() & 1 == 0 {
                    extra.push(firn_world::Stamp::Roller(
                        x + jitter_x,
                        z,
                        width,
                        length,
                        height,
                    ));
                } else {
                    extra.push(firn_world::Stamp::WindLip(
                        x + jitter_x,
                        z,
                        width,
                        length,
                        height * 0.85,
                    ));
                }
            }
            at += 360 + (rng.next_u32() as usize % 130);
        }
    }
    m.stamps.extend(extra);
    Arc::new(m)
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
            flags: [[DVec3::ZERO; 2]; GATES.len()],
            gates: [DVec3::ZERO; GATES.len()],
            next: 0,
            runout: 0.,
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
        LINES[self.line]
    }

    pub fn remaining(&self, z: f64) -> f64 {
        (SECTIONS[self.cleared.min(LEGS - 1)].1 - z).max(0.)
    }

    pub fn fraction(&self, z: f64) -> f32 {
        (1. - self.remaining(z) / self.remaining(self.start.z).max(1.)).clamp(0., 1.) as f32
    }

    fn fork(&self) -> Vec<usize> {
        let mut rng = Pcg32::new(self.seed.into(), self.branch);
        let pick = |rng: &mut Pcg32, list: &[usize]| {
            let mut choices = list
                .iter()
                .copied()
                .filter(|&line| self.cleared == 0 || line != self.line);
            let index = rng.next_u32() as usize % choices.clone().count();
            choices.nth(index).unwrap()
        };
        if self.cleared + 1 == LEGS {
            // The long runout has no groomed bypass.
            return vec![pick(&mut rng, &[0, 1, 3, 4])];
        }
        let open: &[usize] = if self.cleared == 0 {
            &[0, 3]
        } else {
            &[0, 3, 5]
        };
        // Kestrel's upper spine is almost a straight chute. Offer it
        // from the third descent on, where the gates span its first bend.
        let technical = if self.cleared < 2 {
            &[1, 4][..]
        } else {
            &[1, 2, 4][..]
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
        let (x, z) = route.next().expect("Firn line crosses each band");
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
        self.runout = 0.;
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
            0 | 3 => 15.5,
            2 => 14.0,
            _ => 13.0,
        };
        let base_offset = (12.8 + 0.65 * (self.cleared as f64)).min(line_cap);
        let jump_zs: Vec<f64> = mountain
            .jumps()
            .iter()
            .filter(|j| j.line == self.line)
            .filter_map(|j| route.get(j.at).map(|p| p.1))
            .collect();
        self.gates = std::array::from_fn(|i| {
            let target = start.z + GATES[i] * distance;
            let base_idx = route
                .partition_point(|&(_, z)| z < target)
                .min(route.len() - 1);
            // Step slightly up or down the line if the nominal spot sits on a jump lip.
            let idx = [0isize, -24, 24, -44, 44]
                .into_iter()
                .map(|d| (base_idx as isize + d).clamp(0, (route.len() - 1) as isize) as usize)
                .find(|&k| {
                    let z = route[k].1;
                    z > start.z + 40.
                        && z < SECTIONS[self.cleared.min(LEGS - 1)].1 - 25.
                        && jump_zs.iter().all(|&jz| (z - jz).abs() > 28.)
                })
                .unwrap_or(base_idx);
            let (cx, cz) = route[idx];
            let side = if i % 2 == 0 { first_side } else { -first_side };
            let jitter = rng.range(0.92, 1.08);
            let want = side * base_offset * jitter;
            let margin = (mountain.size as f64) - hw - 12.;
            let chosen_x = [
                want,
                want * 0.86,
                want * 0.72,
                -want,
                -want * 0.86,
                -want * 0.72,
                want * 0.55,
                0.,
            ]
            .into_iter()
            .map(|off| (cx + off).clamp(hw + 12., margin))
            .find(|&gx| safe(gx, cz, hw))
            .unwrap_or_else(|| cx.clamp(hw + 12., margin));
            DVec3::new(chosen_x, height(chosen_x, cz), cz)
        });
        self.flags = self.gates.map(|gate| {
            [gate.x - hw, gate.x + hw].map(|x| DVec3::new(x, height(x, gate.z), gate.z))
        });
        self.set(Phase::Riding);
    }

    pub fn next_gate(&self) -> Option<DVec3> {
        self.gates.get(self.next).copied()
    }

    /// Upcoming gates starting from the next gate (`[0]` is always the active gate).
    pub fn upcoming_flags(&self) -> &[[DVec3; 2]] {
        &self.flags[self.next.min(self.flags.len())..]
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
        if let Some(outcome) = self.outcome {
            self.runout += TICK;
            // Show the tumble and slide, including the last fall of a trip.
            // A long slide on a steep face must still lead to a retry.
            let ready = match outcome {
                Outcome::Fall => {
                    self.runout >= 4.
                        || (self.runout >= 1.8 && (snap.velocity.length() < 1.5 || snap.rise > 0.))
                }
                Outcome::Missed => self.runout >= 1.8,
                Outcome::Clear if self.cleared + 1 == LEGS => self.runout >= 2.6,
                Outcome::Clear => self.runout >= 1.8,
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
        if snap.mode == SkierMode::Crashed
            || snap
                .events
                .iter()
                .any(|e| matches!(e, SimEvent::Crash { .. }))
        {
            self.crashes += 1;
            self.outcome = Some(Outcome::Fall);
            return;
        }
        self.top_speed = self.top_speed.max(snap.velocity.length());
        // Check the first southbound crossing only. A jump through the
        // opening counts, but the finish still requires weight on a ski.
        let hw = self.gate_half_width();
        while let Some(gate) = self.next_gate() {
            if snap.com.z < gate.z {
                break;
            }
            self.next += 1;
            if (snap.com.x - gate.x).abs() <= hw {
                self.passed += 1;
            } else if self.passed + GATES.len() - self.next < REQUIRED {
                self.outcome = Some(Outcome::Missed);
                return;
            }
        }
        if self.remaining(snap.com.z) > 0.
            || snap.mode != SkierMode::Skiing
            || !snap.skis.iter().any(|s| s.load > 20.)
        {
            return;
        }
        self.vertical += (self.start.y - snap.com.y).max(0.);
        self.outcome = Some(Outcome::Clear);
    }

    fn advance(&mut self) {
        self.cleared += 1;
        self.branch = self.branch * 7 + self.line as u64 + 1;
        self.set(match self.cleared {
            LEGS => Phase::Won,
            2 | 4 => Phase::Hut,
            _ => Phase::Fork,
        });
    }

    pub fn heading(&self) -> &'static str {
        match self.phase {
            Phase::Fork if self.cleared + 1 == LEGS => "FINAL DESCENT",
            Phase::Fork => "CHOOSE A LINE",
            Phase::Hut => "MOUNTAIN HUT",
            Phase::Recover => "TAKE A BREATHER",
            Phase::Won => "VALLEY REACHED",
            Phase::Lost => "EXPEDITION OVER",
            Phase::Riding => "EXPEDITION",
        }
    }

    /// Sets up a specific leg on `world` and returns its gates, flags, and a
    /// spawn 80 m uphill of the second gate for headless visibility captures.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn preview_leg(
        seed: u32,
        leg: usize,
        world: &World,
    ) -> (Vec<[DVec3; 2]>, Spawn, DVec3) {
        let mut e = Self::new(seed, SkiPreset::AllMountain);
        for step in 0..=leg.min(LEGS - 1) {
            e.cleared = step;
            let forks = e.fork();
            e.line = forks[0];
            if step < leg.min(LEGS - 1) {
                e.branch = e.branch * 7 + e.line as u64 + 1;
            }
        }
        let start_spawn = e.spawn(world, e.line);
        let start_pos = DVec3::new(
            start_spawn.x,
            world.height(start_spawn.x, start_spawn.z),
            start_spawn.z,
        );
        e.begin(
            world.mountain(),
            start_pos,
            |x, z| world.height(x, z),
            |x, z, hw| gate_is_clear(world, x, z, hw),
        );
        let gate = e.gates[1];
        let route: Vec<_> = world.mountain().route(e.line).collect();
        // Start ~110 m above gate 2 so after snowfall warm-up the skier is ~100 m away.
        let target_z = (gate.z - 110.).max(start_pos.z + 10.);
        let idx = route
            .partition_point(|&(_, z)| z < target_z)
            .min(route.len() - 1);
        let (sx, sz) = route[idx];
        let heading = DVec3::new(gate.x - sx, 0., gate.z - sz).normalize_or(DVec3::Z);
        let spawn = Spawn {
            x: sx,
            z: sz,
            heading,
            speed: 9.5,
        };
        (e.flags[1..].to_vec(), spawn, gate)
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
        self.title_focus = 0;
        self.load_error = None;
        self.attract = AttractPilot::default();
        self.pending_spray.clear();
        self.clear_spray_needed = true;
        self.sync_settings_to_subsystems();
        self.load_place(PostLoadTarget::Title);
    }

    pub fn expedition_items(&self) -> Vec<MenuItem> {
        let Some(e) = &self.expedition else {
            return vec![];
        };
        let mut items = vec![];
        let units = self.settings.units;
        let option = |label, detail: String, choice| {
            MenuItem::new(label, UiCommand::ExpeditionChoice(choice), Tone::Warm).detail(detail)
        };
        match e.phase {
            Phase::Fork => {
                let world = self.ride.hill.world().expect("expedition loaded");
                for line in e.fork() {
                    let spawn = e.spawn(world, line);
                    let style = match line {
                        0 => "Open bowls",
                        1 => "Tight chute",
                        2 => "Exposed ridge",
                        3 => "Rolling bowls",
                        4 => "Pillows and trees",
                        _ => "Groomed piste",
                    };
                    let grade = world.surface(spawn.x, spawn.z);
                    let pitch = grade.dhdx.hypot(grade.dhdz).atan().to_degrees();
                    items.push(option(
                        LINES[line],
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
                "RETRY THIS LINE",
                "Spend one recovery to return to the start".into(),
                Choice::Retry,
            )),
            Phase::Won | Phase::Lost => items.push(
                MenuItem::new("NEW EXPEDITION", UiCommand::NewExpedition, Tone::Warm)
                    .detail("New route and three recoveries"),
            ),
            Phase::Riding => return items,
        }
        let done = matches!(e.phase, Phase::Won | Phase::Lost);
        items.push(MenuItem::new(
            if done {
                "BACK TO TITLE"
            } else {
                "END EXPEDITION"
            },
            if done {
                UiCommand::QuitToTitle
            } else {
                UiCommand::Ask(Confirm::QuitToTitle)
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
        let setup = Setup::in_weather(ski, &weather);
        self.skier_tune.size = self.settings.skier_size;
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
        self.trick_note = None;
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
    let slope_deg = |px: f64, pz: f64| {
        let s = world.surface(px, pz);
        s.dhdx.hypot(s.dhdz).atan().to_degrees()
    };
    let s = world.surface(x, z);
    let here = s.dhdx.hypot(s.dhdz).atan().to_degrees();
    let uphill = slope_deg(x, (z - 22.).max(4.));
    // Avoid cliffs, steep cross-slope banks, and blind convex drop-offs above a gate.
    if here > 33. || uphill > 33. || here - uphill > 14. || s.dhdx.abs() > 0.42 {
        return false;
    }
    let mut blocked = false;
    for &(px, r) in &[(x, (hw * 0.55).min(5.5)), (x - hw, 1.8), (x + hw, 1.8)] {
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
    fn seeded_forks_cover_the_mountain_and_respect_unlocks() {
        let mut settings = UserSettings::default();
        settings.progress.mode = crate::progression::Mode::Earn;
        let m = mountain(42);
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
    fn finish_requires_contact_and_crash_wins_a_tie() {
        let game = GameSession::new_sync(Default::default(), false).unwrap();
        let mut snap = game.last_snapshot.clone();
        let mut e = Expedition::new(1, game.settings.ski);
        let m = mountain(1);
        e.begin(&m, DVec3::new(409., 0., 296.), |_, _| 0., |_, _, _| true);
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
        e.begin(&m, DVec3::new(415., 0., 700.), |_, _| 0., |_, _, _| true);
        for gate in e.gates {
            snap.com = gate;
            e.observe(&snap);
        }
        snap.com.z = SECTIONS[1].1;
        snap.mode = SkierMode::Crashed;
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
    }

    #[test]
    fn a_missed_gate_can_be_saved_but_straight_lining_kestrel_cannot() {
        let game = GameSession::new_sync(Default::default(), false).unwrap();
        let mut snap = game.last_snapshot.clone();
        snap.mode = SkierMode::Skiing;
        snap.skis[0].load = 100.;
        let mut e = Expedition::new(0xDDF35331, game.settings.ski);
        e.cleared = 2;
        e.line = 2;
        let m = mountain(e.seed);
        let mut path = m.route(e.line).skip_while(|&(_, z)| z < SECTIONS[2].0);
        let (x, z) = path.next().unwrap();
        let (ahead, south) = path.nth(24).unwrap();
        let start = DVec3::new(x, 0., z);
        e.begin(&m, start, |_, _| 0., |_, _, _| true);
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
        e.begin(&m, start, |_, _| 0., |_, _, _| true);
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
        let pins = game.settings.pins.clone();
        game.apply_command(
            game.title_items()
                .into_iter()
                .find(|item| item.label == "EXPEDITION")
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
                assert_eq!(game.restart_hold_progress, 0.);
                assert!(game.ride.snapshot().time > 0.75);
                assert!(game.pause());
                game.apply_command(game.pause_items()[1].command.clone());
                assert_eq!(game.screen, Screen::Skiing);
                assert_eq!(game.ride.spawn(), spawn);
                assert_eq!(game.expedition.as_ref().unwrap().recoveries, 2);
            }
            let path: Vec<_> = game
                .ride
                .hill
                .world()
                .unwrap()
                .mountain()
                .route(line)
                .collect();
            let mut pilot = Pilot::new(Plan::Glide, 2);
            for _ in 0..7500 {
                let sim = game.ride.sim().unwrap();
                let (x, z) = aim_for_gate(
                    &path,
                    sim.snapshot().com,
                    game.expedition.as_ref().unwrap().next_gate(),
                );
                pilot.plan = Plan::Reach { x, z, speed: 13.5 };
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
        assert_eq!(game.ride.place(), "firn");
        game.apply_command(UiCommand::DropIn);
        assert_eq!(game.screen, Screen::Skiing);
        assert_eq!(game.ride.sim().unwrap().setup.ski, original_ski);
        assert_eq!(game.settings.pins, pins);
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
            (gate.x, gate.z.max(pos.z + 18.))
        } else if ahead <= 135. {
            let g_idx = path
                .partition_point(|&(_, z)| z < gate.z)
                .min(path.len() - 1);
            let gate_offset = gate.x - path[g_idx].0;
            let t = ((135. - ahead) / 119.).clamp(0., 1.);
            let smooth = t * t * (3. - 2. * t);
            (rx + gate_offset * smooth, rz.min(gate.z))
        } else {
            (rx, rz)
        }
    }

    #[test]
    fn leg_weather_resolves_presets_by_name() {
        for (leg, allowed) in LEG_WEATHER_PREFS.into_iter().enumerate() {
            let preset = leg_weather(leg);
            assert!(
                allowed.contains(&preset.name.as_str()),
                "leg {leg}: got {:?}, expected one of {allowed:?}",
                preset.name
            );
        }
        assert_ne!(leg_weather(0).seed, leg_weather(4).seed);
    }

    #[test]
    fn expedition_weather_and_gates_get_harder_each_leg() {
        let weathers: Vec<_> = (0..LEGS).map(leg_weather).collect();
        for w in weathers.windows(2) {
            assert!(w[1].murk >= w[0].murk, "{} vs {}", w[0].name, w[1].name);
            assert!(
                w[1].falling_snow >= w[0].falling_snow,
                "{} vs {}",
                w[0].name,
                w[1].name
            );
            let wind0 = w[0].hours.last().unwrap().wind;
            let wind1 = w[1].hours.last().unwrap().wind;
            assert!(wind1 >= wind0, "{wind0} vs {wind1}");
        }
        assert!(weathers[LEGS - 1].murk > weathers[0].murk + 0.8);
        assert!(weathers[LEGS - 1].falling_snow > 0.9);
        for leg in 0..LEGS - 1 {
            assert!(HALF_WIDTHS[leg + 1] < HALF_WIDTHS[leg]);
        }
        let m = mountain(3723703601);
        let mut e = Expedition::new(3723703601, SkiPreset::AllMountain);
        e.line = 0;
        let start = DVec3::new(409., 0., 296.);
        e.begin(&m, start, |_, _| 0., |_, _, _| true);
        let route: Vec<_> = m.route(0).collect();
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

    #[derive(Clone, Copy)]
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
        for tick in 0..120_000 {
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
                return e.outcome;
            }
            if snap.velocity.length() < 0.5 && tick > 4_000 {
                slow += 1;
                if slow > 3_000 {
                    return None;
                }
            } else {
                slow = 0;
            }
        }
        None
    }

    #[test]
    fn holding_forward_cannot_clear_expedition_legs() {
        let seed = 3723703601;
        let m = mountain(seed);
        let mut world = World::build(&m).unwrap();
        let mut e = Expedition::new(seed, SkiPreset::AllMountain);
        let mut cleared_later = 0usize;
        for leg in 0..LEGS {
            e.cleared = leg;
            let weather = e.weather();
            world.apply_conditions(&weather, &SnowTuning::default());
            let forks = e.fork();
            for &line in &forks {
                let out = run_leg(&world, &weather, &e, line, RobotKind::Tuck);
                if leg > 0 && out == Some(Outcome::Clear) {
                    cleared_later += 1;
                }
            }
            e.line = forks[0];
            e.branch = e.branch * 7 + e.line as u64 + 1;
        }
        assert_eq!(cleared_later, 0, "straight tuck cleared a later leg");
    }

    #[test]
    #[ignore = "measures straight-tuck, glide and gate-steering robots across 10 seeds and all forks"]
    fn expedition_robot_audit() {
        let next_idx = std::sync::atomic::AtomicUsize::new(0);
        let results: Vec<_> = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        let mut out = Vec::new();
                        loop {
                            let idx = next_idx.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            let Some(&seed) = AUDIT_SEEDS.get(idx) else {
                                return out;
                            };
                            let m = mountain(seed);
                            let mut world = World::build(&m).unwrap();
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
                                e.branch = e.branch * 7 + e.line as u64 + 1;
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
}
