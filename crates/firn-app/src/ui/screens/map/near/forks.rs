//! Branches are departures, not ordinary crossings or merges. Use the
//! surveyed knots, before the two lines get sampled at different intervals.
use super::*;

pub(in crate::ui::screens::map) struct Fork {
    from: usize,
    to: usize,
    at: DVec2,
    along: DVec2,
    side: DVec2,
    link: Option<usize>,
}

pub(in crate::ui::screens::map) fn branches(m: &firn_world::Mountain) -> Vec<Fork> {
    let paths: Vec<Vec<_>> = m
        .drops
        .iter()
        .map(|d| {
            std::iter::once(d.at)
                .chain(d.line.iter().copied())
                .map(DVec2::from)
                .collect()
        })
        .collect();
    let mut forks = Vec::new();
    for (from, path) in paths.iter().enumerate() {
        for (to, other) in paths.iter().enumerate() {
            if from == to {
                continue;
            }
            for pair in path.windows(2) {
                let at = pair[0];
                if let Some(branch) = other.windows(2).find(|w| w[0] == at) {
                    let along = (pair[1] - at).normalize_or_zero();
                    let side = (branch[1] - at).normalize_or_zero();
                    if (-0.85..0.995).contains(&side.dot(along)) {
                        forks.push(Fork {
                            from,
                            to,
                            at,
                            along,
                            side,
                            link: None,
                        });
                    }
                }
            }
        }
    }
    // The end of a cut-through can land between survey knots, or a few
    // metres inside the receiving lane. Resolve it once, not while riding.
    let nearest = |p: DVec2, path: &[DVec2]| {
        path.windows(2)
            .enumerate()
            .map(|(i, pair)| {
                let delta = pair[1] - pair[0];
                let t = ((p - pair[0]).dot(delta) / delta.length_squared().max(1e-9)).clamp(0., 1.);
                (p.distance(pair[0] + delta * t), i)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
    };
    for (id, link) in m.connections().enumerate() {
        let [first, next, .., last] = link else {
            continue;
        };
        let at = DVec2::from(*first);
        let end = DVec2::from(*last);
        let Some((distance, to)) = paths
            .iter()
            .enumerate()
            .filter_map(|(i, path)| Some((nearest(end, path)?.0, i)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
        else {
            continue;
        };
        if distance > 14. {
            continue;
        }
        for (from, path) in paths.iter().enumerate() {
            let Some((d, index)) = nearest(at, path) else {
                continue;
            };
            if d > 8. || from == to || nearest(end, path).is_some_and(|(d, _)| d < 14.) {
                continue;
            }
            let along = (path[index + 1] - path[index]).normalize_or_zero();
            let side = (DVec2::from(*next) - at).normalize_or_zero();
            forks.push(Fork {
                from,
                to,
                at,
                along,
                side,
                link: Some(id),
            });
        }
    }
    forks
}

fn next<'a>(forks: &'a [Fork], active: usize, here: DVec2, disc: &Disc) -> Option<&'a Fork> {
    let mut nearest = None;
    let mut distance = f64::MAX;
    for fork in forks.iter().filter(|f| f.from == active) {
        let d = fork.at - here;
        let ahead = d.dot(disc.forward);
        if ahead < 0.
            || ahead > distance
            || d.perp_dot(disc.forward).abs() > 0.6 * ahead + 30.
            || fork.along.dot(disc.forward) < 0.1
            || disc.marker(fork.at).is_none()
        {
            continue;
        }
        distance = ahead;
        nearest = Some(fork);
    }
    nearest
}

pub(super) fn draw(p: &Painter, game: &GameSession, disc: &Disc, here: DVec2, forks: &[Fork]) {
    let Some(f) = next(forks, game.settings.run.drop_index, here, disc) else {
        return;
    };
    let place = game.mapped_place();
    let s = disc.scale;
    let at = disc.project(f.at - disc.centre);
    let sign = if disc.axes(f.side - f.along).x > 0. {
        1.
    } else {
        -1.
    };
    let Some(info) = game.drop_infos.get(f.to) else {
        return;
    };
    let ink = trails::colour(info, place.line_kinds[f.to]);
    let g = p.layout_no_wrap(
        place.lines[f.to].0.clone(),
        FontId::proportional(12.5 * s),
        PAPER,
    );
    let size = g.size() + vec2(9., 4.) * s;
    let offset = at - disc.at;
    let link = f
        .link
        .and_then(|i| game.ride.hill.world()?.mountain().connections().nth(i));
    // The chosen line can bend sharply right before the fork. Check the
    // projected lines of both branches, including any connecting path.
    let clear = |r: Rect| {
        let gap = r.expand(4. * s);
        if gap.contains(at) || r.expand(16. * s).contains(disc.project(here - disc.centre)) {
            return false;
        }
        let mut free = true;
        let mut check = |[a, b]: [Pos2; 2]| free &= !Rect::from_two_pos(a, b).intersects(gap);
        for i in [f.from, f.to] {
            disc.route(place.lines[i].1.iter().copied(), &mut check);
        }
        if let Some(path) = link {
            disc.route(path.iter().copied().map(DVec2::from), &mut check);
        }
        free
    };
    let candidate = [0., -24., 24., -46., 46., 64.].into_iter().find_map(|dy| {
        let y = (offset.y + dy * s).clamp(-58. * s, 17. * s);
        let bound = ((96. * s).powi(2) - (y.abs() + size.y * 0.5).powi(2))
            .max(0.)
            .sqrt()
            - size.x * 0.5;
        if bound <= 0. {
            return None;
        }
        let x = (offset.x + sign * (size.x * 0.5 + 18. * s)).clamp(-bound, bound);
        let r = Rect::from_center_size(disc.at + vec2(x, y), size);
        clear(r).then_some(r)
    });
    let rect = if let Some(r) = candidate {
        p.line_segment([at, r.center()], Stroke::new(2.8 * s, PAPER));
        p.line_segment([at, r.center()], Stroke::new(1.35 * s, ink));
        r
    } else {
        Rect::from_center_size(disc.at + vec2(0., 117.) * s, size)
    };
    p.circle(at, 3.3 * s, ink, Stroke::new(1.2 * s, PAPER));
    p.rect_filled(rect, 3. * s, BASE);
    p.galley(rect.center() - g.size() * 0.5, g, PAPER);
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn the_fork_ahead_names_the_other_exit_and_clears_when_passed() {
    let mountain = firn_world::mountain("horseshoe").unwrap();
    let forks = branches(mountain);
    let disc = Disc {
        at: Pos2::ZERO,
        centre: DVec2::new(2656., 1590.),
        forward: DVec2::Y,
        radius: 380.,
        scale: 1.,
    };
    let here = DVec2::new(2656., 1430.);
    let fork = next(&forks, 0, here, &disc).unwrap();
    assert_eq!(mountain.drops[fork.to].name, "Sounding");
    assert!(next(&forks, 0, fork.at + DVec2::Y, &disc).is_none());
    let alder = firn_world::home();
    let forks = branches(alder);
    assert!(forks.iter().any(
        |f| alder.drops[f.from].name == "North Bowl" && alder.drops[f.to].name == "White Pines"
    ));
}
