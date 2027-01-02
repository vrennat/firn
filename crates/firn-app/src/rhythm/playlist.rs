//! The native soundtrack lives with the window. Only the Title and
//! Pause menus have controls. Other screens keep their own button bindings.
use super::{Rhythm, Soundtrack, message};
use crate::{
    controls::{InputDevice, MenuActions},
    game::{GameSession, PostLoadTarget, ReturnTo, Screen},
    ui::{
        prompts::{PromptGlyph, paint_badge},
        theme::UiTheme,
    },
};
use egui::{Align2, Context, FontId, Rect, pos2, vec2};

const GAIN: f32 = 0.32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Toggle,
    Restart,
    Next,
}

// Navigation, the pin, feedback and Photo mode win simultaneous presses.
pub(super) fn reserved(a: MenuActions) -> bool {
    a.confirm || a.back || a.pause || a.action_y || a.mountain_map || a.feedback || a.photo.open
}

impl Action {
    fn shortcut(a: MenuActions) -> Option<Self> {
        if reserved(a) {
            None
        } else if a.slow_mo {
            Some(Self::Toggle)
        } else if a.tab_prev {
            Some(Self::Restart)
        } else if a.tab_next {
            Some(Self::Next)
        } else {
            None
        }
    }
}

impl Rhythm {
    /// Discovery is window-only. Offscreen renders and simulations never
    /// read a player's library.
    pub(crate) fn windowed() -> Self {
        if cfg!(test) || std::env::args_os().any(|arg| arg == "--smoke") {
            return Self::default();
        }
        let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        let soundtrack = std::env::var_os(home)
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_absolute())
            .map(|p| Soundtrack::new(p.join("Music").join("Firn")));
        let mut player = Self::with_soundtrack(soundtrack);
        let storage = crate::settings::FileStorage::platform_default();
        player.history = super::recent::History::open(&storage);
        player.bests = super::best::Bests::open(&storage);
        player
    }

    pub(super) fn with_soundtrack(soundtrack: Option<Soundtrack>) -> Self {
        Self {
            listening: soundtrack.is_some(),
            soundtrack,
            ..Self::default()
        }
    }

    pub(super) fn afterglow_active(&self) -> bool {
        self.song.is_some() || self.loading.is_some() && !self.cancel.stopped()
    }

    fn menu_available(&self, game: &GameSession) -> bool {
        matches!(game.screen, Screen::Title | Screen::Pause)
            && !game.afterglow_open
            && !game.note_open
            && game.confirm.is_none()
            && game.photo.is_none()
            && !self.afterglow_active()
            && self.soundtrack.as_ref().is_some_and(Soundtrack::available)
    }

    fn command(&mut self, action: Action) {
        let Some(music) = &self.soundtrack else {
            return;
        };
        match action {
            Action::Toggle => self.listening = !self.listening,
            // Changing tracks while paused must not resume playback.
            Action::Restart if music.credits().is_some() => music.restart(),
            Action::Next if music.credits().is_some() => music.next(),
            _ => {}
        }
    }

    pub(crate) fn soundtrack_input(&mut self, game: &GameSession, actions: MenuActions) {
        if let Some(action) = Action::shortcut(actions)
            && self.menu_available(game)
        {
            self.command(action);
        }
    }

    pub(super) fn suspend_soundtrack(&self) {
        if let Some(music) = &self.soundtrack {
            music.volume(None);
        }
    }

    fn soundtrack_gain(&self, game: &GameSession, visible: bool) -> Option<f32> {
        let gain = game.settings.volumes.music_gain();
        (self.listening
            && visible
            && game.photo.is_none()
            && !self.afterglow_active()
            && !game.replay.playback.exporting()
            && gain > 0.)
            .then_some(gain * GAIN)
    }

    pub(crate) fn sync_soundtrack(&mut self, game: &mut GameSession, visible: bool) {
        let Some(music) = &self.soundtrack else {
            return;
        };
        // A worker still discovering files is not a failed worker. Keep
        // the player's current intent, including Pause during download.
        if self.listening && music.finished() {
            self.listening = false;
            if music.choices().iter().any(Option::is_some) {
                message(game, "Soundtrack unavailable");
            }
        }
        // The title is where the music greets the player. Other menus sit over
        // a ride and leave it room.
        let title = matches!(
            game.screen,
            Screen::Title
                | Screen::Loading {
                    next: PostLoadTarget::Title
                }
                | Screen::Settings {
                    return_to: ReturnTo::Title
                }
                | Screen::Controls {
                    return_to: ReturnTo::Title
                }
                | Screen::Wardrobe {
                    return_to: ReturnTo::Title
                }
        );
        music.soften(!title && !super::live(game));
        music.volume(self.soundtrack_gain(game, visible));
    }

    pub(super) fn paint_soundtrack(
        &mut self,
        ctx: &Context,
        theme: &UiTheme,
        game: &GameSession,
        device: InputDevice,
        ridge_height: f32,
    ) {
        if !self.menu_available(game) {
            return;
        }
        let credits = self.soundtrack.as_ref().and_then(Soundtrack::credits);
        if let Some(action) = panel(
            ctx,
            theme,
            game,
            device,
            self.listening,
            credits,
            ridge_height,
        ) {
            self.command(action);
        }
    }
}

fn panel(
    ctx: &Context,
    theme: &UiTheme,
    game: &GameSession,
    device: InputDevice,
    playing: bool,
    credits: Option<(usize, &str, &str)>,
    ridge_height: f32,
) -> Option<Action> {
    let screen = ctx.content_rect();
    let scale = UiTheme::scale_for(screen, game.settings.ui.ui_size);
    // Title stacks above the Afterglow hint. Pause stacks above run stats.
    let (s, offset, span) = if game.screen == Screen::Title {
        (scale.min(screen.width() / 820.), ridge_height + 36., 345.)
    } else {
        (crate::ui::screens::pause_scale(screen, scale), 330., 368.)
    };
    let corner = screen.right_bottom() - vec2(28., offset) * s;
    let width = span * s;
    // The title already credits the music beside the wordmark. Keep the
    // active track and controls together without a second heading.
    let compact = game.screen == Screen::Title
        && credits.is_some()
        && game.settings.volumes.music_gain() > 0.;
    let height = if compact {
        78.
    } else if credits.is_some() {
        104.
    } else {
        46.
    };
    let card = Rect::from_min_size(corner - vec2(width, height * s), vec2(width, height * s));
    egui::Area::new(egui::Id::unique("soundtrack"))
        .order(egui::Order::Middle)
        .fade_in(false)
        .fixed_pos(card.min)
        .default_size(card.size())
        .show(ctx, |ui| {
            ui.set_min_size(card.size());
            let p = ui.painter();
            p.rect_filled(card, 8., theme.panel_bg());
            let left = card.left() + 16. * s;
            let top = card.top() + 22. * s;
            if !compact {
                p.text(
                    pos2(left, top),
                    Align2::LEFT_CENTER,
                    "Soundtrack",
                    FontId::proportional(17. * s),
                    theme.text_primary(),
                );
            }
            let status = if game.settings.volumes.music_gain() == 0. {
                "Muted"
            } else if playing && credits.is_none() {
                "Loading…"
            } else {
                ""
            };
            if !status.is_empty() {
                p.text(
                    pos2(left + 112. * s, top),
                    Align2::LEFT_CENTER,
                    status,
                    FontId::proportional(14. * s),
                    theme.text_muted(),
                );
            }
            if let Some((number, title, artist)) = credits {
                if !compact {
                    p.text(
                        pos2(card.right() - 16. * s, top),
                        Align2::RIGHT_CENTER,
                        format!("{number:02}"),
                        FontId::monospace(14. * s),
                        theme.accent(),
                    );
                }
                let row = Rect::from_center_size(
                    card.center_bottom() - vec2(0., 57.) * s,
                    vec2(card.width() - 32. * s, 20. * s),
                );
                paint_credits(p, theme, row, s, title, artist);
            }
            buttons(ui, theme, game, device, card, s, playing, credits.is_some())
        })
        .inner
}

fn buttons(
    ui: &egui::Ui,
    theme: &UiTheme,
    game: &GameSession,
    device: InputDevice,
    card: Rect,
    s: f32,
    playing: bool,
    loaded: bool,
) -> Option<Action> {
    let p = ui.painter();
    let pad = game.pad_style();
    let mut clicked = None;
    let mut button = |right: f32, glyph: PromptGlyph, label: &str, action| {
        let target = Rect::from_min_size(
            pos2(right - 103. * s, card.bottom() - 40. * s),
            vec2(103., 34.) * s,
        );
        let hit = ui
            .interact(target, ui.scope_id().with(label), egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if hit.hovered() || action == Action::Toggle {
            p.rect_filled(
                target,
                5.,
                if hit.hovered() {
                    theme.panel_hi()
                } else {
                    theme.bar_bg()
                },
            );
        }
        let key = glyph.width(device, pad, s);
        let text = p.layout_no_wrap(
            label.to_owned(),
            FontId::proportional(15. * s),
            if action == Action::Toggle {
                theme.accent()
            } else {
                theme.text_primary()
            },
        );
        let start = target.center() - vec2((key + 8. * s + text.size().x) * 0.5, 0.);
        paint_badge(p, theme, start, glyph, device, pad, s);
        p.galley(
            start + vec2(key + 8. * s, -text.size().y * 0.5),
            text,
            theme.text_primary(),
        );
        if hit.clicked() {
            clicked = Some(action);
        }
    };
    if loaded {
        button(
            card.left() + 111. * s,
            PromptGlyph::PrevShot,
            "Restart",
            Action::Restart,
        );
        button(
            card.center().x + 51.5 * s,
            PromptGlyph::NextShot,
            "Next",
            Action::Next,
        );
    }
    button(
        card.right() - 8. * s,
        PromptGlyph::SlowMo,
        if playing { "Pause" } else { "Play" },
        Action::Toggle,
    );
    clicked
}

/// Reserve part of the line for the artist even with a very long title.
pub(super) fn paint_credits(
    p: &egui::Painter,
    theme: &UiTheme,
    mut card: Rect,
    s: f32,
    title: &str,
    artist: &str,
) {
    let line = |text, color, width| {
        let mut job =
            egui::text::LayoutJob::simple(text, FontId::proportional(15. * s), color, width);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        p.layout_job(job)
    };
    if artist == "Seafarer" {
        let cover =
            Rect::from_center_size(card.left_center() + vec2(14. * s, 0.), vec2(28., 28.) * s);
        crate::ui::screens::seafarer_cover(p, cover);
        card.min.x += 38. * s;
    }
    let width = card.width();
    let artist = line(format!("   ·   {artist}"), theme.text_muted(), width * 0.45);
    let title = line(
        title.to_owned(),
        theme.text_primary(),
        width - artist.size().x,
    );
    let mut start = card.left_center();
    for text in [title, artist] {
        let size = text.size();
        p.galley(start - vec2(0., size.y * 0.5), text, theme.text_primary());
        start.x += size.x;
    }
}

#[cfg(test)]
mod tests;
