//! A single strip away from the skier. It works without the light show,
//! and has a text-only countdown for reduced motion.
use super::{
    Line, Rhythm,
    line::{Link, Move, PREVIEW, WINDOW},
    live,
};
use crate::{
    game::{GameSession, Screen},
    settings::HudMode,
    ui::theme::{UiTheme, paint_italic_wordmark},
};
use egui::{Align2, Color32, Context, FontId, Id, LayerId, Order, Painter, Rect, vec2};

const ICE: Color32 = Color32::from_rgb(108, 239, 232);
const ROSE: Color32 = Color32::from_rgb(255, 148, 199);

impl Rhythm {
    pub fn paint(&self, ctx: &Context, theme: &UiTheme, game: &GameSession) {
        if game.note_open || game.confirm.is_some() || game.photo.is_some() || !super::solo(game) {
            return;
        }
        let line = self.song.as_ref().map(|(line, _)| line);
        let loading = self.loading.is_some() && !self.cancelled;
        let screen = ctx.content_rect();
        let scale = UiTheme::scale_for(screen, game.settings.ui_size).min(screen.width() / 820.);
        let title = game.screen == Screen::Title;
        if title || game.screen == Screen::Pause && (line.is_some() || loading) {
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
                    "J   Cancel",
                )
            } else if line.is_some() {
                let lights = if game.settings.reduced_motion {
                    "Reduced motion"
                } else if self.quiet {
                    "G   Lights on"
                } else {
                    "G   Lights off"
                };
                let help = if title {
                    "Try Terrain parks or drop in anywhere."
                } else {
                    "Turn, jump or grind on the pulse."
                };
                ("Ready", help, lights)
            } else {
                (
                    "Local music",
                    "Drop an MP3 or 16-bit WAV here.",
                    "Turn, jump or grind on the pulse.",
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
                ROSE,
            );
            text(53., 16., theme.text_primary(), help);
            text(77., 14., theme.text_muted(), keys);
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
            && game.settings.hud != HudMode::Off
            && let Some(line) = line
        {
            score(ctx, theme, game, line);
        }
    }
}

fn painter(ctx: &Context) -> Painter {
    ctx.layer_painter(LayerId::new(Order::Middle, Id::unique("afterglow")))
}

fn award(link: Link) -> String {
    let label = match link.action {
        Move::Carve => "Carve",
        Move::Launch => "Takeoff",
        Move::Grind => "Grind",
        Move::Slide => "Slide",
        Move::Pop => "Pop off",
        Move::Spin => "Rotation",
        Move::Grab => "Grab",
        Move::Land => "Landed",
        Move::Trick(t) => {
            let mut name = t.name();
            if let Some(cap) = name.get_mut(..1) {
                cap.make_ascii_uppercase();
            }
            return format!("{name}  +{}", link.points);
        }
    };
    let timing = if link.offset.abs() > WINDOW {
        "Bonus"
    } else if link.offset.abs() < 0.08 {
        "On beat"
    } else if link.offset > 0. {
        "Late"
    } else {
        "Early"
    };
    format!("{label}  +{}   ·   {timing}", link.points)
}

pub(super) fn score(ctx: &Context, theme: &UiTheme, game: &GameSession, line: &Line) {
    let p = painter(ctx);
    let screen = ctx.content_rect();
    let scale = UiTheme::scale_for(screen, game.settings.ui_size).min(screen.width() / 840.);
    let y = if game.settings.show_fps { 70. } else { 18. };
    let panel = Rect::from_min_size(screen.min + vec2(18., y) * scale, vec2(238., 92.) * scale);
    let at = |x, y| panel.min + vec2(x, y) * scale;
    let body = FontId::proportional(15. * scale);
    p.rect_filled(panel, 8., theme.bar_bg());
    p.text(
        at(14., 23.),
        Align2::LEFT_CENTER,
        line.score,
        FontId::monospace(25. * scale),
        theme.text_primary(),
    );
    p.text(
        at(224., 23.),
        Align2::RIGHT_CENTER,
        if line.multiplier() > 1 {
            format!("{} linked   ×{}", line.chain, line.multiplier())
        } else {
            format!("{} linked", line.chain)
        },
        body.clone(),
        ICE,
    );
    let next = line.upcoming().next().map(|a| a.at - line.time);
    if game.settings.reduced_motion {
        let label = match next {
            Some(t) if t <= WINDOW => "On beat".to_owned(),
            Some(t) => format!("Next in {t:.1} s"),
            None => "Free line".to_owned(),
        };
        p.text(
            at(14., 48.),
            Align2::LEFT_CENTER,
            label,
            body.clone(),
            theme.text_primary(),
        );
    } else {
        let x = |seconds: f64| 34. + (seconds / PREVIEW) as f32 * 185.;
        p.line_segment(
            [at(14., 48.), at(224., 48.)],
            (1.4 * scale, theme.outline()),
        );
        p.rect_filled(
            Rect::from_min_max(at(x(-WINDOW), 43.), at(x(WINDOW), 53.)),
            4.,
            theme.panel_hi(),
        );
        p.line_segment([at(x(0.), 40.), at(x(0.), 56.)], (2.0 * scale, ICE));
        for a in line.upcoming() {
            let t = a.at - line.time;
            let ink = if a.bright > 0.46 { ROSE } else { ICE };
            p.circle_filled(at(x(t), 48.), (3.4 + 1.9 * a.strength) * scale, ink);
        }
    }
    let last = line.last.filter(|link| line.time - link.at < 1.15);
    let (caption, ink) = match last {
        Some(link) => (award(link), theme.accent_warm()),
        None if line.time < 5. => ("Turn, jump or grind on beat".into(), theme.text_primary()),
        None => (
            format!("Best {}    ·    J   Stop music", line.best),
            theme.text_muted(),
        ),
    };
    p.with_clip_rect(panel)
        .text(at(14., 73.), Align2::LEFT_CENTER, caption, body, ink);
}
