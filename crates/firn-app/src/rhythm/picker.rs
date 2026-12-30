//! Title sub-menu. Input is exclusive, and a successful import starts the ride.
mod chooser;
mod link;
mod panel;

use super::{Rhythm, Soundtrack, solo, soundtrack::Choice};
use crate::{
    controls::{InputDevice, MenuActions},
    game::{GameSession, Screen, UiCommand},
    ui::theme::UiTheme,
};
use egui::Context;
use link::Link;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Row {
    Track(usize),
    Paste,
    Match,
    Browse,
    Back,
}

#[derive(Default)]
pub(super) struct Picker {
    focus: Option<Row>,
    text: String,
    error: Option<&'static str>,
    browse: bool,
    editing: bool,
}

impl Picker {
    pub(super) fn failed(&mut self, reason: &'static str) {
        self.error = Some(reason);
        if reason == link::MISSING {
            self.focus = Some(Row::Browse);
        }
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
        if !offline || game.screen != Screen::Title || !solo(game) {
            game.afterglow_open = false;
        }
        if !game.afterglow_open {
            self.picker = Picker::default();
        }
    }

    // A drop on Title takes the same path as a file selected in the dialog.
    pub(crate) fn drop_file(&mut self, game: &mut GameSession, file: std::path::PathBuf) {
        if game.screen == Screen::Title && !game.afterglow_open {
            game.apply_command(UiCommand::OpenAfterglow);
        }
        self.file(game, file);
    }

    fn choices(&self) -> [Option<&Choice>; 2] {
        self.soundtrack
            .as_ref()
            .map_or([None; 2], Soundtrack::choices)
    }

    fn rows(&self) -> impl Iterator<Item = Row> {
        self.choices()
            .into_iter()
            .flatten()
            .map(|c| Row::Track(c.credit.0))
            .chain([Row::Paste, Row::Match, Row::Browse, Row::Back])
    }

    fn activate(&mut self, game: &mut GameSession, row: Row) {
        if row == Row::Back {
            self.stop();
            self.picker = Default::default();
            game.apply_command(UiCommand::Back);
            return;
        }
        if self.loading.is_some() {
            return;
        }
        self.picker.focus = Some(row);
        self.picker.error = None;
        match row {
            Row::Track(slot) => {
                let track = self
                    .choices()
                    .into_iter()
                    .flatten()
                    .find(|t| t.credit.0 == slot)
                    .cloned();
                if let Some(track) = track {
                    self.import(game, Some(slot), move |cancel| track.load(cancel));
                }
            }
            Row::Paste => self
                .picker
                .paste(&crate::clipboard::paste().unwrap_or_default()),
            Row::Match => {
                if let Some(link) = Link::parse(&self.picker.text) {
                    self.picker.text = link.canonical();
                    self.import(game, None, move |cancel| link.load(cancel));
                } else {
                    self.picker.failed("Enter a link to one YouTube video.");
                }
            }
            Row::Browse => self.picker.browse = true,
            Row::Back => unreachable!(),
        }
    }

    pub(crate) fn picker_input(&mut self, game: &mut GameSession, a: MenuActions) {
        if !game.afterglow_open
            || game.note_open
            || game.confirm.is_some()
            || !solo(game)
            || game.screen != Screen::Title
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
                Ok(Some(file)) => self.file(game, file),
                Ok(None) => {}
                Err(reason) => self.picker.failed(reason),
            }
            return;
        }
        if !(a.up || a.down || a.left || a.right || a.confirm) {
            return;
        }
        let rows: Vec<_> = self.rows().collect();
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
                if let Some(row) =
                    self.picker
                        .panel(ctx, theme, game, device, choices, self.loading.is_some())
                    && visible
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
