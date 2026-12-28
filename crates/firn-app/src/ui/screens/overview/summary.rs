//! Run length and elevation on the selected line, with the launch conditions.
use super::*;
use crate::game::RunProfile;

/// Reserve space for the tallest note on this mountain, so moving between
/// lines never shifts the run buttons under the pointer.
pub(super) fn height(
    p: &egui::Painter,
    theme: &UiTheme,
    game: &GameSession,
    width: f32,
    s: f32,
) -> f32 {
    if game.overview_tab != OverviewTab::DropPoint {
        return 62. * s;
    }
    let notes = game.drop_infos.iter().map(|info| {
        p.layout(
            info.tagline.clone(),
            FontId::proportional(16. * s),
            theme.text_primary(),
            width,
        )
        .size()
        .y
    });
    notes.fold(38. * s, f32::max) + 107. * s
}

pub(super) fn draw(p: &egui::Painter, theme: &UiTheme, session: &GameSession, area: Rect, s: f32) {
    let Some(info) = session.drop_infos.get(session.settings.drop_index) else {
        return;
    };
    let units = session.settings.units;
    let show_line = session.overview_tab == OverviewTab::DropPoint;
    let summary = if show_line { &info.tagline } else { &info.name };
    let layout = |width| {
        p.layout(
            summary.to_owned(),
            FontId::proportional(16. * s),
            theme.text_primary(),
            width,
        )
    };
    let mut title = layout(area.width());
    // Balance a short last line without increasing the number of rows.
    if title.rows.len() == 2 && title.rows[1].size.x < area.width() * 0.45 {
        let width = (title.rows[0].size.x + title.rows[1].size.x) * 0.5 + 32. * s;
        let balanced = layout(width.min(area.width()));
        if balanced.rows.len() == 2 {
            title = balanced;
        }
    }
    p.hline(area.x_range(), area.top(), Stroke::new(1., theme.outline()));
    p.galley(area.min + vec2(0., 10.) * s, title, theme.text_primary());
    if show_line {
        let vertical = units.height_text(info.vertical_m.into());
        let stats = match &info.profile {
            Some(profile) if profile.level.is_some() => format!(
                "{} long   /   {vertical} vertical   /   {}° start",
                units.distance_text(profile.length_m),
                info.pitch_deg,
            ),
            _ => format!("{vertical} vertical   /   {}° at the start", info.pitch_deg),
        };
        p.text(
            area.left_bottom() - vec2(0., 83.) * s,
            Align2::LEFT_CENTER,
            stats,
            FontId::proportional(14. * s),
            theme.text_muted(),
        );
        if let Some(profile) = &info.profile {
            chart(
                p,
                theme,
                Rect::from_min_max(
                    area.left_bottom() + vec2(2., -62.) * s,
                    area.right_bottom() - vec2(2., 36.) * s,
                ),
                profile,
                s,
            );
        }
    }
    p.text(
        area.left_bottom() - vec2(0., 12.) * s,
        Align2::LEFT_CENTER,
        session.setup_summary(),
        FontId::proportional(14. * s),
        theme.text_muted(),
    );
}

pub(in crate::ui::screens) fn chart(
    p: &egui::Painter,
    theme: &UiTheme,
    r: Rect,
    profile: &RunProfile,
    s: f32,
) {
    let low = profile
        .heights
        .iter()
        .copied()
        .fold(f32::INFINITY, f32::min);
    let high = profile
        .heights
        .iter()
        .copied()
        .fold(f32::NEG_INFINITY, f32::max);
    let span = (high - low).max(1.);
    let mut mesh = egui::Mesh::default();
    let mut points = Vec::with_capacity(profile.heights.len());
    for (i, h) in profile.heights.iter().enumerate() {
        let x = r.left() + r.width() * i as f32 / (profile.heights.len() - 1) as f32;
        let y = r.bottom() - r.height() * (h - low) / span;
        let a = pos2(x, y);
        points.push(a);
        mesh.colored_vertex(a, theme.accent().gamma_multiply(0.4));
        mesh.colored_vertex(pos2(x, r.bottom()), theme.accent().gamma_multiply(0.04));
        if i > 0 {
            let j = i as u32 * 2;
            mesh.add_triangle(j - 2, j - 1, j);
            mesh.add_triangle(j, j - 1, j + 1);
        }
    }
    p.add(Shape::mesh(mesh));
    let [start, end] = [points[0], points[points.len() - 1]];
    p.add(Shape::line(points, Stroke::new(1.4 * s, theme.accent())));
    p.circle_filled(start, 2.8 * s, theme.accent_warm());
    p.circle_filled(end, 2. * s, theme.accent());
}
