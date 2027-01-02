//! A forward view of the next turn, using the same routes and grades as the full map.
use super::*;
use key::grade::Grade;
use std::sync::Arc;
mod compass;

const OFFSET: f64 = 0.42;
const PAPER: Color32 = Color32::from_rgb(243, 249, 250);
const BASE: Color32 = Color32::from_rgb(19, 36, 48);

struct Disc {
    at: Pos2,
    centre: DVec2,
    forward: DVec2,
    radius: f64,
    scale: f32,
}

impl Disc {
    fn axes(&self, d: DVec2) -> egui::Vec2 {
        vec2(self.forward.perp_dot(d) as f32, -self.forward.dot(d) as f32)
    }

    fn project(&self, d: DVec2) -> Pos2 {
        self.at + self.axes(d) * (100. * self.scale / self.radius as f32)
    }

    // Sample the full map texture directly. Only the footprint rotates,
    // so neither the relief mesh nor the contours need rebuilding here.
    fn ground(&self, p: &Painter, game: &GameSession) {
        let chart = relief::sheet(p.ctx(), game);
        let extent = game.mapped_place().size;
        let key = egui::Id::unique("near relief");
        let mesh = p.ctx().data_mut(|d| {
            let saved = d.get_temp_mut_or_default::<Arc<egui::Mesh>>(key);
            let mesh = Arc::make_mut(saved);
            mesh.texture_id = chart.texture.id();
            self.footprint(mesh, extent);
            Arc::clone(saved)
        });
        p.add(Shape::Mesh(mesh));
    }

    // Intersect the rotating disc with the surveyed rectangle. Sampling
    // beyond it would stretch the last row of trees out to the rim.
    fn footprint(&self, mesh: &mut egui::Mesh, extent: DVec2) {
        use egui::epaint::Vertex;
        const SIDES: usize = 64;
        static RIM: std::sync::LazyLock<[DVec2; SIDES]> = std::sync::LazyLock::new(|| {
            std::array::from_fn(|i| {
                DVec2::from_angle(std::f64::consts::TAU * i as f64 / SIDES as f64)
            })
        });
        // Each cut of a convex polygon adds at most one vertex.
        let mut points = [DVec2::ZERO; SIDES + 4];
        let mut scratch = points;
        for (p, v) in points.iter_mut().zip(RIM.iter()) {
            *p = self.centre + *v * self.radius;
        }
        let mut n = SIDES;
        mesh.vertices.clear();
        mesh.indices.clear();
        for axis in [DVec2::X, DVec2::Y, -DVec2::X, -DVec2::Y] {
            let edge = extent.dot(axis).max(0.);
            if self.centre.dot(axis) + self.radius <= edge {
                continue;
            }
            let mut a = points[n - 1];
            let mut da = edge - a.dot(axis);
            let mut out = 0;
            for &b in &points[..n] {
                let db = edge - b.dot(axis);
                if (da < 0. && db > 0.) || (da > 0. && db < 0.) {
                    scratch[out] = a.lerp(b, da / (da - db));
                    out += 1;
                }
                if db >= 0. {
                    scratch[out] = b;
                    out += 1;
                }
                a = b;
                da = db;
            }
            if out < 3 {
                return;
            }
            std::mem::swap(&mut points, &mut scratch);
            n = out;
        }
        let centre = self.centre.clamp(DVec2::ZERO, extent);
        for v in std::iter::once(centre).chain(points[..n].iter().copied()) {
            let uv = (v / extent).clamp(DVec2::ZERO, DVec2::ONE);
            mesh.vertices.push(Vertex {
                pos: self.project(v - self.centre),
                uv: pos2(uv.x as f32, uv.y as f32),
                color: Color32::WHITE,
            });
        }
        for i in 0..n as u32 {
            mesh.add_triangle(0, i + 1, (i + 1) % n as u32 + 1);
        }
    }

    fn marker(&self, point: DVec2) -> Option<Pos2> {
        let d = point - self.centre;
        (d.length_squared() < (self.radius * 0.91).powi(2)).then(|| self.project(d))
    }

    // The skier is off centre. Follow the bearing from the arrow, even
    // for a destination behind us, until the mark would meet the rim.
    fn bearing(&self, delta: DVec2) -> (Pos2, egui::Vec2) {
        let v = self.axes(delta).normalized();
        let offset = vec2(0., OFFSET as f32 * 100. * self.scale);
        let along = offset.dot(v);
        let rim = ((94. * self.scale).powi(2) - offset.length_sq() + along * along).sqrt() - along;
        let distance = delta.length() as f32 * 100. * self.scale / self.radius as f32;
        (
            self.at + offset + v * distance.clamp(21. * self.scale, rim),
            v,
        )
    }

    fn riders(&self, p: &Painter, marks: &[crate::game::map::RiderMark], strip: bool) {
        let s = self.scale;
        for (i, rider) in marks.iter().enumerate() {
            let (pos, direction) = self.bearing(rider.delta);
            let [r, g, b] = rider.jacket;
            let color = Color32::from_rgb(r, g, b);
            let dot = |at| {
                if rider.online {
                    p.circle(at, 6. * s, PAPER, Stroke::new(1.6 * s, BASE));
                    p.circle_filled(at, 4.4 * s, color);
                } else {
                    p.circle(at, 3.4 * s, color, Stroke::new(0.9 * s, BASE));
                }
            };
            dot(pos);
            if strip && (i < 3 || rider.online) {
                dot(compass::position(p, direction, s));
            }
        }
    }

    fn destination(&self, p: &Painter, here: DVec2, goal: DVec2, ink: Color32, strip: bool) {
        let delta = goal - here;
        if delta.length_squared() < 36. {
            return;
        }
        let (pos, v) = self.bearing(delta);
        p.circle(
            pos,
            5.5 * self.scale,
            ink,
            Stroke::new(2. * self.scale, BASE),
        );
        if strip {
            compass::mark(p, v, ink, self.scale);
        }
    }

    // Clip the same ordered ground points for runs and chair lines.
    fn route(&self, mut line: impl Iterator<Item = DVec2>, mut draw: impl FnMut([Pos2; 2])) {
        let Some(start) = line.next() else { return };
        let mut prev = start - self.centre;
        let visible_point = |d: DVec2| d.length_squared() <= self.radius * self.radius;
        let mut inside = visible_point(prev);
        let mut from = self.project(prev);
        for point in line {
            let next = point - self.centre;
            let visible = visible_point(next);
            if inside || visible {
                let end = if visible { next } else { self.edge(prev, next) };
                if !inside {
                    from = self.project(self.edge(next, prev));
                }
                let to = self.project(end);
                if !visible || to.distance_sq(from) >= (5. * self.scale).powi(2) {
                    draw([from, to]);
                    from = to;
                }
            }
            inside = visible;
            prev = next;
        }
        if inside && self.project(prev) != from {
            draw([from, self.project(prev)]);
        }
    }

    fn edge(&self, inside: DVec2, outside: DVec2) -> DVec2 {
        let axis = (outside - inside).normalize();
        let along = inside.dot(axis);
        let rim = (along * along + self.radius * self.radius - inside.length_squared())
            .max(0.)
            .sqrt()
            - along;
        inside + axis * rim
    }
}

/// Stroke each continuous stretch in one piece. Individual line segments
/// leave hairline seams at every antialiased end, especially at 4K.
#[derive(Clone, Default)]
struct Lines {
    points: Vec<Pos2>,
    path: egui::epaint::tessellator::Path,
    mesh: Arc<egui::Mesh>,
}

impl Lines {
    fn add(
        &mut self,
        disc: &Disc,
        line: impl Iterator<Item = DVec2>,
        feather: f32,
        width: f32,
        edge: bool,
        color: impl Fn() -> Color32,
    ) {
        let flush = |lines: &mut Self| {
            if lines.points.len() >= 2 {
                lines.path.clear();
                lines.path.add_open_points(&lines.points);
                let mesh = Arc::make_mut(&mut lines.mesh);
                if edge {
                    lines.path.stroke_open(
                        feather,
                        &Stroke::new((width + 1.4) * disc.scale, PAPER).into(),
                        mesh,
                    );
                }
                lines.path.stroke_open(
                    feather,
                    &Stroke::new(width * disc.scale, color()).into(),
                    mesh,
                );
            }
            lines.points.clear();
        };
        disc.route(line, |[a, b]| {
            if self.points.last() != Some(&a) {
                flush(self);
                self.points.push(a);
            }
            if a != b {
                self.points.push(b);
            }
        });
        flush(self);
    }
}

pub(in crate::ui::screens) fn draw(p: &Painter, game: &GameSession, scale: f32) {
    let screen = p.clip_rect();
    let s = scale.min(screen.height() / 600.);
    let top = if game.company.is_some() || (game.expedition.is_some() && game.settings.ui.show_fps)
    {
        120.
    } else {
        50.
    };
    let at = screen.right_top() + vec2(-121., top + 104.) * s;
    let snap = &game.last_snapshot;
    let b = game.ride.hill.bounds();
    let flat = |v: DVec3| DVec2::new(v.x - b.min_x, v.z - b.min_z);
    let here = flat(snap.com);
    let travel = &game.segment.travel;
    let forward = travel.forward(snap);
    let compass_visible = game.status_banner.is_none()
        && game.finishes.arrival().is_none()
        && game.race.on().is_none()
        && game.expedition.is_none();
    if compass_visible {
        compass::draw(p, forward, s);
    }
    // Travel eases from 250 to 600 m of lookahead, held through jumps
    // and spins. The full disc spans 520 m at rest and 1360 m at speed.
    let radius = 260. + 1.2 * (travel.ahead() - 250.);
    let disc = Disc {
        at,
        centre: here + forward * radius * OFFSET,
        forward,
        radius,
        scale: s,
    };
    p.circle_filled(at, 104. * s, BASE);
    disc.ground(p, game);
    let active = game.settings.run.drop_index;
    let feather = 1. / p.pixels_per_point();
    let mesh = p.ctx().data_mut(|data| {
        let lines = data.get_temp_mut_or_default::<Lines>(egui::Id::unique("near routes"));
        let mesh = Arc::make_mut(&mut lines.mesh);
        mesh.vertices.clear();
        mesh.indices.clear();
        if let Some(world) = game.ride.hill.world() {
            for lift in world.ropes() {
                lines.add(
                    &disc,
                    lift.posts.iter().copied().map(flat),
                    feather,
                    1.5,
                    false,
                    || ink::LIFT,
                );
            }
        }
        let place = game.mapped_place();
        for (i, (_, line)) in place.lines.iter().enumerate() {
            if i == active {
                continue;
            }
            lines.add(
                &disc,
                line.iter().copied(),
                feather,
                2.2,
                true,
                || match game
                    .drop_infos
                    .get(i)
                    .and_then(|info| Grade::of(info, place.line_kinds[i]))
                {
                    Some(Grade::Green) => Color32::from_rgb(20, 124, 67),
                    Some(Grade::Blue) => Color32::from_rgb(26, 92, 177),
                    Some(Grade::Black | Grade::Double) => ink::INK,
                    None if place.line_kinds[i] == LineKind::Park => {
                        Color32::from_rgb(231, 109, 26)
                    }
                    None => Color32::from_gray(125),
                },
            );
        }
        if let Some((_, line)) = place.lines.get(active) {
            lines.add(&disc, line.iter().copied(), feather, 4., true, || {
                ink::ROUTE
            });
        }

        Arc::clone(&lines.mesh)
    });
    p.add(Shape::Mesh(mesh));

    let skier = disc.project(here - disc.centre);
    let finish = game
        .finishes
        .approaching(active, snap.com, f64::INFINITY)
        .and_then(|(goal, _)| disc.marker(flat(goal.center)));
    if let Some(world) = game.ride.hill.world() {
        for station in &world.mountain().stations {
            if let Some(pos) = disc.marker(station.at.into()) {
                // Most portals share a station. Set the gondola to one side
                // and keep its cable attached to the actual boarding point.
                let offset = if pos.distance(skier) < 20. * s
                    || finish.is_some_and(|f| f.distance(pos) < 17. * s)
                {
                    if pos.x < at.x - 28. * s { 20. } else { -20. }
                } else {
                    0.
                };
                let label = pos + vec2(offset * s, 0.);
                if label.distance(at) > 90. * s {
                    continue;
                }
                if offset != 0. {
                    p.line_segment([pos, label], Stroke::new(s, ink::MARK));
                }
                let pos = label;
                p.circle_filled(pos, 8. * s, BASE);
                let cable = |x, y| pos + vec2(x, y) * s;
                p.line_segment(
                    [cable(-6., -3.), cable(6., -6.)],
                    Stroke::new(1.5 * s, PAPER),
                );
                p.line_segment([cable(0., -4.), pos], Stroke::new(1.5 * s, PAPER));
                p.rect_filled(
                    Rect::from_center_size(cable(0., 2.), vec2(9., 7.) * s),
                    2. * s,
                    ink::MARK,
                );
            }
        }
    }
    if let Some(pos) = finish {
        p.line_segment([pos, pos - vec2(0., 13.) * s], Stroke::new(2. * s, PAPER));
        for i in 0..6 {
            let offset = vec2((i % 3) as f32 * 4., (i / 3) as f32 * 4. - 13.);
            p.rect_filled(
                Rect::from_min_size(pos + offset * s, vec2(4., 4.) * s),
                0.,
                if i % 2 == 0 { PAPER } else { Color32::BLACK },
            );
        }
    }
    disc.riders(p, &game.map.skiers, compass_visible);
    if let Some(pin) = game.ride.pin() {
        let point = DVec2::new(pin.x - b.min_x, pin.z - b.min_z);
        disc.destination(p, here, point, PAPER, compass_visible);
    }
    if let Some(point) = game.map.waypoint {
        disc.destination(p, here, point, ink::MARK, compass_visible);
    }
    let direction = DVec2::new(snap.velocity.x, snap.velocity.z);
    let axis =
        if direction.length_squared() > 2.25 && snap.mode == SkierMode::Skiing && !snap.trick.on {
            direction
        } else {
            forward
        };
    ink::skier(p, skier, disc.axes(axis), 1.12 * s);
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    #[test]
    fn southbound_travel_puts_west_on_the_right_and_clips_each_branch() {
        let disc = Disc {
            at: Pos2::ZERO,
            centre: DVec2::ZERO,
            forward: DVec2::Y,
            radius: 200.,
            scale: 1.,
        };
        assert!(disc.axes(-DVec2::X).x > 0.);
        assert!(disc.axes(DVec2::Y).y < 0.);
        let mut strokes = 0;
        disc.route(
            [
                -DVec2::X * 300.,
                DVec2::ZERO,
                DVec2::X * 300.,
                DVec2::Y * 300.,
                DVec2::ZERO,
            ]
            .into_iter(),
            |ends| {
                assert!(ends.iter().all(|p| p.distance(disc.at) <= 100.01));
                assert!(ends.iter().any(|p| p.distance(disc.at) > 99.99));
                strokes += 1;
            },
        );
        assert_eq!(strokes, 3);
        let mut rear = None;
        disc.route([DVec2::ZERO, -DVec2::Y * 300.].into_iter(), |ends| {
            rear = Some(ends[1])
        });
        assert!((rear.unwrap().y - 100.).abs() < 0.001);
    }

    #[test]
    fn near_map_clips_the_chart_without_stretching_its_last_row() {
        let extent = DVec2::splat(4096.);
        let mut mesh = egui::Mesh::default();
        for centre in [
            DVec2::new(2653., 283.),
            DVec2::new(-60., 40.),
            DVec2::new(4088., 4110.),
            DVec2::splat(2000.),
        ] {
            let disc = Disc {
                at: pos2(0., 0.),
                centre,
                forward: DVec2::new(0.772, -0.636).normalize(),
                radius: 575.,
                scale: 1.,
            };
            disc.footprint(&mut mesh, extent);
            assert!(mesh.vertices.len() > 3 && mesh.is_valid());
            assert_eq!(mesh.indices.len(), 3 * (mesh.vertices.len() - 1));
            for v in &mesh.vertices {
                assert!((0.0..=1.0).contains(&v.uv.x) && (0.0..=1.0).contains(&v.uv.y));
                let at = DVec2::new(v.uv.x.into(), v.uv.y.into()) * extent;
                assert!(disc.project(at - centre).distance(v.pos) < 0.001);
                assert!(disc.at.distance(v.pos) <= 100.01);
            }
            if centre.y == 283. {
                assert_eq!(mesh.vertices.iter().filter(|v| v.uv.y == 0.).count(), 2);
            }
        }
    }

    #[test]
    fn jacket_marks_keep_players_at_the_rim_and_only_three_locals_on_the_compass() {
        use crate::character::{
            Animator,
            look::{Dye, Part},
        };
        let mut game = GameSession::new_sync(Default::default(), true).unwrap();
        game.drop_in_sync().unwrap();
        game.settings.ui.minimap = true;
        let mut animator = Animator::new(&Default::default());
        let shown = [1000., 0., 150., 20., 70., 90., 151.].map(|distance| {
            animator.requested.part_mut(Part::Jacket).dyes[0] =
                Dye(if distance > 500. { 11 } else { 26 });
            let mut skier = animator.shown(
                Default::default(),
                if distance == 0. { 0. } else { 1. },
                false,
            );
            skier.pose.origin = game.last_snapshot.com + DVec3::X * distance;
            skier
        });
        game.mark_skiers(&shown, 1);
        let marks = &game.map.skiers;
        assert_eq!(marks.len(), 5);
        assert_eq!(marks[3].delta.x, 150.);
        assert!(marks[4].online);
        assert_eq!(marks[4].jacket, Dye(11).srgb());
        let disc = Disc {
            at: pos2(200., 200.),
            centre: DVec2::ZERO,
            forward: DVec2::Y,
            radius: 200.,
            scale: 1.,
        };
        let ctx = egui::Context::default();
        let mut frame = ctx.run_pass(Default::default(), |ctx| {
            disc.riders(&ctx.debug_painter(), marks, true);
        });
        frame.textures_delta.clear();
        let [r, g, b] = Dye(11).srgb();
        let mut compass = 0;
        let mut player = None;
        for shape in frame.shapes {
            if let Shape::Circle(dot) = shape.shape {
                if dot.center.y < 30. {
                    compass += usize::from(dot.fill != PAPER);
                } else if dot.fill == Color32::from_rgb(r, g, b) {
                    player = Some(dot.center);
                }
            }
        }
        assert_eq!(compass, 4);
        assert!((player.unwrap().distance(disc.at) - 94.).abs() < 0.01);
        game.mark_skiers(&[], 0);
        assert!(game.map.skiers.is_empty());
    }

    #[test]
    fn minimap_visibility_survives_save_and_respects_hud_and_scout() {
        use crate::options::OptionId;
        use crate::settings::{MemoryStorage, UserSettings};
        let mut settings = UserSettings::from_ron_recover("(hud: Minimal,)");
        assert!(settings.ui.minimap);
        assert!(OptionId::Minimap.adjust(&mut settings, 0, None));
        let store = MemoryStorage::default();
        settings.save(&store).unwrap();
        let mut game = GameSession::new_sync(UserSettings::load(&store), true).unwrap();
        game.drop_in_sync().unwrap();
        let ctx = egui::Context::default();
        let navigation = |g: &mut GameSession| {
            let mut output = ctx.run_pass(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800., 450.))),
                    ..Default::default()
                },
                |c| {
                    hud::draw_skiing(c, &UiTheme::load_embedded(), g, InputDevice::Gamepad, 1.);
                },
            );
            output.textures_delta.clear();
            let ground = output.shapes.iter().any(|s| {
                matches!(&s.shape, Shape::Mesh(m) if m.vertices.len() == 65 &&
                    m.texture_id == relief::sheet(&ctx, g).texture.id())
            });
            let strip = output.shapes.iter().any(|s| {
                matches!(&s.shape, Shape::Text(t) if t.pos.y < 35. &&
                    matches!(t.galley.text(), "N"|"S"|"E"|"W"|"NE"|"SE"|"SW"|"NW"))
            });
            (ground, strip)
        };
        game.status_banner = None;
        assert_eq!(navigation(&mut game), (false, false));
        game.settings.ui.minimap = true;
        assert_eq!(navigation(&mut game), (true, true));
        game.status_banner = Some(("Run".into(), 1.));
        assert_eq!(navigation(&mut game), (true, false));
        game.status_banner = None;
        game.confirm = Some(Confirm::Leave);
        assert_eq!(navigation(&mut game), (false, false));
        game.confirm = None;
        game.settings.ui.hud = HudMode::Off;
        assert_eq!(navigation(&mut game), (false, false));
        game.settings.ui.hud = HudMode::Minimal;
        game.camera.mode = CamMode::Scout;
        assert_eq!(navigation(&mut game), (false, false));
    }
}
