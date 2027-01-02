//! Centre the selection on short screens. The wheel and D-pad use the same rows.
//! The numbered row doubles as the heading for the profile below it.
use super::grade::Grade;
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
        if let Some(n) = g.lobby.public_skiers {
            let total = if n == 1 {
                "Only you here".to_owned()
            } else {
                format!("{n} skiers")
            };
            p.text(
                pos2(r.right(), at(19.).y),
                Align2::RIGHT_CENTER,
                total,
                FontId::proportional(15. * s),
                t.accent(),
            );
        }
        let subtitle = format!("{}  ·  {}", place.lines_are, place.lines.len());
        self.text(at(57.), subtitle, 16., t.text_muted());
        let mut action = UiCommand::None;
        if g.map.ascent.is_none() {
            let glyph = PromptGlyph::MapRuns;
            let scale = s * 0.88;
            let pad = g.pad_style();
            let mut right = r.right();
            if g.can_start_map_run() && !g.choosing_run() {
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
        let start = at(76.);
        // Keep the list still when switching between short and long notes.
        let profile = g.map.ascent.is_some() || g.map.target == Target::Run;
        let describe = profile
            && g.drop_infos
                .get(index)
                .is_some_and(|info| !info.is_test_hill);
        let foot = r.left_bottom() - vec2(0., if describe { 226. } else { 122. }) * s;
        let room = foot.y - start.y;
        let rows = ((room / (23. * s).max(20.)).floor() as usize).clamp(1, place.lines.len());
        let row_h = (room / rows as f32).min(44. * s);
        let first = index.saturating_sub(rows / 2).min(place.lines.len() - rows);
        if rows < place.lines.len() {
            let scroll = p.ctx().input(|i| {
                if i.pointer.hover_pos().is_some_and(|at| r.contains(at)) {
                    i.raw
                        .events
                        .iter()
                        .filter_map(|e| {
                            if let egui::Event::MouseWheel { delta, .. } = e {
                                Some(delta.y)
                            } else {
                                None
                            }
                        })
                        .sum::<f32>()
                } else {
                    0.
                }
            });
            if scroll != 0. && g.map.ascent.is_none() {
                let next = if scroll < 0. {
                    (index + 1).min(place.lines.len() - 1)
                } else {
                    index.saturating_sub(1)
                };
                if next != index {
                    action = UiCommand::MapRun(next);
                }
            }
        }
        for (i, (name, _)) in place.lines.iter().enumerate().skip(first).take(rows) {
            let row = Rect::from_min_size(
                start + vec2(0., (i - first) as f32 * row_h),
                vec2(r.width(), row_h),
            );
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
            if let Some(grade) = g
                .drop_infos
                .get(i)
                .and_then(|info| Grade::of(info, place.line_kinds[i]))
            {
                grade.draw(
                    p,
                    row.right_center() - vec2(18. * s, 0.),
                    (7. * s).min(row_h * 0.30),
                );
            } else if place.line_kinds[i] == LineKind::Park {
                // Dedicated park lanes keep their authored skill marks above.
                // Long, level sides distinguish the park sign at small sizes.
                let radius = (7. * s).min(row_h * 0.30);
                let sign = Rect::from_center_size(
                    row.right_center() - vec2(18. * s, 0.),
                    vec2(3.5, 1.48) * radius,
                );
                p.rect(
                    sign,
                    (sign.height() * 0.5).ceil(),
                    Color32::from_rgb(251, 132, 29),
                    Stroke::new(radius * 0.17, Color32::from_gray(228)),
                    egui::StrokeKind::Middle,
                );
            } else if place.line_kinds[i] == LineKind::Race {
                p.text(
                    row.right_center() - vec2(4. * s, 0.),
                    Align2::RIGHT_CENTER,
                    "Race",
                    FontId::proportional(13. * s),
                    fg,
                );
            }
            if click {
                action = UiCommand::MapRun(i);
            }
        }
        self.rule(r, foot.y + 8. * s);
        let next = g.next_skier();
        let panel = Rect::from_min_max(foot, r.max);
        if !profile {
            let cmd = self.rider(panel, next);
            return if cmd == UiCommand::None { action } else { cmd };
        }
        let kind = match place.line_kinds[index] {
            LineKind::Freeride => "Freeride",
            LineKind::Groomed => "Piste",
            LineKind::Race => "Race",
            LineKind::Park => "Park",
        };
        let units = g.settings.ui.units;
        if let Some(info) = g.drop_infos.get(index).filter(|i| !i.is_test_hill) {
            let kind = Grade::of(info, place.line_kinds[index]).map_or(kind, Grade::name);
            let route = info
                .tagline
                .strip_prefix("Double black. ")
                .unwrap_or(&info.tagline);
            let note = p.layout(
                route.to_owned(),
                FontId::proportional(15. * s),
                t.text_primary(),
                r.width(),
            );
            p.galley(foot + vec2(0., 152.) * s, note, t.text_primary());
            if let Some(seat) = next {
                let label = if seat == 0 {
                    "Find partner"
                } else {
                    "Find skier"
                };
                let row = Rect::from_min_size(foot + vec2(0., 12.) * s, vec2(162., 36.) * s);
                if self.control(row, PromptGlyph::MapSkier, label) {
                    action = UiCommand::MapSkier(seat);
                }
                p.text(
                    panel.right_top() + vec2(0., 30.) * s,
                    Align2::RIGHT_CENTER,
                    format!("{kind} · {}° start", info.pitch_deg),
                    FontId::proportional(13. * s),
                    t.text_muted(),
                );
            } else {
                self.text(
                    foot + vec2(0., 30.) * s,
                    format!(
                        "{kind}   ·   {}° start   ·   {}",
                        info.pitch_deg,
                        units.height_text(info.elevation_m.into())
                    ),
                    15.,
                    t.text_muted(),
                );
            }
            if let Some(profile) = &info.profile {
                let steep = steepest(profile);
                if let Some(part) = &steep {
                    self.text(
                        foot + vec2(0., 56.) * s,
                        format!(
                            "Steepest {:.0}° for {}",
                            part.degrees,
                            units.distance_text(part.metres)
                        ),
                        16.,
                        t.accent_warm(),
                    );
                }
                overview::summary::chart(
                    p,
                    t,
                    Rect::from_min_max(
                        foot + vec2(3., 76.) * s,
                        foot + vec2(r.width() - 3. * s, 112. * s),
                    ),
                    profile,
                    steep.map(|part| part.samples),
                    s,
                );
                self.text(
                    foot + vec2(0., 132.) * s,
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
                .ui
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
            let offer = if g.can_start_map_run() && !g.choosing_run() {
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
