//! On the shared mountain the whole group can start under the player's arrow.
//! Group by the space the symbols take on this view, never by metres on snow.
use super::*;

struct Marker {
    at: Pos2,
    count: usize,
    seats: Vec<u8>,
    centre: Pos2,
    size: egui::Vec2,
}

impl Marker {
    fn rect(&self) -> Rect {
        Rect::from_center_size(self.centre, self.size)
    }
}

fn markers(
    positions: impl Iterator<Item = Pos2>,
    live: &[(u8, Pos2)],
    room: Rect,
    here: Pos2,
    s: f32,
) -> Vec<Marker> {
    let mut waiting: Vec<_> = positions.filter(|&at| room.contains(at)).collect();
    let mut markers: Vec<Marker> = Vec::new();
    let mut group = Vec::new();
    while let Some(start) = waiting.pop() {
        // Follow touching dots across a row. Comparing only against their
        // changing centre would split the row according to arrival order.
        group.clear();
        group.push(start);
        let mut i = 0;
        while i < group.len() {
            waiting.retain(|&point| {
                if point.distance(group[i]) < 16. * s {
                    group.push(point);
                    false
                } else {
                    true
                }
            });
            i += 1;
        }
        let mut seats: Vec<_> = live
            .iter()
            .filter_map(|&(id, at)| group.contains(&at).then_some(id))
            .collect();
        let mut count = group.len();
        let span = group
            .iter()
            .fold(egui::Vec2::ZERO, |sum, &p| sum + (p - start));
        let mut at = start + span / count as f32;
        loop {
            let size = if count == 1 {
                vec2(16., 16.)
            } else {
                vec2(34., 20.)
            } * s;
            let centre = room.shrink2(size * 0.5).clamp(at);
            let rect = Rect::from_center_size(centre, size);
            // A widened count can cover another dot. Recheck after every merge.
            let overlap = markers
                .iter()
                .position(|m| (count > 1 || m.count > 1) && rect.intersects(m.rect()));
            let Some(i) = overlap else {
                markers.push(Marker {
                    at,
                    count,
                    seats,
                    centre,
                    size,
                });
                break;
            };
            let other = markers.remove(i);
            seats.extend(other.seats);
            count += other.count;
            at = at.lerp(other.at, other.count as f32 / count as f32);
        }
    }
    // Move a covered marker only after grouping. Otherwise two neighbours
    // hidden under the arrow can appear on opposite sides of it.
    for i in 0..markers.len() {
        let rect = markers[i].rect();
        let centre = markers[i].centre;
        if rect.clamp(here).distance(here) >= 16. * s {
            continue;
        }
        let safe = Rect::from_center_size(here, rect.size()).expand(18. * s);
        let options = [
            pos2(centre.x, safe.top()),
            pos2(centre.x, safe.bottom()),
            pos2(safe.left(), centre.y),
            pos2(safe.right(), centre.y),
        ];
        // Prefer the same side until space runs out. Choosing the shortest
        // shift makes a group jump across the arrow as its centre passes us.
        let placement = options
            .into_iter()
            .map(|p| Rect::from_center_size(p, rect.size()))
            .filter(|r| room.contains_rect(*r))
            .min_by_key(|r| {
                let blocked = markers
                    .iter()
                    .enumerate()
                    .any(|(j, m)| i != j && m.rect().intersects(*r));
                let fallback = if blocked {
                    r.center().distance(centre).round() as i32
                } else {
                    0
                };
                (blocked, fallback)
            });
        if let Some(rect) = placement {
            markers[i].centre = rect.center();
        }
    }
    markers
}

pub(super) fn paint(
    p: &Painter,
    positions: impl Iterator<Item = Pos2>,
    live: &[(u8, Pos2)],
    target: Target,
    here: Pos2,
    s: f32,
    avoid: &mut Vec<Pos2>,
) -> Option<u8> {
    let room = p.clip_rect();
    let mut hit = None;
    for marker in markers(positions, live, room, here, s) {
        let rect = marker.rect();
        let Marker {
            at,
            count,
            centre,
            seats,
            ..
        } = marker;
        if !rect.contains(at) {
            p.line_segment([at, centre], Stroke::new(3.5 * s, PAPER));
            p.line_segment([at, centre], Stroke::new(1.5 * s, ROUTE));
        }
        let selected = matches!(target, Target::Rider(id) if seats.contains(&id));
        let over = !seats.is_empty()
            && p.ctx().input(|i| {
                i.pointer
                    .hover_pos()
                    .is_some_and(|pt| room.contains(pt) && rect.expand(4. * s).contains(pt))
            });
        if over {
            p.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            if p.ctx().input(|i| i.pointer.primary_clicked()) {
                hit = target.next(seats.iter().copied());
            }
        }
        if selected || over {
            let halo = rect.expand(4. * s);
            let radius = if count == 1 { 12. } else { 9. } * s;
            p.rect_filled(halo, radius, INK);
            p.rect_filled(
                halo.shrink(1.5 * s),
                radius,
                if selected { MARK } else { PAPER },
            );
        }
        if count == 1 {
            p.circle(centre, 7. * s, ROUTE, Stroke::new(2. * s, PAPER));
            avoid.push(centre);
        } else {
            p.rect_filled(rect, 6., PAPER);
            p.rect_filled(rect.shrink(1.5 * s), 5., ROUTE);
            p.text(
                centre,
                Align2::CENTER_CENTER,
                format!("×{count}"),
                FontId::proportional(14. * s),
                PAPER,
            );
            avoid.extend([rect.left_center(), rect.right_center()]);
        }
    }
    hit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visitors_under_the_arrow_stay_visible_even_at_the_edge_of_the_sheet() {
        let room = Rect::from_min_max(pos2(100., 50.), pos2(500., 390.));
        for here in [room.center(), room.left_top(), room.right_bottom()] {
            for count in [1, 2, 15] {
                let group = markers(std::iter::repeat_n(here, count), &[], room, here, 0.85);
                assert_eq!(group.len(), 1);
                let marker = &group[0];
                assert_eq!(marker.count, count);
                assert!(room.contains_rect(marker.rect()));
                assert!(marker.rect().clamp(here).distance(here) >= 15. * 0.85);
            }
        }
    }

    #[test]
    fn a_live_group_passing_under_the_arrow_keeps_its_attachment_side() {
        let room = Rect::from_min_max(Pos2::ZERO, pos2(400., 300.));
        let here = room.center();
        let mut prior = None::<Pos2>;
        let mut max_step = 0_f32;
        for frame in 0..=120 {
            let at = here + vec2(frame as f32 / 80., frame as f32 / 60. - 1.);
            let seats = [(3, at), (9, at)];
            let shown = markers([at, at].into_iter(), &seats, room, here, 1.);
            assert_eq!(shown.len(), 1);
            let marker = &shown[0];
            assert_eq!(
                (marker.at, marker.count, &marker.seats[..]),
                (at, 2, &[3_u8, 9][..])
            );
            assert!(marker.centre.y < here.y && room.contains_rect(marker.rect()));
            if let Some(prev) = prior.replace(marker.centre) {
                max_step = max_step.max(marker.centre.distance(prev));
            }
        }
        println!("120 group steps: count moved at most {max_step:.3} pt");
        assert!(max_step < 0.02);
    }

    #[test]
    fn separate_dots_keep_their_positions_and_offscreen_skiers_do_not_count() {
        let room = Rect::from_min_max(Pos2::ZERO, pos2(400., 300.));
        let dots = [pos2(13., 52.), pos2(25., 64.), pos2(88., 62.)];
        let points = dots.into_iter().chain([pos2(-1., 53.)]);
        let shown = markers(points, &[], room, room.center(), 1.);
        assert_eq!(shown.len(), dots.len());
        for at in dots {
            assert!(shown.iter().any(|m| m.count == 1 && m.centre == at));
        }
    }
}
