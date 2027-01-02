//! Each visible row is independent. The highlight follows its current
//! choice, and the outline and arrows show which row takes horizontal input.
use super::*;
use crate::{
    character::look::Part,
    game::{GearRow, wardrobe::Row},
    ui::prompts::paint_badge,
};
use egui::Mesh;
use firn_sim::ski::SkiShape;

pub(super) const SKI_STRIPE: Color32 = Color32::from_rgb(38, 82, 107);
pub(super) const SUN: Color32 = Color32::from_rgb(255, 247, 200);

// Shared edges inside a mesh stay solid at fractional DPI. Painting each
// cross-section as a separate antialiased shape leaves a row of seams.
fn quad(mesh: &mut Mesh, vertices: [Pos2; 4], inks: [Color32; 4]) {
    let first = mesh.vertices.len() as u32;
    for (point, color) in vertices.into_iter().zip(inks) {
        mesh.colored_vertex(point, color);
    }
    mesh.add_triangle(first, first + 1, first + 2);
    mesh.add_triangle(first, first + 2, first + 3);
}

fn tile(
    ui: &Ui,
    rect: Rect,
    id: (&str, usize),
    active: bool,
    focused: bool,
    theme: &UiTheme,
    scale: f32,
) -> bool {
    let hit = ui
        .interact(rect, ui.scope_id().with(id), egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    let fill = if active || hit.hovered() {
        theme.panel_hi()
    } else {
        theme.well()
    };
    p.rect_filled(rect, 5., fill);
    if active && !focused {
        let c = rect.center_bottom() - vec2(0., 2. * scale);
        let v = vec2(rect.width() * 0.23, 0.);
        p.line_segment([c - v, c + v], Stroke::new(2. * scale, theme.accent()));
    } else if active {
        p.rect_stroke(
            rect,
            5.,
            Stroke::new(1.6 * scale, theme.accent()),
            egui::StrokeKind::Inside,
        );
    }
    hit.clicked()
}

// Use the actual planform, including the progressive sidecut and tapered tips.
fn ski(p: &egui::Painter, rect: Rect, shape: &SkiShape, ink: Color32) {
    // A short window with only the starter kit gives each pair a
    // wide, shallow slot. Run the tips to the right in that space.
    let sideways = rect.width() > 1.5 * rect.height();
    let px = if sideways {
        (rect.width() / 1.95).min(rect.height() / 0.44)
    } else {
        (rect.height() / 1.95).min(rect.width() / 0.40)
    };
    let at = |x, y| {
        if sideways {
            let c = rect.center();
            c + vec2(c.y - y, x - c.x)
        } else {
            pos2(x, y)
        }
    };
    let (fringe, binding) = if sideways {
        (vec2(0., 0.78), vec2(0.097, 0.067))
    } else {
        (vec2(0.78, 0.), vec2(0.067, 0.097))
    };
    let twin = shape.rise_tip == shape.rise_tail;
    for side in [-1., 1.] {
        let x = rect.center().x + side * px * 0.112;
        let start = rect.center().y + px * shape.length as f32 * 0.5;
        let edge = |i: usize, sign: f32| {
            let s = shape.length * i as f64 / 36.;
            at(
                x + sign * shape.half_width(s + shape.tail()) as f32 * px * 1.25,
                start - s as f32 * px,
            )
        };
        let mut mesh = Mesh::default();
        for i in 0..36 {
            let dye = if (28..31).contains(&i) || (twin && (5..8).contains(&i)) {
                SKI_STRIPE
            } else {
                ink
            };
            let [a, b, c, d] = [edge(i, -1.), edge(i + 1, -1.), edge(i + 1, 1.), edge(i, 1.)];
            quad(&mut mesh, [a, b, c, d], [dye; 4]);
            let fade = [dye, dye, Color32::TRANSPARENT, Color32::TRANSPARENT];
            quad(&mut mesh, [b, a, a - fringe, b - fringe], fade);
            quad(&mut mesh, [d, c, c + fringe, d + fringe], fade);
        }
        p.add(Shape::mesh(mesh));
        let mid = start + shape.tail() as f32 * px;
        for offset in [-0.119, 0.122] {
            p.rect_filled(
                Rect::from_center_size(at(x, mid - offset * px), binding * px),
                1.,
                Color32::from_rgb(3, 19, 40),
            );
        }
    }
}

fn light(p: &egui::Painter, rect: Rect, time: TimeOfDay) {
    use TimeOfDay::*;
    let (high, low, x, y) = match time {
        Dawn => ([57, 75, 134], [246, 160, 117], 0.24, 0.58),
        Morning => ([53, 139, 196], [255, 226, 159], 0.30, 0.36),
        Midday => ([21, 117, 207], [164, 226, 247], 0.53, 0.22),
        LowSun => ([47, 94, 161], [255, 190, 82], 0.71, 0.44),
        Alpenglow => ([87, 59, 133], [250, 116, 93], 0.76, 0.63),
        Night => ([8, 16, 46], [46, 82, 142], 0.68, 0.28),
    };
    let at = |x: f32, y: f32| {
        pos2(
            rect.left() + rect.width() * x,
            rect.top() + rect.height() * y,
        )
    };
    let rgb = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
    let mut sky = Mesh::default();
    quad(
        &mut sky,
        [at(0., 0.), at(1., 0.), at(1., 1.), at(0., 1.)],
        [rgb(high), rgb(high), rgb(low), rgb(low)],
    );
    p.add(Shape::mesh(sky));
    let rad = rect.height().min(rect.width()) * 0.115;
    let sun = at(x, y);
    if time == Night {
        for (x, y) in [
            (0.14, 0.28),
            (0.27, 0.15),
            (0.38, 0.42),
            (0.51, 0.24),
            (0.88, 0.36),
            (0.83, 0.10),
        ] {
            p.circle_filled(at(x, y), rad * 0.12, Color32::WHITE);
        }
        p.circle_filled(sun, rad, Color32::from_rgb(204, 233, 255));
        p.circle_filled(
            sun + vec2(-0.43, -0.36) * rad,
            rad * 0.92,
            Color32::from_rgb(17, 34, 75),
        );
    } else {
        p.circle_filled(
            sun,
            rad * 1.62,
            Color32::from_rgba_unmultiplied(255, 216, 130, 48),
        );
        p.circle_filled(sun, rad, SUN);
    }
    let ridge = [
        (0., 0.64),
        (0.17, 0.72),
        (0.42, 0.48),
        (0.51, 0.61),
        (0.59, 0.57),
        (0.78, 0.75),
        (1., 0.55),
    ];
    let shadow = Color32::from_rgb(15, 31, 55);
    let mut peaks = Mesh::default();
    for pair in ridge.windows(2) {
        let [(x, y), (u, v)] = [pair[0], pair[1]];
        let tint = if (v < y) == (x < 0.4) {
            shadow
        } else {
            Color32::from_rgb(34, 58, 95)
        };
        quad(
            &mut peaks,
            [at(x, y), at(u, v), at(u, 1.), at(x, 1.)],
            [tint; 4],
        );
    }
    p.add(Shape::mesh(peaks));
    p.add(Shape::convex_polygon(
        vec![
            at(0.42, 0.48),
            at(0.53, 0.73),
            at(0.43, 0.64),
            at(0.33, 0.68),
        ],
        Color32::from_rgba_unmultiplied(200, 225, 251, 145),
        Stroke::NONE,
    ));
    p.add(Shape::convex_polygon(
        vec![at(0., 0.74), at(1., 0.98), at(1., 1.), at(0., 1.)],
        shadow,
        Stroke::NONE,
    ));
}

/// Keep the differences between skis with the same waist visible. Preset
/// geometry supplies the numbers and the silhouettes, not a separate UI table.
fn feel(ski: SkiPreset) -> (&'static str, &'static str) {
    match ski {
        SkiPreset::Carver => ("Tight turns on firm snow", "Camber"),
        SkiPreset::AllMountain => ("Balanced turns on and off the piste", "Tip rocker"),
        SkiPreset::Compact => ("Short and easy to turn in tight spaces", "Tip rocker"),
        SkiPreset::Powder => ("Wide turns in deep snow", "Dual rocker"),
        SkiPreset::Float => ("Long, stiff skis for open snowfields", "Tip rocker"),
        SkiPreset::UltraCompact => ("Quick turns on gentle slopes", "Short twin"),
        SkiPreset::TwinTip => ("Raised tails float in switch", "Twin tip"),
        SkiPreset::FlatTail => ("Low tails cut deeper in switch", "Flat tail"),
    }
}

pub(super) fn draw(
    ui: &mut Ui,
    theme: &UiTheme,
    session: &GameSession,
    device: InputDevice,
    height: f32,
    scale: f32,
) -> UiCommand {
    let (bounds, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::hover());
    let p = ui.painter();
    let width = bounds.width();
    let s = scale.min(width / 370.).min(height / 300.);
    let gap = 4. * s;
    let content = height.min(490. * s);
    let heading_h = 24. * s;
    let detail_h = 52. * s;
    let poles_h = 32. * s;
    let space = content - 3. * (heading_h + gap) - detail_h - poles_h - 6. * s;
    let skis_h = space * 0.56;
    let time_h = space - skis_h;
    let left = bounds.left();
    let top = bounds.top();
    let poles_top = top + heading_h + gap + skis_h + detail_h;
    let light_top = poles_top + heading_h + gap + poles_h + 6. * s;

    let heading = |y, title: &str, row| {
        let focus = session.menus.gear_row == row;
        let center = pos2(left, y + heading_h * 0.5);
        p.text(
            center,
            Align2::LEFT_CENTER,
            title,
            FontId::proportional(16. * s),
            if focus {
                theme.text_primary()
            } else {
                theme.text_muted()
            },
        );
        if focus {
            let glyph = PromptGlyph::Horizontal;
            let style = session.pad_style();
            let size = 0.86 * s;
            let w = glyph.width(device, style, size);
            paint_badge(
                p,
                theme,
                center + vec2(width - w, 0.),
                glyph,
                device,
                style,
                size,
            );
        }
    };
    let label = |rect: Rect, text: &str, y: f32| {
        let measure = p.layout_no_wrap(
            text.into(),
            FontId::proportional(14. * s),
            theme.text_primary(),
        );
        let fit = ((rect.width() - 6. * s) / measure.size().x).min(1.);
        p.text(
            pos2(rect.center().x, y),
            Align2::CENTER_CENTER,
            text,
            FontId::proportional(14. * s * fit),
            theme.text_primary(),
        );
    };
    let mut cmd = UiCommand::None;
    heading(top, "Skis", GearRow::Skis);
    let skis = SkiPreset::ALL
        .into_iter()
        .filter(|&ski| session.settings.progress.ski(ski));
    let pitch = (width + gap) / skis.clone().count().max(1) as f32;
    let skis_top = top + heading_h + gap;
    for (i, preset) in skis.enumerate() {
        let rect = Rect::from_min_size(
            pos2(left + i as f32 * pitch, skis_top),
            vec2(pitch - gap, skis_h),
        );
        let active = session.settings.ski == preset;
        if tile(
            ui,
            rect,
            ("ski", i),
            active,
            session.menus.gear_row == GearRow::Skis,
            theme,
            s,
        ) {
            cmd = UiCommand::SelectSki(preset);
        }
        let padding = if skis_h < 90. * s { 4. } else { 7. };
        let inset = rect.shrink2(vec2(5., padding) * s);
        let drawing = Rect::from_min_max(inset.min, inset.max - vec2(0., 29. * s));
        ski(
            p,
            drawing,
            &SkiShape::preset(preset),
            if active {
                theme.accent()
            } else {
                theme.text_muted()
            },
        );
        // Keep all the pairs in the same horizontal row. Let compound
        // names wrap at a space or hyphen before shrinking the type.
        let name = preset.name();
        let max_width = rect.width() - 6. * s;
        let size = 13. * s;
        let widest = name
            .split_inclusive(['-', ' '])
            .map(|word| {
                p.layout_no_wrap(
                    word.trim().into(),
                    FontId::proportional(size),
                    theme.text_primary(),
                )
                .size()
                .x
            })
            .fold(0., f32::max);
        let font = FontId::proportional(size * (max_width / (widest + 1.)).min(1.));
        let mut job =
            egui::text::LayoutJob::simple(name.into(), font, theme.text_primary(), max_width);
        job.halign = egui::Align::Center;
        let name = p.layout_job(job);
        let y = rect.bottom() - 18. * s - 0.5 * name.size().y;
        p.galley(pos2(rect.center().x, y), name, theme.text_primary());
    }

    let shape = SkiShape::preset(session.settings.ski);
    let (description, profile) = feel(session.settings.ski);
    let detail = pos2(left, skis_top + skis_h);
    p.text(
        detail + vec2(0., 15. * s),
        Align2::LEFT_CENTER,
        description,
        FontId::proportional(16. * s),
        theme.text_primary(),
    );
    let radius = (shape.radius * 10.).round() / 10.;
    let specs = format!(
        "{:.0} cm   /   {:.0} mm waist   /   {radius} m radius   /   {profile}",
        shape.length * 100.,
        shape.waist * 1000.
    );
    p.text(
        detail + vec2(0., 35. * s),
        Align2::LEFT_CENTER,
        specs,
        FontId::proportional(13.5 * s),
        theme.text_muted(),
    );

    heading(poles_top, "Poles", GearRow::Poles);
    let preview = Rect::from_min_size(
        pos2(left + width - 223. * s, poles_top),
        vec2(159. * s, heading_h),
    );
    let hit = ui
        .interact(
            preview,
            ui.scope_id().with("pole_preview"),
            egui::Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if hit.clicked() {
        cmd = UiCommand::PreviewPoles;
    }
    let glyph = PromptGlyph::NextOutfit;
    let style = session.pad_style();
    let start = preview.left_center();
    paint_badge(p, theme, start, glyph, device, style, s * 0.86);
    p.text(
        start + vec2(glyph.width(device, style, s * 0.86) + 7. * s, 0.),
        Align2::LEFT_CENTER,
        "Preview & colours",
        FontId::proportional(14. * s),
        if hit.hovered() {
            theme.text_primary()
        } else {
            theme.accent()
        },
    );
    let poles = Part::Poles
        .styles()
        .iter()
        .enumerate()
        .filter(|&(i, _)| Row::Style.offered(Part::Poles, i, session.settings.progress));
    let pitch = (width + gap) / poles.clone().count().max(1) as f32;
    for (column, (i, style)) in poles.enumerate() {
        let rect = Rect::from_min_size(
            pos2(left + column as f32 * pitch, poles_top + heading_h + gap),
            vec2(pitch - gap, poles_h),
        );
        if tile(
            ui,
            rect,
            ("pole", i),
            usize::from(session.settings.look.part(Part::Poles).style) == i,
            session.menus.gear_row == GearRow::Poles,
            theme,
            s,
        ) {
            cmd = UiCommand::SelectPoles(i);
        }
        label(rect, style.name, rect.center().y);
    }

    if session.lobby.shared {
        heading(light_top, "Shared sky", GearRow::Light);
        p.text(
            pos2(left, light_top + heading_h + gap),
            Align2::LEFT_TOP,
            "Light and weather change for everyone. See Conditions.",
            FontId::proportional(15. * s),
            theme.text_muted(),
        );
        return cmd;
    }
    heading(light_top, "Time of day", GearRow::Light);
    let pitch = (width + gap) / TimeOfDay::ALL.len() as f32;
    for (i, time) in TimeOfDay::ALL.into_iter().enumerate() {
        let rect = Rect::from_min_size(
            pos2(left + i as f32 * pitch, light_top + heading_h + gap),
            vec2(pitch - gap, time_h),
        );
        let active = session.settings.run.time_of_day == time;
        if tile(
            ui,
            rect,
            ("light", i),
            active,
            session.menus.gear_row == GearRow::Light,
            theme,
            s,
        ) {
            cmd = UiCommand::SelectTimeOfDay(time);
        }
        // Leave the sky enough height for the sun to clear the peaks.
        let (pad, text_h, caption, hour) = if time_h < 74. * s {
            (3., 28.5, 23.5, 10.5)
        } else {
            (4., 36., 30., 13.)
        };
        let inset = rect.shrink(pad * s);
        light(
            p,
            Rect::from_min_max(inset.min, inset.max - vec2(0., text_h * s)),
            time,
        );
        label(rect, time.label(), rect.bottom() - caption * s);
        p.text(
            rect.center_bottom() - vec2(0., hour * s),
            Align2::CENTER_CENTER,
            time.hour_label(),
            FontId::monospace(12. * s),
            if active {
                theme.accent()
            } else {
                theme.text_muted()
            },
        );
    }
    cmd
}
