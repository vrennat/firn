//! Title-only actions. Keep the main menu's focus on Drop in and leave the
//! Soundtrack transport separate from the choice of ridge.
use super::{Rhythm, Soundtrack, message, playlist, solo, soundtrack::Choice};
use crate::{
    controls::{InputDevice, MenuActions},
    game::{GameSession, Screen},
    ui::{
        prompts::{PromptGlyph, paint_badge},
        theme::{UiTheme, paint_italic_wordmark},
    },
};
use egui::{Align2, Context, FontId, Rect, vec2};

impl Rhythm {
    fn selected(&self) -> Option<usize> {
        match &self.loading {
            Some(job) => job.slot,
            None => self.installed,
        }
    }

    fn choices(&self, game: &GameSession) -> [Option<&Choice>; 2] {
        if game.screen != Screen::Title
            || !solo(game)
            || game.confirm.is_some()
            || game.note_open
            || game.photo.is_some()
            || game.playback.exporting()
            || self.loading.is_some() && self.cancel.stopped()
            || self.afterglow_active() && self.selected().is_none()
        {
            return [None; 2];
        }
        self.soundtrack
            .as_ref()
            .map_or([None; 2], Soundtrack::choices)
    }

    fn choose(&mut self, game: &mut GameSession, number: usize) {
        let Some(choice) = self
            .choices(game)
            .into_iter()
            .flatten()
            .find(|c| c.credit.0 == number)
        else {
            return;
        };
        if let Some(selected) = self.selected() {
            if number == selected {
                self.stop();
                message(game, "Music off");
            }
        } else {
            let track = choice.clone();
            self.import(game, Some(number), move |cancel| track.load(cancel));
        }
    }

    pub(crate) fn picker_input(&mut self, game: &mut GameSession, a: MenuActions) {
        if a.outfit_prev == a.outfit_next
            || a.up
            || a.down
            || playlist::reserved(a)
            || a.slow_mo
            || a.tab_prev
            || a.tab_next
        {
            return;
        }
        self.choose(game, if a.outfit_prev { 1 } else { 2 });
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
        let choices = self.choices(game);
        let mut height = 98.;
        if visible && offline && choices.iter().any(Option::is_some) {
            height = card_height(choices, self.selected());
            if let Some(slot) = panel(
                ctx,
                theme,
                game,
                device,
                choices,
                self.selected(),
                self.loading.is_some(),
            ) {
                self.choose(game, slot);
            }
        } else {
            self.paint(ctx, theme, game);
        }
        if visible {
            self.paint_soundtrack(ctx, theme, game, device, height);
        }
    }
}

fn card_height(choices: [Option<&Choice>; 2], selected: Option<usize>) -> f32 {
    let count = if selected.is_some() {
        1
    } else {
        choices.iter().flatten().count()
    };
    71. + count as f32 * 38.
}

fn glyph(number: usize) -> PromptGlyph {
    if number == 1 {
        PromptGlyph::PrevOutfit
    } else {
        PromptGlyph::NextOutfit
    }
}

fn panel(
    ctx: &Context,
    theme: &UiTheme,
    game: &GameSession,
    device: InputDevice,
    choices: [Option<&Choice>; 2],
    selected: Option<usize>,
    loading: bool,
) -> Option<usize> {
    let screen = ctx.content_rect();
    let s = UiTheme::scale_for(screen, game.settings.ui_size).min(screen.width() / 820.);
    let size = vec2(345., card_height(choices, selected)) * s;
    let card = Rect::from_min_size(screen.right_bottom() - size - vec2(28., 28.) * s, size);
    let pad = game.pad_style();
    let at = |x, y| card.min + vec2(x, y) * s;
    egui::Area::new(egui::Id::unique("ridge_tracks"))
        .order(egui::Order::Middle)
        .fade_in(false)
        .fixed_pos(card.min)
        .default_size(card.size())
        .show(ctx, |ui| {
            ui.set_min_size(card.size());
            let p = ui.painter();
            p.rect_filled(card, 8., theme.panel_bg());
            paint_italic_wordmark(
                p,
                at(17., 14.),
                "AFTERGLOW",
                15. * s,
                super::hud::ICE,
                theme.text_dark(),
            );
            let status = match selected {
                None => "Choose a track",
                Some(_) if loading => "Reading music…",
                Some(_) => "Ready",
            };
            p.text(
                at(329., 22.),
                Align2::RIGHT_CENTER,
                status,
                FontId::proportional(14. * s),
                super::hud::MINT,
            );
            let mut clicked = None;
            for (i, choice) in choices
                .into_iter()
                .flatten()
                .filter(|c| selected.is_none_or(|n| n == c.credit.0))
                .enumerate()
            {
                let (number, title, artist) = &choice.credit;
                let target = Rect::from_min_size(at(8., 39. + i as f32 * 38.), vec2(329., 35.) * s);
                let mut row = target.shrink2(vec2(9., 0.) * s);
                let hit = ui
                    .interact(
                        target,
                        ui.scope_id().with((*number, selected)),
                        egui::Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                p.rect_filled(
                    target,
                    5.,
                    if hit.hovered() {
                        theme.panel_hi()
                    } else {
                        theme.bar_bg()
                    },
                );
                row.min.x +=
                    paint_badge(p, theme, row.left_center(), glyph(*number), device, pad, s)
                        + 10. * s;
                if hit.clicked() {
                    clicked = Some(*number);
                }
                if selected.is_some() {
                    let label = if loading { "Cancel" } else { "Clear" };
                    row.min.x = p
                        .text(
                            row.left_center(),
                            Align2::LEFT_CENTER,
                            label,
                            FontId::proportional(15. * s),
                            theme.accent(),
                        )
                        .right()
                        + 12. * s;
                }

                playlist::paint_credits(p, theme, row, s, title, artist);
            }
            let hint = match selected {
                None => "Or drop an MP3 or 16-bit WAV here.",
                Some(_) if loading => "You can ski while it loads.",
                Some(_) => "Drop in to ride your track’s ridge.",
            };
            p.text(
                at(16., card_height(choices, selected) - 17.),
                Align2::LEFT_CENTER,
                hint,
                FontId::proportional(14. * s),
                theme.text_muted(),
            );
            if selected.is_some() {
                p.text(
                    at(329., card_height(choices, selected) - 17.),
                    Align2::RIGHT_CENTER,
                    if loading { "J   Cancel" } else { "J   Stop" },
                    FontId::proportional(14. * s),
                    theme.text_primary(),
                );
            }
            clicked
        })
        .inner
}

#[cfg(test)]
mod tests;
