//! Cache park geometry in ground coordinates. On the snow only project
//! nearby features. No rail sampling or lip search in the frame loop.
use super::*;
use crate::{game::places::Place, ride::Hill};

#[derive(Default)]
pub(super) struct Details {
    ramps: Vec<[DVec2; 3]>,
    rails: Vec<[DVec2; 9]>,
    pub bands: near::Bands,
    pub forks: Vec<near::forks::Fork>,
}

impl Details {
    pub fn new(place: &Place, hill: &Hill) -> Self {
        let mut details = Self {
            bands: near::Bands::new(place, hill),
            ..Default::default()
        };
        if let Some(w) = hill.world() {
            let m = w.mountain();
            for ([a, b], jump) in place.lips.iter().zip(m.jumps()) {
                let at = (*a + *b) * 0.5;
                let dir = (*a - *b).perp().normalize_or_zero();
                details.ramps.push([at, *a, at - dir * jump.ramp]);
            }
            details.forks = near::forks::branches(m);
        }
        for rail in hill.rails() {
            details.rails.push(std::array::from_fn(|i| {
                let p = rail.at(i as f64 * rail.length() / 8.).p;
                DVec2::new(p.x, p.z)
            }));
        }
        details
    }

    pub fn draw(
        &self,
        p: &Painter,
        project: impl Fn(DVec2) -> Pos2,
        visible: impl Fn(DVec2) -> bool,
        s: f32,
        rider: Option<Pos2>,
    ) {
        let paper = Color32::from_rgb(248, 251, 249);
        let edge = Color32::from_rgb(122, 57, 24);
        let mut next = [(f32::INFINITY, usize::MAX); 2];
        if let Some(here) = rider {
            for (i, &[at, _, _]) in self.ramps.iter().enumerate() {
                if !visible(at) {
                    continue;
                }
                let d = project(at) - here;
                if d.y >= 0. || d.x.abs() > 15. * s - d.y * 0.35 {
                    continue;
                }
                let score = d.length_sq() + 4. * d.x * d.x;
                if score < next[1].0 {
                    next[1] = (score, i);
                    if score < next[0].0 {
                        next.swap(0, 1);
                    }
                }
            }
        }
        for (i, &[at, side, base]) in self.ramps.iter().enumerate() {
            if !visible(at) || !visible(base) || !visible(side) || !visible(at * 2. - side) {
                continue;
            }
            let lip = project(at);
            let side = project(side) - lip;
            if rider.is_some() && !next.iter().any(|&(_, id)| id == i) {
                p.line_segment(
                    [lip - side, lip + side],
                    Stroke::new(1.65 * s, Color32::from_rgb(174, 105, 64)),
                );
                continue;
            }
            let ramp = project(base) - lip;
            let width = side
                .length()
                .max(if rider.is_some() { 5. * s } else { 4.4 * s });
            let len = ramp.length().max(1.54 * width);
            let off = side.normalized() * width;
            let dir = ramp.normalized();
            let end = lip + dir * len;
            let points = vec![lip - off, lip + off, end + off * 0.65, end - off * 0.65];
            p.add(Shape::convex_polygon(
                points,
                Color32::from_rgb(232, 103, 27),
                Stroke::new(1.15 * s, paper),
            ));
            p.line_segment([lip - off, lip + off], Stroke::new(1.7 * s, edge));
            let apex = lip + dir * (0.27 * len);
            let b = apex + dir * (0.37 * len);
            p.add(Shape::line(
                vec![b - off * 0.55, apex, b + off * 0.55],
                Stroke::new(1.55 * s, paper),
            ));
        }
        for rail in &self.rails {
            if !visible(rail[0]) || !visible(rail[8]) {
                continue;
            }
            let a = project(rail[0]);
            let b = project(rail[8]);
            if a.distance(b) < 1.75 * s {
                continue;
            }
            if rider.is_some() {
                p.line_segment(
                    [a, b],
                    Stroke::new(1.3 * s, Color32::from_rgb(96, 119, 131)),
                );
            } else {
                let points = rail.map(&project);
                p.add(Shape::line(points.to_vec(), Stroke::new(4.3 * s, paper)));
                p.add(Shape::line(points.to_vec(), Stroke::new(2.4 * s, ink::INK)));
                if a.distance(b) > 6. * s {
                    let n = (b - a).normalized().rot90() * (2. * s);
                    for pt in [a, b] {
                        p.line_segment([pt - n, pt + n], Stroke::new(1.7 * s, ink::INK));
                    }
                }
            }
        }
    }
}
