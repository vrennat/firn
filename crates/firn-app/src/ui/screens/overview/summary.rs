//! Run length and elevation on the selected line, with the launch conditions.
use super::*;
use crate::game::RunProfile;

pub(super) fn draw(
    p: &egui::Painter,
    theme: &UiTheme,
    session: &GameSession,
    screen: Rect,
    scale: f32,
) {
    let Some(info) = session.drop_infos.get(session.settings.drop_index) else {
        return;
    };
    let units = session.settings.units;
    let width = (368. * scale).min(screen.width() * 0.39);
    let s = scale.min(width / 336.);
    let inner = width - 36. * s;
    let stats = [
        format!("{} ASL", units.height_text(info.elevation_m.into())),
        format!("{} VERT", units.height_text(info.vertical_m.into())),
        format!("{}° START", info.pitch_deg),
    ]
    .map(|label| {
        p.layout_no_wrap(
            label.to_uppercase(),
            FontId::monospace(11. * s),
            theme.accent_warm(),
        )
    });
    let conditions = format!(
        "{}   •   {}   •   {}",
        session.active_weather().name,
        session.settings.ski.name(),
        session.settings.time_of_day.label(),
    );
    let body = |text, ink| p.layout(text, FontId::proportional(12. * s), ink, inner);
    let note = body(info.tagline.clone(), theme.text_muted());
    let setup = body(conditions, theme.accent());
    let len = info.profile.as_ref().map(|profile| {
        p.layout_no_wrap(
            units.distance_text(profile.length_m),
            FontId::monospace(12. * s),
            theme.text_primary(),
        )
    });
    let name = p.layout(
        info.name.to_uppercase(),
        FontId::proportional(16. * s),
        theme.text_primary(),
        inner - len.as_ref().map_or(0., |l| l.size().x + 12. * s),
    );
    let chart_h = if info.profile.is_some() { 42. * s } else { 0. };
    let height =
        name.size().y + stats[0].size().y + note.size().y + setup.size().y + chart_h + 44. * s;
    let card = Rect::from_min_size(
        screen.right_bottom() - vec2(width + 28. * scale, height + 52. * scale),
        vec2(width, height),
    );
    paint_slant_rect(
        p,
        card,
        theme.slant * 0.6 * s,
        theme.panel_bg(),
        Stroke::new(1.25 * s, theme.accent()),
    );
    let mut at = card.min + vec2(18., 12.) * s;
    if let Some(length) = len {
        p.galley(
            at + vec2(inner - length.size().x, 3. * s),
            length,
            Color32::WHITE,
        );
    }
    let name_h = name.size().y;
    p.galley(at, name, Color32::WHITE);
    at.y += name_h + 5. * s;
    // Space the three facts by their measured widths. The degree and
    // its label belong together, even at fractional UI scales.
    let gap = (inner - stats.iter().map(|g| g.size().x).sum::<f32>()) * 0.5;
    let row_h = stats[0].size().y;
    let mut x = at.x;
    for line in stats {
        let width = line.size().x;
        p.galley(pos2(x, at.y), line, Color32::WHITE);
        x += width + gap;
    }
    at.y += row_h + 9. * s;
    if let Some(profile) = &info.profile {
        let r = Rect::from_min_size(
            at + vec2(2., 2.) * s,
            vec2(inner - 4. * s, chart_h - 11. * s),
        );
        chart(p, theme, r, profile, s);
        at.y += chart_h;
    }
    p.galley(at, note.clone(), Color32::WHITE);
    at.y += note.size().y + 6. * s;
    p.galley(at, setup, Color32::WHITE);
}

fn chart(p: &egui::Painter, theme: &UiTheme, r: Rect, profile: &RunProfile, s: f32) {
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
    for i in 1..4 {
        let x = r.left() + r.width() * i as f32 / 4.;
        p.line_segment(
            [pos2(x, r.top()), pos2(x, r.bottom())],
            Stroke::new(s, theme.outline()),
        );
    }
    let [start, end] = [points[0], points[points.len() - 1]];
    p.add(Shape::line(points, Stroke::new(1.4 * s, theme.accent())));
    p.circle_filled(start, 2.8 * s, theme.accent_warm());
    p.circle_filled(end, 2. * s, theme.accent());
}
