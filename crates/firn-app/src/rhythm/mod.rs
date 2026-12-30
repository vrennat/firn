//! Afterglow. Choose an installed track, drop a file or launch directly.
//! Music and its chart belong to the native window. Pause lends the ridge
//! to the session so its cameras can visit the same skier and snow.
mod assist;
mod chart;
mod decode;
mod energy;
mod fork;
mod hud;
mod lights;
mod line;
mod picker;
mod player;
mod playlist;
mod pulse;
mod recording;
mod show;
mod slalom;
mod slope;
mod soundcheck;
mod soundtrack;
mod stage;
#[cfg(test)]
mod study;

use crate::game::{GameSession, Screen};
use chart::Chart;
use firn_sim::input::InputFrame;
use line::Line;
use player::Player;
pub(crate) use show::Show;
pub(crate) use slope::Slope;
pub(crate) use soundtrack::Soundtrack;
pub(crate) use stage::Stage;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};
use winit::keyboard::KeyCode;

type Loaded = Result<(Line, Player, Option<Box<Stage>>), &'static str>;

struct Import {
    task: thread::JoinHandle<Loaded>,
    slot: Option<usize>,
}

// The importer owns its file, analysis and device setup. Keep its handle
// until it finishes so cancelling never lets two imports run at once.
#[derive(Default, Clone)]
struct Cancel(Arc<AtomicBool>);

impl Cancel {
    fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    fn stopped(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    fn check(&self) -> Result<(), &'static str> {
        if self.stopped() {
            Err("Music off")
        } else {
            Ok(())
        }
    }
}

#[derive(Default)]
pub(crate) struct Rhythm {
    picker: picker::Picker,
    soundtrack: Option<Soundtrack>,
    listening: bool,
    loading: Option<Import>,
    installed: Option<usize>,
    cancel: Cancel,
    launch: bool,
    in_run: bool,
    song: Option<(Line, Player)>,
    stage: Option<Box<Stage>>,
    mountain: Option<(u64, recording::Exposures)>,
    input: InputFrame,
    was_on_stage: bool,
}

fn solo(game: &GameSession) -> bool {
    game.company.is_none()
        && game.expedition.is_none()
        && !matches!(game.screen, Screen::Together | Screen::Expedition)
}

fn message(game: &mut GameSession, text: impl Into<String>) {
    game.status_banner = Some((text.into(), 3.5));
}

impl Rhythm {
    pub fn start(&mut self, game: &mut GameSession, path: PathBuf) {
        self.file(game, path);
        self.launch = self.loading.is_some() && !self.cancel.stopped();
    }

    pub fn starting(&self) -> bool {
        self.launch
    }

    pub fn file(&mut self, game: &mut GameSession, path: PathBuf) {
        self.import(game, None, move |cancel| decode::load(&path, cancel));
    }

    fn import(
        &mut self,
        game: &mut GameSession,
        slot: Option<usize>,
        load: impl FnOnce(&Cancel) -> Result<decode::Song, &'static str> + Send + 'static,
    ) {
        if self.loading.is_some()
            || game.note_open
            || game.confirm.is_some()
            || game.photo.is_some()
        {
            return;
        }
        if !solo(game)
            || !matches!(
                game.screen,
                Screen::Title | Screen::Overview | Screen::Pause | Screen::Skiing
            )
        {
            message(game, "Drop music on the title screen or in solo skiing.");
            return;
        }
        // One bounded import at a time. A bad replacement leaves the
        // playing track alone. Even device setup stays off the game thread.
        let generate =
            game.screen == Screen::Title || self.stage.is_some() || game.paused_ridge.is_some();
        self.cancel = Cancel::default();
        let cancel = self.cancel.clone();
        let job = thread::Builder::new()
            .name("firn-rhythm".into())
            .spawn(move || {
                let song = load(&cancel)?;
                let duration = song.frames.len() as f64 / f64::from(song.rate);
                let chart = Chart::analyse(&song, &cancel)?;
                cancel.check()?;
                if chart.silent() {
                    return Err("This track is silent. Choose another.");
                }
                let (line, stage) = if generate {
                    let (stage, line) = Stage::course(chart, duration);
                    (line, Some(Box::new(stage)))
                } else {
                    (Line::new(chart, duration), None)
                };
                cancel.check()?;
                let level = soundcheck::volume(&song, &cancel)?;
                cancel.check()?;
                Ok((line, Player::start(song, level)?, stage))
            });
        match job {
            Ok(job) => {
                self.suspend_soundtrack();
                self.in_run = matches!(game.screen, Screen::Skiing | Screen::Pause);
                self.loading = Some(Import { task: job, slot });
                self.launch = game.afterglow_open;
            }
            Err(_) if game.afterglow_open => self.picker.failed("Couldn’t open music."),
            Err(_) => message(game, "Couldn’t open music."),
        }
    }

    pub fn stage<'a>(&'a self, game: &'a GameSession) -> Option<&'a Stage> {
        self.stage
            .as_deref()
            .or(game.paused_ridge.as_deref())
            .filter(|_| {
                game.photo.is_none()
                    && !game.ride.is_playing_back()
                    && (game.screen == Screen::Pause || game.wants_active_haptics())
            })
    }

    /// The original skier stays at the drop. The pause menu still belongs
    /// to the session, including controller loss and focus transitions.
    pub fn drive(
        &mut self,
        game: &mut GameSession,
        input: InputFrame,
        pause: bool,
        dt: f64,
    ) -> bool {
        self.park(game);
        if self.stage.is_none() || !live(game) {
            return false;
        }
        self.input = input;
        if pause {
            game.apply_command(crate::game::UiCommand::Pause);
            self.park(game);
        }
        if let Some((_, ttl)) = &mut game.status_banner {
            *ttl -= dt as f32;
            if *ttl <= 0. {
                game.status_banner = None;
            }
        }
        true
    }

    pub fn draw(
        &mut self,
        game: &mut GameSession,
        renderer: &mut crate::render::Renderer,
        gpu: &crate::render::Gpu,
        target: &wgpu::TextureView,
        size: [u32; 2],
    ) -> bool {
        // The shared scene path handles the shutter, replay snow and clip
        // target. Keep the live pose and spray intact on entering Photo.
        if matches!(game.ride.hill, crate::ride::Hill::Descent(_)) {
            renderer.others.clear();
            return false;
        }
        let active = self.stage(game).is_some();
        if !active && self.was_on_stage {
            renderer.camera_cut();
            renderer.new_skier();
            renderer.particles.clear();
        }
        self.was_on_stage = active;
        if active {
            if let Some(stage) = &mut self.stage {
                stage.draw(game, renderer, gpu, target, size);
            } else if let Some(mut stage) = game.paused_ridge.take() {
                stage.draw(game, renderer, gpu, target, size);
                game.paused_ridge = Some(stage);
            }
        }
        active
    }

    pub fn light(&mut self, game: &GameSession, show: &mut Show) {
        if let Some(stage) = &game.paused_ridge
            && matches!(game.ride.hill, crate::ride::Hill::Descent(_))
        {
            show.review(game, &stage.recording);
            return;
        }
        let line = self.song.as_ref().map(|(line, _)| line);
        if let Some(stage) = self.stage(game)
            && let Some(line) = line
        {
            show.stage(stage, line, game.settings.reduced_motion);
            return;
        }
        if self.stage.is_none()
            && game.paused_ridge.is_none()
            && let Some(line) = line
        {
            let start = game.ride.start().0;
            if self.mountain.as_ref().is_none_or(|(id, _)| *id != start) {
                let duration = crate::replay::ReplayConfig::default().duration_s;
                self.mountain = Some((start, recording::Exposures::new(duration)));
            }
            show.mountain(game, line, &mut self.mountain.as_mut().unwrap().1);
        } else {
            show.frame(game, None);
        }
    }

    pub fn suspend(&self) {
        self.suspend_soundtrack();
        if let Some((_, player)) = &self.song {
            player.set_volume(None);
        }
    }

    fn stop(&mut self) {
        self.cancel.stop();
        self.in_run = false;
        self.launch = false;
        self.song = None;
        self.installed = None;
        self.stage = None;
        self.mountain = None;
        self.input = InputFrame::default();
    }

    pub fn key(&mut self, game: &mut GameSession, key: KeyCode) {
        if game.afterglow_open
            || game.confirm.is_some()
            || game.photo.is_some()
            || game.note_open
            || game.playback.exporting()
        {
            return;
        }
        match key {
            KeyCode::KeyJ
                if self.song.is_some() || (self.loading.is_some() && !self.cancel.stopped()) =>
            {
                // J can leave a ridge from replay too. Return the parked
                // mountain before dropping the recording that owns it.
                if game.screen == Screen::Replay && game.paused_ridge.is_some() {
                    game.apply_command(crate::game::UiCommand::ExitReplay);
                }
                self.stop();
                game.paused_ridge = None;
                message(game, "Music off");
            }
            _ => {}
        }
    }

    pub fn frame(&mut self, game: &mut GameSession, visible: bool, offline: bool) {
        self.sync_picker(game, offline);
        self.park(game);
        // Leaving a run also cancels an import still decoding, even if
        // not a single audio callback has been delivered yet.
        if !offline || !solo(game) || self.in_run && game.screen == Screen::Title {
            game.end_ridge_capture();
            self.stop();
            game.paused_ridge = None;
        } else if self.song.is_some() || self.loading.is_some() && !self.cancel.stopped() {
            self.in_run |= game.screen == Screen::Skiing;
        }
        // A replacement may finish while a camera still owns the old ridge.
        if game.photo.is_none()
            && !game.note_open
            && (!game.afterglow_open || visible)
            && game.screen != Screen::Replay
            && self
                .loading
                .as_ref()
                .is_some_and(|job| job.task.is_finished())
            && let Some(Import { task, slot }) = self.loading.take()
            && !self.cancel.stopped()
        {
            let launch = std::mem::take(&mut self.launch);
            match task.join().unwrap_or(Err("Couldn’t read this track.")) {
                Ok((line, player, stage)) => {
                    self.song = Some((line, player));
                    self.installed = slot;
                    self.stage = stage;
                    self.mountain = None;
                    self.park(game);
                    self.input = InputFrame::default();
                    if launch && game.screen == Screen::Title {
                        self.picker = Default::default();
                        game.afterglow_open = false;
                        game.begin_drop_in();
                    }
                }
                Err(reason) if game.afterglow_open => self.picker.failed(reason),
                Err(reason) => message(game, reason),
            }
        }
        let Some((line, player)) = self.song.as_mut() else {
            return;
        };
        let playing = visible && live(game);
        // Some(0) keeps the ridge in time when muted. None pauses the song.
        player.set_volume(playing.then_some(game.settings.volumes.music_gain()));
        if !playing {
            if let Some(stage) = self.stage.as_mut().or(game.paused_ridge.as_mut()) {
                stage.clear_pulse();
            }
            return;
        }
        match player.time() {
            Ok(time) if time < line.duration => {
                if let Some(stage) = &mut self.stage {
                    let was_down = stage.snap.mode == firn_sim::snapshot::SkierMode::Crashed;
                    stage.advance(line, time, self.input, game.settings.reduced_motion);
                    if !was_down && stage.snap.mode == firn_sim::snapshot::SkierMode::Crashed {
                        player.bail();
                    }
                } else {
                    line.step(time, &game.last_snapshot);
                }
            }
            Ok(_) => {
                let result = if line.gates_total != 0 {
                    format!("{}/{} posts", line.gates_hit, line.gates_total)
                } else {
                    format!("{} linked", line.hits)
                };
                let summary = format!(
                    "Afterglow   ·   {} pts   ·   {result}   ·   Best chain {}",
                    line.score, line.best
                );
                self.stop();
                message(game, summary);
            }
            Err(reason) => {
                self.stop();
                message(game, reason);
            }
        }
    }
}

fn live(game: &GameSession) -> bool {
    game.wants_active_haptics()
        && game.confirm.is_none()
        && game.photo.is_none()
        && !game.note_open
        && !game.ride.is_playing_back()
}
