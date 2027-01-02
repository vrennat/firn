//! Title sub-menu. Input is exclusive, and a successful import starts the ride.
mod chooser;
mod link;
mod panel;

use super::recent::Track;
use super::{Rhythm, Soundtrack, decode, message, solo, soundtrack::Choice};
use crate::{
    controls::{InputDevice, MenuActions},
    game::{Encore, GameSession, Screen, UiCommand},
    ui::theme::UiTheme,
};
use egui::Context;
use link::Link;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Row {
    Playlist,
    Track(usize),
    History,
    Recent(usize),
    /// The playlist button on the row of a song.
    ListTrack(usize),
    ListRecent(usize),
    ListFiles,
    ListClear,
    Clear,
    Paste,
    Match,
    Browse,
    Back,
}

impl Row {
    fn list(self) -> Option<Self> {
        match self {
            Self::Track(slot) => Some(Self::ListTrack(slot)),
            Self::Recent(i) => Some(Self::ListRecent(i)),
            Self::Browse => Some(Self::ListFiles),
            Self::Playlist => Some(Self::ListClear),
            _ => None,
        }
    }

    /// The row that lights up for this button.
    fn song(self) -> Self {
        match self {
            Self::ListTrack(slot) => Self::Track(slot),
            Self::ListRecent(i) => Self::Recent(i),
            Self::ListFiles => Self::Browse,
            Self::ListClear => Self::Playlist,
            row => row,
        }
    }
}

#[derive(Default)]
pub(super) struct Picker {
    focus: Option<Row>,
    text: String,
    error: Option<&'static str>,
    browse: bool,
    /// The chosen files go on the playlist.
    adding: bool,
    recent: bool,
    editing: bool,
}

/// Where a song can be chosen: on the title screen and once one has ended.
fn at_menu(game: &GameSession) -> bool {
    game.screen == Screen::Title || game.screen == Screen::Pause && game.results.is_some()
}

impl From<&Choice> for Track {
    fn from(choice: &Choice) -> Self {
        let (slot, title, artist) = choice.credit.clone();
        Self::Installed {
            slot,
            title,
            artist,
        }
    }
}

impl Picker {
    pub(super) fn failed(&mut self, reason: &'static str) {
        self.error = Some(reason);
        if reason == link::MISSING {
            self.focus = Some(Row::Browse);
        }
    }

    fn matching_video(&self) -> Option<String> {
        if self.error != Some(link::MISSING) {
            return None;
        }
        Link::parse(&self.text).map(|link| link.id().to_owned())
    }

    fn paste(&mut self, value: &str) {
        if let Some(link) = Link::parse(value) {
            self.text = link.canonical();
            self.error = None;
            self.focus = Some(Row::Match);
        } else {
            self.text.clear();
            self.focus = Some(Row::Paste);
            self.failed("Paste a link to one YouTube video.");
        }
    }
}

impl Rhythm {
    pub(super) fn sync_picker(&mut self, game: &mut GameSession, offline: bool) {
        if !offline || !at_menu(game) || !solo(game) {
            game.afterglow_open = false;
        }
        if !game.afterglow_open {
            self.picker = Picker::default();
        }
    }

    /// Files dropped together arrive one by one, so the next frame decides.
    pub(crate) fn drop_file(&mut self, file: PathBuf) {
        self.dropped.push(file);
    }

    /// One file is ridden at once, as if chosen in the dialog. Several go on
    /// the playlist.
    pub(super) fn take_dropped(&mut self, game: &mut GameSession) {
        let mut files = std::mem::take(&mut self.dropped);
        if files.is_empty() {
            return;
        }
        if let Some(results) = &mut game.results {
            results.countdown = None;
        }
        if solo(game)
            && !game.afterglow_open
            && (game.screen == Screen::Title || files.len() > 1 && at_menu(game))
        {
            game.apply_command(UiCommand::OpenAfterglow);
        }
        if files.len() == 1 {
            self.file(game, files.remove(0));
        } else if solo(game) {
            self.add_files(game, files);
        } else {
            message(game, "Drop music on the title screen or in solo skiing.");
        }
    }

    fn add_files(&mut self, game: &mut GameSession, files: Vec<PathBuf>) {
        let count = self.queue.len();
        let any = files.iter().any(|file| decode::accepts(file));
        for path in files.into_iter().filter(|file| decode::accepts(file)) {
            let track = Track::File { path, video: None };
            if !self.queue.iter().any(|t| t.same(&track)) {
                self.queue.push(track);
            }
        }
        self.offer_next(game);
        if game.afterglow_open {
            self.picker.recent = false;
            self.picker.error = (!any).then_some(decode::INVALID);
            if any {
                self.picker.focus = Some(Row::Playlist);
            }
        } else if any {
            let added = self.queue.len() - count;
            message(game, format!("Added to your playlist: {added}"));
        } else {
            message(game, decode::INVALID);
        }
    }

    fn choices(&self) -> [Option<&Choice>; 2] {
        self.soundtrack
            .as_ref()
            .map_or([None; 2], Soundtrack::choices)
    }

    fn rows(&self) -> Vec<Row> {
        if self.picker.recent {
            return (0..self.history.tracks.len())
                .map(Row::Recent)
                .chain((!self.history.tracks.is_empty()).then_some(Row::Clear))
                .chain([Row::Back])
                .collect();
        }
        let tracks = self.choices().into_iter().flatten();
        (!self.queue.is_empty())
            .then_some(Row::Playlist)
            .into_iter()
            .chain(tracks.map(|c| Row::Track(c.credit.0)))
            .chain([Row::Browse, Row::Paste, Row::Match, Row::Back, Row::History])
            .collect()
    }

    fn play_installed(
        &mut self,
        game: &mut GameSession,
        slot: usize,
        expected: Option<(String, String)>,
    ) {
        let track = self
            .choices()
            .into_iter()
            .flatten()
            .find(|t| {
                t.credit.0 == slot
                    && expected
                        .as_ref()
                        .is_none_or(|(title, artist)| &t.credit.1 == title && &t.credit.2 == artist)
            })
            .cloned();
        let Some(track) = track else {
            self.picker.failed("This track is no longer installed.");
            return;
        };
        self.import(game, Some(slot), move |cancel| {
            let (_, title, artist) = track.credit.clone();
            let song = track.load(cancel)?;
            Ok((
                song,
                Track::Installed {
                    slot,
                    title,
                    artist,
                },
            ))
        });
    }

    fn ride_track(&mut self, game: &mut GameSession, track: Track) {
        match track {
            Track::File { path, .. } => self.file(game, path),
            Track::Installed {
                slot,
                title,
                artist,
            } => self.play_installed(game, slot, Some((title, artist))),
        }
    }

    /// The first of the playlist. Without one, the song after this: first
    /// the installed ones, then the history.
    pub(super) fn next_track(&self) -> Option<Track> {
        if let Some(track) = self.queue.first() {
            return Some(track.clone());
        }
        let choices = self.choices().into_iter().flatten();
        let mut tracks: Vec<Track> = choices.map(Track::from).collect();
        for track in &self.history.tracks {
            if !tracks.contains(track) {
                tracks.push(track.clone());
            }
        }
        let current = self.track.as_ref()?;
        let at = tracks.iter().position(|t| t.same(current))?;
        tracks.rotate_left(at);
        tracks.into_iter().nth(1)
    }

    /// Keeps the finish screen right when the playlist has changed.
    pub(super) fn offer_next(&self, game: &mut GameSession) {
        if let Some(results) = &mut game.results {
            results.next = self.next_track().map(|t| t.label().0.to_owned());
        }
    }

    /// Adds the song to the end of the playlist, or takes it off.
    fn toggle(&mut self, game: &mut GameSession, track: Option<Track>) {
        let Some(track) = track else {
            return;
        };
        let count = self.queue.len();
        self.queue.retain(|t| !t.same(&track));
        if self.queue.len() == count {
            self.queue.push(track);
        }
        self.offer_next(game);
    }

    pub(super) fn encore(&mut self, game: &mut GameSession, encore: Encore) {
        if self.loading.is_some() {
            return;
        }
        let track = match encore {
            Encore::Next => self.next_track(),
            Encore::Again => self.track.clone(),
        };
        if let Some(track) = track {
            // A song that will not load must not hold up the rest.
            if encore == Encore::Next {
                self.queue.retain(|t| !t.same(&track));
            }
            self.ride_track(game, track);
        }
    }

    fn activate(&mut self, game: &mut GameSession, row: Row) {
        if row == Row::Back && self.picker.recent && self.loading.is_none() {
            self.picker.recent = false;
            self.picker.error = None;
            self.picker.focus = Some(Row::History);
            return;
        }
        if row == Row::Back {
            if game.results.is_some() {
                self.cancel.stop();
                self.launch = false;
            } else {
                self.stop();
            }
            self.picker = Default::default();
            game.apply_command(UiCommand::Back);
            return;
        }
        if self.loading.is_some() {
            return;
        }
        self.picker.focus = Some(row.song());
        if row != Row::Browse {
            self.picker.error = None;
        }
        match row {
            Row::Playlist => self.encore(game, Encore::Next),
            Row::Track(slot) => self.play_installed(game, slot, None),
            Row::Paste => self
                .picker
                .paste(&crate::clipboard::paste().unwrap_or_default()),
            Row::Match => {
                if let Some(link) = Link::parse(&self.picker.text) {
                    self.picker.text = link.canonical();
                    let video = Some(link.id().to_owned());
                    let paired = self.history.paired(link.id());
                    self.import(game, None, move |cancel| {
                        let (song, path) = if let Some(path) = paired {
                            let song =
                                super::decode::load(&path, cancel).map_err(|_| link::MISSING)?;
                            (song, path)
                        } else {
                            link.load(cancel)?
                        };
                        Ok((song, Track::File { path, video }))
                    });
                } else {
                    self.picker.failed("Enter a link to one YouTube video.");
                }
            }
            Row::History => {
                self.picker.recent = true;
                self.picker.focus = Some(if self.history.tracks.is_empty() {
                    Row::Back
                } else {
                    Row::Recent(0)
                });
            }
            Row::Recent(i) => {
                if let Some(track) = self.history.tracks.get(i).cloned() {
                    self.ride_track(game, track);
                }
            }
            Row::ListTrack(slot) => {
                let [a, b] = self.choices();
                let track = a.into_iter().chain(b).find(|c| c.credit.0 == slot);
                let track = track.map(Track::from);
                self.toggle(game, track);
            }
            Row::ListRecent(i) => {
                let track = self.history.tracks.get(i).cloned();
                self.toggle(game, track);
            }
            Row::Clear => {
                self.history.clear();
                // Their rows are gone, and with them the way to take them off.
                self.queue.retain(|t| matches!(t, Track::Installed { .. }));
                self.offer_next(game);
                self.picker = Picker::default();
            }
            Row::Browse | Row::ListFiles => {
                self.picker.browse = true;
                self.picker.adding = row == Row::ListFiles;
            }
            Row::ListClear => {
                self.queue.clear();
                self.picker.focus = None;
                self.offer_next(game);
            }
            Row::Back => unreachable!(),
        }
    }

    pub(crate) fn picker_input(&mut self, game: &mut GameSession, a: MenuActions) {
        if !game.afterglow_open
            || game.note_open
            || game.confirm.is_some()
            || !solo(game)
            || !at_menu(game)
        {
            return;
        }
        if a.back {
            self.activate(game, Row::Back);
            return;
        }
        if self.loading.is_some() {
            return;
        }
        if std::mem::take(&mut self.picker.browse) {
            match chooser::choose() {
                Ok(files) if files.is_empty() => {}
                Ok(files) if self.picker.adding => self.add_files(game, files),
                Ok(mut files) => {
                    let video = self.picker.matching_video();
                    let file = files.remove(0);
                    if !files.is_empty() {
                        self.add_files(game, files);
                    }
                    self.local_track(game, file, video);
                }
                Err(reason) => self.picker.failed(reason),
            }
            return;
        }
        let rows = self.rows();
        if a.action_y {
            let row = self.picker.focus.unwrap_or(rows[0]);
            if let Some(list) = row.list() {
                self.activate(game, list);
            }
            return;
        }
        if !(a.up || a.down || a.left || a.right || a.confirm) {
            return;
        }
        let count = rows.len();
        let i = rows
            .iter()
            .position(|&row| self.picker.focus == Some(row))
            .unwrap_or(0);
        let next = if a.up || a.left {
            (i + count - 1) % count
        } else if a.down || a.right {
            (i + 1) % count
        } else {
            i
        };
        let row = rows[next];
        if i != next {
            self.picker.focus = Some(row);
        } else if a.confirm {
            self.activate(game, row);
        }
    }

    pub(crate) fn paint_windowed(
        &mut self,
        ctx: &Context,
        theme: &UiTheme,
        game: &mut GameSession,
        device: InputDevice,
        visible: bool,
        offline: bool,
    ) {
        if game.afterglow_open {
            if offline && !game.note_open && game.confirm.is_none() && solo(game) {
                let choices = self
                    .soundtrack
                    .as_ref()
                    .map_or([None; 2], Soundtrack::choices);
                if let Some(row) = self.picker.panel(
                    ctx,
                    theme,
                    game,
                    device,
                    choices,
                    &self.history.tracks,
                    &self.queue,
                    &self.bests,
                    self.loading.is_some(),
                ) && visible
                {
                    self.activate(game, row);
                }
            }
            return;
        }
        if game.screen != Screen::Title || self.afterglow_active() {
            self.paint(ctx, theme, game);
        }
        if visible {
            self.paint_soundtrack(ctx, theme, game, device, 0.);
        }
    }
}

#[cfg(test)]
mod tests;
