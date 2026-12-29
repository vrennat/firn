//! Afterglow. A drop or an explicit solo launch supplies a local track.
//! Music and its chart belong to the native window. Only transient status
//! messages (including the final score) go to the ordinary game session.
mod assist;
mod chart;
mod decode;
mod energy;
mod fork;
mod hud;
mod lights;
mod line;
mod player;
mod playlist;
mod pulse;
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
use stage::Stage;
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
    soundtrack: Option<Soundtrack>,
    listening: bool,
    loading: Option<thread::JoinHandle<Loaded>>,
    cancel: Cancel,
    launch: bool,
    in_run: bool,
    song: Option<(Line, Player)>,
    quiet: bool,
    stage: Option<Box<Stage>>,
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
        let generate = game.screen == Screen::Title || self.stage.is_some();
        self.cancel = Cancel::default();
        let cancel = self.cancel.clone();
        let job = thread::Builder::new()
            .name("firn-rhythm".into())
            .spawn(move || {
                let song = decode::load(&path, &cancel)?;
                drop(path);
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
                self.loading = Some(job);
            }
            Err(_) => message(game, "Couldn’t open music."),
        }
    }

    pub fn stage(&self, game: &GameSession) -> Option<&Stage> {
        self.stage.as_deref().filter(|_| {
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
        if self.stage.is_none() || !live(game) {
            return false;
        }
        self.input = input;
        if pause {
            game.apply_command(crate::game::UiCommand::Pause);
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
        game: &GameSession,
        renderer: &mut crate::render::Renderer,
        gpu: &crate::render::Gpu,
        target: &wgpu::TextureView,
        size: [u32; 2],
    ) -> bool {
        let active = self.stage(game).is_some();
        if !active && self.was_on_stage {
            renderer.camera_cut();
            renderer.new_skier();
            renderer.particles.clear();
        }
        self.was_on_stage = active;
        if active && let Some(stage) = &mut self.stage {
            stage.draw(game, renderer, gpu, target, size);
        }
        active
    }

    pub fn light(&self, game: &GameSession, show: &mut Show) {
        if let Some(stage) = self.stage(game)
            && let Some((line, _)) = &self.song
        {
            show.stage(stage, line, self.quiet || game.settings.reduced_motion);
            return;
        }
        let paint = !self.quiet && live(game);
        show.frame(
            game,
            self.song.as_ref().filter(|_| paint).map(|(line, _)| line),
        );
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
        self.stage = None;
        self.input = InputFrame::default();
    }

    pub fn key(&mut self, game: &mut GameSession, key: KeyCode) {
        if game.confirm.is_some() || game.photo.is_some() || game.note_open {
            return;
        }
        match key {
            KeyCode::KeyJ
                if self.song.is_some() || (self.loading.is_some() && !self.cancel.stopped()) =>
            {
                self.stop();
                message(game, "Music off");
            }
            KeyCode::KeyG if self.song.is_some() => {
                if game.settings.reduced_motion {
                    message(game, "Reduced motion keeps the lights off.");
                } else {
                    self.quiet = !self.quiet;
                    message(
                        game,
                        if self.quiet {
                            "Lights off"
                        } else {
                            "Lights on"
                        },
                    );
                }
            }
            _ => {}
        }
    }

    pub fn frame(&mut self, game: &mut GameSession, visible: bool, offline: bool) {
        // Leaving a run also cancels an import still decoding, even if
        // not a single audio callback has been delivered yet.
        if !offline || !solo(game) || self.in_run && game.screen == Screen::Title {
            self.stop();
        } else if self.song.is_some() || self.loading.is_some() && !self.cancel.stopped() {
            self.in_run |= game.screen == Screen::Skiing;
        }
        if self.loading.as_ref().is_some_and(|job| job.is_finished())
            && let Some(job) = self.loading.take()
            && !self.cancel.stopped()
        {
            let launch = std::mem::take(&mut self.launch);
            match job.join().unwrap_or(Err("Couldn’t read this track.")) {
                Ok((line, player, stage)) => {
                    self.song = Some((line, player));
                    self.stage = stage;
                    self.input = InputFrame::default();
                    if launch && game.screen == Screen::Title {
                        game.begin_drop_in();
                    }
                }
                Err(reason) => message(game, reason),
            }
        }
        let Some((line, player)) = self.song.as_mut() else {
            return;
        };
        let playing = visible && live(game);
        player.set_volume(playing.then_some(game.settings.volumes.master));
        if !playing {
            if let Some(stage) = &mut self.stage {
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
