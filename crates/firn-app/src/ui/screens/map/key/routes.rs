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
        let subtitle = format!(
            "{}    {} / {}",
            place.lines_are,
            index + 1,
            place.lines.len()
        );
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
            let focus = i == index;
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
        let kind = match place.line_kinds[index] {
            LineKind::Freeride => "Freeride",
            LineKind::Groomed => "Piste",
            LineKind::Race => "Race",
            LineKind::Park => "Park",
        };
        let units = g.settings.units;
        if let Some(info) = g.drop_infos.get(index).filter(|i| !i.is_test_hill) {
            self.text(
                foot + vec2(0., 30.) * s,
                format!("{kind}   /   {}° at the start", info.pitch_deg),
                15.,
                t.text_muted(),
            );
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
}
