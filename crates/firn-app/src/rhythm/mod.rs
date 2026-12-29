//! Afterglow. Only an explicit local file drop can supply a track.
//! Everything lives in the native window. No paths, music or scores enter
//! GameSession, multiplayer, settings, run files or the feedback log.
mod chart;
mod decode;
mod energy;
mod hud;
mod lights;
mod line;
mod show;
mod slope;
pub(crate) use slope::Slope;
pub(crate) use show::Show;
mod player;
#[cfg(test)]
mod study;

use crate::game::{GameSession, Screen};
use chart::Chart;
use line::Line;
use player::Player;
use std::{path::PathBuf, thread};
use winit::keyboard::KeyCode;

type Loaded = Result<(Line, Player), &'static str>;

#[derive(Default)]
pub(crate) struct Rhythm {
    loading: Option<thread::JoinHandle<Loaded>>,
    cancelled: bool,
    in_run: bool,
    song: Option<(Line, Player)>,
    quiet: bool,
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
        let job = thread::Builder::new()
            .name("firn-rhythm".into())
            .spawn(move || {
                let song = decode::open(&path)?;
                drop(path);
                let duration = song.frames.len() as f64 / f64::from(song.rate);
                let chart = Chart::read(&song);
                if chart.silent() {
                    return Err("This track is silent. Choose another.");
                }
                let line = Line::new(chart, duration);
                Ok((line, Player::start(song)?))
            });
        match job {
            Ok(job) => {
                self.cancelled = false;
                self.in_run = matches!(game.screen, Screen::Skiing | Screen::Pause);
                self.loading = Some(job);
            }
            Err(_) => message(game, "Couldn’t open music."),
        }
    }

    pub fn light(&self, game: &GameSession, show: &mut Show) {
        let paint = !self.quiet && live(game);
        show.frame(
            game,
            self.song.as_ref().filter(|_| paint).map(|(line, _)| line),
        );
    }

    pub fn suspend(&self) {
        if let Some((_, player)) = &self.song {
            player.set_volume(None);
        }
    }

    fn stop(&mut self) {
        self.cancelled = true;
        self.in_run = false;
        self.song = None;
    }

    pub fn key(&mut self, game: &mut GameSession, key: KeyCode) {
        if game.confirm.is_some() || game.photo.is_some() || game.note_open {
            return;
        }
        match key {
            KeyCode::KeyJ if self.song.is_some() || (self.loading.is_some() && !self.cancelled) => {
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
        } else if self.song.is_some() || self.loading.is_some() && !self.cancelled {
            self.in_run |= game.screen == Screen::Skiing;
        }
        if self.loading.as_ref().is_some_and(|job| job.is_finished())
            && let Some(job) = self.loading.take()
            && !self.cancelled
        {
            match job.join().unwrap_or(Err("Couldn’t read this track.")) {
                Ok(song) => self.song = Some(song),
                Err(reason) => message(game, reason),
            }
        }
        let Some((line, player)) = self.song.as_mut() else {
            return;
        };
        let playing = visible && live(game);
        player.set_volume(playing.then_some(game.settings.volumes.master));
        if !playing {
            return;
        }
        match player.time() {
            Ok(time) if time < line.duration => line.step(time, &game.last_snapshot),
            Ok(_) => {
                let summary = format!(
                    "Afterglow   ·   {} pts   ·   {} linked   ·   Best chain {}",
                    line.score, line.hits, line.best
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
        && game.photo.is_none()
        && !game.note_open
        && !game.ride.is_playing_back()
}
