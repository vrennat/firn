//! The route index, live readout and map key.
use super::*;
use crate::game::trail::{LineOverlay, TrailPoint};

pub(super) struct Legend<'a> {
    pub p: &'a Painter,
    pub theme: &'a UiTheme,
    pub game: &'a GameSession,
    pub device: InputDevice,
    pub s: f32,
}

impl Legend<'_> {
    fn text(&self, at: Pos2, text: impl ToString, size: f32, color: Color32) {
        self.p.text(
            at,
            Align2::LEFT_CENTER,
            text.to_string(),
            FontId::proportional(size * self.s),
            color,
        );
    }

    fn rule(&self, area: Rect, y: f32) {
        self.p.line_segment(
            [pos2(area.left(), y), pos2(area.right(), y)],
            Stroke::new(self.s, self.theme.outline()),
        );
    }

    pub fn runs(&self, r: Rect) -> Option<usize> {
        let Self {
            p,
            theme: t,
            game: g,
            s,
            ..
        } = *self;
        let place = g.mapped_place();
        let index = g.map.selected;
        let at = |y| r.min + vec2(0., y) * s;
        self.text(at(11.), "Mountain map", 16., t.accent());
        self.text(at(48.), &place.name, 35., t.text_primary());
        self.rule(r, at(83.).y);
        self.text(at(109.), place.lines_are, 18., t.text_muted());
        if g.map.ascent.is_none() {
            crate::ui::prompts::paint_badge(
                p,
                t,
                at(109.) + vec2(130. * s, 0.),
                PromptGlyph::MapRuns,
                self.device,
                g.pad_style(),
                s * 0.9,
            );
        }
        let (hover, click) = p
            .ctx()
            .input(|i| (i.pointer.hover_pos(), i.pointer.primary_clicked()));
        let mut selected = None;
        let start = at(126.);
        let foot = r.left_bottom() - vec2(0., 176.) * s;
        let row_h = ((foot.y - start.y) / place.lines.len() as f32).min(47. * s);
        for (i, (name, _)) in place.lines.iter().enumerate() {
            let row =
                Rect::from_min_size(start + vec2(0., i as f32 * row_h), vec2(r.width(), row_h));
            let over = hover.is_some_and(|q| row.contains(q))
                && g.confirm.is_none()
                && g.map.ascent.is_none();
            let focus = i == index;
            let fg = if focus {
                t.accent()
            } else if over {
                t.text_primary()
            } else {
                t.text_muted()
            };
            if over || focus {
                p.rect_filled(row.shrink2(vec2(0., 1.5) * s), 5., t.well());
            }
            let centre = row.left_center() + vec2(18., 0.) * s;
            let radius = (10.5 * s).min(row_h * 0.4);
            p.circle(
                centre,
                radius,
                if focus {
                    ink::ROUTE
                } else {
                    Color32::TRANSPARENT
                },
                Stroke::new(1. * s, fg),
            );
            p.text(
                centre,
                Align2::CENTER_CENTER,
                (i + 1).to_string(),
                FontId::proportional((13. * s).min(row_h * 0.62)),
                if focus { Color32::WHITE } else { fg },
            );
            self.text(
                centre + vec2(22. * s, 0.),
                name,
                18f32.min(row_h * 0.76 / s),
                fg,
            );
            if over && click {
                selected = Some(i);
            }
        }
        self.rule(r, foot.y + 9. * s);
        let kind = match place.line_kinds[index] {
            LineKind::Freeride => "Freeride",
            LineKind::Groomed => "Piste",
            LineKind::Race => "Race",
            LineKind::Park => "Park",
        };
        self.text(
            foot + vec2(0., 35.) * s,
            &place.lines[index].0,
            21.,
            t.text_primary(),
        );
        let units = g.settings.units;
        let info = g.drop_infos.get(index).filter(|i| !i.is_test_hill);
        if let Some(info) = info {
            if let Some(profile) = &info.profile {
                overview::summary::chart(
                    p,
                    t,
                    Rect::from_min_max(
                        foot + vec2(3., 62.) * s,
                        r.right_bottom() - vec2(3., 74.) * s,
                    ),
                    profile,
                    s,
                );
                self.text(
                    foot + vec2(0., 120.) * s,
                    format!(
                        "{}   /   {} vertical",
                        units.distance_text(profile.length_m),
                        units.height_text(info.vertical_m.into())
                    ),
                    15.,
                    t.accent(),
                );
            }
            self.text(
                foot + vec2(0., 155.) * s,
                format!("{kind}   /   {}° at the start", info.pitch_deg),
                15.,
                t.text_muted(),
            );
        } else {
            let about = p.layout(
                place.about.clone(),
                FontId::proportional(15. * s),
                t.text_muted(),
                r.width(),
            );
            p.galley(foot + vec2(0., 65.) * s, about, t.text_muted());
        }
        selected
    }

    pub fn readings(&self, r: Rect, view: &Projection) {
        let Self {
            p,
            theme: t,
            game: g,
            s,
            ..
        } = *self;
        let u = g.settings.units;
        let map = &g.map;
        let v = map.terrain(map.cursor);
        let ground = g.ride.hill.surface(v.x, v.y);
        let pitch = ground.dhdx.hypot(ground.dhdz).atan().to_degrees();
        let here = g.last_snapshot.com;
        let dist = map.on_sheet(here.x, here.z).distance(map.cursor);
        let at = |x, y| r.min + vec2(x, y) * s;
        let label = |y, text| self.text(at(29., y), text, 16., t.text_muted());
        let skin = t.text_primary();
        let compass = r.right_top() + vec2(-19., 40.) * s;
        let north = view.direction(-DVec2::Y).normalized();
        let side = north.rot90();
        p.text(
            compass + north * 26. * s,
            Align2::CENTER_CENTER,
            "N",
            FontId::proportional(15. * s),
            skin,
        );
        p.add(Shape::convex_polygon(
            vec![
                compass + north * 15. * s,
                compass - (side + north) * 7. * s,
                compass,
            ],
            skin,
            Stroke::NONE,
        ));
        p.add(Shape::convex_polygon(
            vec![
                compass + north * 15. * s,
                compass + (side - north) * 7. * s,
                compass,
            ],
            t.accent().gamma_multiply(0.56),
            Stroke::NONE,
        ));
        let metres_per_unit = 1. / u.height(1.).0;
        let across = f64::from(103. * s / view.px) / metres_per_unit;
        let step = 10f64.powf(across.log10().floor());
        let nice = if across >= 5. * step {
            5.
        } else if across >= 2. * step {
            2.
        } else {
            1.
        };
        let length = step * nice * metres_per_unit;
        let end = length as f32 * view.px;
        self.text(at(0., 15.), u.distance_text(length), 15., skin);
        p.add(Shape::line(
            vec![at(0., 29.), at(0., 35.), at(end / s, 35.), at(end / s, 29.)],
            Stroke::new(1.4 * s, skin),
        ));
        self.text(
            at(0., 57.),
            format!("{} contours", u.height_text(f64::from(relief::interval(g)))),
            14.,
            t.text_muted(),
        );
        self.rule(r, at(0., 83.).y);
        if let Some(ascent) = map.ascent {
            let lift = ascent.lift;
            let (pos, remaining) = ascent.position(g);
            let altitude = pos.y;
            self.text(at(0., 109.), "Riding up", 17., t.accent());
            self.text(
                at(0., 146.),
                lift.change_at(g)
                    .unwrap_or(&g.mapped_place().lines[lift.drop].0),
                21.,
                skin,
            );
            self.text(at(0., 188.), u.height_text(altitude), 28., skin);
            let dist = u.distance_text(remaining);
            self.text(
                at(0., 223.),
                format!("{dist} to station"),
                15.,
                t.text_muted(),
            );
            let end = r.right();
            let left = at(0., 260.);
            p.line_segment([left, pos2(end, left.y)], Stroke::new(4. * s, t.well()));
            p.line_segment(
                [
                    left,
                    pos2(left.x + r.width() * ascent.progress() as f32, left.y),
                ],
                Stroke::new(4. * s, ink::MARK),
            );
            return;
        }
        self.text(
            at(0., 109.),
            if map.on_mark() {
                "Waypoint"
            } else if dist <= 1. {
                "Your position"
            } else {
                "At cursor"
            },
            17.,
            t.accent(),
        );
        self.text(at(0., 144.), u.height_text(ground.height), 30., skin);
        self.text(
            at(0., 176.),
            if dist <= 1. {
                format!(
                    "{pitch:.0}° slope   /   {}",
                    u.speed_text(g.last_snapshot.velocity.length())
                )
            } else {
                format!("{pitch:.0}° slope   /   {} away", u.distance_text(dist))
            },
            15.,
            t.text_muted(),
        );
        self.rule(r, at(0., 205.).y);

        ink::skier(p, at(11., 233.), vec2(0.4, -1.), 0.76 * s);
        label(233., "You");
        let mut y = 263.;
        if let Some(other) = &g.company
            && other.at.is_some()
        {
            p.circle(
                at(11., y),
                6. * s,
                ink::ROUTE,
                Stroke::new(1.5 * s, Color32::WHITE),
            );
            label(y, "Partner");
            y += 30.;
        }
        if map.waypoint.is_some() {
            ink::flag(p, at(8., y + 7.), ink::MARK, s);
            label(y, "Waypoint");
            y += 30.;
        }
        if g.ride.pin().is_some() {
            ink::flag(p, at(8., y + 7.), Color32::WHITE, s);
            label(y, "Restart pin");
            y += 30.;
        }
        if !g.mapped_place().lifts.is_empty() {
            let colour = if g.mapped_place().lifts.iter().any(|l| l.gondola) {
                ink::LIFT
            } else {
                Color32::from_gray(110)
            };
            let cable = [at(2., y), at(20., y)];
            p.line_segment(cable, Stroke::new(4. * s, Color32::WHITE));
            p.line_segment(cable, Stroke::new(2. * s, colour));
            p.line_segment(
                [at(11., y - 4.), at(11., y + 4.)],
                Stroke::new(2. * s, t.text_muted()),
            );
            label(y, "Lift");
            y += 30.;
        }
        if g.mapped_place().landmarks.iter().any(|l| l.shelter) {
            ink::cabin(p, at(11., y), 1.2 * s);
            label(y, "Shelter");
            y += 30.;
        }
        let base = r.left_bottom() - vec2(0., 101.) * s;
        if let Some(world) = g.ride.hill.world()
            && let Some(station) = world
                .mountain()
                .stations
                .iter()
                .find(|st| st.departures.contains(&map.selected))
            && at(0., y + 36.).y < base.y - 24. * s
        {
            self.rule(r, at(0., y - 6.).y);
            let change = g.nearby_lift().and_then(|l| l.change_at(g)).is_some();
            let verb = if change { "Change at" } else { "Board at" };
            self.text(at(0., y + 16.), verb, 15., t.text_muted());
            self.text(at(0., y + 39.), &station.name, 19., t.accent());
        }
        self.rule(r, base.y - 12. * s);
        self.text(base + vec2(0., 10.) * s, "Your track", 17., t.accent());
        self.text(base + vec2(0., 37.) * s, g.overlay.label(u), 16., skin);
        let strip = base + vec2(0., 59.) * s;
        let steps = 48;
        for i in 0..steps {
            let f = i as f32 / (steps - 1) as f32;
            let sample = TrailPoint {
                pos: DVec3::ZERO,
                speed: 25. * f,
                load: 1800. * f,
                slip: 8. * f,
                segment: 0,
            };
            let x = r.width() / steps as f32;
            p.rect_filled(
                Rect::from_min_size(strip + vec2(i as f32 * x, 0.), vec2(x + 0.5, 5. * s)),
                0.,
                ink::track(g, &sample),
            );
        }
        if g.overlay != LineOverlay::Plain {
            let (lo, hi) = g.overlay.range_labels(u);
            self.text(strip + vec2(0., 23.) * s, lo, 14., t.text_muted());
            p.text(
                r.right_bottom() - vec2(0., 19.) * s,
                Align2::RIGHT_CENTER,
                hi,
                FontId::proportional(14. * s),
                t.text_muted(),
            );
        }
    }
}
