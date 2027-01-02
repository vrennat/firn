//! Score the line just ridden. Keep the sky and the landing clear.
use super::{
    Line, Rhythm,
    line::{Link, Move},
    live,
};
use crate::{
    game::{GameSession, Screen},
    settings::HudMode,
    ui::{
        screens,
        theme::{UiTheme, paint_italic_wordmark},
    },
};
use egui::{Align2, Color32, Context, FontId, Id, LayerId, Order, Painter, Rect, vec2};

pub(super) const ICE: Color32 = Color32::from_rgb(108, 239, 232);
pub(super) const MINT: Color32 = Color32::from_rgb(113, 255, 178);

#[cfg(test)]
mod tests;

impl Rhythm {
    pub(super) fn best(&self, line: &Line) -> Option<usize> {
        self.bests.of(self.track.as_ref()?, line.duration)
    }

    pub fn paint(&self, ctx: &Context, theme: &UiTheme, game: &GameSession) {
        if game.note_open || game.confirm.is_some() || game.photo.is_some() || !super::solo(game) {
            return;
        }
        let line = self.song.as_ref().map(|(line, _)| line);
        let loading = self.loading.is_some() && !self.cancel.stopped();
        let screen = ctx.content_rect();
        let scale = UiTheme::scale_for(screen, game.settings.ui.ui_size).min(screen.width() / 820.);
        let title = game.screen == Screen::Title;
        if title
            || game.screen == Screen::Pause && (line.is_some() && game.results.is_none() || loading)
        {
            let p = painter(ctx);
            let size = vec2(345., 98.) * scale;
            let corner = if title {
                screen.right_bottom() - size - vec2(28., 28.) * scale
            } else {
                screen.right_top() + vec2(-373., 80.) * scale
            };
            let panel = Rect::from_min_size(corner, size);
            p.rect_filled(panel, 8., theme.panel_bg());
            let at = |x, y| panel.min + vec2(x, y) * scale;
            paint_italic_wordmark(
                &p,
                at(17., 16.),
                "AFTERGLOW",
                15. * scale,
                ICE,
                theme.text_dark(),
            );
            let (label, help, keys) = if loading {
                (
                    "Reading music…",
                    "You can ski while it loads.",
                    Some("J   Cancel"),
                )
            } else if line.is_some() {
                let lights = game.settings.ui.reduced_motion.then_some("Reduced motion");
                ("Ready", "Turns, tricks and grinds score points.", lights)
            } else {
                (
                    "Local music",
                    "Drop an MP3 or 16-bit WAV here.",
                    Some("Build a ridge from your music."),
                )
            };
            let text = |y, size, ink, words: &str| {
                p.text(
                    at(16., y),
                    Align2::LEFT_CENTER,
                    words,
                    FontId::proportional(size * scale),
                    ink,
                );
            };
            p.text(
                at(329., 24.),
                Align2::RIGHT_CENTER,
                label,
                FontId::proportional(14. * scale),
                MINT,
            );
            text(53., 16., theme.text_primary(), help);
            if let Some(keys) = keys {
                text(77., 14., theme.text_muted(), keys);
            }
            if line.is_some() && !loading {
                p.text(
                    at(329., 77.),
                    Align2::RIGHT_CENTER,
                    "J   Stop music",
                    FontId::proportional(14. * scale),
                    theme.text_primary(),
                );
            }
        } else if live(game)
            && game.settings.ui.hud != HudMode::Off
            && let Some(line) = line
        {
            if let Some(stage) = &self.stage {
                arcade(ctx, theme, game, line, stage, self.best(line));
            } else {
                score(ctx, theme, game, line);
            }
        }
    }
}

fn painter(ctx: &Context) -> Painter {
    ctx.layer_painter(LayerId::new(Order::Middle, Id::unique("afterglow")))
}

fn action(link: Link) -> String {
    let label = match link.action {
        Move::Carve { .. } => "Carve",
        Move::Gate => "Gate",
        Move::Launch => "Takeoff",
        Move::Grind => "Grind",
        Move::Slide if let Some(degrees) = link.rail_spin => return format!("Rail {degrees}°"),
        Move::Slide => "Slide",
        Move::Pop => "Pop off",
        Move::Spin => "Rotation",
        Move::Grab => "Grab",
        Move::Land if link.transfer > 0. => "Transfer",
        Move::Land => "Clean catch",
        Move::Trick(t) => return screens::trick_name(t),
    };
    label.to_owned()
}

fn recent(line: &Line) -> Option<Link> {
    if let Some(landing) = line.last_landing.filter(|l| line.time - l.at < 0.85) {
        return Some(landing);
    }
    line.last.filter(|link| line.time - link.at < 1.35)
}

/// The normal mountain keeps its own combo on the left. When a song is
/// dropped there, put the music total below the build label on the right.
fn tally(p: &Painter, theme: &UiTheme, line: &Line, scale: f32, ridge: bool, status: Option<&str>) {
    let screen = p.clip_rect();
    let (at, anchor) = if ridge {
        (
            screen.left_top() + vec2(28., 32.) * scale,
            Align2::LEFT_CENTER,
        )
    } else {
        (
            screen.right_top() + vec2(-28., 52.) * scale,
            Align2::RIGHT_CENTER,
        )
    };
    let message = if let Some(status) = status {
        Some((status.to_owned(), theme.text_primary()))
    } else if let Some(link) = recent(line) {
        let mut label = action(link);
        if line.hits > 1 {
            label.push_str(&format!("  +{}", link.points));
        }
        let color = if link.offset.abs() <= 0.08 {
            theme.accent()
        } else {
            theme.text_primary()
        };
        Some((label, color))
    } else if line.best > line.chain {
        Some((format!("Best chain {}", line.best), theme.text_muted()))
    } else {
        None
    };
    if let Some((label, color)) = message {
        // Keep the full gain beside a compound trick in small windows.
        let font = FontId::proportional(17. * scale);
        let width = p
            .layout_no_wrap(label.clone(), font.clone(), color)
            .size()
            .x;
        let fit = (screen.width() * 0.41 / width.max(1.)).min(1.);
        p.text(
            at,
            anchor,
            label,
            FontId::proportional(font.size * fit),
            color,
        );
    }
    if line.hits == 0 {
        return;
    }
    let mut row = egui::text::LayoutJob::default();
    let ink = |size, color| egui::TextFormat {
        valign: egui::Align::Center,
        ..egui::TextFormat::simple(FontId::proportional(size * scale), color)
    };
    row.append(
        &line.score.to_string(),
        0.,
        egui::TextFormat::simple(FontId::monospace(29. * scale), theme.text_primary()),
    );
    if line.multiplier() > 1 {
        row.append(
            &format!(" ×{}", line.multiplier()),
            4. * scale,
            ink(22., theme.accent_warm()),
        );
    }
    if line.chain > 1 {
        row.append(
            &format!(" {} linked", line.chain),
            8. * scale,
            ink(16., theme.accent()),
        );
    }
    let total = p.layout_job(row);
    let rect = anchor.anchor_size(at + vec2(0., 30.) * scale, total.size());
    p.galley(rect.min, total, theme.text_primary());
}

pub(super) fn score(ctx: &Context, theme: &UiTheme, game: &GameSession, line: &Line) {
    let p = painter(ctx);
    let screen = ctx.content_rect();
    let scale = UiTheme::scale_for(screen, game.settings.ui.ui_size).min(screen.width() / 840.);
    screens::on_snow(&p, scale, || tally(&p, theme, line, scale, false, None));
}

/// The generated course replaces the ordinary race map and prompts.
pub(super) fn arcade(
    ctx: &Context,
    theme: &UiTheme,
    game: &GameSession,
    line: &Line,
    stage: &super::Stage,
    best: Option<usize>,
) {
    let screen = ctx.content_rect();
    let scale = UiTheme::scale_for(screen, game.settings.ui.ui_size).min(screen.width() / 810.);
    let p = painter(ctx);
    let units = game.settings.ui.units;
    screens::on_snow(&p, scale, || {
        let status = game.status_banner.as_ref().map(|(text, _)| text.as_str());
        tally(&p, theme, line, scale, true, status);
        if let Some(best) = best {
            let (words, ink) = if line.score > best {
                ("New best".to_owned(), theme.accent())
            } else {
                (format!("Best {best}"), theme.text_muted())
            };
            p.text(
                screen.left_top() + vec2(28., 90.) * scale,
                Align2::LEFT_CENTER,
                words,
                FontId::proportional(15. * scale),
                ink,
            );
        }
        progress(&p, theme, line, scale);
        screens::speed_value(&p, theme, units.speed(stage.snap.velocity.length()), scale);
        if let Some((label, color)) = technique(stage, line, units, theme) {
            p.text(
                screen.right_bottom() + vec2(-28., -59.) * scale,
                Align2::RIGHT_CENTER,
                label,
                FontId::proportional(19. * scale),
                color,
            );
        }
    });
}

/// How far the song has come, along the bottom, and the time that is left.
fn progress(p: &Painter, theme: &UiTheme, line: &Line, scale: f32) {
    let time = line.time.clamp(0., line.duration);
    let done = (time / line.duration.max(1e-3)) as f32;
    let middle = p.clip_rect().center_bottom() - vec2(0., 28.) * scale;
    let half = vec2(120., 0.) * scale;
    let (from, to) = (middle - half, middle + half);
    let at = from.lerp(to, done);
    p.line_segment([from, to], (2. * scale, theme.text_muted()));
    p.line_segment([from, at], (3. * scale, theme.accent()));
    p.circle_filled(at, 4.5 * scale, theme.accent());
    let left = (line.duration - time).ceil() as u64;
    p.text(
        to + vec2(14., 0.) * scale,
        Align2::LEFT_CENTER,
        format!("{}:{:02}", left / 60, left % 60),
        FontId::proportional(14. * scale),
        theme.text_primary(),
    );
}

fn technique(
    stage: &super::Stage,
    line: &Line,
    units: crate::settings::Units,
    theme: &UiTheme,
) -> Option<(String, Color32)> {
    use firn_sim::{snapshot::SkierMode, terrain::Terrain};
    let s = &stage.snap;
    let air = s.mode == SkierMode::Airborne;
    Some(if s.mode == SkierMode::Crashed {
        ("Rejoining".into(), theme.accent())
    } else if air && stage.let_go() {
        ("Open to land".into(), theme.accent_warm())
    } else if air {
        let height = (s.com.y - stage.hill.height(s.com.x, s.com.z) - 0.8).max(0.);
        let [spin, flip] = s
            .trick
            .turned
            .map(|turn| (turn.abs().to_degrees() / 90.).floor() as i32 * 90);
        let action = if spin.max(flip) > 0 {
            format!("{}°", spin.max(flip))
        } else {
            "Air".into()
        };
        (
            format!("{action}    ·    {}", units.height_text(height)),
            theme.text_primary(),
        )
    } else if s.grind.on {
        ("Grind".into(), theme.accent())
    } else {
        let link = line
            .last_landing
            .filter(|l| l.transfer > 0. && line.time - l.at < 1.35)?;
        (
            format!("{} transfer", units.distance_text(link.transfer)),
            theme.accent(),
        )
    })
}
