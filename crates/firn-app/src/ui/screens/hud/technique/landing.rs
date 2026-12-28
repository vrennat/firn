//! The settled verdict belongs below the skis. Keep the running rotation
//! and the controls at the edge, and leave the snow ahead clear.
use super::*;
use firn_sim::skier::Trick;

pub(super) fn title(words: &str) -> String {
    let mut text = String::with_capacity(words.len());
    for word in words.split_whitespace() {
        if !text.is_empty() {
            text.push(' ');
        }
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            text.extend(first.to_uppercase());
            text.push_str(chars.as_str());
        }
    }
    text
}

fn combo(trick: Trick) -> String {
    let mut moves = Vec::with_capacity(3);
    if trick.flips != 0 {
        let flip = Trick {
            flips: trick.flips,
            ..Default::default()
        };
        moves.push(title(&flip.name()));
    }
    if trick.spins != 0 {
        moves.push(format!("{}°", 180 * u32::from(trick.spins.unsigned_abs())));
    }
    if let Some(grab) = trick.grab {
        moves.push(title(grab.name()));
    }
    moves.join(" + ")
}

pub(super) fn draw(
    p: &egui::Painter,
    theme: &UiTheme,
    (trick, landed, left): (Trick, Landed, f32),
    strength: f32,
    hint_width: f32,
    scale: f32,
) {
    let (label, fill) = match landed {
        Landed::Clean => ("Clean", theme.accent()),
        Landed::Sketchy => ("Sketchy", theme.accent_warm()),
        Landed::Bail => ("Bail", theme.accent_alert()),
    };
    let mut p = p.clone();
    p.set_opacity(ease(left / 0.35) * ease(strength));
    let screen = p.clip_rect();
    let grade = p.layout_no_wrap(
        label.into(),
        FontId::proportional(16. * scale),
        theme.text_dark(),
    );
    let badge = grade.size().x + 38. * scale;
    // Leave space for the wind and speed on one side, the runout
    // shortcut on the other, even before the shortcut fades in.
    let lo = screen.left() + 244. * scale;
    let hi = screen.right() - (330. * scale).max(hint_width + 44. * scale);
    let name = p.layout(
        combo(trick),
        FontId::proportional(21. * scale),
        theme.text_primary(),
        (hi - lo - 24. * scale).max(130. * scale),
    );
    let wide = name.size().x + badge + 35. * scale;
    let stacked = wide > hi - lo;
    let size = if stacked {
        vec2(
            name.size().x.max(badge) + 24. * scale,
            name.size().y + 39. * scale,
        )
    } else {
        vec2(wide, 40. * scale)
    };
    let x = if size.x > hi - lo {
        screen.center().x
    } else {
        screen.center().x.clamp(lo + size.x / 2., hi - size.x / 2.)
    };
    let y = screen.bottom() - 14. * scale - size.y / 2.;
    let rect = Rect::from_center_size(pos2(x, y), size);
    p.rect_filled(rect, 7. * scale, theme.bar_bg());
    let (at, grade_at) = if stacked {
        (
            pos2(x, y - 14. * scale),
            pos2(x, rect.bottom() - 18. * scale),
        )
    } else {
        (
            pos2(rect.left() + 14. * scale + name.size().x / 2., y),
            pos2(rect.right() - 7. * scale - badge / 2., y),
        )
    };
    p.galley(at - name.size() / 2., name, theme.text_primary());
    let tag = Rect::from_center_size(grade_at, vec2(badge, 26. * scale));
    p.rect_filled(tag, 4. * scale, fill);
    p.galley(
        grade_at + vec2(8. * scale, 0.) - grade.size() / 2.,
        grade,
        theme.text_dark(),
    );
    let mark = pos2(tag.left() + 15. * scale, grade_at.y);
    let stroke = Stroke::new(1.8 * scale, theme.text_dark());
    let point = |x, y| mark + vec2(x, y) * scale;
    match landed {
        Landed::Clean => {
            p.add(Shape::line(
                vec![point(-5., 0.), point(-1.5, 3.5), point(5., -4.)],
                stroke,
            ));
        }
        Landed::Sketchy => {
            p.add(Shape::line(
                vec![
                    point(-6., 1.),
                    point(-3., -2.5),
                    point(2., 2.5),
                    point(6., -1.),
                ],
                stroke,
            ));
        }
        Landed::Bail => {
            p.line_segment([point(-4., -4.), point(4., 4.)], stroke);
            p.line_segment([point(-4., 4.), point(4., -4.)], stroke);
        }
    }
}
