//! Geographic marks drawn above relief. Route numbers sit along the line
//! wherever there is room. The skier, gates, marks and lifts stay at scale.
use super::*;
use crate::game::trail::TrailPoint;

mod names;
mod routes;
mod visitors;

pub(super) const INK: Color32 = Color32::from_rgb(23, 48, 62);
pub(super) const ROUTE: Color32 = Color32::from_rgb(17, 114, 128);
pub(super) const YOU: Color32 = Color32::from_rgb(242, 94, 39);
pub(super) const MARK: Color32 = Color32::from_rgb(255, 196, 66);
pub(super) const LIFT: Color32 = Color32::from_rgb(111, 65, 90);
const PAPER: Color32 = Color32::from_rgb(248, 251, 249);

pub(super) fn track(game: &GameSession, pt: &TrailPoint) -> Color32 {
    let [r, g, b, _] = game.trail.color_for(pt, game.overlay);
    Color32::from_rgb(r, g, b)
}

pub(super) fn skier(p: &Painter, at: Pos2, ahead: egui::Vec2, s: f32) {
    let axis = ahead.normalized() * s;
    let side = axis.rot90();
    p.circle_filled(at, 13. * s, PAPER);
    p.circle_filled(at, 11.5 * s, INK);
    p.add(Shape::convex_polygon(
        vec![
            at + axis * 14.,
            at - axis * 7. + side * 7.5,
            at - axis * 7. - side * 7.5,
        ],
        YOU,
        Stroke::new(1.3 * s, PAPER),
    ));
}

pub(super) fn flag(p: &Painter, at: Pos2, color: Color32, s: f32) {
    let top = at - vec2(0., 19.) * s;
    p.line_segment([top, at], Stroke::new(4. * s, PAPER));
    p.line_segment([top, at], Stroke::new(2. * s, INK));
    p.add(Shape::convex_polygon(
        vec![top, top + vec2(14., 4.) * s, top + vec2(0., 9.) * s],
        color,
        Stroke::new(1.4 * s, INK),
    ));
    p.circle(at, 3.3 * s, color, Stroke::new(1.5 * s, INK));
}

pub(super) fn cabin(p: &Painter, at: Pos2, s: f32) {
    let house = [(-5., 5.), (-5., -1.), (0., -6.), (5., -1.), (5., 5.)];
    p.add(Shape::convex_polygon(
        house
            .into_iter()
            .map(|(x, y)| at + vec2(x, y) * s)
            .collect(),
        INK,
        Stroke::new(1.4 * s, PAPER),
    ));
    p.line_segment([at + vec2(0., 4.) * s, at], Stroke::new(2. * s, PAPER));
}

fn cables(p: &Painter, view: &Projection, game: &GameSession, s: f32) {
    let Some(m) = game.ride.hill.world() else {
        return;
    };
    for rope in m.ropes() {
        let stops: Vec<_> = rope
            .posts
            .iter()
            .map(|q| view.at(DVec2::new(q.x, q.z)))
            .collect();
        if stops.len() < 2 {
            continue;
        }
        // At full extent the towers on parallel lifts used to join up.
        // Keep the cable and both stations. Fade intermediate crossbars at
        // their own posts as the projected space either side opens up.
        let arm = (stops[1] - stops[0]).normalized().rot90() * (3.6 * s);
        let detail = ((view.px / s - 0.10) / 0.27).clamp(0., 1.);
        let cable = 1.13 + 0.57 * detail;
        p.add(Shape::line(
            stops.clone(),
            Stroke::new((cable + 1.5) * s, PAPER),
        ));
        for (i, triple) in stops.windows(3).enumerate() {
            let q = triple[1];
            let gap = q.distance(triple[0]).min(q.distance(triple[2])) / s;
            // Every second post can stay at half the spacing, every fourth
            // at a quarter, without moving a single mark during a zoom.
            let stride = 1u32 << (i + 1).trailing_zeros().min(5);
            let fade = ((gap * stride as f32 - 12.) / 12.).clamp(0., 1.);
            if fade > 0. {
                p.line_segment(
                    [q - arm, q + arm],
                    Stroke::new(cable * s, LIFT.gamma_multiply(fade)),
                );
            }
        }
        p.add(Shape::line(stops, Stroke::new(cable * s, LIFT)));
    }
}

fn landmarks(p: &Painter, view: &Projection, game: &GameSession, s: f32) -> Option<Rect> {
    let m = game.ride.hill.world()?;
    let mut lake = None;
    for rope in m.ropes() {
        let [base, .., top] = rope.posts.as_slice() else {
            continue;
        };
        for q in [base, top] {
            let at = view.at(DVec2::new(q.x, q.z));
            p.rect_filled(Rect::from_center_size(at, vec2(10., 10.) * s), 1., PAPER);
            p.rect_filled(Rect::from_center_size(at, vec2(7., 7.) * s), 1., LIFT);
        }
    }
    if m.mountain().id == "horseshoe" {
        let at = view.at(relief::LAKE);
        let name = p.layout_no_wrap(
            "Horseshoe Lake".into(),
            FontId::proportional(15. * s),
            PAPER,
        );
        let rect = Rect::from_center_size(at, name.size());
        if p.clip_rect().contains_rect(rect) {
            p.galley(rect.min, name, PAPER);
            lake = Some(rect);
        }
    }
    for spot in &game.mapped_place().landmarks {
        let at = view.at(spot.at);
        if spot.shelter {
            cabin(p, at, s);
        } else {
            p.circle(at, 3.5 * s, INK, Stroke::new(1.1 * s, PAPER));
        }
    }
    lake
}

fn lines(p: &Painter, game: &GameSession, view: &Projection, s: f32, projected: &[Vec<Pos2>]) {
    let place = game.mapped_place();
    let selected = game.map.preview_run();
    if let Some(world) = game.ride.hill.world() {
        for path in world.mountain().connections() {
            let points: Vec<_> = path.iter().map(|&v| view.at(v.into())).collect();
            p.extend(Shape::dashed_line(
                &points,
                Stroke::new(1.7 * s, INK),
                4. * s,
                3. * s,
            ));
        }
    }
    // Keeping the chosen line on top matters in parks with shared runouts.
    for i in (0..place.lines.len())
        .filter(|i| *i != selected)
        .chain(std::iter::once(selected))
    {
        let points = &projected[i];
        let active = i == selected;
        if active {
            // Lay the selected route over the lift cables at crossings.
            cables(p, view, game, s);
        }
        let zoom = (view.px / s / 0.36).clamp(0., 1.);
        let weight = if active { 3.35 - zoom } else { 2.35 - zoom } * s;
        let ink = if active {
            ROUTE
        } else {
            game.drop_infos
                .get(i)
                .map_or(INK, |info| trails::colour(info, place.line_kinds[i]))
        };
        p.add(Shape::line(
            points.clone(),
            Stroke::new(weight + 1.1 * s, PAPER),
        ));
        if active || place.line_kinds[i] != LineKind::Freeride {
            p.add(Shape::line(points.clone(), Stroke::new(weight, ink)));
        } else {
            p.extend(Shape::dashed_line(
                points,
                Stroke::new(weight, ink),
                6. * s,
                3.5 * s,
            ));
        }
        if active {
            let room = p.clip_rect().expand(10. * s);
            routes::chevrons(
                &place.lines[i].1,
                points,
                view.px,
                s,
                |tip, along, opacity| {
                    if !room.contains(tip) {
                        return;
                    }
                    let axis = along.normalized() * s;
                    let base = tip - axis * 7.;
                    let side = axis.rot90() * 4.5;
                    p.add(Shape::line(
                        vec![base - side, tip, base + side],
                        Stroke::new(2. * s, ink.gamma_multiply(opacity)),
                    ));
                },
            );
            if let Some(&end) = points.last() {
                p.circle(end, 4. * s, ink, Stroke::new(1.5 * s, PAPER));
            }
        }
    }
}

fn trail(p: &Painter, game: &GameSession, view: &Projection, s: f32) {
    let points = game.trail.points();
    let project = |pt: &TrailPoint| view.at(game.map.on_sheet(pt.pos.x, pt.pos.z));
    let Some(first) = points.first() else {
        return;
    };
    let mut prev = (project(first), first.segment);
    let mut colour = Vec::new();
    // Preserve breaks at every restart. Decimate on screen, not in metres.
    for (i, pt) in points.iter().enumerate().skip(1) {
        let q = project(pt);
        if prev.1 == pt.segment {
            if prev.0.distance(q) < 1.1 * s
                && points.get(i + 1).is_some_and(|n| n.segment == pt.segment)
            {
                continue;
            }
            let leg = [prev.0, q];
            if p.clip_rect().intersects(Rect::from_two_pos(prev.0, q)) {
                p.line_segment(leg, Stroke::new(5.2 * s, INK));
                colour.push(Shape::line_segment(
                    leg,
                    Stroke::new(2.9 * s, track(game, pt)),
                ));
            }
        }
        prev = (q, pt.segment);
    }
    p.extend(colour);
}

fn gates(p: &Painter, game: &GameSession, view: &Projection, s: f32) {
    if let Some(e) = &game.expedition {
        for (i, [a, b]) in e.flags.iter().enumerate() {
            let at = view.at(DVec2::new(a.x + b.x, a.z + b.z) * 0.5);
            let fill = if i == e.next { MARK } else { PAPER };
            p.circle(at, 6. * s, fill, Stroke::new(1.6 * s, INK));
        }
    } else if let Some(world) = game.ride.hill.world()
        && let Some(course) = world
            .mountain()
            .courses
            .iter()
            .find(|c| c.plan.drop == game.map.preview_run())
    {
        for gate in &course.gates {
            let color = if gate.red { YOU } else { ROUTE };
            let [a, b] = gate.poles.map(|v| view.at(v.into()));
            p.line_segment([a, b], Stroke::new(1.7 * s, color));
            for pt in [a, b] {
                p.circle(pt, 2.1 * s, color, Stroke::new(0.7 * s, PAPER));
            }
        }
    }
}

fn numbers(
    p: &Painter,
    projected: &[Vec<Pos2>],
    game: &GameSession,
    motion: Option<egui::Id>,
    s: f32,
    occupied: &mut Vec<Pos2>,
    (mut labels, gates): (Vec<Rect>, Vec<Option<Pos2>>),
) -> Option<usize> {
    let selected = game.map.preview_run();
    let mut name_hit = None;
    let mut badge_hit = None;
    let (now, hover, click) = p.ctx().input(|i| {
        let click = i
            .pointer
            .primary_clicked()
            .then(|| i.pointer.interact_pos())
            .flatten();
        (i.time, i.pointer.hover_pos(), click)
    });
    let room = p.clip_rect().shrink(13. * s);
    for i in std::iter::once(selected).chain((0..projected.len()).filter(|i| *i != selected)) {
        let active = i == selected;
        let title = &game.mapped_place().lines[i].0;
        if let Some(label) = names::place(p, projected, i, title, s, active, &labels) {
            if click.is_some_and(|pt| label.contains(pt)) {
                name_hit = Some(i);
            }
            labels.push(label.bounds);
            label.reserve(s, occupied);
            continue;
        }
        let gate = gates[i];
        if let Some(up) = gate {
            let leader = [up, projected[i][0]];
            p.line_segment(leader, Stroke::new(2. * s, PAPER));
            p.line_segment(leader, Stroke::new(s, INK));
        }
        if let Some(at) = gate.or_else(|| routes::number_at(&projected[i], room, occupied, 28. * s))
        {
            occupied.push(at);
            labels.push(Rect::from_center_size(at, vec2(25., 25.) * s));
            if click.is_some_and(|pt| pt.distance(at) < 13. * s) {
                badge_hit = Some(i);
            }
            let (fg, bg) = if i == selected {
                (PAPER, ROUTE)
            } else {
                (INK, PAPER)
            };
            let mut ink = p.clone();
            if let Some(id) = motion {
                let opacity = p.ctx().data_mut(|data| {
                    data.get_temp_mut_or_default::<routes::Badge>(id.with(i))
                        .opacity(at, now, s)
                });
                if opacity < 1. && !hover.is_some_and(|pt| pt.distance(at) < 13. * s) {
                    ink.multiply_opacity(opacity);
                    p.ctx().request_repaint();
                }
            }
            ink.circle(at, 10. * s, bg, Stroke::new(1.6 * s, fg));
            ink.text(
                at,
                Align2::CENTER_CENTER,
                (i + 1).to_string(),
                FontId::proportional(13. * s),
                fg,
            );
        }
    }
    name_hit.or(badge_hit)
}

/// A meeting place can have sending and receiving platforms on either
/// side of the piste. Label the shared apron once, clear of run numbers.
fn stations(
    p: &Painter,
    game: &GameSession,
    view: &Projection,
    s: f32,
    avoid: &[Pos2],
    routes: &[Vec<Pos2>],
    lake: Option<Rect>,
) -> Vec<Rect> {
    let Some(world) = game.ride.hill.world() else {
        return Vec::new();
    };
    let room = p.clip_rect().shrink(4. * s);
    let run = game.map.preview_run();
    let mountain = world.mountain();
    let horseshoe = mountain.id == "horseshoe";
    // Reserve space for the main stations and named ridges before placing
    // the closely spaced park returns on the same side of the mountain.
    let stops = |park: bool| {
        mountain
            .stations
            .iter()
            .filter(move |st| {
                let park_only =
                    horseshoe && st.departures.iter().all(|&i| mountain.drops[i].freestyle);
                park_only == park
            })
            .map(|st| (st.name.as_str(), st.at, st.departures.contains(&run)))
    };
    let drops = if horseshoe {
        Some([
            (
                "The Crown",
                mountain.drops[0].at,
                mountain
                    .drops
                    .get(run)
                    .is_some_and(|drop| drop.at == mountain.drops[0].at),
            ),
            ("The Perch", mountain.drops[2].at, run == 2),
        ])
    } else {
        None
    };
    // The two outer lifts end at named ridges with no onward departures.
    let heads = mountain.scenery.lifts.iter().filter_map(|lift| {
        use firn_world::scenery::Terminal;
        match lift.to_station {
            Terminal::Crowbar => Some(("Crowbar", lift.to, run == 8)),
            Terminal::Sugarhouse => Some(("Sugarhouse", lift.to, run == 9)),
            _ => None,
        }
    });
    let mut labels = Vec::new();
    let lower = stops(false).chain(drops.into_iter().flatten());
    for ((label, point, active), ridge) in lower
        .map(|st| (st, false))
        .chain(heads.map(|st| (st, true)))
        .chain(stops(true).map(|st| (st, false)))
    {
        let at = view.at(point.into());
        if !room.contains(at) {
            continue;
        }
        let fill = if active { LIFT } else { INK };
        let name = p.layout_no_wrap(label.to_owned(), FontId::proportional(14. * s), PAPER);
        let size = name.size() + vec2(15., 5.) * s;
        let gaps: &[f32] = if ridge {
            &[26., 58., 96., 132.]
        } else if horseshoe {
            &[58., 96., 132.]
        } else {
            &[58.]
        };
        let sides = gaps.iter().flat_map(|&gap| {
            [0., -28., 28., -52., 52.].into_iter().flat_map(move |dy| {
                [1., -1.].map(move |sign| {
                    let centre = at + vec2(sign * (gap * s + size.x * 0.5), dy * s);
                    Rect::from_center_size(centre, size)
                })
            })
        });
        // Above the outer summits there is room clear of the Crown runs.
        let vertical: &[f32] = if ridge {
            &[-42., -78., 42., 78., -114., 114.]
        } else {
            &[]
        };
        let mut candidates = vertical
            .iter()
            .map(|&dy| Rect::from_center_size(at + vec2(0., dy) * s, size))
            .chain(sides);
        let mut fallback = None;
        let clear = candidates.find(|r| {
            let gap = r.expand(4. * s);
            if !room.contains_rect(*r)
                || avoid.iter().any(|q| r.expand(15. * s).contains(*q))
                || lake.is_some_and(|water| gap.intersects(water))
                || horseshoe && labels.iter().any(|(prev, _, _)| gap.intersects(*prev))
            {
                return false;
            }
            fallback.get_or_insert(*r);
            if !horseshoe {
                return true;
            }
            let margin = r.expand(5. * s);
            !routes.iter().flatten().any(|&q| margin.contains(q))
                && !world.ropes().iter().any(|rope| {
                    rope.posts
                        .iter()
                        .any(|q| margin.contains(view.at(DVec2::new(q.x, q.z))))
                })
        });
        let Some(rect) = clear.or(fallback) else {
            continue;
        };
        let edge = if rect.right() < at.x {
            rect.right_center()
        } else if rect.left() > at.x {
            rect.left_center()
        } else if rect.bottom() < at.y {
            rect.center_bottom()
        } else {
            rect.center_top()
        };
        let end = at + (edge - at).normalized() * 15. * s;
        let leader = [end, edge];
        p.line_segment(leader, Stroke::new(2.7 * s, PAPER));
        p.line_segment(leader, Stroke::new(1.3 * s, fill));
        labels.push((rect, fill, name));
    }
    // Turning the mountain can bring a later leader across an earlier name.
    let areas = labels.iter().map(|(r, _, _)| *r).collect();
    for (rect, fill, name) in labels {
        p.rect_filled(rect, 4., fill);
        p.galley(rect.center() - name.size() * 0.5, name, PAPER);
    }
    areas
}

pub(super) fn paint(
    p: &Painter,
    game: &GameSession,
    view: &Projection,
    s: f32,
    warm: Color32,
) -> Option<UiCommand> {
    let projected: Vec<_> = game
        .mapped_place()
        .lines
        .iter()
        .map(|(_, line)| line.iter().map(|&v| view.at(v)).collect())
        .collect();
    lines(p, game, view, s, &projected);
    let lake = landmarks(p, view, game, s);
    if view.px > 0.21 * s {
        let room = p.clip_rect().expand(32. * s);
        relief::sheet(p.ctx(), game).details.draw(
            p,
            |at| view.at(at),
            |at| room.contains(view.at(at)),
            s,
            None,
        );
    }
    gates(p, game, view, s);
    trail(p, game, view, s);

    let map = &game.map;
    let snap = &game.last_snapshot;
    let here = view.at(map.on_sheet(snap.com.x, snap.com.z));
    let cursor = view.at(map.cursor);
    let mut avoid = vec![here, cursor];
    let selected = game.map.preview_run();
    if (game.map.ascent.is_some() || game.map.target == Target::Run)
        && let Some(profile) = game
            .drop_infos
            .get(selected)
            .and_then(|info| info.profile.as_ref())
        && let Some(part) = steepest(profile)
    {
        let line = &game.mapped_place().lines[selected].1;
        let points = routes::stretch(line, &projected[selected], part.start_m, part.metres);
        if points.len() > 1 {
            // Keep the numbered badge clear of a short highlight at full extent.
            avoid.push(points[points.len() / 2]);
            p.add(Shape::line(points.clone(), Stroke::new(8. * s, INK)));
            p.add(Shape::line(points, Stroke::new(5.5 * s, warm)));
        }
    }

    if let Some(pin) = game.ride.pin() {
        let at = view.at(map.on_sheet(pin.x, pin.z));
        flag(p, at, PAPER, s);
        avoid.push(at);
    }
    if let Some(at) = map.waypoint.map(|m| view.at(m)) {
        flag(p, at, MARK, s);
        avoid.push(at);
    }
    let project = |other: DVec3| view.at(map.on_sheet(other.x, other.z));
    let live: Vec<_> = game
        .map_riders()
        .map(|(id, at)| (id, project(at)))
        .collect();
    let positions = game.other_skiers().map(project);
    let rider = visitors::paint(p, positions, &live, map.target, here, s, &mut avoid);
    let motion = (!game.settings.ui.reduced_motion)
        .then(|| egui::Id::unique(("route numbers", &game.mapped_place().id)));
    let gates = names::gates(
        &projected,
        &game.mapped_place().line_kinds,
        p.clip_rect().shrink(13. * s),
        s,
        &mut avoid,
    );
    let mut labels = stations(p, game, view, s, &avoid, &projected, lake);
    labels.extend(lake);
    for &r in &labels {
        names::reserve(r, s, &mut avoid);
    }
    if view.px > 0.21 * s {
        avoid.extend(
            game.mapped_place()
                .lips
                .iter()
                .map(|[a, b]| view.at((*a + *b) * 0.5)),
        );
    }
    labels.extend(
        avoid
            .iter()
            .map(|&pt| Rect::from_center_size(pt, vec2(19., 19.) * s)),
    );
    let run = numbers(p, &projected, game, motion, s, &mut avoid, (labels, gates));
    if let Some(ascent) = map.ascent {
        let (a, b, t) = ascent.span(game);
        let grip = view.at(a).lerp(view.at(b), t);
        let at = grip + vec2(0., 12.) * s;
        // Keep the grip on the line and the cabin hanging vertically.
        p.line_segment([grip, at], Stroke::new(3. * s, INK));
        p.circle_filled(grip, 3.4 * s, INK);
        p.circle_filled(grip, 1.6 * s, MARK);
        let body = Rect::from_center_size(at, vec2(22., 16.) * s);
        p.rect_filled(body.translate(vec2(1., 2.) * s), 5., INK);
        p.rect_filled(body, 5., MARK);
        for x in [-4.5, 4.5] {
            p.rect_filled(
                Rect::from_center_size(at + vec2(x, -1.5) * s, vec2(7., 7.) * s),
                1.5,
                INK,
            );
        }
        return None;
    } else if let Some(lift) = game.nearby_lift() {
        let base = view.at(lift.bottom);
        p.circle(base, 8. * s, MARK, Stroke::new(1.5 * s, INK));
        p.rect_filled(Rect::from_center_size(base, vec2(7., 7.) * s), 1., INK);
    }
    let body = snap.pelvis.forward();
    let d = DVec2::new(snap.velocity.x, snap.velocity.z);
    let f = if d.length_squared() > 2. {
        d
    } else {
        DVec2::new(body.x, body.z)
    };
    skier(p, here, view.direction(f), s);
    let on_rider = live
        .iter()
        .any(|&(id, pt)| map.target == Target::Rider(id) && pt.distance(cursor) < 14. * s);
    if here.distance(cursor) > 3. * s && !map.on_mark() && !on_rider {
        for delta in [vec2(1., 0.), vec2(-1., 0.), vec2(0., 1.), vec2(0., -1.)] {
            let ends = [cursor + delta * 4. * s, cursor + delta * 13. * s];
            p.line_segment(ends, Stroke::new(4. * s, PAPER));
            p.line_segment(ends, Stroke::new(2. * s, INK));
        }
    }
    rider
        .map(UiCommand::MapSkier)
        .or_else(|| run.map(UiCommand::MapRun))
}
