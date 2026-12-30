//! The route index, live readout and map key.
mod routes;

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

    /// The map and key paint directly on the same pass. These targets stay
    /// inactive during a ride or while a confirmation owns the input.
    fn pointer(&self, rect: Rect) -> (bool, bool) {
        if self.game.confirm.is_some() || self.game.map.ascent.is_some() {
            return (false, false);
        }
        let ctx = self.p.ctx();
        let (hover, click) = ctx.input(|i| {
            (
                i.pointer.hover_pos().is_some_and(|p| rect.contains(p)),
                i.pointer.primary_clicked()
                    && i.pointer.interact_pos().is_some_and(|p| rect.contains(p)),
            )
        });
        if hover {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        (hover, click)
    }

    fn control(&self, rect: Rect, glyph: PromptGlyph, label: &str) -> bool {
        let Self {
            p,
            theme: t,
            game: g,
            device,
            s,
        } = *self;
        let (over, click) = self.pointer(rect);
        let primary = matches!(glyph, PromptGlyph::Gondola | PromptGlyph::MapStart);
        if primary || over {
            let fill = if over { t.panel_hi() } else { t.well() };
            p.rect_filled(rect, 5., fill);
        }
        let left = rect.left_center() + vec2(if primary { 12. } else { 0. }, 0.) * s;
        let w = crate::ui::prompts::paint_badge(p, t, left, glyph, device, g.pad_style(), s * 0.9);
        self.text(left + vec2(w + 10. * s, 0.), label, 16., t.text_primary());
        click
    }

    pub fn readings(&self, r: Rect, view: &Projection) -> UiCommand {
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
            let destination = &g.mapped_place().lines[lift.destination()].0;
            let change = lift.change_at(g);
            self.text(at(0., 115.), "Riding up", 16., t.text_muted());
            self.text(at(0., 147.), change.unwrap_or(destination), 23., skin);
            if change.is_some() {
                self.text(at(0., 176.), format!("Then {destination}"), 17., t.accent());
            }
            let progress = at(0., 217.);
            p.line_segment(
                [progress, pos2(r.right(), progress.y)],
                Stroke::new(4. * s, t.well()),
            );
            p.line_segment(
                [
                    progress,
                    progress + vec2(r.width() * ascent.progress() as f32, 0.),
                ],
                Stroke::new(4. * s, ink::MARK),
            );
            self.text(
                at(0., 250.),
                format!("{} to station", u.distance_text(remaining)),
                16.,
                skin,
            );
            self.text(
                at(0., 277.),
                format!("Altitude  {}", u.height_text(pos.y)),
                15.,
                t.text_muted(),
            );
            return UiCommand::None;
        }
        self.text(
            at(0., 102.),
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
        self.text(at(0., 132.), u.height_text(ground.height), 30., skin);
        self.text(
            at(0., 164.),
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
        // Six symbols can coexist. Reserve space for all of them, a
        // connection, and the track key even on the shortest display.
        self.rule(r, at(0., 187.).y);
        self.symbols(r, 213.);
        let base = r.left_bottom() - vec2(0., 99.) * s;
        let boarding = self.station(Rect::from_min_max(
            at(0., 295.),
            pos2(r.right(), base.y - 12. * s),
        ));
        self.rule(r, base.y - 5. * s);
        let overlay = self.control(
            Rect::from_min_size(base, vec2(r.width(), 36. * s)),
            PromptGlyph::ActionY,
            "Overlay",
        );
        self.text(
            base + vec2(0., 48.) * s,
            g.overlay.label(u),
            16.,
            t.accent(),
        );
        let strip = base + vec2(0., 65.) * s;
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
                r.right_bottom() - vec2(0., 11.) * s,
                Align2::RIGHT_CENTER,
                hi,
                FontId::proportional(14. * s),
                t.text_muted(),
            );
        }
        if boarding {
            UiCommand::Gondola
        } else if overlay {
            UiCommand::CycleOverlay
        } else {
            UiCommand::None
        }
    }

    fn symbols(&self, r: Rect, top: f32) {
        let Self {
            p,
            game: g,
            theme: t,
            s,
            ..
        } = *self;
        let mut n = 0;
        let mut symbol = |name: &str| {
            let at = r.min + vec2(11. + 108. * (n % 2) as f32, top + 28. * (n / 2) as f32) * s;
            self.text(at + vec2(17., 0.) * s, name, 15., t.text_muted());
            n += 1;
            at
        };
        ink::skier(p, symbol("You"), vec2(0.4, -1.), 0.76 * s);
        if g.company.as_ref().and_then(|other| other.at).is_some() {
            p.circle(
                symbol(if g.lobby.shared { "Skiers" } else { "Partner" }),
                6. * s,
                ink::ROUTE,
                Stroke::new(1.5 * s, Color32::WHITE),
            );
        }
        if g.map.waypoint.is_some() {
            ink::flag(p, symbol("Waypoint") + vec2(-3., 7.) * s, ink::MARK, s);
        }
        if g.ride.pin().is_some() {
            ink::flag(
                p,
                symbol("Restart pin") + vec2(-3., 7.) * s,
                Color32::WHITE,
                s,
            );
        }
        let place = g.mapped_place();
        if !place.lifts.is_empty() {
            let colour = if place.lifts.iter().any(|l| l.gondola) {
                ink::LIFT
            } else {
                Color32::from_gray(110)
            };
            let mid = symbol("Lift");
            let cable = [mid - vec2(9., 0.) * s, mid + vec2(9., 0.) * s];
            p.line_segment(cable, Stroke::new(4. * s, Color32::WHITE));
            p.line_segment(cable, Stroke::new(2. * s, colour));
            p.line_segment(
                [mid - vec2(0., 4.) * s, mid + vec2(0., 4.) * s],
                Stroke::new(2. * s, t.text_muted()),
            );
        }
        if place.landmarks.iter().any(|l| l.shelter) {
            ink::cabin(p, symbol("Shelter"), 1.2 * s);
        }
    }

    /// The selected run can need a change, or even a different station.
    /// Name the lift that actually boards here, regardless of cursor position.
    fn station(&self, r: Rect) -> bool {
        let Self {
            game: g,
            theme: t,
            s,
            ..
        } = *self;
        let at = |y| r.min + vec2(0., y) * s;
        if let Some(lift) = g.nearby_lift() {
            let name = &g.mapped_place().lines[lift.destination()].0;
            let via = lift.change_at(g).map(|stop| format!("Change at {stop}"));
            self.rule(r, r.top());
            self.text(at(20.), name, 19., t.accent());
            self.text(
                at(44.),
                via.as_deref().unwrap_or("Direct lift"),
                15.,
                t.text_muted(),
            );
            let area = Rect::from_min_size(at(61.), vec2(r.width(), 39. * s));
            return self.control(area, PromptGlyph::Gondola, "Board lift");
        }
        if let Some(world) = g.ride.hill.world()
            && let Some(station) = world
                .mountain()
                .stations
                .iter()
                .find(|st| st.departures.contains(&g.map.selected))
        {
            self.rule(r, r.top());
            self.text(at(24.), "Board at", 15., t.text_muted());
            self.text(at(50.), &station.name, 19., t.accent());
        }
        false
    }
}
