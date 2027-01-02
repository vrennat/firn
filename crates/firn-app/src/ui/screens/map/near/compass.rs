//! The strip reads in the same direction as the small map. Draw only
//! bearings either side of travel, including across the north seam.
use super::*;

fn heading(forward: DVec2) -> f64 {
    forward.x.atan2(-forward.y).to_degrees().rem_euclid(360.)
}

pub(super) fn position(p: &Painter, bearing: egui::Vec2, s: f32) -> Pos2 {
    let degrees = bearing.x.atan2(-bearing.y).to_degrees().clamp(-59., 59.);
    p.clip_rect().center_top() + vec2(degrees * 2.5, 12.) * s
}

pub(super) fn mark(p: &Painter, bearing: egui::Vec2, color: Color32, s: f32) {
    let at = position(p, bearing, s);
    p.circle(at, 4.5 * s, color, Stroke::new(1.6 * s, BASE));
}

pub(super) fn draw(p: &Painter, forward: DVec2, s: f32) {
    let at = p.clip_rect().center_top() + vec2(0., 27.) * s;
    let plate = Rect::from_center_size(at, vec2(310., 32.) * s);
    p.rect_filled(
        plate,
        8. * s,
        Color32::from_rgba_unmultiplied(10, 26, 37, 160),
    );
    let degrees = heading(forward);
    let middle = (degrees / 5.).round() as i32;
    for i in middle - 12..=middle + 12 {
        let d = i * 5;
        let offset = (f64::from(d) - degrees) as f32;
        let opacity = ((60. - offset.abs()) * 0.08).clamp(0., 1.);
        let centre = at + vec2(offset * 2.5, 0.) * s;
        let ink = Color32::WHITE.gamma_multiply(opacity);
        if d % 45 == 0 {
            let label =
                ["N", "NE", "E", "SE", "S", "SW", "W", "NW"][(d.rem_euclid(360) / 45) as usize];
            p.text(
                centre,
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(15. * s),
                ink,
            );
        } else if !matches!(d.rem_euclid(45), 5 | 40) {
            let h = if d % 15 == 0 { 5. } else { 2. };
            p.line_segment(
                [centre - vec2(0., h) * s, centre + vec2(0., h) * s],
                Stroke::new(1.4 * s, ink),
            );
        }
    }
    let tip = at + vec2(0., 10.) * s;
    for v in [-5., 5.] {
        p.line_segment(
            [tip, tip + vec2(v, 5.) * s],
            Stroke::new(2.6 * s, ink::MARK),
        );
    }
}

#[test]
fn bearings_wrap_through_true_north() {
    for (f, a) in [
        (-DVec2::Y, 0.),
        (DVec2::X, 90.),
        (DVec2::Y, 180.),
        (-DVec2::X, 270.),
    ] {
        assert!((heading(f) - a).abs() < 0.0001);
    }
    assert!(heading(DVec2::new(-0.001, -1.)) > 359.);
}
