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
const HALF_WIDTH: f64 = 18.;
const LINES: [&str; 6] = [
    "BELLWETHER",
    "NEEDLE GATE",
    "KESTREL COMB",
    "BLUE AMPHITHEATRE",
    "CHALK FLUTE",
    "LANTERN ROAD",
];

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
}

#[cfg(not(target_arch = "wasm32"))]
pub fn mountain(seed: u32) -> Arc<Mountain> {
    // Reuse Firn's sculpted ridgeline, pistes and jumps. The terrain builder
    // uses the new seed for the relief, snow features and obstacle placement.
    let mut m = mountains()[0].as_ref().clone();
    m.seed = u64::from(seed);
    m.id = format!("expedition-{seed}");
    m.name = format!("Expedition {seed}");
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
        }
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

    fn begin(&mut self, mountain: &Mountain, start: DVec3, height: impl Fn(f64, f64) -> f64) {
        self.start = start;
        self.outcome = None;
        self.runout = 0.;
        self.next = 0;
        self.passed = 0;
        let distance = self.remaining(start.z);
        let mut path = mountain.route(self.line);
        self.gates = GATES.map(|fraction| {
            let target = start.z + fraction * distance;
            let (x, z) = path
                .find(|&(_, z)| z >= target)
                .expect("line extends past finish");
            DVec3::new(x, height(x, z), z)
        });
        self.flags = self.gates.map(|gate| {
            [gate.x - HALF_WIDTH, gate.x + HALF_WIDTH]
                .map(|x| DVec3::new(x, height(x, gate.z), gate.z))
        });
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
        if let Some(outcome) = self.outcome {
            self.runout += TICK;
            // Show the tumble and slide, including the last fall of a trip.
            // A long slide on a steep face must still lead to a retry.
            let ready = match outcome {
                Outcome::Fall => {
                    self.runout >= 4.
                        || (self.runout >= 1.6 && (snap.velocity.length() < 1.5 || snap.rise > 0.))
                }
                Outcome::Missed => self.runout >= 1.5,
                Outcome::Clear if self.cleared + 1 == LEGS => self.runout >= 2.25,
                Outcome::Clear => self.runout >= 1.5,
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
        while let Some(gate) = self.next_gate() {
            if snap.com.z < gate.z {
                break;
            }
            self.next += 1;
            if (snap.com.x - gate.x).abs() <= HALF_WIDTH {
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
        let spawn = e.spawn(self.ride.hill.world().unwrap(), e.line);
        let setup = Setup {
            ski: e.ski,
            wind: wind_from_preset(&weather),
            seed: weather.seed,
        };
        self.skier_tune.size = self.settings.skier_size;
        self.ride.reset_sim(
            spawn,
            setup,
            self.skier_tune.clone(),
            self.snow_tune.clone(),
        );
        let world = self.ride.hill.world().unwrap();
        e.begin(world.mountain(), self.ride.snapshot().com, |x, z| {
            world.height(x, z)
        });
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
            self.set_screen(Screen::Expedition);
        }
    }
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
        e.begin(&m, DVec3::new(409., 0., 296.), |_, _| 0.);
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
        for _ in 0..1600 {
            e.observe(&snap);
        }
        assert_eq!(e.seconds, seconds);
        assert_eq!(e.phase, Phase::Fork);
        e.begin(&m, DVec3::new(415., 0., 700.), |_, _| 0.);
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
        e.begin(&m, start, |_, _| 0.);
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
        for _ in 0..1600 {
            e.observe(&snap);
        }
        assert_eq!(e.phase, Phase::Recover);
        e.begin(&m, start, |_, _| 0.);
        for (i, gate) in e.gates.into_iter().enumerate() {
            snap.com = gate;
            if i == 0 {
                snap.com.x += HALF_WIDTH + 1.;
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
                let at = sim.snapshot().com.z;
                let (x, z) = path[path
                    .partition_point(|&(_, z)| z < at + 40.)
                    .min(path.len() - 1)];
                pilot.plan = Plan::Reach { x, z, speed: 16. };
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
}
