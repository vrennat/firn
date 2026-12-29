//! What a player waits through from choosing a place until he skis there, frame by frame
//! as in play and without a window:
//! `LOAD=halfmoon,stormglass firn --capture load --size 3024x1964 --out dir`.
//!
//! Tells every frame that kept the game for longer than two refreshes at 120 Hz, writes
//! all of them to `load.csv`, and saves the first and the last picture of every screen.
use super::{Gpu, Renderer, read_pixels, save};
use crate::{
    controls::{InputDevice, MenuActions},
    game::{GameSession, Screen, UiCommand, places::places},
    settings::{TimeOfDay, UserSettings},
    ui::UiOverlay,
};
use firn_sim::input::InputFrame;
use std::{
    fmt::Write,
    path::Path,
    time::{Duration, Instant},
};

/// Seconds from one frame to the next.
const STEP: f64 = 1. / 120.;
/// What is worth telling, ms.
const LONG: f64 = 16.;

struct Play<'a> {
    gpu: &'a Gpu,
    out: &'a Path,
    texture: &'a wgpu::Texture,
    target: wgpu::TextureView,
    size: [u32; 2],
    renderer: Renderer,
    ui: UiOverlay,
    game: GameSession,
    /// The frames the chip still draws, as many as a window has pictures.
    sent: [Option<wgpu::SubmissionIndex>; 2],
    last: Instant,
    table: String,
    place: String,
}

impl Play<'_> {
    /// One frame as the window loop has it. Returns how long it took, ms.
    fn frame(&mut self) -> f64 {
        let next = self.last + Duration::from_secs_f64(STEP);
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
        let start = Instant::now();
        let dt = (start - self.last).as_secs_f64().min(0.1);
        self.last = start;
        let ms = |from: Instant| from.elapsed().as_secs_f64() * 1e3;
        let screen = self.game.screen;
        self.game.step_frame(
            dt,
            InputFrame::default(),
            Default::default(),
            MenuActions::default(),
        );
        let step = ms(start);
        let drawn = Instant::now();
        let bare = matches!(
            self.game.screen,
            Screen::Loading { .. } | Screen::Places | Screen::MountainMap
        );
        super::follow_session(&mut self.renderer.cfg, self.game.render_cfg);
        if self.game.take_camera_cut() {
            self.renderer.camera_cut();
        }
        if self.game.preparing {
            self.renderer
                .prepare_place(self.gpu, &mut self.game.ride, self.size);
        }
        if !bare {
            let snap = self.game.last_snapshot.clone();
            let view = self.game.view();
            let ride = &mut self.game.ride;
            (self.renderer).draw(self.gpu, &self.target, self.size, ride, &snap, view);
        }
        let draw = ms(drawn);
        let shown = Instant::now();
        let mouse = InputDevice::KeyboardMouse;
        (self.ui).draw_headless(self.gpu, &self.target, self.size, 2., &mut self.game, mouse);
        let ui = ms(shown);
        let all = ms(start);
        let [oldest, last] = &mut self.sent;
        let before = std::mem::replace(oldest, last.take());
        *last = Some(self.gpu.queue.submit([]));
        if let Some(index) = before {
            let wait = wgpu::PollType::Wait {
                submission_index: Some(index),
                timeout: None,
            };
            self.gpu.device.poll(wait).expect("a frame before");
        }
        let stages = if bare {
            [0.; 4]
        } else {
            self.renderer.stage_ms
        };
        let [skier, upload, encode, submit] = stages;
        let fill = if bare { 0. } else { self.renderer.fill_ms };
        let to = self.game.screen;
        let to = if to == screen {
            format!("{to:?}")
        } else {
            format!("{screen:?} to {to:?}")
        };
        let row = format!(
            "{},{to},{all:.1},{step:.1},{draw:.1},{skier:.1},{upload:.1},{fill:.1},{encode:.1},{submit:.1},{ui:.1}",
            self.place
        );
        if all > LONG {
            eprintln!("{row}");
        }
        _ = writeln!(self.table, "{row}");
        all
    }

    /// Goes on until the game shows `screen`, and then for some more frames.
    fn until(&mut self, screen: Screen, frames: usize) -> Result<(), String> {
        let start = Instant::now();
        self.frame();
        while self.game.screen != screen {
            self.frame();
            if start.elapsed() > Duration::from_secs(120) {
                return Err(format!("{screen:?} never came"));
            }
        }
        self.picture("first")?;
        for _ in 0..frames {
            self.frame();
        }
        self.picture("last")
    }

    fn picture(&mut self, which: &str) -> Result<(), String> {
        let name = format!("{} {:?} {which}.png", self.place, self.game.screen);
        let extent = self.texture.size();
        let pixels = read_pixels(self.gpu, self.texture, extent);
        save(&self.out.join(name.replace(' ', "-")), extent, &pixels)?;
        // The game does not wait for this.
        self.last = Instant::now();
        Ok(())
    }
}

pub(super) fn run(
    out: &Path,
    gpu: &Gpu,
    texture: &wgpu::Texture,
    mut renderer: Renderer,
) -> Result<(), String> {
    let list = std::env::var("LOAD").map_err(|_| "LOAD names places")?;
    let extent = texture.size();
    let mut game = GameSession::new_async(UserSettings::default());
    game.settings.progress.mode = crate::progression::Mode::AllAccess;
    renderer.in_play();
    let columns = "place,screen,all,step,draw,skier,upload,clip,encode,submit,ui";
    let mut play = Play {
        gpu,
        out,
        texture,
        target: texture.create_view(&Default::default()),
        size: [extent.width, extent.height],
        renderer,
        ui: UiOverlay::new_headless(gpu, texture.format()),
        game,
        sent: [None, None],
        last: Instant::now(),
        table: format!("{columns}\n"),
        place: "start".into(),
    };
    eprintln!("{columns}");
    play.until(Screen::Title, 60)?;
    for id in list.split(',') {
        let place = places().iter().position(|p| p.id == id);
        let place = place.ok_or(format!("no place {id}"))?;
        play.place = id.into();
        play.game.apply_command(UiCommand::GoPlaces);
        play.until(Screen::Places, 30)?;
        play.game.apply_command(UiCommand::SelectPlace(place));
        play.game.apply_command(UiCommand::ChoosePlace);
        play.until(Screen::Overview, 120)?;
        play.game.apply_command(UiCommand::DropIn);
        play.until(Screen::Skiing, 240)?;
        // The same place once more, and a drop that nothing has been prepared for.
        play.place = format!("{id} again");
        play.game.apply_command(UiCommand::RestartRun);
        play.until(Screen::Skiing, 60)?;
        play.game.apply_command(UiCommand::GoOverview);
        play.until(Screen::Overview, 60)?;
        play.place = format!("{id} other drop");
        play.game.apply_command(UiCommand::SelectDrop(1));
        play.until(Screen::Overview, 120)?;
        play.place = format!("{id} other hour");
        let hour = match play.game.settings.time_of_day {
            TimeOfDay::Midday => TimeOfDay::LowSun,
            _ => TimeOfDay::Midday,
        };
        play.game.apply_command(UiCommand::SelectTimeOfDay(hour));
        play.until(Screen::Overview, 120)?;
        play.game.apply_command(UiCommand::QuitToTitle);
    }
    std::fs::write(out.join("load.csv"), play.table).map_err(|e| e.to_string())
}
