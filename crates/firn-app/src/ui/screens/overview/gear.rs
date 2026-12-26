//! A single viewport. Horizontal input changes skis, vertical input follows
//! the light down the first column, then down the second.
use super::*;
use egui::Mesh;
use firn_sim::ski::SkiShape;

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

fn tile(ui: &Ui, rect: Rect, id: (&str, usize), active: bool, accent: Color32, scale: f32) -> bool {
    let hit = ui.interact(rect, ui.scope_id().with(id), egui::Sense::click());
    let p = ui.painter();
    let (fill, line) = if active {
        (
            Color32::from_rgb(22, 48, 78),
            Stroke::new(1.65 * scale, accent),
        )
    } else if hit.hovered() {
        (
            Color32::from_rgb(24, 48, 78),
            Stroke::new(scale, accent.gamma_multiply(0.74)),
        )
    } else {
        (
            Color32::from_rgba_unmultiplied(5, 15, 33, 180),
            Stroke::new(scale, Color32::from_rgb(48, 73, 103)),
        )
    };
    paint_slant_rect(p, rect, 0., fill, line);
    if active {
        p.rect_filled(
            Rect::from_min_size(rect.min, vec2(3. * scale, rect.height())),
            0.,
            accent,
        );
    }
    hit.clicked()
}

fn heading(p: &egui::Painter, row: Rect, title: &str, keys: &str, ink: Color32, scale: f32) {
    p.text(
        row.left_center(),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(13. * scale),
        ink,
    );
    p.text(
        row.right_center(),
        Align2::RIGHT_CENTER,
        keys,
        FontId::monospace(10.5 * scale),
        Color32::from_rgb(172, 198, 218),
    );
}

// Use the actual planform, including the progressive sidecut and tapered tips.
fn ski(p: &egui::Painter, rect: Rect, shape: &SkiShape, ink: Color32) {
    let px = (rect.width() / 1.90).min(rect.height() / 0.40);
    for side in [-1., 1.] {
        let y = rect.center().y + side * px * 0.112;
        let start = rect.center().x - px * shape.length as f32 * 0.5;
        let edge = |i: usize, sign: f32| {
            let s = shape.length * i as f64 / 36.;
            pos2(
                start + s as f32 * px,
                y + sign * shape.half_width(s + shape.tail()) as f32 * px * 1.25,
            )
        };
        let mut mesh = Mesh::default();
        let fringe = vec2(0., 0.78);
        for i in 0..36 {
            let dye = if (28..31).contains(&i) {
                Color32::from_rgb(38, 82, 107)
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
        let mid = start - shape.tail() as f32 * px;
        for x in [-0.119, 0.122] {
            p.rect_filled(
                Rect::from_center_size(pos2(mid + x * px, y), vec2(0.097 * px, 0.067 * px)),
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
        p.circle_filled(sun, rad, Color32::from_rgb(255, 247, 200));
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

pub(super) fn draw(
    ui: &mut Ui,
    theme: &UiTheme,
    session: &GameSession,
    height: f32,
    scale: f32,
) -> UiCommand {
    let (bounds, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::hover());
    let p = ui.painter();
    let scale = scale.min(bounds.width() / 317.).min(height / 345.);
    let width = bounds.width();
    let gap = 8. * scale;
    let title = 24. * scale;
    let use_height = height.min(480. * scale);
    let top = bounds.top() + 2. * scale;
    let row = |y, h| Rect::from_min_size(pos2(bounds.left(), y), vec2(width, h));
    heading(
        p,
        row(top, title),
        "SKIS",
        "LEFT / RIGHT",
        theme.accent(),
        scale,
    );
    let mut cmd = UiCommand::None;
    // Three to a row. With the reward track on, what is locked is not here.
    let mut skis = SkiPreset::ALL.to_vec();
    skis.retain(|&s| session.settings.progress.ski(s));
    let tile_h = use_height * 0.156;
    let tile_w = (width - 2. * gap) / 3.;
    let skis_top = top + title + gap * 0.5;
    let rows = skis.len().div_ceil(3) as f32;
    for (i, preset) in skis.into_iter().enumerate() {
        let active = session.settings.ski == preset;
        let shape = SkiShape::preset(preset);
        let at = pos2(
            bounds.left() + (i % 3) as f32 * (tile_w + gap),
            skis_top + (i / 3) as f32 * (tile_h + gap),
        );
        let rect = Rect::from_min_size(at, vec2(tile_w, tile_h));
        if tile(ui, rect, ("ski", i), active, theme.accent(), scale) {
            cmd = UiCommand::SelectSki(preset);
        }
        let ink = if active {
            theme.accent()
        } else {
            theme.text_muted()
        };
        let center = rect.center();
        ski(
            p,
            Rect::from_center_size(center, vec2(tile_w * 0.80, tile_h * 0.4)),
            &shape,
            ink,
        );
        p.text(
            center - vec2(0., tile_h * 0.31),
            Align2::CENTER_CENTER,
            preset.name(),
            FontId::proportional(13.7 * scale),
            theme.text_primary(),
        );
        p.text(
            center + vec2(0., tile_h * 0.31),
            Align2::CENTER_CENTER,
            format!("{:.0} mm", shape.waist * 1000.),
            FontId::monospace(11. * scale),
            ink,
        );
    }
    let shape = SkiShape::preset(session.settings.ski);
    let profile = match session.settings.ski {
        SkiPreset::Carver => "Twin tip • Camber",
        SkiPreset::AllMountain | SkiPreset::Compact | SkiPreset::Float => "Tip rocker",
        SkiPreset::Powder => "Dual rocker",
    };
    let specs = format!(
        "{:.0} cm     /     {:.0} m radius     /     {profile}",
        shape.length * 100.,
        shape.radius
    );
    let base = skis_top + rows * (tile_h + gap) - gap;
    let h = use_height * 0.075;
    p.text(
        row(base, h).center(),
        Align2::CENTER_CENTER,
        specs,
        FontId::proportional(12.5 * scale),
        theme.text_muted(),
    );
    let label_top = base + h + gap;
    heading(
        p,
        row(label_top, title),
        "TIME OF DAY",
        "UP / DOWN",
        theme.accent_warm(),
        scale,
    );
    let times_top = label_top + title + gap * 0.5;
    let times_h = (bounds.top() + use_height - 3. * scale - times_top - 2. * gap) / 3.;
    let times_w = (width - gap) * 0.5;
    for (i, time) in TimeOfDay::ALL.into_iter().enumerate() {
        let active = session.settings.time_of_day == time;
        let at = pos2(
            bounds.left() + (i / 3) as f32 * (times_w + gap),
            times_top + (i % 3) as f32 * (times_h + gap),
        );
        let rect = Rect::from_min_size(at, vec2(times_w, times_h));
        if tile(ui, rect, ("light", i), active, theme.accent_warm(), scale) {
            cmd = UiCommand::SelectTimeOfDay(time);
        }
        let size = vec2((times_w * 0.39).min(83. * scale), times_h - 8. * scale);
        light(
            p,
            Rect::from_min_size(
                rect.right_top() + vec2(-size.x - 4. * scale, 4. * scale),
                size,
            ),
            time,
        );
        let anchor = rect.left_center() + vec2(11. * scale, 0.);
        p.text(
            anchor - vec2(0., 7.5 * scale),
            Align2::LEFT_CENTER,
            time.label(),
            FontId::proportional(14. * scale),
            theme.text_primary(),
        );
        let hour = if active {
            theme.accent_warm()
        } else {
            theme.text_muted()
        };
        p.text(
            anchor + vec2(0., 8.5 * scale),
            Align2::LEFT_CENTER,
            time.hour_label(),
            FontId::monospace(11. * scale),
            hour,
        );
    }
    cmd
}
