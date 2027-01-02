//! Keep the width and both banks in ground metres. Only project the part
//! of a run near the disc, with one pixel of feathering at either bank.
use super::*;
use crate::{game::places::Place, ride::Hill};
use key::grade::Grade;

const CHARCOAL: Color32 = Color32::from_rgb(22, 37, 51);

fn pigment(info: &crate::game::DropInfo, kind: LineKind) -> Color32 {
    match Grade::of(info, kind) {
        Some(Grade::Black | Grade::Double) => CHARCOAL,
        Some(Grade::Blue) => Color32::from_rgb(0, 132, 240),
        Some(Grade::Green) => Color32::from_rgb(0, 162, 89),
        None if kind == LineKind::Park => Color32::from_rgb(255, 126, 8),
        _ => trails::colour(info, kind),
    }
}

#[derive(Default)]
pub(in crate::ui::screens::map) struct Bands {
    runs: Vec<Vec<Section>>,
    links: Vec<Vec<Section>>,
}

struct Section {
    at: DVec2,
    side: DVec2,
    width: f64,
}

impl Bands {
    pub(in crate::ui::screens::map) fn new(place: &Place, hill: &Hill) -> Self {
        let world = hill.world();
        let m = world.map(|w| w.mountain());
        let build = |path: &[DVec2], width: &dyn Fn(f64) -> Option<f64>| {
            let mut knots = Vec::new();
            let mut measured = Vec::new();
            let mut along = 0.;
            for w in path.windows(2) {
                let d = w[1] - w[0];
                let len = d.length();
                if len < 0.01 {
                    continue;
                }
                let side = d.perp() / len;
                let n = (len / 12.).ceil() as usize;
                for j in 0..n {
                    let t = j as f64 / n as f64;
                    let p = w[0] + d * t;
                    // On uncut lines measure the TRAIL mask, using the
                    // nearer bank so a junction cannot swallow a second lane.
                    let half = width(along + t * len).unwrap_or_else(|| {
                        let Some(world) = world else {
                            return 10.;
                        };
                        let bank = |sign: f64| {
                            let mut r: f64 = 1.;
                            while r < 80. {
                                let q = p + side * (r * sign);
                                if !world.piste(q.x, q.y) {
                                    break;
                                }
                                r += 2.;
                            }
                            r
                        };
                        let r = bank(1.).min(bank(-1.)).max(5.);
                        measured.push((knots.len(), r));
                        r
                    });
                    knots.push((p, half));
                }
                along += len;
            }
            // Shared stopping aprons have no inside edge. Limit only
            // inferred banks there, using the lane's own typical width.
            if !measured.is_empty() {
                let mid = measured.len() / 2;
                let (_, typical, _) =
                    measured.select_nth_unstable_by(mid, |a, b| a.1.total_cmp(&b.1));
                let half = typical.1;
                for (i, r) in measured {
                    // Between marked sections of an uncut chute, keep
                    // its banks going across gaps in the grooming mask.
                    knots[i].1 = if r <= 5. { half } else { r.min(half * 1.25) };
                }
            }
            if let Some(&(_, r)) = knots.last() {
                knots.push((*path.last().unwrap(), r));
            }
            smooth(&knots)
        };
        let runs = place
            .lines
            .iter()
            .enumerate()
            .map(|(i, (_, line))| build(line, &|d| m?.floor_half_width(i, d)))
            .collect();
        let mut links = Vec::new();
        if let Some(m) = m {
            for (i, path) in m.connections().enumerate() {
                let points: Vec<_> = path.iter().copied().map(DVec2::from).collect();
                links.push(build(&points, &|d| m.branch_half_width(i, d)));
            }
        }
        Self { runs, links }
    }

    pub(super) fn draw(
        &self,
        mesh: &mut egui::Mesh,
        disc: &Disc,
        game: &GameSession,
        active: usize,
        feather: f32,
    ) {
        if let Some(path) = self.runs.get(active) {
            let color = game.drop_infos.get(active).map_or(ink::INK, |info| {
                pigment(info, game.mapped_place().line_kinds[active])
            });
            strip(mesh, disc, path, color, feather);
        }
    }

    // Take the union of round-ended, tapered segments before shading the
    // banks. A join then has neither a seam nor a square end through it.
    pub(in crate::ui::screens::map) fn bake(
        &self,
        place: &Place,
        hill: &Hill,
        image: &mut [Color32],
        w: usize,
        step: f32,
    ) {
        let h = image.len() / w;
        let mut paint = vec![[0u8; 4]; image.len()];
        let mut trace = |path: &[Section], color: Color32| {
            let [r, g, b, _] = color.to_array();
            for pair in path.windows(2) {
                let a = pair[0].at.as_vec2() / step;
                let bpos = pair[1].at.as_vec2() / step;
                let u = pair[0].width as f32 / step;
                let v = pair[1].width as f32 / step;
                let d = bpos - a;
                let inv = 1. / d.length_squared().max(0.0001);
                let pad = glam::Vec2::splat(u.max(v) + 1.);
                let lo = (a.min(bpos) - pad).to_array().map(|x| x as usize);
                let hi = (a.max(bpos) + pad).to_array().map(|x| x as usize);
                for j in lo[1]..=hi[1].min(h - 1) {
                    for i in lo[0]..=hi[0].min(w - 1) {
                        let q = glam::Vec2::new(i as f32 + 0.5, j as f32 + 0.5) - a;
                        let t = (q.dot(d) * inv).clamp(0., 1.);
                        let inside = u + (v - u) * t - (q - d * t).length();
                        let depth = ((inside + 1.) * 8.) as u8;
                        let pixel = &mut paint[j * w + i];
                        if depth > pixel[3] {
                            // The first run owns its floor. A later route
                            // following it (or a crossing) can extend the
                            // bank without repainting the shared middle.
                            if pixel[3] < 16 {
                                *pixel = [r, g, b, depth];
                            } else {
                                pixel[3] = depth;
                            }
                        }
                    }
                }
            }
        };
        let infos = hill
            .world()
            .map(crate::game::build_drop_infos)
            .unwrap_or_default();
        for (i, path) in self.runs.iter().enumerate() {
            trace(
                path,
                infos
                    .get(i)
                    .map_or(ink::INK, |info| pigment(info, place.line_kinds[i])),
            );
        }
        for path in &self.links {
            trace(path, Color32::from_rgb(74, 114, 132));
        }
        for (base, [r, g, b, depth]) in image.iter_mut().zip(paint) {
            if depth == 0 {
                continue;
            }
            let f = f32::from(depth) / 8.;
            let dark = Color32::from_rgb(r, g, b) == CHARCOAL;
            let tint =
                if dark { 0.78 } else { 0.37 } + 0.15 * (1. - (f - 1.).max(0.) / 1.6).max(0.);
            let alpha = (f * 0.55).min(0.92);
            let blend = |v: u8, c: u8| {
                (f32::from(v) * (1. - alpha) + (245. + (f32::from(c) - 245.) * tint) * alpha) as u8
            };
            *base = Color32::from_rgb(blend(base.r(), r), blend(base.g(), g), blend(base.b(), b));
        }
    }
}

fn smooth(knots: &[(DVec2, f64)]) -> Vec<Section> {
    // A short binomial filter rounds survey corners without moving the gates.
    if knots.len() < 2 {
        return Vec::new();
    }
    let mut points = knots.to_vec();
    for _ in 0..4 {
        let mut prev = points[0];
        for i in 1..points.len() - 1 {
            let (p, r) = points[i];
            let next = points[i + 1];
            points[i] = (
                (prev.0 + 2. * p + next.0) * 0.25,
                (prev.1 + 2. * r + next.1) * 0.25,
            );
            prev = (p, r);
        }
    }
    points
        .iter()
        .enumerate()
        .map(|(i, &(at, width))| {
            let d = points[(i + 1).min(points.len() - 1)].0 - points[i.saturating_sub(1)].0;
            Section {
                at,
                side: d.perp().normalize_or_zero(),
                width,
            }
        })
        .collect()
}

fn strip(mesh: &mut egui::Mesh, disc: &Disc, line: &[Section], color: Color32, feather: f32) {
    let scale = 100. * disc.scale / disc.radius as f32;
    let outer = 102. * disc.scale;
    let [r, g, b, _] = color.to_array();
    let accent = Color32::from_rgba_unmultiplied(r, g, b, 162);
    let mut last = None;
    for (i, sample) in line.iter().enumerate() {
        let delta = sample.at - disc.centre;
        if delta.length_squared() > (disc.radius + sample.width + 16.).powi(2) {
            last = None;
            continue;
        }
        let centre = disc.axes(delta) * scale;
        let side = disc.axes(sample.side);
        let r = (sample.width as f32 * scale).max(feather * 1.4);
        let soft = feather * 0.7;
        // Fade the live tint into the baked round cap at either end.
        let fade = (i.min(line.len() - 1 - i) as f32 * 0.34).min(1.);
        let fill = accent.gamma_multiply(fade);
        let first = mesh.vertices.len() as u32;
        for (off, tone) in [
            (-r - soft, Color32::TRANSPARENT),
            (-r + soft, fill),
            (r - soft, fill),
            (r + soft, Color32::TRANSPARENT),
        ] {
            let mut offset = centre + side * off;
            if offset.length_sq() > outer * outer {
                offset *= outer / offset.length();
            }
            mesh.colored_vertex(disc.at + offset, tone);
        }
        if let Some(a) = last {
            for k in 0..3 {
                mesh.add_triangle(a + k, first + k, first + k + 1);
                mesh.add_triangle(a + k, first + k + 1, a + k + 1);
            }
        }
        last = Some(first);
    }
}

#[test]
fn the_two_banks_round_a_turn_and_stop_at_the_disc_rim() {
    let corners = [
        (DVec2::new(-60., 0.), 12.),
        (DVec2::new(-30., 0.), 12.),
        (DVec2::ZERO, 12.),
        (DVec2::new(0., 30.), 12.),
        (DVec2::new(0., 60.), 12.),
    ];
    let curve = smooth(&corners);
    assert_eq!(curve[0].at, corners[0].0);
    assert_eq!(curve[4].at, corners[4].0);
    assert!(curve[2].at.x < 0. && curve[2].at.y > 0.);
    assert!(curve.iter().all(|p| p.width == 12.));
    let disc = Disc {
        at: Pos2::ZERO,
        centre: DVec2::ZERO,
        forward: DVec2::Y,
        radius: 50.,
        scale: 1.,
    };
    let mut mesh = egui::Mesh::default();
    strip(&mut mesh, &disc, &curve, ink::INK, 1.);
    assert!(!mesh.indices.is_empty());
    assert!(
        mesh.vertices
            .iter()
            .all(|p| p.pos.distance(disc.at) < 102.001)
    );
}
