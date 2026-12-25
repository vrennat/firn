//! The other player: a line in the corner, and where they are when they are out
//! of sight or far away.

use super::*;

/// Nearer than this a skier in the picture is seen well enough, m.
const FAR: f64 = 40.;
/// Above the middle of the body, m.
const ABOVE: f64 = 1.4;

pub(super) fn paint(ctx: &egui::Context, theme: &UiTheme, session: &GameSession, scale: f32) {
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
        let font = FontId::proportional(11.0 * scale);
        let galley = painter.layout_no_wrap(text, font, theme.text_primary());
        let rect = align.anchor_size(at, galley.size());
        let plate = rect.expand2(vec2(5.0, 2.5) * scale);
        painter.rect_filled(plate, 3.0 * scale, Color32::from_black_alpha(110));
        painter.galley(rect.min, galley, Color32::WHITE);
        rect
    };
    let corner = pos2(screen.right() - 14.0 * scale, screen.top() + 14.0 * scale);
    let line = company.line.to_uppercase();
    let line = text(corner, Align2::RIGHT_CENTER, line);
    let dot = pos2(line.left() - 12.0 * scale, corner.y);
    painter.circle(
        dot,
        3.2 * scale,
        color,
        Stroke::new(1.0 * scale, Color32::from_black_alpha(170)),
    );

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
    let far = session.settings.units.distance_text(away);
    let align = match points {
        p if p.x > 0.7 => Align2::RIGHT_CENTER,
        p if p.x < -0.7 => Align2::LEFT_CENTER,
        _ => Align2::CENTER_CENTER,
    };
    text(label, align, far);
}

/// Where the arrow for `at` stands and which way it points: over a skier who is
/// `far` away in the picture, at the edge for one outside of it, and nowhere for
/// one who is plain to see.
fn place(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arrow_points_where_the_other_skier_is() {
        // Looking south, so east is on the left.
        let view = crate::camera::View {
            eye: DVec3::ZERO,
            direction: DVec3::Z,
            fov: 60.,
            ..Default::default()
        };
        let room = Rect::from_min_size(pos2(0., 0.), vec2(1600., 1000.));
        let at = |x, y, z, far| place(&view, DVec3::new(x, y, z), room, egui::Vec2::ZERO, far);
        assert_eq!(at(0., 0., 20., false), None);
        let (over, down) = at(0., 0., 100., true).unwrap();
        assert!((over - room.center()).length() < 1. && down.y == 1.);
        for (x, z) in [(1., 0.1), (9., -1.), (30., 1.)] {
            let (left, way) = at(x, 0., z, false).unwrap();
            assert!(left.x < 1. && way.x < -0.9, "{left} {way}");
            let (right, way) = at(-x, 0., z, false).unwrap();
            assert!(right.x > 1599. && way.x > 0.9, "{right} {way}");
        }
        // Up the slope behind the player is at the bottom, not in the sky.
        let (edge, _) = at(0.5, 8., -30., false).unwrap();
        assert!(room.expand(1.).contains(edge) && edge.y > 999.);
    }
}
