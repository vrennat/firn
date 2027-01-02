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

pub(crate) fn combo(trick: Trick) -> String {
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

/// Quiet joints let the flip, the rotation and the grab read as separate
/// moves at a glance.
fn lettering(theme: &UiTheme, words: &str, size: f32, width: f32) -> egui::text::LayoutJob {
    let ink = |color| egui::TextFormat::simple(FontId::proportional(size), color);
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = width;
    for (i, part) in words.split(" + ").enumerate() {
        if i > 0 {
            job.append(" + ", 0., ink(theme.text_muted()));
        }
        job.append(part, 0., ink(theme.text_primary()));
    }
    job
}

pub(super) fn draw(
    p: &egui::Painter,
    theme: &UiTheme,
    (trick, landed, left): (Trick, Landed, f32),
    strength: f32,
    hint_width: f32,
    scale: f32,
) {
    let (label, ink) = match landed {
        Landed::Clean => ("Clean", theme.accent()),
        Landed::Sketchy => ("Sketchy", theme.accent_warm()),
        Landed::Bail => ("Bail", theme.accent_alert()),
    };
    let mut p = p.clone();
    p.set_opacity(ease(left / 0.35) * ease(strength));
    let screen = p.clip_rect();
    // The verdict colours wash out on bright snow. Keep one dark surface
    // under both, and let the size say that the trick comes first. A filled
    // verdict would look like a button and shout down the name.
    let grade = p.layout_no_wrap(label.into(), FontId::proportional(16. * scale), ink);
    let verdict = grade.size().x + 19. * scale;
    // Leave space for the wind and speed on one side, the runout
    // shortcut on the other, even before the shortcut fades in.
    let lo = screen.left() + 244. * scale;
    let hi = screen.right() - (330. * scale).max(hint_width + 44. * scale);
    let words = combo(trick);
    // The same size as the running rotation, so the result carries on from it.
    let mut name = p.layout_job(lettering(theme, &words, 23. * scale, f32::INFINITY));
    let wide = name.size().x + verdict + 50. * scale;
    let stacked = wide > hi - lo;
    let size = if stacked {
        let width = (hi - lo - 24. * scale).max(130. * scale);
        name = p.layout_job(lettering(theme, &words, 21. * scale, width));
        vec2(
            name.size().x.max(verdict) + 24. * scale,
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
    // Left centre of each. Stacked, they share a left edge. In a row the
    // smaller verdict sits a little lower, near the baseline of the name.
    let (at, grade_at) = if stacked {
        let edge = rect.left() + 12. * scale;
        (
            pos2(edge, y - 14. * scale),
            pos2(edge, rect.bottom() - 18. * scale),
        )
    } else {
        (
            pos2(rect.left() + 16. * scale, y),
            pos2(rect.right() - 16. * scale - verdict, y + 2. * scale),
        )
    };
    p.galley(
        at - vec2(0., name.size().y / 2.),
        name,
        theme.text_primary(),
    );
    p.galley(
        grade_at + vec2(19. * scale, -grade.size().y / 2.),
        grade,
        ink,
    );
    // The shape tells the verdicts apart without the colour.
    let mark = grade_at + vec2(6. * scale, 0.);
    let stroke = Stroke::new(2. * scale, ink);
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
