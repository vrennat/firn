//! The other player: a line in the corner, and where they are when they are out
//! of sight or far away.

use super::*;

/// Nearer than this a skier in the picture is seen well enough, m.
const FAR: f64 = 40.;
/// Above the middle of the body, m.
const ABOVE: f64 = 1.4;

pub(super) fn paint(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &GameSession,
    scale: f32,
    top: f32,
) {
    // The sheet marks the actual position instead of projecting through the ski camera.
    // The last network update can still carry the host's LAN address.
    if session.note_open || matches!(session.screen, Screen::MountainMap | Screen::Together) {
        return;
    }
    let Some(company) = &session.company else {
        return;
    };
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("company"),
    ));
    let screen = ctx.content_rect();
    let with = company.at.is_some();
    let color = if with {
        theme.accent()
    } else {
        theme.text_muted()
    };
    // Small letters, and snow behind them more often than not.
    let text = |at: Pos2, align: Align2, text: String| {
        let font = FontId::proportional(13.5 * scale);
        let galley = painter.layout_no_wrap(text, font, theme.text_primary());
        let rect = align.anchor_size(at, galley.size());
        let plate = rect.expand2(vec2(9., 5.) * scale);
        painter.rect_filled(plate, 3.0 * scale, theme.panel_bg());
        painter.galley(rect.min, galley, Color32::WHITE);
        rect
    };
    let corner = pos2(screen.right() - 26. * scale, top + 14. * scale);
    if session.screen == Screen::Skiing
        && !session.lobby.shared
        && let Some(friend) = &session.lobby.friend
        && let Some(result) = friend.landing
    {
        landing(
            &painter,
            theme,
            corner,
            scale,
            &friend.name,
            result,
            session.settings.ui.reduced_motion,
        );
    } else {
        let line = text(corner, Align2::RIGHT_CENTER, company.line.clone());
        let dot = pos2(line.left() - 17. * scale, corner.y);
        painter.circle(
            dot,
            3.2 * scale,
            color,
            Stroke::new(1.0 * scale, Color32::from_black_alpha(170)),
        );
    }

    let Some(at) = company.at else {
        return;
    };
    let away = (at - session.last_snapshot.com).length();
    let Some((mark, points)) = place(
        &session.last_view,
        at + DVec3::Y * ABOVE,
        screen,
        vec2(46.0, 64.0) * scale,
        away > FAR,
    ) else {
        return;
    };
    // An arrowhead that points at the skier, and how far it is.
    let side = points.rot90();
    let shape = vec![
        mark + points * 9.0 * scale,
        mark - points * 5.0 * scale + side * 4.5 * scale,
        mark - points * 5.0 * scale - side * 4.5 * scale,
    ];
    painter.add(Shape::convex_polygon(
        shape,
        theme.accent(),
        Stroke::new(1.0 * scale, theme.text_dark()),
    ));
    let label = mark - points * 17.0 * scale;
    let far = session.settings.ui.units.distance_text(away);
    let align = match points {
        p if p.x > 0.7 => Align2::RIGHT_CENTER,
        p if p.x < -0.7 => Align2::LEFT_CENTER,
        _ => Align2::CENTER_CENTER,
    };
    text(label, align, far);
}

fn landing(
    p: &egui::Painter,
    theme: &UiTheme,
    corner: Pos2,
    scale: f32,
    name: &str,
    result: crate::net::Landing,
    quiet: bool,
) {
    let mut p = p.clone();
    // Even the end of the float stays below the build and timing rows.
    let mut at = corner + vec2(0., 9.) * scale;
    if !quiet {
        let enter = (1. - result.phase / 0.06).max(0.).powi(2);
        let leave = ((result.phase - 0.90) * 10.).max(0.).powi(2);
        at.y += (12. * enter - 6. * leave) * scale;
        p.set_opacity((1. - 0.50 * enter - leave).clamp(0., 1.));
    }
    let (grade, ink) = match result.landed {
        Landed::Clean => ("Clean", theme.accent()),
        Landed::Sketchy => ("Sketchy", theme.accent_warm()),
        Landed::Bail => ("Bail", theme.accent_alert()),
    };
    let who = if name.is_empty() { "Your friend" } else { name };
    let upper = p.layout_no_wrap(
        format!("{who}   /   {grade}"),
        FontId::proportional(14. * scale),
        ink,
    );
    let trick = p.layout_no_wrap(
        result.trick.name(),
        FontId::proportional(19. * scale),
        theme.text_primary(),
    );
    let height = upper.size().y + trick.size().y + 2. * scale;
    let width = upper.size().x.max(trick.size().x);
    let rect = Rect::from_min_size(at - vec2(width, upper.size().y * 0.5), vec2(width, height));
    p.rect_filled(
        rect.expand2(vec2(12., 8.) * scale),
        5. * scale,
        theme.panel_bg(),
    );
    p.galley(rect.min, upper, ink);
    p.galley(
        rect.left_bottom() - vec2(0., trick.size().y),
        trick,
        theme.text_primary(),
    );
}

/// Where the arrow for `at` stands and which way it points: over a skier who is
/// `far` away in the picture, at the edge for one outside of it, and nowhere for
/// one who is plain to see.
pub(super) fn place(
    view: &crate::camera::View,
    at: DVec3,
    screen: Rect,
    margin: egui::Vec2,
    far: bool,
) -> Option<(Pos2, egui::Vec2)> {
    let aspect = screen.width() / screen.height().max(1.0);
    let room = screen.shrink2(margin);
    if let Some((u, v)) = view.project_uv(at, aspect) {
        let over = screen.min + screen.size() * vec2(u, v);
        if room.contains(over) {
            return far.then_some((over, vec2(0.0, 1.0)));
        }
        if !far && screen.contains(over) {
            return None;
        }
    }
    let clip = view.matrix(aspect) * (at - view.eye).as_vec3().extend(1.0);
    // Behind the camera is down, however far up the slope it is.
    let down = if clip.w < 0.0 { -clip.w } else { -clip.y };
    let way = vec2(clip.x * screen.width(), down * screen.height()).normalized();
    if !way.is_finite() || way == egui::Vec2::ZERO {
        return None;
    }
    let half = room.size() * 0.5;
    let reach = (half.x / way.x.abs().max(1e-4)).min(half.y / way.y.abs().max(1e-4));
    Some((room.center() + way * reach, way))
}
