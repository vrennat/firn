//! Seven editable stops. Inherited appearance is separate from an explicit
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
        Jaw | Nose | Mouth => ("Narrow", "Wide"),
        Chin => ("Recessed", "Forward"),
        Cheeks => ("Subtle", "Defined"),
        Spacing => ("Close", "Wide"),
        Opening => ("Narrow", "Open"),
        Brows | Bridge => ("Low", "High"),
        Lips => ("Thin", "Full"),
        Lines | Freckles => ("None", "Full"),
        Balance => ("Masculine", "Feminine"),
        Iris => ("", ""),
    }
}

fn value_text(feature: Feature, look: &Look) -> String {
    let step = usize::from(look.sculpt.0[feature as usize]);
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
        let offset = (look.sculpt.offset(feature as usize) * 3.).round() as i32;
        return match offset.cmp(&0) {
            std::cmp::Ordering::Equal => "Neutral".into(),
            std::cmp::Ordering::Less => format!("−{}", -offset),
            std::cmp::Ordering::Greater => format!("+{offset}"),
        };
    }
    format!("{} / 6", step - 1)
}

impl Page<'_> {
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
        let pitch = track.width() / 7.;
        let step_at = |x: f32| 1 + ((x - track.left()) / pitch).floor().clamp(0., 6.) as usize;
        let hover = hit
            .hover_pos()
            .filter(|pos| pos.y >= track.top())
            .map(|pos| step_at(pos.x));
        for step in 1..=7 {
            let at = pos2(track.left() + (step as f32 - 0.5) * pitch, y);
            let selected = step == now;
            let over = hover == Some(step);
            if feature == Feature::Iris {
                let r = 9.5 * s;
                p.circle_filled(at, r, paint(IRIS[step - 1].1));
                let ink = if selected || over {
                    theme.text_primary()
                } else {
                    theme.text_muted().gamma_multiply(0.6)
                };
                p.circle_stroke(
                    at,
                    r + if selected { 2.5 * s } else { 0. },
                    Stroke::new(if selected { 2. * s } else { s }, ink),
                );
            } else {
                let neutral = feature.bipolar() && step == 4;
                let h = if selected {
                    12.
                } else if neutral {
                    8.
                } else {
                    6.
                };
                let tick = Rect::from_center_size(at, vec2(pitch - 5. * s, h * s));
                if now == 0 && neutral {
                    p.rect_stroke(
                        tick,
                        2. * s,
                        Stroke::new(1.4 * s, theme.accent()),
                        egui::StrokeKind::Inside,
                    );
                } else {
                    let ink = if selected {
                        theme.accent()
                    } else if over {
                        theme.text_primary()
                    } else {
                        theme.text_muted().gamma_multiply(0.5)
                    };
                    p.rect_filled(tick, 2. * s, ink);
                }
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
