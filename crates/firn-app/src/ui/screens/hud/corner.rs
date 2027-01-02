//! Keep the snow visible right up to the lettering, even on bright runs.
use super::*;
use crate::game::hints::{contact::Edge, ease};

/// Put the shadow behind just this group of labels and button glyphs.
/// Reuse the laid-out text, including each cue's current opacity. A single
/// pass behind the group keeps neighbouring strokes off the key faces.
pub(crate) fn on_snow<T>(p: &egui::Painter, scale: f32, draw: impl FnOnce() -> T) -> T {
    let behind = p.add(Shape::Noop);
    let result = draw();
    let px = (0.85 * scale).max(1. / p.pixels_per_point());
    p.ctx().graphics_mut(|g| {
        let layer = g.entry(p.layer_id());
        let mut shadows = Vec::new();
        for item in layer.all_entries().skip(behind.0 + 1) {
            match &item.shape {
                Shape::Text(text) => {
                    let opacity = f32::from(text.fallback_color.a()) / 255.;
                    for (x, y, alpha) in [
                        (-1., 0., 158),
                        (1., 0., 158),
                        (0., -1., 122),
                        (0., 1.3, 224),
                    ] {
                        let ink = Color32::from_rgba_unmultiplied(9, 22, 33, alpha);
                        shadows.push(Shape::galley_with_override_text_color(
                            text.pos + vec2(x, y) * px,
                            text.galley.clone(),
                            ink.gamma_multiply(opacity),
                        ));
                    }
                }
                Shape::LineSegment { .. } | Shape::Path(_) | Shape::Circle(_) | Shape::Rect(_) => {
                    let mut glyph = item.shape.clone();
                    egui::epaint::shape_transform::adjust_colors(&mut glyph, |ink| {
                        *ink = Color32::from_black_alpha(ink.a()).gamma_multiply(0.68);
                    });
                    glyph.translate(vec2(0., px));
                    shadows.push(glyph);
                }
                _ => {}
            }
        }
        layer.set(behind, p.clip_rect(), Shape::Vec(shadows));
    });
    result
}

/// The left edge stays clear of the landing and rail alignment cues.
pub(super) fn combo(p: &egui::Painter, theme: &UiTheme, score: &crate::game::score::Score, s: f32) {
    let Some((action, gain)) = &score.last else {
        return;
    };
    let at = p.clip_rect().left_top() + vec2(28., 79.) * s;
    let color = if *gain == 0 {
        theme.accent_warm()
    } else {
        theme.accent()
    };
    // On the first link the large pending total is the whole gain.
    // Banking clears that total, so keep the amount in the notice.
    let label = if *gain == 0 || score.links == 1 {
        action.clone()
    } else {
        format!("{action}  +{gain}")
    };
    p.text(
        at,
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(17. * s),
        color,
    );
    if score.pending == 0 {
        return;
    }
    let total = p.text(
        at + vec2(0., 27.) * s,
        Align2::LEFT_CENTER,
        score.pending.to_string(),
        FontId::monospace(29. * s),
        theme.text_primary(),
    );
    if score.links > 1 {
        p.text(
            total.right_center() + vec2(9., 2.) * s,
            Align2::LEFT_CENTER,
            format!("×{}", score.multiplier),
            FontId::proportional(22. * s),
            theme.accent_warm(),
        );
    }
    let start = at + vec2(0., 49.) * s;
    let length = vec2(138., 0.) * s;
    for (width, ink) in [
        (1., Color32::from_black_alpha(112)),
        (score.remaining, color),
    ] {
        p.line_segment([start, start + length * width], Stroke::new(2.5 * s, ink));
    }
}

pub(crate) fn speed_value(
    p: &egui::Painter,
    theme: &UiTheme,
    (speed, unit): (f64, &str),
    scale: f32,
) {
    // Keep the speed fixed through jumps and changes in wind.
    let value = p.text(
        p.clip_rect().left_bottom() + vec2(27., -59.) * scale,
        Align2::LEFT_CENTER,
        format!("{speed:.0}"),
        FontId::monospace(35. * scale),
        theme.text_primary(),
    );
    p.text(
        pos2(value.right() + 5. * scale, value.center().y + 5. * scale),
        Align2::LEFT_CENTER,
        unit,
        FontId::proportional(15. * scale),
        theme.text_primary(),
    );
}

pub(super) fn speed(p: &egui::Painter, theme: &UiTheme, game: &GameSession, scale: f32) {
    let snap = &game.last_snapshot;
    let on_rail = game.segment.slide.is_some_and(|s| s.exit.is_none());
    let uphill = if snap.mode == SkierMode::Skiing && !on_rail {
        let surf = game.ride.hill.surface(snap.com.x, snap.com.z);
        uphill_degrees(DVec2::new(surf.dhdx, surf.dhdz), snap.velocity)
    } else {
        None
    };
    let wind = game.ride.air().at(snap.com, snap.time);
    let wind_speed = wind.x.hypot(wind.z);
    let contact = game.hints.underfoot.shown;
    let switch = ease(game.hints.switch);
    let origin = p.clip_rect().left_bottom();
    let at = |x: f32, y: f32| origin + vec2(x, -y) * scale;
    let font = |size| FontId::proportional(size * scale);
    speed_value(
        p,
        theme,
        game.settings.ui.units.speed(snap.velocity.length()),
        scale,
    );
    let row = 59.;
    let stacked = uphill.is_some() && switch > 0.;
    if switch > 0. {
        let mut stance = p.clone();
        stance.set_opacity(switch);
        let accent = theme.accent();
        let stroke = Stroke::new(1.65 * scale, accent);
        let c = at(155., row - 3.);
        for d in [-1., 1.] {
            let tip = c + vec2(8., -3.5) * (d * scale);
            stance.add(Shape::line(
                vec![
                    tip - vec2(15., 0.) * (d * scale),
                    tip,
                    tip - vec2(4., 4.) * (d * scale),
                ],
                stroke,
            ));
        }
        stance.text(
            at(170., row - 3.),
            Align2::LEFT_CENTER,
            "Switch",
            font(16.),
            accent,
        );
    }
    if let Some(degrees) = uphill {
        let pos = if stacked {
            at(28., row + 34.)
        } else {
            at(137., row - 3.)
        };
        p.text(
            pos,
            Align2::LEFT_CENTER,
            format!("Uphill +{degrees}°"),
            font(17.),
            theme.accent_warm(),
        );
    }
    if let Some(snow) = contact {
        p.text(
            at(29., 26.),
            Align2::LEFT_CENTER,
            snow.label(),
            font(14.),
            theme.text_primary(),
        );
        let state = match snow.edge {
            Edge::Grip => Some(("Grip", theme.accent())),
            Edge::Skid => Some(("Skid", theme.accent_warm())),
            Edge::Glide => None,
        };
        if let Some((label, color)) = state {
            p.text(at(105., 26.), Align2::LEFT_CENTER, label, font(14.), color);
        }
    }
    if wind_speed >= 0.5 {
        let speed_text = game.settings.ui.units.speed_text(wind_speed);
        let wind_rect = p.text(
            at(243., 26.),
            Align2::RIGHT_CENTER,
            speed_text,
            font(14.),
            theme.text_primary(),
        );
        // Wind relative to camera heading, up for a tailwind.
        let fwd = game.last_view.direction.with_y(0.).normalize_or(DVec3::Z);
        let right = fwd.cross(DVec3::Y).normalize_or(DVec3::X);
        let d = vec2(wind.dot(right) as f32, -wind.dot(fwd) as f32).normalized() * (5.8 * scale);
        let c = wind_rect.left_center() - vec2(12. * scale, 0.);
        let ink = Stroke::new(1.5 * scale, theme.accent());
        p.line_segment([c - d, c + d], ink);
        p.add(Shape::line(
            vec![
                c + d * 0.22 + d.rot90() * 0.62,
                c + d,
                c + d * 0.22 - d.rot90() * 0.62,
            ],
            ink,
        ));
    }
}
