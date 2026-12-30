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
const MINT: Color32 = Color32::from_rgb(113, 255, 178);
const GLACIER: Color32 = Color32::from_rgb(117, 203, 255);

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
                let help = if title && self.stage.is_some() {
                    "Drop in to ride your track’s ridge."
                } else {
                    "Turn, jump or grind on the pulse."
                };
                ("Ready", help, lights)
            } else {
                (
                    "Local music",
                    "Drop an MP3 or 16-bit WAV here.",
                    "Build a ridge from your music.",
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
        Move::Gate(super::slalom::Side::Left) => "Left",
        Move::Gate(super::slalom::Side::Right) => "Right",
        Move::Carve => "Carve",
        Move::Launch => "Takeoff",
        Move::Grind => "Grind",
        Move::Slide if let Some(degrees) = link.rail_spin => &format!("Rail {degrees}°"),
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
            let ink = if a.bright > 0.46 { MINT } else { ICE };
            p.circle_filled(at(x(t), 48.), (3.4 + 1.9 * a.strength) * scale, ink);
        }
    }
    let last = line
        .latest_award()
        .filter(|link| line.time - link.at < 1.15);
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
    panel(vec![at(0., 0.), at(279., 0.), at(261., 88.), at(0., 88.)]);
    p.line_segment([at(0., 1.), at(0., 88.)], (3. * scale, ICE));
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
    if game.settings.reduced_motion {
        let text = match line.upcoming().next().map(|a| a.at - line.time) {
            Some(t) if t <= WINDOW => "On beat".to_string(),
            Some(t) => format!("Next in {t:.1} s"),
            None => "Free line".to_string(),
        };
        p.text(at(14., 46.), Align2::LEFT_CENTER, text, font(15.), dim);
    } else {
        p.line_segment(
            [at(14., 46.), at(247., 46.)],
            (1.3 * scale, theme.outline()),
        );
        let x = |dt: f64| 34. + (dt / PREVIEW) as f32 * 210.;
        p.rect_filled(
            Rect::from_min_max(at(x(-WINDOW), 41.), at(x(WINDOW), 51.)),
            2.,
            Color32::from_white_alpha(41),
        );
        p.line_segment([at(x(0.), 38.), at(x(0.), 54.)], (2. * scale, bright));
        for a in line.upcoming() {
            let ink = match a.gate {
                Some(super::slalom::Side::Left) => GLACIER,
                Some(super::slalom::Side::Right) => MINT,
                None => ICE,
            };
            let x = x(a.at - line.time);
            let r = 3. + a.strength * 2.65;
            if let Some(side) = a.gate {
                let d = side.sign() as f32 * r;
                p.add(egui::Shape::line(
                    vec![
                        at(x - d * 0.6, 46. - r),
                        at(x + d * 0.5, 46.),
                        at(x - d * 0.6, 46. + r),
                    ],
                    (2.6 * scale, ink),
                ));
                continue;
            }
            p.add(egui::Shape::convex_polygon(
                vec![
                    at(x - r, 46.),
                    at(x, 46. - r),
                    at(x + r, 46.),
                    at(x, 46. + r),
                ],
                ink,
                egui::Stroke::NONE,
            ));
        }
    }
    let (message, ink) = if let Some((message, _)) = &game.status_banner {
        (message.clone(), bright)
    } else if let Some(side) = line.missed_gate()
        && s.mode != SkierMode::Crashed
    {
        let text = match side {
            super::slalom::Side::Left => "Missed left",
            super::slalom::Side::Right => "Missed right",
        };
        (text.into(), dim)
    } else if let Some(link) = line.latest_award().filter(|l| line.time - l.at < 1.16) {
        (award(link), frost)
    } else if line.time < 4. {
        ("Carve between matching poles".into(), bright)
    } else {
        (
            format!("Best {}    ·    J   Exit Afterglow", line.best),
            dim,
        )
    };
    p.with_clip_rect(Rect::from_min_max(left, at(253., 88.)))
        .text(at(14., 69.), Align2::LEFT_CENTER, message, font(15.), ink);
    if s.mode == SkierMode::Skiing && !s.grind.on {
        let bindings = (s.skis[0].pose.p + s.skis[1].pose.p) * 0.5;
        let across = stage.hill.arc.x(bindings.z) - bindings.x;
        slalom(
            &p,
            line,
            screen,
            scale,
            game.settings.reduced_motion,
            across,
        );
    }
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
        ("LET GO".into(), frost)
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
    } else if stage
        .hill
        .flights
        .iter()
        .any(|f| (0. ..58.).contains(&(f.lip - s.com.z)))
    {
        speed_panel(frost);
        // The HUD font doesn't include the direction arrows.
        for (x, name, axis) in [(104., "Spin", vec2(1., 0.)), (36., "Flip", vec2(0., 1.))] {
            p.text(end(x, 53.), Align2::RIGHT_CENTER, name, font(16.), frost);
            let center = end(x - 14., 53.);
            let half = axis * (8. * scale);
            for offset in [half, -half] {
                p.arrow(center - offset, offset * 2., (1.6 * scale, frost));
            }
        }
        return;
    } else if let Some(f) = stage.hill.fork(s.com.z)
        && (0. ..78.).contains(&(f.lip - s.com.z))
    {
        speed_panel(ICE);
        let air_left = f.side < 0.;
        let (inset, text) = if air_left {
            (15., "Air    ·    Grind")
        } else {
            (40., "Grind    ·    Air")
        };
        let bounds = p.text(end(inset, 53.), Align2::RIGHT_CENTER, text, font(16.), ICE);
        let (edge, dir) = if air_left {
            (bounds.left_center(), -1.)
        } else {
            (bounds.right_center(), 1.)
        };
        let step = vec2(dir * scale, 0.);
        p.arrow(edge + step * 6., step * 19., (1.8 * scale, ICE));
        return;
    } else if line.gates_total > 0 {
        (
            format!("Slalom   {} / {}", line.gates_hit, line.gates_total),
            ICE,
        )
    } else {
        ("Afterglow".into(), ICE)
    };
    speed_panel(color);
    p.text(end(15., 53.), Align2::RIGHT_CENTER, label, font(16.), color);
}

/// The small dot follows the bindings relative to the ridge. It reaches
/// the coloured interval when the skis line up between the poles.
fn slalom(p: &Painter, line: &Line, screen: Rect, scale: f32, reduced: bool, across: f64) {
    use super::slalom::{INNER, OUTER};
    let Some((dt, side, hit)) = line.gate_cue() else {
        return;
    };
    let d = side.sign() as f32;
    let center = screen.center_bottom() - vec2(0., 55.) * scale;
    let at = |x, y| center + vec2(x * d, y) * scale;
    let ice = if d < 0. { GLACIER } else { MINT };
    let white = Color32::from_rgb(240, 252, 255);
    let dark = Color32::from_rgba_unmultiplied(3, 20, 39, 211);
    let hot = dt <= WINDOW;
    let distance = across * side.sign();
    let lined_up = hit || line.lined_up(across, side, dt);
    let label = match line.last.filter(|_| hit) {
        Some(l) if l.offset.abs() < 0.08 => "ON BEAT",
        Some(l) if l.offset < 0. => "EARLY",
        Some(_) => "LATE",
        None if lined_up => "HOLD LINE",
        None if d < 0. => "CARVE LEFT",
        None => "CARVE RIGHT",
    };
    let fill = if hit { ice } else { dark };
    let ink = if hit {
        Color32::from_rgb(3, 24, 44)
    } else {
        white
    };
    p.add(egui::Shape::convex_polygon(
        vec![
            at(-86., -21.),
            at(67., -21.),
            at(88., 0.),
            at(67., 21.),
            at(-86., 21.),
        ],
        fill,
        egui::Stroke::NONE,
    ));
    p.text(
        at(-13., 0.),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(18. * scale),
        ink,
    );
    for x in [46., 58.] {
        let color = if hit || hot { ink } else { ice };
        p.add(egui::Shape::line(
            vec![at(x, -10.), at(x + 10., 0.), at(x, 10.)],
            (4. * scale, color),
        ));
    }
    if !reduced && !hit {
        let unit = 78. / OUTER as f32;
        let lane = |x| at(unit * x, 29.);
        p.line_segment([lane(-5.3), lane(5.3)], (6. * scale, dark));
        p.line_segment([lane(INNER as f32), lane(OUTER as f32)], (5. * scale, ice));
        p.line_segment([at(0., 25.), at(0., 33.)], (1.4 * scale, white));
        let dot = lane((distance as f32).clamp(-5.3, 5.3));
        p.circle_filled(dot, 6.7 * scale, dark);
        p.circle_filled(dot, 4.5 * scale, if lined_up { ice } else { white });
        let remaining = (dt as f32 / 0.76).clamp(0., 1.);
        let end = 78. + 66. * remaining;
        p.add(egui::Shape::line(
            vec![at(end, -18.), at(end + 18., 0.), at(end, 18.)],
            (3.5 * scale, ice),
        ));
        p.line_segment([at(-86., -20.), at(-86., 20.)], (3. * scale, ice));
    }
}
