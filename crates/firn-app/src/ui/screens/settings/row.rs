//! The same controls appear in the list and over the preview.
use super::*;
use crate::options::{OFF_ON, frame_label};

pub(super) fn draw(
    ui: &mut Ui,
    theme: &UiTheme,
    game: &GameSession,
    id: OptionId,
    rect: Rect,
    focused: bool,
    s: f32,
) -> Option<Value> {
    let control = id.control(&game.settings, game.display_refresh());
    let locked = matches!(control, Control::Unavailable(_));
    let p = ui.painter();
    if focused && !game.settings_preview {
        p.rect_filled(rect, 6., theme.panel_hi());
        let mark = Rect::from_min_size(
            rect.min + vec2(0., 9.) * s,
            vec2(3. * s, rect.height() - 18. * s),
        );
        p.rect_filled(mark, 2., theme.accent());
    } else if !locked && ui.is_enabled() && !game.settings_preview && ui.rect_contains_pointer(rect)
    {
        p.rect_filled(rect, 6., theme.well());
    }
    let left = rect.left_center() + vec2(16. * s, 0.);
    let right = rect.right_center() - vec2(16. * s, 0.);
    p.text(
        left,
        Align2::LEFT_CENTER,
        id.label(),
        FontId::proportional(17.5 * s),
        if locked {
            theme.text_muted()
        } else {
            theme.text_primary()
        },
    );
    let key = ui.scope_id().with(("option", id));
    match control {
        Control::Unavailable(why) => {
            let text = if let (OptionId::FrameRate, Some(t)) = (id, game.display_refresh()) {
                format!("{:.0} fps with VSync", t.recip())
            } else {
                why.to_string()
            };
            p.text(
                right,
                Align2::RIGHT_CENTER,
                text,
                FontId::proportional(15. * s),
                theme.text_muted(),
            );
            None
        }
        Control::Slider(slider) => {
            let track = Rect::from_center_size(right - vec2(210. * s, 0.), vec2(286., 8.) * s);
            p.text(
                right,
                Align2::RIGHT_CENTER,
                slider.text(),
                FontId::monospace(15. * s),
                theme.text_primary(),
            );
            slider_track(ui, theme, key, track, slider.fraction(), focused, s)
                .map(|f| Value::Number(slider.at_fraction(f)))
        }
        Control::Choice(OFF_ON, selected) => {
            let resp = ui
                .interact(rect, key, egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let on = selected == 1;
            let pill = Rect::from_center_size(right - vec2(20. * s, 0.), vec2(40., 22.) * s);
            p.text(
                right - vec2(52. * s, 0.),
                Align2::RIGHT_CENTER,
                OFF_ON[selected],
                FontId::proportional(15. * s),
                if on {
                    theme.accent()
                } else {
                    theme.text_muted()
                },
            );
            p.rect_filled(
                pill,
                12. * s,
                if on { theme.accent() } else { theme.outline() },
            );
            let knob = pill.center() + vec2(if on { 9. } else { -9. }, 0.) * s;
            p.circle_filled(
                knob,
                if resp.hovered() { 9. * s } else { 8. * s },
                if on {
                    theme.text_dark()
                } else {
                    theme.text_primary()
                },
            );
            resp.clicked().then_some(Value::Index(1 - selected))
        }
        Control::Choice(labels, selected) => {
            // Show every available step. Auto sits apart from the fixed
            // scales so one step left of Auto always returns to native.
            let mut x = right.x;
            let mut picked = None;
            for (i, label) in labels.iter().enumerate().rev() {
                let on = i == selected;
                let text = match (id, game.display_refresh()) {
                    (OptionId::FrameRate, Some(t)) => frame_label(&game.settings, t, i),
                    _ => label.to_string(),
                };
                let color = if on {
                    theme.text_dark()
                } else {
                    theme.text_primary()
                };
                let galley = p.layout_no_wrap(text, FontId::proportional(15. * s), color);
                let w = (galley.size().x + 22. * s).max(56. * s);
                let cell = Rect::from_center_size(pos2(x - w * 0.5, right.y), vec2(w, 32. * s));
                let hit = ui
                    .interact(cell, key.with(i), egui::Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let fill = if on {
                    theme.accent()
                } else if hit.hovered() {
                    theme.outline()
                } else {
                    theme.well()
                };
                p.rect_filled(cell, 4., fill);
                p.galley(cell.center() - galley.size() * 0.5, galley, color);
                if hit.clicked() && !on {
                    picked = Some(Value::Index(i));
                }
                let separate = id == OptionId::Resolution && i == labels.len() - 1;
                x = cell.left() - if separate { 12. } else { 3. } * s;
            }
            picked
        }
    }
}
