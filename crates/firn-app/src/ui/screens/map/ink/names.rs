//! Lay names beside a long enough stretch of trail, reading left to right
//! even after the map is turned. Short or crowded routes keep a number.
use super::*;

pub(super) fn reserve(rect: Rect, s: f32, occupied: &mut Vec<Pos2>) {
    // Sample the long dimension so a badge cannot sit on the end of a
    // steeply rotated word.
    let (a, b) = if rect.width() >= rect.height() {
        (rect.left_center(), rect.right_center())
    } else {
        (rect.center_top(), rect.center_bottom())
    };
    let steps = (a.distance(b) / (14. * s)).ceil().max(1.) as usize;
    for i in 0..=steps {
        occupied.push(a.lerp(b, i as f32 / steps as f32));
    }
}

// Separating axes of the word rectangle and the trail segment. Testing
// just the sampled vertices misses lines between knots when zoomed in.
fn crosses(line: &[Pos2], centre: Pos2, axis: egui::Vec2, half: egui::Vec2) -> bool {
    let side = axis.rot90();
    line.windows(2).any(|pts| {
        let mid = pts[0].lerp(pts[1], 0.5) - centre;
        let arm = (pts[1] - pts[0]) * 0.5;
        let normal = arm.rot90();
        mid.dot(side).abs() <= half.y + arm.dot(side).abs()
            && mid.dot(axis).abs() <= half.x + arm.dot(axis).abs()
            && mid.dot(normal).abs()
                <= half.x * axis.dot(normal).abs() + half.y * side.dot(normal).abs()
    })
}

// Set aside the uphill side of closely spaced park gates before fitting
// station names. Fan out in the order of the gates across the slope.
pub(super) fn gates(
    paths: &[Vec<Pos2>],
    kinds: &[LineKind],
    room: Rect,
    s: f32,
    occupied: &mut Vec<Pos2>,
) -> Vec<Option<Pos2>> {
    let mut gates = vec![None; paths.len()];
    for (i, points) in paths.iter().enumerate() {
        if kinds[i] != LineKind::Park {
            continue;
        }
        let Some(&start) = points.first().filter(|p| room.contains(**p)) else {
            continue;
        };
        let Some(&down) = points.iter().find(|p| p.distance(start) > 10. * s) else {
            continue;
        };
        let dir = (down - start).normalized();
        let across = dir.rot90();
        let mut rank = 0;
        let mut n = 0;
        let mut mean = 0.;
        for (j, line) in paths.iter().enumerate() {
            if kinds[j] != LineKind::Park {
                continue;
            }
            let Some(&other) = line.first() else {
                continue;
            };
            let delta = other - start;
            if delta.length() > 55. * s || delta.dot(dir).abs() > 14. * s {
                continue;
            }
            let offset = delta.dot(across);
            if offset < 0. {
                rank += 1;
            }
            n += 1;
            mean += offset;
        }
        if n == 0 {
            continue;
        }
        let spread = mean / n as f32 + (rank as f32 - 0.5 * (n - 1) as f32) * 26. * s;
        for back in [24., 39., 54.] {
            let at = start - dir * back * s + across * spread;
            if room.contains(at) && occupied.iter().all(|q| q.distance(at) > 22. * s) {
                gates[i] = Some(at);
                occupied.push(at);
                occupied.push(at.lerp(start, 0.55));
                break;
            }
        }
    }
    gates
}

pub(super) struct Label {
    pub bounds: Rect,
    centre: Pos2,
    axis: egui::Vec2,
    half: egui::Vec2,
}

impl Label {
    pub fn contains(&self, pt: Pos2) -> bool {
        let d = pt - self.centre;
        d.dot(self.axis).abs() <= self.half.x && d.dot(self.axis.rot90()).abs() <= self.half.y
    }

    pub fn reserve(&self, s: f32, occupied: &mut Vec<Pos2>) {
        // Follow the baseline, including both ends of a diagonal word.
        let steps = (self.half.x / (7. * s)).ceil().max(1.) as usize;
        let arm = self.axis * self.half.x;
        for i in 0..=steps {
            occupied.push((self.centre - arm).lerp(self.centre + arm, i as f32 / steps as f32));
        }
    }
}

pub(super) fn place(
    p: &Painter,
    paths: &[Vec<Pos2>],
    i: usize,
    title: &str,
    s: f32,
    active: bool,
    avoid: &[Rect],
) -> Option<Label> {
    let points = &paths[i];
    let room = p.clip_rect().shrink(3. * s);
    let colour = if active { ROUTE } else { INK };
    let name = p.layout_no_wrap(title.to_owned(), FontId::proportional(13.5 * s), colour);
    let span = name.size().x + 6. * s;
    let mut best = None;
    let mut cost = f32::INFINITY;
    for t in [
        0.26, 0.42, 0.58, 0.18, 0.73, 0.09, 0.85, 0.35, 0.5, 0.65, 0.8, 0.93,
    ] {
        let at = (points.len() as f32 * t) as usize;
        let point = *points.get(at)?;
        if !room.contains(point) {
            continue;
        }
        let far = |v: &&Pos2| v.distance(point) > span * 0.5;
        let (Some(&a), Some(&b)) = (
            points[..at].iter().rev().find(far),
            points[at..].iter().find(far),
        ) else {
            continue;
        };
        if a.distance(b) < span * 0.88 {
            continue;
        }
        let axis = if a.x <= b.x { b - a } else { a - b };
        let angle = axis.angle();
        let axis = axis.normalized();
        let shared = paths.iter().enumerate().any(|(j, line)| {
            i != j && line.iter().any(|q| q.distance_sq(point) < (2. * s).powi(2))
        });
        let penalty = if shared { 100. } else { 0. };
        if penalty >= cost {
            continue;
        }
        for offset in [13., 17., 21.] {
            for sign in [-1., 1.] {
                let centre = point + axis.rot90() * (sign * offset * s);
                let r = Rect::from_center_size(centre, name.size());
                let text = egui::epaint::TextShape::new(r.min, name.clone(), colour)
                    .with_angle_and_anchor(angle, Align2::CENTER_CENTER);
                let area = text.visual_bounding_rect().expand(2. * s);
                if !room.contains_rect(area) || avoid.iter().any(|r| r.intersects(area)) {
                    continue;
                }
                let half = name.size() * 0.5 + vec2(5., 3.) * s;
                if crosses(points, centre, axis, half) {
                    continue;
                }
                let busy = paths
                    .iter()
                    .enumerate()
                    .any(|(j, line)| j != i && crosses(line, centre, axis, half));
                let score = penalty + offset + if busy { 30. } else { 0. };
                if score < cost {
                    cost = score;
                    best = Some((text, area, centre, axis));
                }
            }
        }
        if cost <= 13. {
            break;
        }
    }
    let (text, area, centre, axis) = best?;
    let half = axis * (name.size().x * 0.5);
    p.line_segment(
        [centre - half, centre + half],
        Stroke::new(name.size().y, Color32::from_white_alpha(216)),
    );
    p.add(text);
    Some(Label {
        bounds: area,
        centre,
        axis,
        half: name.size() * 0.5 + vec2(3., 2.) * s,
    })
}
