//! All the runs stay visible, including on small displays with Large UI.
//! The numbered row doubles as the heading for the profile below it.
use super::*;

impl Legend<'_> {
    pub(in crate::ui::screens::map) fn runs(&self, r: Rect) -> UiCommand {
        let Self {
            p,
            theme: t,
            game: g,
            s,
            ..
        } = *self;
        let place = g.mapped_place();
        let index = g.map.preview_run();
        let at = |y| r.min + vec2(0., y) * s;
        self.text(at(19.), &place.name, 30., t.text_primary());
        let subtitle = format!("{}  {}/{}", place.lines_are, index + 1, place.lines.len());
        self.text(at(57.), subtitle, 16., t.text_muted());
        let mut action = UiCommand::None;
        if g.map.ascent.is_none() {
            let glyph = PromptGlyph::MapRuns;
            let scale = s * 0.88;
            let pad = g.pad_style();
            let mut right = r.right();
            if g.can_start_map_run() {
                let button =
                    Rect::from_min_size(pos2(r.right() - 130. * s, at(40.).y), vec2(130., 34.) * s);
                if self.control(button, PromptGlyph::MapStart, "Go to start") {
                    action = UiCommand::MapStart;
                }
                right = button.left() - 8. * s;
            }
            let x = right - glyph.width(self.device, pad, scale) - 8. * s;
            crate::ui::prompts::paint_badge(
                p,
                t,
                pos2(x, at(57.).y),
                glyph,
                self.device,
                pad,
                scale,
            );
        }
        let start = at(79.);
        let foot = r.left_bottom() - vec2(0., 122.) * s;
        let row_h = ((foot.y - start.y) / place.lines.len() as f32).min(44. * s);
        for (i, (name, _)) in place.lines.iter().enumerate() {
            let row =
                Rect::from_min_size(start + vec2(0., i as f32 * row_h), vec2(r.width(), row_h));
            let (over, click) = self.pointer(row);
            let focus = i == index
                && (g.map.ascent.is_some()
                    || matches!(g.map.target, Target::Run | Target::Closest));
            let fg = if focus {
                t.accent()
            } else if over {
                t.text_primary()
            } else {
                t.text_muted()
            };
            if over || focus {
                let fill = if focus { t.panel_hi() } else { t.well() };
                p.rect_filled(row.shrink2(vec2(0., 1.5) * s), 5., fill);
            }
            let centre = row.left_center() + vec2(18., 0.) * s;
            let radius = (10.5 * s).min(row_h * 0.38);
            p.circle(
                centre,
                radius,
                if focus {
                    ink::ROUTE
                } else {
                    Color32::TRANSPARENT
                },
                Stroke::new(s, fg),
            );
            p.text(
                centre,
                Align2::CENTER_CENTER,
                (i + 1).to_string(),
                FontId::proportional((13. * s).min(row_h * 0.53)),
                if focus { Color32::WHITE } else { fg },
            );
            self.text(
                centre + vec2(22. * s, 0.),
                name,
                17f32.min(row_h * 0.7 / s),
                fg,
            );
            if click {
                action = UiCommand::MapRun(i);
            }
        }
        self.rule(r, foot.y + 8. * s);
        let next = g.next_skier();
        let panel = Rect::from_min_max(foot, r.max);
        if g.map.ascent.is_none() && g.map.target != Target::Run {
            let cmd = self.rider(panel, next);
            return if cmd == UiCommand::None { action } else { cmd };
        }
        let kind = match place.line_kinds[index] {
            LineKind::Freeride => "Freeride",
            LineKind::Groomed => "Piste",
            LineKind::Race => "Race",
            LineKind::Park => "Park",
        };
        let units = g.settings.units;
        if let Some(info) = g.drop_infos.get(index).filter(|i| !i.is_test_hill) {
            if let Some(seat) = next {
                let label = if seat == 0 {
                    "Find partner".to_owned()
                } else {
                    format!("Find skier  ·  {}", g.map_riders().count())
                };
                let row = Rect::from_min_size(foot + vec2(0., 12.) * s, vec2(162., 36.) * s);
                if self.control(row, PromptGlyph::MapSkier, &label) {
                    action = UiCommand::MapSkier(seat);
                }
                p.text(
                    panel.right_top() + vec2(0., 30.) * s,
                    Align2::RIGHT_CENTER,
                    format!("{kind}  /  {}°", info.pitch_deg),
                    FontId::proportional(14. * s),
                    t.text_muted(),
                );
            } else {
                self.text(
                    foot + vec2(0., 30.) * s,
                    format!("{kind}   /   {}° at the start", info.pitch_deg),
                    15.,
                    t.text_muted(),
                );
            }
            if let Some(profile) = &info.profile {
                overview::summary::chart(
                    p,
                    t,
                    Rect::from_min_max(
                        foot + vec2(3., 52.) * s,
                        r.right_bottom() - vec2(3., 34.) * s,
                    ),
                    profile,
                    s,
                );
                self.text(
                    foot + vec2(0., 108.) * s,
                    format!(
                        "{}   /   {} vertical",
                        units.distance_text(profile.length_m),
                        units.height_text(info.vertical_m.into())
                    ),
                    15.,
                    t.accent(),
                );
            }
        } else {
            let about = p.layout(
                place.about.clone(),
                FontId::proportional(15. * s),
                t.text_muted(),
                r.width(),
            );
            p.galley(foot + vec2(0., 24.) * s, about, t.text_muted());
        }
        action
    }

    fn rider(&self, r: Rect, next: Option<u8>) -> UiCommand {
        let Self {
            game: g,
            theme: t,
            s,
            ..
        } = *self;
        let at = |x, y| r.min + vec2(x, y) * s;
        let mut label = "Find skier";
        let mut action = UiCommand::None;
        if let Target::Rider(seat) = g.map.target
            && let Some((_, pos)) = g.map_riders().find(|&(id, _)| id == seat)
        {
            let here = g.last_snapshot.com;
            let distance = g
                .settings
                .units
                .distance_text((pos.x - here.x).hypot(pos.z - here.z));
            let name = if seat == 0 {
                "Partner".to_owned()
            } else {
                format!("Skier {seat}")
            };
            self.p.circle(
                at(9., 31.),
                7. * s,
                ink::ROUTE,
                Stroke::new(2.5 * s, ink::MARK),
            );
            self.text(
                at(26., 31.),
                format!("{name}   /   {distance} away"),
                18.,
                t.accent(),
            );
            self.text(
                at(0., 58.),
                "Start on clear snow beside them",
                15.,
                t.text_muted(),
            );
            label = if next == Some(seat) {
                "Recenter"
            } else {
                "Next skier"
            };
            let button = Rect::from_min_size(at(130., 80.), vec2(155., 40.) * s);
            if self.control(button, PromptGlyph::MapStart, "Ride nearby") {
                action = UiCommand::RideNearby(seat);
            }
        } else if g.map.target == Target::Closest {
            self.text(at(0., 31.), "No clear snow nearby", 18., t.text_primary());
            let name = &g.mapped_place().lines[g.map.selected].0;
            let offer = if g.can_start_map_run() {
                format!("Closest start  ·  {name}")
            } else {
                "Start busy  ·  Choose another run".to_owned()
            };
            self.text(at(0., 58.), offer, 16., t.accent());
        } else {
            self.text(at(0., 31.), "Skier unavailable", 18., t.text_primary());
            self.text(
                at(0., 58.),
                "Select a run or a live skier",
                15.,
                t.text_muted(),
            );
        }
        if let Some(seat) = next {
            let row = Rect::from_min_size(at(0., 80.), vec2(126., 40.) * s);
            if self.control(row, PromptGlyph::MapSkier, label) {
                return UiCommand::MapSkier(seat);
            }
        }
        action
    }
}
