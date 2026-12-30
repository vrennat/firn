//! Score the line just ridden. Keep the sky and the landing clear.
use super::{
    Line, Rhythm,
    line::{Link, Move},
    live,
};
use crate::{
    game::{GameSession, Screen},
    settings::HudMode,
    ui::theme::{UiTheme, paint_italic_wordmark},
};
use egui::{Align2, Color32, Context, FontId, Id, LayerId, Order, Painter, Rect, vec2};

pub(super) const ICE: Color32 = Color32::from_rgb(108, 239, 232);
pub(super) const MINT: Color32 = Color32::from_rgb(113, 255, 178);

impl Rhythm {
    pub fn paint(&self, ctx: &Context, theme: &UiTheme, game: &GameSession) {
        if game.note_open || game.confirm.is_some() || game.photo.is_some() || !super::solo(game) {
            return;
        }
        let line = self.song.as_ref().map(|(line, _)| line);
        let loading = self.loading.is_some() && !self.cancel.stopped();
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
                    Some("J   Cancel"),
                )
            } else if line.is_some() {
                let lights = game.settings.reduced_motion.then_some("Reduced motion");
                let help = if title && self.stage.is_some() {
                    "Carve off a lip and land across the slope."
                } else {
                    "Link turns, tricks and grinds."
                };
                ("Ready", help, lights)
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
            && game.settings.hud != HudMode::Off
            && let Some(line) = line
        {
            if let Some(stage) = &self.stage {
                arcade(ctx, theme, game, line, stage);
            } else {
                score(ctx, theme, game, line);
            }
        }
    }
}

fn painter(ctx: &Context) -> Painter {
    ctx.layer_painter(LayerId::new(Order::Middle, Id::unique("afterglow")))
}

fn award(link: Link) -> String {
    let label = match link.action {
        Move::Carve { .. } => "Carve",
        Move::Launch => "Takeoff",
        Move::Grind => "Grind",
        Move::Slide if let Some(degrees) = link.rail_spin => &format!("Rail {degrees}°"),
        Move::Slide => "Slide",
        Move::Pop => "Pop off",
        Move::Spin => "Rotation",
        Move::Grab => "Grab",
        Move::Land if link.transfer > 0. => "Transfer",
        Move::Land => "Clean catch",
        Move::Trick(t) => {
            let mut name = t.name();
            if let Some(cap) = name.get_mut(..1) {
                cap.make_ascii_uppercase();
            }
            return format!("{name}  +{}", link.points);
        }
    };
    format!("{label}  +{}", link.points)
}

fn recent(line: &Line) -> Option<Link> {
    if let Some(landing) = line.last_landing.filter(|l| line.time - l.at < 0.85) {
        return Some(landing);
    }
    line.last.filter(|link| line.time - link.at < 1.35)
}

fn hint(line: &Line, exit: &str) -> String {
    if line.hits == 0 && line.time < 6. {
        "Hold an edge, then carve back".into()
    } else if line.time < 9. {
        "Carry a turn off a lip".into()
    } else {
        format!("Best {}    ·    J   {exit}", line.best)
    }
}

pub(super) fn score(ctx: &Context, theme: &UiTheme, game: &GameSession, line: &Line) {
    let p = painter(ctx);
    let screen = ctx.content_rect();
    let scale = UiTheme::scale_for(screen, game.settings.ui_size).min(screen.width() / 840.);
    let y = if game.settings.show_fps { 70. } else { 18. };
    let panel = Rect::from_min_size(screen.min + vec2(18., y) * scale, vec2(252., 66.) * scale);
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
        at(238., 23.),
        Align2::RIGHT_CENTER,
        if line.multiplier() > 1 {
            format!("{} linked   ×{}", line.chain, line.multiplier())
        } else {
            format!("{} linked", line.chain)
        },
        body.clone(),
        ICE,
    );
    let (caption, ink) = match recent(line) {
        Some(link) => (award(link), theme.accent_warm()),
        None => (hint(line, "Stop music"), theme.text_muted()),
    };
    p.with_clip_rect(panel)
        .text(at(14., 48.), Align2::LEFT_CENTER, caption, body, ink);
}

/// The generated course replaces the ordinary race map and prompts.
/// Keep the centre clear even during a grab or an inverted landing.
pub(super) fn arcade(
    ctx: &Context,
    theme: &UiTheme,
    game: &GameSession,
    line: &Line,
    stage: &super::Stage,
) {
    use firn_sim::{snapshot::SkierMode, terrain::Terrain};
    let screen = ctx.content_rect();
    let scale = UiTheme::scale_for(screen, game.settings.ui_size).min(screen.width() / 810.);
    let p = painter(ctx);
    let s = &stage.snap;
    let bright = Color32::from_rgb(243, 250, 255);
    let dim = Color32::from_rgb(167, 194, 224);
    let frost = Color32::from_rgb(188, 255, 192);
    let bg = Color32::from_rgba_unmultiplied(3, 19, 39, 202);
    let left = screen.min + vec2(22., if game.settings.show_fps { 70. } else { 19. }) * scale;
    let right = screen.right_top() + vec2(-22., 35.) * scale;
    let at = |x, y| left + vec2(x, y) * scale;
    let end = |x: f32, y| right + vec2(-x, y) * scale;
    let font = |size: f32| FontId::proportional(size * scale);
    let panel = |points: Vec<egui::Pos2>| {
        p.add(egui::Shape::convex_polygon(points, bg, egui::Stroke::NONE));
    };
    panel(vec![at(0., 0.), at(279., 0.), at(265., 66.), at(0., 66.)]);
    p.line_segment([at(0., 1.), at(0., 66.)], (3. * scale, ICE));
    p.text(
        at(13., 22.),
        Align2::LEFT_CENTER,
        format!("{:06}", line.score),
        FontId::monospace(26. * scale),
        bright,
    );
    p.text(
        at(252., 22.),
        Align2::RIGHT_CENTER,
        format!("{} linked    ×{}", line.chain, line.multiplier()),
        font(16.),
        ICE,
    );
    let last = recent(line);
    let (message, ink) = if let Some((message, _)) = &game.status_banner {
        (message.clone(), bright)
    } else if let Some(link) = last {
        (
            award(link),
            if link.offset.abs() <= 0.08 {
                frost
            } else {
                bright
            },
        )
    } else {
        (hint(line, "Exit Afterglow"), dim)
    };
    // Fit long compound trick names without losing the points.
    let width = p.layout_no_wrap(message.clone(), font(15.), ink).size().x;
    let size = 15. * (238. * scale / width.max(1.)).clamp(0.78, 1.);
    p.with_clip_rect(Rect::from_min_max(left, at(256., 66.)))
        .text(at(14., 48.), Align2::LEFT_CENTER, message, font(size), ink);
    let units = game.settings.units;
    let speed_panel = |color: Color32| {
        panel(vec![
            end(158., 0.),
            end(0., 0.),
            end(0., 71.),
            end(173., 71.),
        ]);
        p.line_segment([end(0., 0.), end(0., 71.)], (3. * scale, color));
        p.text(
            end(15., 21.),
            Align2::RIGHT_CENTER,
            units.speed_text(s.velocity.length()),
            FontId::monospace(25. * scale),
            bright,
        );
    };
    let air = stage.snap.mode == SkierMode::Airborne;
    let (label, color) = if s.mode == SkierMode::Crashed {
        ("Rejoining".into(), MINT)
    } else if air && stage.let_go() {
        ("Open to land".into(), frost)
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
            ICE,
        )
    } else if s.grind.on {
        ("Grind   /   Pop off".into(), frost)
    } else if let Some(link) = line
        .last_landing
        .filter(|l| l.transfer > 0. && line.time - l.at < 1.35)
    {
        (
            format!("{} transfer", units.distance_text(link.transfer)),
            frost,
        )
    } else {
        ("Afterglow".into(), ICE)
    };
    speed_panel(color);
    p.text(end(15., 53.), Align2::RIGHT_CENTER, label, font(16.), color);
}
