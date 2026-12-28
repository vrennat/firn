//! Local shade falls away into the snow on both axes. The underlying image
//! stays untouched between the instruments, including just behind the skis.
use super::*;
use crate::game::hints::ease;

pub(super) fn shade(p: &egui::Painter, bottom: Pos2, extent: egui::Vec2, scale: f32) {
    let mut mesh = egui::Mesh::default();
    let x = extent.x.abs();
    let y = extent.y;
    let width = x + 137. * scale;
    let height = y + 87. * scale;
    const N: u32 = 12;
    for j in 0..=N {
        let v = height * j as f32 / N as f32;
        for i in 0..=N {
            let u = width * i as f32 / N as f32;
            // A soft elliptical falloff instead of a dark rectangle with a
            // moving edge. The centre sits a little inside the glass.
            let a = (u - 0.44 * x).max(0.) / (width - 0.44 * x);
            let b = (v - 0.38 * y).max(0.) / (height - 0.38 * y);
            let r = (a * a + b * b).sqrt();
            let opacity = 1. - ease((r - 0.40) / 0.60);
            let c = Color32::from_rgba_unmultiplied(15, 32, 42, (235. * opacity) as u8);
            let at = bottom + vec2(extent.x.signum() * u, -v);
            mesh.colored_vertex(at, c);
            if i > 0 && j > 0 {
                let n = j * (N + 1) + i;
                mesh.add_triangle(n - N - 2, n - N - 1, n - 1);
                mesh.add_triangle(n - 1, n - N - 1, n);
            }
        }
    }
    p.add(Shape::mesh(mesh));
}

pub(super) fn speed(p: &egui::Painter, theme: &UiTheme, game: &GameSession, scale: f32) {
    let snap = &game.last_snapshot;
    let on_rail = game.slide.is_some_and(|s| s.exit.is_none());
    let uphill = if snap.mode == SkierMode::Skiing && !on_rail {
        let surf = game.ride.hill.surface(snap.com.x, snap.com.z);
        uphill_degrees(DVec2::new(surf.dhdx, surf.dhdz), snap.velocity)
    } else {
        None
    };
    let wind = game.ride.air().at(snap.com, snap.time);
    let wind_speed = wind.x.hypot(wind.z);
    let weather = wind_speed >= 0.5 || game.ride.weather(snap.time).snow > 0.05;
    let switch = ease(game.hints.switch);
    let origin = p.clip_rect().left_bottom();
    let at = |x: f32, y: f32| origin + vec2(x, -y) * scale;
    let font = |size| FontId::proportional(size * scale);
    let (speed, unit) = game.settings.units.speed(snap.velocity.length());
    let row = if weather { 59. } else { 40. };
    // Reserve a stable alignment for three-digit speeds, a stance and the
    // weather. No speedometer movement when a hint or warning comes and goes.
    let wide = if weather || uphill.is_some() {
        1.
    } else {
        switch
    };
    let stacked = uphill.is_some() && switch > 0.;
    let height = row + 22. + if stacked { 30. } else { 0. };
    shade(p, origin, vec2(137. + wide * 94., height) * scale, scale);
    let value = p.text(
        at(27., row),
        Align2::LEFT_CENTER,
        format!("{speed:.0}"),
        FontId::monospace(35. * scale),
        theme.text_primary(),
    );
    p.text(
        pos2(value.right() + 5. * scale, value.center().y + 5. * scale),
        Align2::LEFT_CENTER,
        unit,
        font(15.),
        theme.text_muted(),
    );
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
    if weather {
        p.text(
            at(29., 26.),
            Align2::LEFT_CENTER,
            game.active_weather().name,
            font(14.),
            theme.text_primary(),
        );
        if wind_speed >= 0.5 {
            let speed_text = game.settings.units.speed_text(wind_speed);
            let wind_rect = p.text(
                at(222., 26.),
                Align2::RIGHT_CENTER,
                speed_text,
                font(14.),
                theme.text_primary(),
            );
            // Wind relative to camera heading, up for a tailwind.
            let fwd = game.last_view.direction.with_y(0.).normalize_or(DVec3::Z);
            let right = fwd.cross(DVec3::Y).normalize_or(DVec3::X);
            let d =
                vec2(wind.dot(right) as f32, -wind.dot(fwd) as f32).normalized() * (5.8 * scale);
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
}
