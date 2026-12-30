//! Place route ink on the same segments used to draw the chart.
use super::*;

pub(super) fn chevrons(
    line: &[DVec2],
    projected: &[Pos2],
    px: f32,
    s: f32,
    mut draw: impl FnMut(Pos2, egui::Vec2, f32),
) {
    let desired_gap = f64::from(84. * s / px);
    if !desired_gap.is_finite() || desired_gap <= 0. {
        return;
    }
    // Keep the same ground anchors across zoom levels. Double the density
    // one octave at a time, fading in only the chevrons between old anchors.
    let gap = desired_gap.log2().floor().exp2();
    let detail = (2. - desired_gap / gap) as f32;
    let mut start = 0.;
    let mut next = 1;
    for (leg, screen) in line.windows(2).zip(projected.windows(2)) {
        let length = leg[0].distance(leg[1]);
        let end = start + length;
        while f64::from(next) * gap < end {
            let t = ((f64::from(next) * gap - start) / length) as f32;
            let opacity = if next % 2 == 0 { 1. } else { detail };
            draw(screen[0].lerp(screen[1], t), screen[1] - screen[0], opacity);
            next += 1;
        }
        start = end;
    }
}

pub(super) fn number_at(points: &[Pos2], room: Rect, avoid: &[Pos2], clear: f32) -> Option<Pos2> {
    // Prefer a point just below the start, past the summit furniture.
    let skip = points.len() / 10;
    let anchor = *points.get(skip)?;
    if room.contains(anchor) && avoid.iter().all(|q| q.distance_sq(anchor) >= clear * clear) {
        return Some(anchor);
    }

    // Search both ways so a skier approaching the anchor from below can
    // initially push it uphill. Pick the nearest fit by distance along the line.
    let down = first_clear(points[skip..].iter().copied(), room, avoid, clear);
    let up = first_clear(points[..=skip].iter().rev().copied(), room, avoid, clear);
    down.into_iter()
        .chain(up)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, at)| at)
}

fn first_clear(
    mut points: impl Iterator<Item = Pos2>,
    room: Rect,
    avoid: &[Pos2],
    clear: f32,
) -> Option<(f32, Pos2)> {
    let mut from = points.next()?;
    let mut travelled = 0.;
    for to in points {
        let delta = to - from;
        let length = delta.length();
        if length > 0. && room.intersects(Rect::from_two_pos(from, to)) {
            let axis = delta / length;
            if let Some(at) = clear_distance(from, axis, length, room, avoid, clear) {
                return Some((travelled + at, from + axis * at));
            }
        }
        travelled += length;
        from = to;
    }
    None
}

fn clear_distance(
    from: Pos2,
    axis: egui::Vec2,
    length: f32,
    room: Rect,
    avoid: &[Pos2],
    clear: f32,
) -> Option<f32> {
    let (mut start, mut end) = (0_f32, length);
    for (position, direction, min, max) in [
        (from.x, axis.x, room.left(), room.right()),
        (from.y, axis.y, room.top(), room.bottom()),
    ] {
        // A parallel leg has already passed this slab's bounding-box check.
        if direction != 0. {
            let a = (min - position) / direction;
            let b = (max - position) / direction;
            start = start.max(a.min(b));
            end = end.min(a.max(b));
        }
    }
    // Walk the union of blocked intervals from the visible end of the leg.
    // Every step clears one more circle, even if the circles overlap.
    while start <= end {
        let mut next = start;
        for &point in avoid {
            let offset = point - from;
            let side = offset.dot(axis.rot90());
            let half_sq = clear * clear - side * side;
            if half_sq > 0. {
                let half = half_sq.sqrt();
                let centre = offset.dot(axis);
                if centre - half <= start {
                    next = next.max(centre + half);
                }
            }
        }
        if start == next {
            return Some(start);
        }
        start = next;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zoom_sweep_keeps_chevrons_anchored_and_slides_numbers_at_the_edge() {
        let terrain = Relief::new(
            firn_world::Miniature {
                across: 17,
                step: 64.,
                heights: vec![0.; 17 * 17],
                cover: vec![Default::default(); 17 * 17],
            },
            DVec2::Y,
        );
        let focus = DVec2::splat(512.);
        let room = Rect::from_min_size(Pos2::ZERO, vec2(740., 520.));
        let inside = room.shrink(13.);
        let line: Vec<_> = (0..=28)
            .map(|i| DVec2::new(64. + f64::from(i) * 32., 512.))
            .collect();
        let (mut prior, mut max_step, mut max_error) = (None::<Pos2>, 0_f32, 0_f32);
        for frame in 0..=240 {
            let zoom = (f64::from(frame) / 120.).exp2();
            let view = Projection::fit(room, &terrain, focus, zoom, 0.);
            let points: Vec<_> = line.iter().map(|&q| view.at(q)).collect();
            let at = number_at(&points, inside, &[], 28.).unwrap();
            assert!(inside.expand(0.001).contains(at));
            let next = number_at(&points, inside, &[at], 28.).unwrap();
            assert!(next.distance(at) >= 27.999);
            if let Some(prev) = prior.replace(at) {
                max_step = max_step.max(at.distance(prev));
            }
            let expected = view.at(DVec2::new(320., 512.));
            let mut error = f32::INFINITY;
            chevrons(&line, &points, view.px, 1., |tip, _, opacity| {
                if opacity == 1. {
                    error = error.min(tip.distance(expected));
                }
            });
            max_error = max_error.max(error);
        }
        println!(
            "240 zoom steps: number moved at most {max_step:.3} pt; anchor error {max_error:.3} pt"
        );
        assert!(max_step < 4. && max_error < 0.01);
        assert!((prior.unwrap().x - inside.left()).abs() < 0.001);
    }

    #[test]
    fn an_approaching_skier_can_push_a_number_back_without_a_jump() {
        let room = Rect::from_min_size(Pos2::ZERO, vec2(600., 300.));
        let points: Vec<_> = (0..20).map(|i| pos2(40. + i as f32 * 20., 80.)).collect();
        let mut prior = points[2];
        let mut max_step = 0_f32;
        for frame in 0..=150 {
            let skier = points[2] + vec2(34. - frame as f32 * 0.1, 0.);
            let at = number_at(&points, room, &[skier], 28.).unwrap();
            max_step = max_step.max(at.distance(prior));
            assert!(at.distance(skier) >= 27.999);
            prior = at;
        }
        println!("150 skier steps: number moved at most {max_step:.3} pt");
        assert!(max_step < 0.11 && prior.x < points[2].x);
    }
}
