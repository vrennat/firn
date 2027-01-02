//! Inherited appearance is separate from an explicit
//! neutral value, a minimum amount of detail, or any of the seven iris colours.
use super::*;
use crate::game::wardrobe::Feature;

const IRIS: [(&str, [u8; 3]); 7] = [
    ("Dark brown", [90, 56, 39]),
    ("Amber", [178, 116, 48]),
    ("Hazel", [138, 125, 72]),
    ("Green", [94, 134, 97]),
    ("Grey", [154, 165, 171]),
    ("Blue", [94, 150, 190]),
    ("Deep blue", [46, 82, 124]),
];

fn limits(feature: Feature) -> (&'static str, &'static str) {
    use Feature::*;
    match feature {
        Jaw | ChinWidth | Nose | Mouth => ("Narrow", "Wide"),
        Chin => ("Recessed", "Forward"),
        Cheeks => ("Subtle", "Defined"),
        Spacing => ("Close", "Wide"),
        Opening => ("Narrow", "Open"),
        Brows | Bridge => ("Low", "High"),
        NoseLength | FaceLength => ("Short", "Long"),
        NoseTip => ("Down", "Up"),
        Lips | CheekFullness => ("Thin", "Full"),
        JawEdge => ("Soft", "Sharp"),
        BrowRidge => ("Flat", "Strong"),
        BrowThickness => ("Thin", "Thick"),
        BrowArch => ("Straight", "Arched"),
        Lines | Freckles => ("None", "Full"),
        Balance => ("Masculine", "Feminine"),
        Iris => ("", ""),
    }
}

fn value_text(feature: Feature, look: &Look) -> String {
    let step = feature.value(look);
    if step == 0 {
        return if feature == Feature::Balance {
            "From build"
        } else {
            "Inherited"
        }
        .into();
    }
    if feature == Feature::Iris {
        return IRIS[step - 1].0.into();
    }
    if feature.bipolar() {
        let offset = step as i32 - feature.centre() as i32;
        return match offset.cmp(&0) {
            std::cmp::Ordering::Equal => "Neutral".into(),
            std::cmp::Ordering::Less => format!("−{}", -offset),
            std::cmp::Ordering::Greater => format!("+{offset}"),
        };
    }
    format!(
        "{:.0}%",
        (step - 1) as f32 * 100. / (feature.last() - 1) as f32
    )
}

/// Paired outlines from crown to chin. Keep the jaw, length and cheeks
/// distinct even at the smallest scale, without implying a skin tone.
fn silhouette(p: &egui::Painter, centre: Pos2, face: usize, s: f32, ink: Color32) {
    // Temple width, jaw width and drop, chin width and length.
    let (temple, jaw, drop, chin, length) = [
        (10., 8., 6., 3., 13.),    // Even
        (11., 10.5, 8., 6., 12.),  // Broad
        (8.5, 7., 7., 3., 15.),    // Long
        (11.5, 10., 6., 4., 11.5), // Round
    ][face];
    let side = [
        (temple * 0.46, -length * 0.93),
        (temple * 0.85, -length * 0.67),
        (temple, -length * 0.34),
        (temple, 0.),
        (jaw, drop),
        ((jaw + chin) * 0.5, length - 2.5),
        (chin, length - 0.5),
    ];
    let at = |x, y| centre + vec2(x, y) * s;
    let outline = [at(0., -length)]
        .into_iter()
        .chain(side.map(|(x, y)| at(x, y)))
        .chain([at(0., length)])
        .chain(side.into_iter().rev().map(|(x, y)| at(-x, y)))
        .collect();
    p.add(Shape::convex_polygon(
        outline,
        ink.gamma_multiply(0.12),
        Stroke::new(1.4 * s, ink),
    ));
    for d in [-1., 1.] {
        p.line_segment(
            [at(d * 2.5, -1.), at(d * 6., -1.5)],
            Stroke::new(1.3 * s, ink),
        );
    }
    p.line_segment([at(-2.5, 5.), at(2.5, 5.)], Stroke::new(s, ink));
}

impl Page<'_> {
    pub(super) fn base_faces(&self, ui: &mut Ui, index: usize, focused: bool) -> Option<Dress> {
        let (s, theme) = (self.scale, self.theme);
        let heading = self.heading(ui, Row::Face, focused, None);
        let mut picked = heading.clicked().then_some(Dress::Focus(index));
        let gap = ui.spacing().item_spacing.x;
        let pitch = (self.width + gap) / FACES.len() as f32;
        let height = if self.compact { 41. } else { 47. };
        let (strip, _) = ui.allocate_exact_size(vec2(self.width, height * s), egui::Sense::hover());
        for (i, name) in FACES.iter().enumerate() {
            let rect = Rect::from_min_size(
                strip.min + vec2(i as f32 * pitch, 0.),
                vec2(pitch - gap, strip.height()),
            );
            let hit = ui
                .interact(
                    rect,
                    ui.scope_id().with(("base_face", i)),
                    egui::Sense::click(),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let (fill, ink) = if i == self.look.features() {
                (theme.accent(), theme.text_dark())
            } else if hit.hovered() {
                (theme.panel_hi(), theme.text_primary())
            } else {
                (theme.well(), theme.text_primary())
            };
            let p = ui.painter();
            p.rect_filled(rect, 5. * s, fill);
            silhouette(p, rect.left_center() + vec2(23. * s, 0.), i, s, ink);
            p.text(
                rect.left_center() + vec2(45. * s, 0.),
                Align2::LEFT_CENTER,
                name,
                FontId::proportional(14. * s),
                ink,
            );
            if hit.clicked() {
                picked = Some(Dress::Set(Row::Face, i));
            }
        }
        picked
    }

    pub(super) fn sculpt(
        &self,
        ui: &mut Ui,
        feature: Feature,
        index: usize,
        focused: bool,
    ) -> Option<Dress> {
        let (s, theme) = (self.scale, self.theme);
        let row = Row::Sculpt(feature);
        let now = row.value(self.room.tab, self.look);
        let height = if self.compact { 54. } else { 66. };
        let (rect, _) = ui.allocate_exact_size(vec2(self.width, height * s), egui::Sense::hover());
        let id = ui.scope_id().with(("sculpt", feature as usize));
        let (low, high) = limits(feature);
        let inset = if feature == Feature::Iris { 14. } else { 92. };
        let track = Rect::from_min_max(
            rect.left_center() + vec2(inset * s, 0.),
            rect.right_bottom() - vec2(inset, 2.) * s,
        );
        let hit = ui
            .interact(rect, id, egui::Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let p = ui.painter();
        if focused || hit.hovered() {
            p.rect_filled(
                rect,
                5. * s,
                if focused {
                    theme.panel_hi()
                } else {
                    theme.well()
                },
            );
        }
        if focused {
            let mark = Rect::from_min_max(
                rect.min + vec2(0., 8.) * s,
                rect.left_bottom() + vec2(3., -8.) * s,
            );
            p.rect_filled(mark, 2., theme.accent());
        }
        let y = rect.top() + height * s * 0.27;
        let side = 15. * s;
        p.text(
            pos2(rect.left() + side, y),
            Align2::LEFT_CENTER,
            feature.label(),
            FontId::proportional(16. * s),
            theme.text_primary(),
        );
        p.text(
            pos2(rect.right() - side, y),
            Align2::RIGHT_CENTER,
            value_text(feature, self.look),
            FontId::proportional(14.5 * s),
            if now == 0 {
                theme.text_muted()
            } else {
                theme.accent()
            },
        );
        let y = track.center().y;
        if feature != Feature::Iris {
            for (label, x, align) in [
                (low, rect.left() + side, Align2::LEFT_CENTER),
                (high, rect.right() - side, Align2::RIGHT_CENTER),
            ] {
                p.text(
                    pos2(x, y),
                    align,
                    label,
                    FontId::proportional(13.5 * s),
                    theme.text_muted(),
                );
            }
        }
        let count = feature.last() as f32;
        let step_at = |x: f32| {
            let a = ((x - track.left()) / track.width()).clamp(0., 1.);
            if feature == Feature::Iris {
                1 + (a * count).floor().min(count - 1.) as usize
            } else {
                1 + (a * (count - 1.)).round() as usize
            }
        };
        let hover = hit
            .hover_pos()
            .filter(|pos| pos.y >= track.top())
            .map(|pos| step_at(pos.x));
        if feature == Feature::Iris {
            let pitch = track.width() / count;
            for (index, &(_, rgb)) in IRIS.iter().enumerate() {
                let at = pos2(track.left() + (index as f32 + 0.5) * pitch, y);
                let selected = index + 1 == now;
                let r = 9.5 * s;
                p.circle_filled(at, r, paint(rgb));
                let ink = if selected || hover == Some(index + 1) {
                    theme.text_primary()
                } else {
                    theme.text_muted().gamma_multiply(0.6)
                };
                p.circle_stroke(
                    at,
                    r + if selected { 2.5 * s } else { 0. },
                    Stroke::new(if selected { 2. * s } else { s }, ink),
                );
            }
        } else {
            let at = |step: usize| {
                pos2(
                    track.left() + track.width() * (step - 1) as f32 / (count - 1.),
                    y,
                )
            };
            let thumb = at(feature.position(self.look));
            let line = Rect::from_center_size(track.center(), vec2(track.width(), 4. * s));
            p.rect_filled(line, 2. * s, theme.text_muted().gamma_multiply(0.42));
            let from = if feature.bipolar() {
                p.vline(
                    line.center().x,
                    (y - 4. * s)..=(y + 4. * s),
                    Stroke::new(1.2 * s, theme.text_muted()),
                );
                line.center()
            } else {
                line.left_center()
            };
            if now != 0 && thumb != from {
                p.line_segment([from, thumb], Stroke::new(4. * s, theme.accent()));
            }
            if let Some(step) = hover {
                p.circle_filled(at(step), 3. * s, theme.text_primary());
            }
            let radius = if focused || hit.dragged() { 7. } else { 5.5 };
            if now == 0 {
                p.circle_filled(thumb, radius * s, theme.text_dark());
                p.circle_stroke(thumb, radius * s, Stroke::new(1.6 * s, theme.accent()));
            } else {
                p.circle_filled(thumb, radius * s, theme.accent());
            }
        }
        let pointer = hit.interact_pointer_pos()?;
        if hit.clicked() || hit.dragged() {
            let from = ui.input(|i| i.pointer.press_origin()).unwrap_or(pointer);
            if from.y >= track.top() {
                let step = step_at(pointer.x);
                if now != step {
                    return Some(Dress::Set(row, step));
                }
            }
            return Some(Dress::Focus(index));
        }
        None
    }
}
