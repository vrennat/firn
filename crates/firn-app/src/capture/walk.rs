//! A scripted walk through the screens of the game (`cargo xtask scenario shell`).
//!
//! It plays with real input, checks where that leads and saves a picture, the hill and
//! the menus together, at every stop.

use std::path::PathBuf;

use firn_sim::{
    input::{Buttons, InputFrame},
    ski::SkiPreset,
    snapshot::{SimEvent, SkierMode},
};
use glam::DVec2;
use wgpu::*;

use super::{feedback, hints, menus, options, read_pixels, save};
use crate::{
    controls::{InputDevice, MenuActions},
    game::{GameSession, OverviewTab, Screen, UiCommand},
    pace::Goal,
    render::{Gpu, Renderer, blank},
    settings::{FrameRate, TimeOfDay, UserSettings},
    ui::{UiOverlay, prompts::PadStyle},
};

const DT: f64 = 1.0 / 60.0;
const FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb;

/// What the command line asks for.
struct Options {
    out: PathBuf,
    size: [u32; 2],
    scale: f32,
    /// The largest menus.
    large: bool,
    /// Also save a replay clip.
    movie: bool,
    tour: Tour,
}

enum Tour {
    Launch,
    All { feedback_large: bool },
    Overview,
    Menus,
    Hints,
    Options,
    Map(String),
}

impl Options {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut o = Self {
            out: PathBuf::from("evidence/11"),
            size: [1280, 720],
            scale: 1.0,
            large: false,
            movie: false,
            tour: Tour::All {
                feedback_large: false,
            },
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = || args.next().ok_or(format!("{arg} needs a value"));
            match arg.as_str() {
                "--launch" => o.tour = Tour::Launch,
                "--clip" => o.movie = true,
                "--large" => o.large = true,
                "--settings" => o.tour = Tour::Options,
                "--hints" => o.tour = Tour::Hints,
                "--menus" => o.tour = Tour::Menus,
                "--overview" => o.tour = Tour::Overview,
                "--feedback-large" => {
                    o.tour = Tour::All {
                        feedback_large: true,
                    }
                }
                "--map" => o.tour = Tour::Map(value()?.clone()),
                "--out" => o.out = value()?.into(),
                "--size" => {
                    let (w, h) = value()?.split_once('x').ok_or("expected WxH")?;
                    o.size = [
                        w.parse().map_err(|_| "bad width")?,
                        h.parse().map_err(|_| "bad height")?,
                    ];
                }
                "--scale" => {
                    let scale: f32 = value()?.parse().map_err(|_| "bad scale")?;
                    o.scale = scale.clamp(0.5, 4.0);
                }
                other => return Err(format!("unknown scenario option: {other}")),
            }
        }
        Ok(o)
    }
}

/// Everything a picture needs besides the game.
struct Stage {
    gpu: Gpu,
    renderer: Renderer,
    ui: UiOverlay,
    texture: Texture,
    target: TextureView,
    size: [u32; 2],
    scale: f32,
    out: PathBuf,
}

impl Stage {
    async fn new(o: &Options) -> Self {
        let gpu = Gpu::new(&Instance::default(), None).await;
        let [width, height] = o.size;
        let texture = gpu.device.create_texture(&TextureDescriptor {
            label: Some("scenario_shell"),
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            dimension: TextureDimension::D2,
            format: FORMAT,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            mip_level_count: 1,
            sample_count: 1,
            view_formats: &[],
        });
        Self {
            renderer: Renderer::new(&gpu, FORMAT),
            ui: UiOverlay::new_headless(&gpu, FORMAT),
            target: texture.create_view(&Default::default()),
            texture,
            gpu,
            size: o.size,
            scale: o.scale,
            out: o.out.clone(),
        }
    }

    fn spray(&mut self, session: &mut GameSession) {
        let (clear_spray, spray) = session.take_pending_spray();
        if clear_spray || !spray.is_empty() {
            self.renderer
                .emit_spray(&self.gpu, &*session.ride.hill, clear_spray, &spray);
        }
    }

    /// Nothing is drawn between two pictures. The spray is let out at the pace of the
    /// screen all the same, or it would all be born at once in the next picture.
    fn emit(&mut self, session: &mut GameSession) {
        self.spray(session);
        let (hill, _, spray) = session.ride.snow();
        self.renderer
            .particles
            .emit(&self.gpu.queue, &**hill, spray, session.last_snapshot.time);
    }

    fn capture(
        &mut self,
        name: &str,
        session: &mut GameSession,
        device: InputDevice,
    ) -> Result<(), String> {
        self.renderer.cfg = session.render_cfg;
        if session.take_camera_cut() {
            self.renderer.camera_cut();
        }
        self.spray(session);
        let snap = session.last_snapshot.clone();
        let view = session.view();
        self.renderer.wear(&session.settings.look);
        self.renderer.model = session.model(self.renderer.skiers.fitting(0));
        if session.covers_run() {
            blank(&self.gpu, &self.target);
        } else {
            self.renderer.draw(
                &self.gpu,
                &self.target,
                self.size,
                &mut session.ride,
                &snap,
                view,
            );
            if let Some(room) = &mut session.wardrobe {
                room.worn = self.renderer.skiers.worn();
            }
        }
        self.ui.draw_headless(
            &self.gpu,
            &self.target,
            self.size,
            self.scale,
            session,
            device,
        );
        self.gpu.device.poll(PollType::wait_indefinitely()).unwrap();
        let pixels = read_pixels(&self.gpu, &self.texture, self.texture.size());
        let path = self.out.join(format!("{name}.png"));
        save(&path, self.texture.size(), &pixels)?;
        println!("captured {}", path.display());
        Ok(())
    }
}

struct Walk {
    session: GameSession,
    stage: Stage,
}

/// Runs the walk with the options after `--scenario shell`.
pub async fn run(args: &[String]) -> Result<(), String> {
    let o = Options::parse(args)?;
    std::fs::create_dir_all(&o.out).map_err(|e| e.to_string())?;
    let mut stage = Stage::new(&o).await;

    // Match the starter kit and earned gear rules of a first launch.
    let mut settings = UserSettings::from_ron_recover(crate::settings::DEFAULT_SETTINGS_RON);
    if matches!(o.tour, Tour::Launch) {
        settings.picture.tier = stage.gpu.initial_tier();
    }
    let mut mountain = true;
    if let Tour::Map(id) = &o.tour {
        mountain = id != crate::settings::TEST_HILL;
        if mountain {
            firn_world::mountain(id).ok_or("expected --map alderhorn or test-hill")?;
        }
        settings.choose_place(id);
    }
    let mut session = GameSession::new_sync(settings, mountain)?;
    if o.large {
        session.settings.ui.ui_size = crate::settings::UiSize::Large;
    }

    let mut draw = |name: Option<&str>, game: &mut GameSession, device| {
        if let Some(name) = name {
            stage.capture(name, game, device)
        } else {
            stage.emit(game);
            Ok(())
        }
    };
    match o.tour {
        Tour::Launch => {
            let mut walk = Walk { session, stage };
            walk.session.drop_in_sync()?;
            walk.glide(10);
            if walk.session.screen != Screen::Skiing {
                return Err("did not reach skiing".into());
            }
            walk.capture("launch", InputDevice::Gamepad)?;
            let picture = walk.session.settings.picture;
            println!(
                "First launch quality {:?}, resolution {:?}",
                picture.tier, picture.resolution
            );
            println!("Skiing on {}", option_env!("FIRN_COMMIT").unwrap_or("dev"));
            Ok(())
        }
        Tour::Map(_) => menus::map(&mut session, |name, game, device| {
            draw(Some(name), game, device)
        }),
        Tour::Menus => menus::run(&mut session, |name, game, device| {
            draw(Some(name), game, device)
        }),
        Tour::Options => options::run(&mut session, &mut draw),
        Tour::Hints => hints::run(&mut session, &mut draw),
        Tour::Overview => Walk { session, stage }.overview(),
        Tour::All { feedback_large } => Walk { session, stage }.all(feedback_large, o.movie),
    }
}

/// A controller with these buttons down and everything else at rest.
fn held(buttons: Buttons) -> InputFrame {
    InputFrame::from_axes(0.0, 0.0, 0.0, 0.0, buttons)
}

impl Walk {
    fn all(&mut self, feedback_large: bool, movie: bool) -> Result<(), String> {
        self.title_to_drop()?;
        self.ski(feedback_large)?;
        if feedback_large {
            return Ok(());
        }
        self.frame_counter()?;
        self.crash()?;
        self.pin()?;
        self.replay_and_map(movie)?;
        self.pause()?;
        self.settings()?;
        self.wardrobe()?;
        verify_mountain_recording(&mut self.session)?;
        self.quit()?;
        println!("scenario shell completed cleanly");
        Ok(())
    }

    fn capture(&mut self, name: &str, device: InputDevice) -> Result<(), String> {
        self.stage.capture(name, &mut self.session, device)
    }

    /// One frame with the skis or the menus under the hands.
    fn step(&mut self, input: InputFrame) {
        self.session
            .step_frame(DT, input, DVec2::ZERO, MenuActions::default());
    }

    fn press(&mut self, actions: MenuActions) {
        self.session
            .step_frame(DT, InputFrame::default(), DVec2::ZERO, actions);
    }

    /// Frames in a menu.
    fn idle(&mut self, frames: usize) {
        for _ in 0..frames {
            self.step(InputFrame::default());
        }
    }

    /// One frame on the hill.
    fn ride(&mut self, input: InputFrame) {
        self.step(input);
        self.stage
            .renderer
            .animate(&self.session.last_snapshot, &*self.session.ride.hill);
        self.stage.emit(&mut self.session);
    }

    /// Frames on the hill with no input.
    fn glide(&mut self, frames: usize) {
        for _ in 0..frames {
            self.ride(InputFrame::default());
        }
    }

    fn hold_until_restart(&mut self, frames: usize) -> bool {
        (0..frames).any(|_| {
            self.ride(held(Buttons::RESTART));
            let events = &self.session.last_snapshot.events;
            events.iter().any(|e| matches!(e, SimEvent::Restart))
        })
    }

    /// From the title over the parks and the conditions into a run.
    fn title_to_drop(&mut self) -> Result<(), String> {
        // Title screen over live attract skiing (exercise PlayStation controller display).
        self.session.set_controller(
            Some("DualSense Wireless Controller"),
            PadStyle::from_controller_name("DualSense Wireless Controller"),
        );
        self.glide(75);
        assert_eq!(self.session.screen, Screen::Title);
        self.capture("01-title", InputDevice::Gamepad)?;

        // Start from the player-facing park shortcut and check that both
        // the list and the general run picker stay on the same mountain.
        self.session.apply_command(UiCommand::EnterMountainMap);
        self.session.apply_command(UiCommand::MapRun(7));
        assert_eq!(self.session.screen, Screen::MountainMap);
        assert_eq!(self.session.ride.place(), firn_world::HOME);
        self.idle(24);
        self.capture("02-parks", InputDevice::Gamepad)?;
        self.session.apply_command(UiCommand::Back);
        assert_eq!(self.session.screen, Screen::Title);
        self.session.apply_command(UiCommand::GoOverview);
        menus::wait_for_place(&mut self.session)?;
        assert_eq!(self.session.screen, Screen::Overview);
        self.idle(24);
        self.capture("02-overview", InputDevice::Gamepad)?;

        // Conditions tab (switch to Custom weather with sliders visible).
        self.press(MenuActions {
            tab_next: true,
            ..Default::default()
        });
        self.session
            .apply_command(UiCommand::SelectWeather(firn_sim::weather::PRESETS));
        self.idle(12);
        self.capture("03-conditions", InputDevice::KeyboardMouse)?;

        // Switch back to Bluebird powder on White Pines and drop in.
        self.session.apply_command(UiCommand::SelectWeather(0));
        self.session.apply_command(UiCommand::SelectDrop(3));
        self.session.drop_in_sync()?;
        assert_eq!(self.session.screen, Screen::Skiing);
        self.glide(10);
        self.capture("04-drop", InputDevice::Gamepad)?;
        Ok(())
    }

    /// Linked turns, so that tracks, spray and the trail build up, then the note box.
    fn ski(&mut self, feedback_large: bool) -> Result<(), String> {
        // Ski: link smooth carving turns downhill on real Sim so tracks, spray and trail build up.
        let mut log = feedback::Scenario::new(
            &self.stage.out,
            &self.session,
            self.stage.size,
            &self.stage.gpu,
            &mut self.stage.renderer,
        );
        for f in 0..95 {
            let start = std::time::Instant::now();
            let phase = f as f64 / 35.0;
            let steer = (phase * 1.15).sin() * 0.28;
            let inp = InputFrame::from_axes(steer, 0.05, 0.2, 0.0, Buttons::default());
            self.step(inp);
            self.stage.emit(&mut self.session);
            let s = &mut self.stage;
            log.frame(
                start,
                &s.gpu,
                &s.target,
                s.size,
                &mut self.session,
                &mut s.renderer,
            );
            if self.session.last_snapshot.mode == SkierMode::Crashed {
                // Keep 05-ski showing clean upright skiing if the steep roll catches an edge.
                self.session.apply_command(UiCommand::RestartRun);
            }
        }
        self.capture("05-ski", InputDevice::Gamepad)?;
        if feedback_large {
            self.session.settings.ui.ui_size = crate::settings::UiSize::Large;
        }
        let s = &mut self.stage;
        log.feedback(
            &s.out,
            &s.gpu,
            &s.target,
            &s.texture,
            s.size,
            s.scale,
            &mut self.session,
            &mut s.renderer,
            &mut s.ui,
        )?;
        Ok(())
    }

    fn frame_counter(&mut self) -> Result<(), String> {
        // The frame counter as on a MacBook that has to shrink the picture.
        self.session.settings.ui.show_fps = true;
        self.session.fps = 118.0;
        self.session.pacing = Some(crate::pace::Report {
            goal: Goal {
                refresh: 1.0 / 120.0,
                sync: true,
                limit: FrameRate::Display,
            },
            frame: 1.0 / 120.0,
            work: [0.004, 0.0075],
            waited: 0.001,
            room: 1.0 / 120.0,
            size: 0.82,
            held_by: Some("graphics chip"),
        });
        self.capture("05a-frame-rate", InputDevice::Gamepad)?;
        self.session.settings.ui.show_fps = false;
        Ok(())
    }

    /// A fall, its replay and the way back up.
    fn crash(&mut self) -> Result<(), String> {
        // Crash: take the skier's balance and steadying hand away and pull hard on the stick.
        if let Some(sim) = self.session.ride.sim_mut() {
            sim.skier.tune.balance = [0.0; 2];
            sim.skier.tune.steady.side[1] = 0.0;
            sim.skier.tune.steady.fore[1] = 0.0;
            sim.skier.tune.steady.body = 0.0;
            sim.skier.tune.steady.skis[2] = 0.0;
            sim.skier.tune.steady.step[2] = 0.0;
            sim.skier.tune.steady.hold[1] = 0.0;
            sim.skier.tune.steady.brake = [0.0; 3];
            sim.skier.tune.steady.catch = [0.0; 4];
        }
        let mut crashed = self.session.last_snapshot.mode == SkierMode::Crashed;
        for f in 0..360 {
            if self.session.last_snapshot.mode == SkierMode::Crashed {
                crashed = true;
                break;
            }
            let inp = InputFrame::from_axes(
                if f % 40 < 20 { 1.0 } else { -1.0 },
                1.0,
                1.0,
                0.0,
                Buttons::default(),
            );
            self.ride(inp);
        }
        if !crashed {
            return Err("scripted crash step did not trigger a crash".into());
        }
        // Let the ragdoll tumble and settle, until the banner is up.
        self.glide(100);
        let crash_clip = self
            .session
            .replay_buffer
            .freeze_through(self.session.ride.snapshot());
        if !crash_clip
            .snapshots
            .iter()
            .any(|s| s.snapshot.mode != SkierMode::Crashed)
            || !crash_clip
                .snapshots
                .iter()
                .any(|s| s.snapshot.mode == SkierMode::Crashed)
            || !crash_clip
                .events
                .iter()
                .any(|e| matches!(e.event, SimEvent::Crash { .. }))
        {
            return Err("crash replay lost the approach, fall or impact event".into());
        }
        let balance = self.session.skier_tune.balance;
        let steady = self.session.skier_tune.steady;
        if let Some(sim) = self.session.ride.sim_mut() {
            sim.skier.tune.balance = balance;
            sim.skier.tune.steady = steady;
        }
        self.capture("06-crash", InputDevice::Gamepad)?;

        menus::replay_lead_in(&mut self.session, |e| matches!(e, SimEvent::Crash { .. }))?;
        self.capture("10e-fall", InputDevice::Gamepad)?;
        self.session.apply_command(UiCommand::ExitReplay);

        // Restart via InputFrame hold (must trigger SimEvent::Restart).
        if !self.hold_until_restart(36) {
            return Err("holding RESTART did not restart from crash".into());
        }
        assert_ne!(self.session.last_snapshot.mode, SkierMode::Crashed);
        self.glide(12);
        self.capture("07-restart", InputDevice::Gamepad)?;
        Ok(())
    }

    /// Setting the restart pin and returning to it.
    fn pin(&mut self) -> Result<(), String> {
        // Pin: press SET_PIN through InputFrame, ski briefly, and capture beacon + toast.
        self.step(held(Buttons::SET_PIN));
        let pin = self
            .session
            .ride
            .pin()
            .ok_or("pressing SET_PIN did not set pin")?;
        for _ in 0..24 {
            let inp = InputFrame::from_axes(0.2, 0.05, 0.15, 0.0, Buttons::default());
            self.ride(inp);
        }
        self.capture("08-pin", InputDevice::KeyboardMouse)?;

        // Return to pin: ski further downhill, hold RESTART to fill ring, then complete return.
        for _ in 0..60 {
            let inp = InputFrame::from_axes(-0.25, 0.1, 0.2, 0.0, Buttons::default());
            self.ride(inp);
        }
        // Hold halfway to verify ring fills cleanly, then complete return.
        for _ in 0..14 {
            self.ride(held(Buttons::RESTART));
        }
        assert!(self.session.segment.restart_hold_progress > 0.4);
        self.capture("09a-hold-ring", InputDevice::Gamepad)?;

        if !self.hold_until_restart(30) {
            return Err("holding RESTART did not return to pin".into());
        }
        let dist_to_pin = (self.session.last_snapshot.com.x - pin.x)
            .hypot(self.session.last_snapshot.com.z - pin.z);
        if dist_to_pin > 2.5 {
            return Err(format!("return landed {dist_to_pin:.2} m away from pin"));
        }
        self.glide(8);
        self.capture("09-return", InputDevice::Gamepad)?;
        Ok(())
    }

    fn replay_and_map(&mut self, movie: bool) -> Result<(), String> {
        // Replay: build a carving segment after returning to the pin so replay
        // captures multi-second motion and fresh recorded spray.
        for f in 0..95 {
            let phase = f as f64 / 28.0;
            let steer = (phase * 1.25).sin() * 0.42;
            let inp = InputFrame::from_axes(steer, 0.08, 0.28, 0.0, Buttons::default());
            self.ride(inp);
        }
        self.session.apply_command(UiCommand::EnterReplay);
        assert_eq!(self.session.screen, Screen::Replay);
        self.glide(55);
        self.capture("10-replay", InputDevice::Gamepad)?;
        if movie {
            let s = &mut self.stage;
            crate::clips::smoke::save(&s.gpu, &mut s.renderer, &mut self.session, FORMAT, &s.out)?;
        }
        self.session.apply_command(UiCommand::ExitReplay);
        assert_eq!(self.session.screen, Screen::Skiing);

        // Mountain map, opened from the pause menu.
        let pause = MenuActions {
            pause: true,
            ..Default::default()
        };
        self.press(pause);
        assert_eq!(self.session.screen, Screen::Pause);
        self.session.apply_command(UiCommand::EnterMountainMap);
        assert_eq!(self.session.screen, Screen::MountainMap);
        self.idle(10);
        self.capture("11-map", InputDevice::Gamepad)?;
        Ok(())
    }

    fn pause(&mut self) -> Result<(), String> {
        // Pause & Settings + Quit (show disconnected "No controller" status on Pause).
        self.session.set_controller(None, PadStyle::Xbox);
        self.session.apply_command(UiCommand::Back);
        assert_eq!(self.session.screen, Screen::Pause);
        self.session.apply_command(UiCommand::Resume);
        self.glide(4);
        self.press(MenuActions {
            pause: true,
            ..Default::default()
        });
        assert_eq!(self.session.screen, Screen::Pause);
        self.session.transition_t = 1.0;
        self.capture("12-pause", InputDevice::Gamepad)?;

        // The pin shortcut must leave the skier, the menu and the focus in place.
        let pin = self
            .session
            .ride
            .pin()
            .expect("the restart pin is still set");
        let tick = self.session.ride.snapshot().tick;
        let banner = self.session.status_banner.take();
        for (name, device, expected) in [
            ("12c-pin-removed", InputDevice::Gamepad, None),
            ("12d-pin-restored", InputDevice::KeyboardMouse, Some(pin)),
        ] {
            let actions = MenuActions {
                action_y: true,
                ..Default::default()
            };
            self.press(actions);
            assert_eq!(
                (self.session.screen, self.session.menus.pause_focus),
                (Screen::Pause, 0)
            );
            assert_eq!(self.session.ride.snapshot().tick, tick);
            assert_eq!(self.session.ride.pin(), expected);
            self.capture(name, device)?;
        }
        self.session.status_banner = banner;
        Ok(())
    }

    fn settings(&mut self) -> Result<(), String> {
        self.session.apply_command(UiCommand::OpenSettings);
        self.session.transition_t = 1.0;
        for tab in crate::options::OptionsTab::ALL {
            self.session.apply_command(UiCommand::SelectOptionsTab(tab));
            self.capture(
                &format!("13-settings-{}", tab.label().to_lowercase()),
                InputDevice::KeyboardMouse,
            )?;
        }
        self.session.apply_command(UiCommand::Back);
        self.session.apply_command(UiCommand::OpenControls);
        self.session.transition_t = 1.0;
        self.capture("13a-controls", InputDevice::Gamepad)?;
        self.session.apply_command(UiCommand::Back);
        Ok(())
    }

    fn wardrobe(&mut self) -> Result<(), String> {
        use crate::character::look::Part;
        use crate::game::wardrobe::{Dress, Row, Tab};
        self.session.apply_command(UiCommand::OpenWardrobe);
        let dress = |d| UiCommand::Dress(d);
        for (preset, tab, device) in [
            (
                crate::character::look::presets()
                    .iter()
                    .position(|p| p.name == "First Chair")
                    .ok_or("Missing First Chair")?,
                Tab::Looks,
                InputDevice::KeyboardMouse,
            ),
            (8, Tab::Body, InputDevice::Gamepad),
            (3, Tab::Part(Part::Headwear), InputDevice::Gamepad),
            (7, Tab::Part(Part::Jacket), InputDevice::KeyboardMouse),
            (9, Tab::Part(Part::Skis), InputDevice::KeyboardMouse),
        ] {
            self.session.apply_command(dress(Dress::Tab(Tab::Looks)));
            self.session
                .apply_command(dress(Dress::Set(Row::Preset(preset), 0)));
            self.session.apply_command(dress(Dress::Tab(tab)));
            self.idle(90);
            let name = format!("13b-skier-{}", tab.label().to_lowercase());
            // The first picture finds out where the free part of the window is.
            for _ in 0..2 {
                self.capture(&name, device)?;
                let none = MenuActions::default();
                self.session
                    .step_frame(0., InputFrame::default(), DVec2::ZERO, none);
            }
            if tab == Tab::Looks {
                self.session.apply_command(dress(Dress::Tab(Tab::Share)));
                self.capture("13j-share", device)?;
                self.session.apply_command(UiCommand::Back);
                assert_eq!(self.session.wardrobe.as_ref().unwrap().tab, Tab::Looks);
            }
        }
        let current = self.session.settings.look;
        self.session.apply_command(dress(Dress::Random));
        let roll = self.session.settings.look;
        self.session.apply_command(dress(Dress::Random));
        self.session.apply_command(dress(Dress::Previous));
        assert_eq!(self.session.settings.look, roll);
        self.session.apply_command(dress(Dress::Previous));
        assert_eq!(self.session.settings.look, current);
        self.session.apply_command(dress(Dress::Tab(Tab::Looks)));
        self.idle(60);
        for _ in 0..2 {
            self.capture("13c-history", InputDevice::Gamepad)?;
        }
        self.session.apply_command(UiCommand::Back);
        assert_eq!(self.session.screen, Screen::Pause);
        Ok(())
    }

    /// Leaves the game with the edge actions a keyboard and a pad send.
    fn quit(&mut self) -> Result<(), String> {
        // Navigate to Quit using the same edge actions as the keyboard and pad.
        for actions in [
            MenuActions {
                pause: true,
                ..Default::default()
            },
            MenuActions {
                up: true,
                ..Default::default()
            },
            MenuActions {
                confirm: true,
                ..Default::default()
            },
            // The dialog opens on Cancel.
            MenuActions {
                right: true,
                ..Default::default()
            },
        ] {
            self.press(actions);
        }
        self.capture("14-quit", InputDevice::Gamepad)?;
        self.press(MenuActions {
            confirm: true,
            ..Default::default()
        });
        if !self.session.quit_requested {
            return Err("quit command did not set quit_requested".into());
        }
        Ok(())
    }

    /// The mountain overview with every kind of drop, light and tab.
    fn overview(&mut self) -> Result<(), String> {
        self.session.set_controller(
            Some("DualSense Wireless Controller"),
            PadStyle::from_controller_name("DualSense Wireless Controller"),
        );
        self.session.apply_command(UiCommand::GoOverview);
        for (label, drop, tab, time, device, frames) in [
            (
                "comb",
                2,
                OverviewTab::GearAndLight,
                TimeOfDay::Alpenglow,
                InputDevice::KeyboardMouse,
                90,
            ),
            (
                "moving",
                4,
                OverviewTab::Conditions,
                TimeOfDay::LowSun,
                InputDevice::KeyboardMouse,
                6,
            ),
            (
                "flute",
                4,
                OverviewTab::Conditions,
                TimeOfDay::LowSun,
                InputDevice::KeyboardMouse,
                90,
            ),
            (
                "weather",
                4,
                OverviewTab::Conditions,
                TimeOfDay::Midday,
                InputDevice::Gamepad,
                60,
            ),
            (
                "freight-yard",
                7,
                OverviewTab::Conditions,
                TimeOfDay::Midday,
                InputDevice::KeyboardMouse,
                90,
            ),
            (
                "top-to-town",
                11,
                OverviewTab::Conditions,
                TimeOfDay::Midday,
                InputDevice::Gamepad,
                90,
            ),
            (
                "late",
                2,
                OverviewTab::GearAndLight,
                *TimeOfDay::ALL.last().unwrap(),
                InputDevice::Gamepad,
                90,
            ),
        ] {
            self.session.apply_command(UiCommand::SelectDrop(drop));
            self.session
                .apply_command(UiCommand::SelectOverviewTab(tab));
            self.session.apply_command(UiCommand::SelectTimeOfDay(time));
            // Show focus on skis here and on light in the evening shot.
            if tab == OverviewTab::GearAndLight && device == InputDevice::KeyboardMouse {
                self.session
                    .apply_command(UiCommand::SelectSki(SkiPreset::Powder));
            }
            for i in 0..frames {
                self.idle(1);
                if i + 2 >= frames {
                    self.capture(label, device)?;
                }
            }
            assert_eq!(self.session.screen, Screen::Overview);
        }
        Ok(())
    }
}

/// Exercise the same native recorder and playback entry points as the panel.
/// Compare the full serialized tick, including signs of zero and discrete events.
fn verify_mountain_recording(session: &mut GameSession) -> Result<(), String> {
    use firn_sim::{input::Buttons, sim::TICK, snapshot::SimEvent};
    session.start_recording()?;
    let mut ticks = Vec::new();
    let mut restarts = 0;
    for i in 0..1000 {
        let buttons = match i {
            10 => Buttons::POLE_PUSH,
            125 => Buttons::SET_PIN,
            250..850 => Buttons::RESTART,
            _ => Buttons::default(),
        };
        let steer = if i < 500 { 0.23 } else { -0.14 };
        let input = InputFrame::from_axes(steer, 0.1, 0.2, 0.0, buttons);
        session.step_frame(TICK, input, DVec2::ZERO, MenuActions::default());
        let tick = session.ride.snapshot();
        restarts += usize::from(tick.events.contains(&SimEvent::Restart));
        ticks.push(tick.clone());
    }
    if restarts != 1 {
        return Err(format!("expected one recorded restart, got {restarts}"));
    }
    let tape = session
        .ride
        .stop_recording()
        .ok_or("recording stopped early")?;
    let text = ron::to_string(&tape).map_err(|e| e.to_string())?;
    session.start_playback(ron::from_str(&text).map_err(|e| e.to_string())?)?;
    for expected in &ticks {
        if expected.tick % 100 == 0 {
            session.sync_settings_to_subsystems();
        }
        session.step_frame(
            TICK,
            InputFrame::default(),
            DVec2::ZERO,
            MenuActions::default(),
        );
        let actual = session.ride.snapshot();
        if ron::to_string(actual).map_err(|e| e.to_string())?
            != ron::to_string(expected).map_err(|e| e.to_string())?
        {
            return Err(format!(
                "mountain recording diverged at tick {}",
                expected.tick
            ));
        }
    }
    if session.ride.is_playing_back() {
        return Err("playback outlasted recorded ticks".into());
    }
    println!(
        "matched {} complete mountain snapshots after input RON round trip",
        ticks.len()
    );
    Ok(())
}
