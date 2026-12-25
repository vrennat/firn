use super::*;
use crate::game::places::{LineKind, Place};

/// Interactive drag-orbit state stored in egui memory for the diorama stage.
#[derive(Clone, Copy, Default)]
struct StageSpin {
    place_focus: usize,
    offset: f64,
    touched_at: f64,
    base_turn: f64,
}

/// Where to ski: a list of all places, and a model of the one in focus.
pub(super) fn draw_places(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &mut GameSession,
    places: &[Place],
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();
    let slide = theme.slide_offset(session.transition_t, scale);
    let mut cmd = UiCommand::None;

    let bg = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("places_bg"),
    ));
    bg.rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(6, 13, 30, 246));
    let panel = Rect::from_min_size(
        pos2(
            screen.left() + 24.0 * scale - slide,
            screen.top() + 20.0 * scale,
        ),
        vec2(
            (420.0 * scale).min(screen.width() * 0.39).max(280.0),
            screen.height() - 78.0 * scale,
        ),
    );
    paint_slant_rect(
        &bg,
        panel,
        theme.slant * 0.65 * scale,
        theme.panel_bg(),
        Stroke::new(1.5, Color32::from_rgba_unmultiplied(72, 152, 224, 130)),
    );
    let title = pos2(panel.left() + 18.0 * scale, panel.top() + 14.0 * scale);
    let inner = panel.width() - 32.0 * scale;
    let visible: Vec<(usize, &Place)> = places
        .iter()
        .enumerate()
        .filter(|(_, p)| session.places_tab.matches(p))
        .collect();
    let vis_pos = visible
        .iter()
        .position(|(i, _)| *i == session.places_focus)
        .map(|p| p + 1)
        .unwrap_or(1);
    let count_text = format!("{vis_pos} / {}", visible.len().max(1));
    let count_g = bg.layout_no_wrap(
        count_text,
        FontId::monospace(12.0 * scale),
        theme.text_muted(),
    );
    let hdr_h = wordmark_height(
        "MOUNTAINS",
        26.0 * scale,
        (inner - count_g.size().x - 14.0 * scale).max(120.0 * scale),
    );
    paint_italic_wordmark(
        &bg,
        title,
        "MOUNTAINS",
        hdr_h,
        theme.text_primary(),
        Color32::from_black_alpha(160),
    );
    bg.galley(
        pos2(
            title.x + inner - count_g.size().x,
            title.y + (hdr_h - count_g.size().y) * 0.5,
        ),
        count_g,
        theme.text_muted(),
    );
    paint_accent_bar(
        &bg,
        Rect::from_min_size(title + vec2(0.0, 34.0 * scale), vec2(inner, 4.0 * scale)),
        theme.slant * scale,
        theme.accent(),
        theme.accent_warm(),
    );

    let footer = 44.0 * scale;
    let tabs_h = 38.0 * scale;
    let list_h = (panel.height() - 122.0 * scale - tabs_h - footer * 0.5).max(120.0);
    egui::Area::new(egui::Id::unique("places_list"))
        .fade_in(false)
        .fixed_pos(title + vec2(0.0, 46.0 * scale))
        .show(ctx, |ui| {
            ui.set_width(inner);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = (6.0 * scale).round_ui();
                for tab in PlacesTab::ALL {
                    if slant_tab(ui, theme, tab.label(), session.places_tab == tab, scale).clicked()
                    {
                        cmd = UiCommand::SelectPlacesTab(tab);
                    }
                }
            });
            ui.add_space(8.0 * scale);
            let scroll = std::mem::take(&mut session.scroll_to_focus);
            egui::ScrollArea::vertical()
                // Keep the buttons below in one place however long the list is.
                .auto_shrink(false)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysVisible)
                .min_scrolled_height(list_h)
                .max_height(list_h)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = (5.0 * scale).round_ui();
                    let width = inner - 16.0 * scale;
                    for &(i, place) in &visible {
                        let focused = session.places_focus == i;
                        let row = place_row(ui, theme, place, width, focused, session, scale);
                        if scroll && focused {
                            row.scroll_to_me(None);
                        }
                        if row.clicked() {
                            cmd = UiCommand::SelectPlace(i);
                        }
                        if row.double_clicked() {
                            cmd = UiCommand::ChoosePlace;
                        }
                    }
                });
            ui.add_space(10.0 * scale);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = (8.0 * scale).round_ui();
                let wide = inner * 0.62;
                let mut button = |label, width, warm: bool| {
                    let accent = if warm {
                        theme.accent_warm()
                    } else {
                        theme.accent()
                    };
                    slant_menu_button(ui, theme, width, footer, label, None, warm, accent, scale)
                        .clicked()
                };
                if button("GO THERE", wide, true) {
                    cmd = UiCommand::ChoosePlace;
                }
                if button("BACK", inner - wide - 12.0 * scale, false) {
                    cmd = UiCommand::Back;
                }
            });
        });

    if let Some(place) = places.get(session.places_focus) {
        let left = panel.right() + 34.0 * scale;
        let right = screen.right() - 30.0 * scale;
        let stage = Rect::from_min_max(pos2(left, panel.top()), pos2(right, panel.bottom()));
        let now = ctx.input(|i| i.time);
        let auto_turn = if session.settings.reduced_motion {
            0.48
        } else {
            (0.22 * now).sin()
        };
        let spin_id = egui::Id::unique("places_diorama_spin");
        let mut spin = ctx
            .data_mut(|d| d.get_temp::<StageSpin>(spin_id))
            .unwrap_or_default();
        if spin.place_focus != session.places_focus {
            spin = StageSpin {
                place_focus: session.places_focus,
                ..Default::default()
            };
        }
        // Let the player drag the diorama left and right with the pointer.
        let (drag_dx, pointer_pos, primary_clicked) = ctx.input(|i| {
            let dragging = i.pointer.any_down()
                && i.pointer
                    .press_origin()
                    .is_some_and(|p| stage.contains(p) && p.y < stage.bottom() - 170.0 * scale);
            (
                if dragging { i.pointer.delta().x } else { 0.0 },
                i.pointer.hover_pos(),
                i.pointer.primary_clicked(),
            )
        });
        if drag_dx.abs() > 0.0 {
            if now - spin.touched_at > 4.0 {
                spin.base_turn = auto_turn;
            }
            spin.offset = (spin.offset - f64::from(drag_dx) * 0.011).clamp(-3.2, 3.2);
            spin.touched_at = now;
        } else if now - spin.touched_at > 3.5 && spin.offset.abs() > 1e-3 {
            spin.offset *= 0.94;
        }
        ctx.data_mut(|d| d.insert_temp(spin_id, spin));
        let turn = if now - spin.touched_at <= 3.5 {
            spin.base_turn + spin.offset
        } else {
            auto_turn + spin.offset
        };
        if let Some(drop_idx) = paint_place(
            &bg,
            theme,
            session,
            place,
            stage,
            turn,
            pointer_pos,
            primary_clicked,
            scale,
        ) && cmd == UiCommand::None
        {
            cmd = UiCommand::ChoosePlaceDrop(drop_idx);
        }
    }

    paint_prompt_bar(
        ctx,
        theme,
        device,
        session.pad_style(),
        &[
            (PromptGlyph::Tabs, "Filter"),
            (PromptGlyph::Navigate, "Choose"),
            (PromptGlyph::Confirm, "Go There"),
            (PromptGlyph::Back, "Title"),
        ],
        scale,
    );
    cmd
}

/// A row of the list with a crisp miniature preview.
fn place_row(
    ui: &mut Ui,
    theme: &UiTheme,
    place: &Place,
    width: f32,
    focused: bool,
    session: &GameSession,
    scale: f32,
) -> egui::Response {
    let height = 52.0 * scale;
    let here = place.id == session.settings.place;
    let accent = if here {
        theme.accent_warm()
    } else {
        theme.accent()
    };
    let top = ui.next_widget_position();
    let response = slant_menu_button(ui, theme, width, height, "", None, focused, accent, scale);
    if !ui.is_rect_visible(response.rect) {
        return response;
    }
    let painter = ui.painter();
    let picture = Rect::from_min_size(
        top + vec2(16.0, 4.0) * scale,
        vec2(74.0 * scale, height - 8.0 * scale),
    );
    if let Some(relief) = &place.relief {
        relief.paint(painter, &relief.view(picture, 0.82), 4);
    }
    let left = picture.right() + 12.0 * scale;
    let right_pad = if focused { 28.0 } else { 12.0 } * scale;
    let text_clip = Rect::from_min_max(
        pos2(left, top.y),
        pos2((top.x + width - right_pad).max(left), top.y + height),
    );
    let text_painter = painter.with_clip_rect(text_clip);
    text_painter.text(
        pos2(left, top.y + height * 0.33),
        Align2::LEFT_CENTER,
        place.name.to_uppercase(),
        FontId::proportional(14.5 * scale),
        theme.text_primary(),
    );
    let units = session.settings.units;
    let (low, high) = place.heights;
    let vertical = units.height_text(high - low);
    text_painter.text(
        pos2(left, top.y + height * 0.70),
        Align2::LEFT_CENTER,
        if here {
            format!("YOU ARE HERE  •  {vertical} vert")
        } else {
            let (count, are) = (place.lines.len(), place.lines_are.to_lowercase());
            format!("{vertical} vert  •  {count} {are}")
        },
        FontId::proportional(11.0 * scale),
        if here {
            theme.accent_warm()
        } else {
            theme.text_muted()
        },
    );
    response
}

fn line_color(theme: &UiTheme, kind: LineKind) -> Color32 {
    match kind {
        LineKind::Freeride => theme.accent_warm(),
        LineKind::Groomed => theme.accent(),
        LineKind::Race => Color32::from_rgb(255, 96, 84),
        LineKind::Park => Color32::from_rgb(255, 214, 78),
    }
}

/// The model with its lifts, landmarks and lines, over the name, numbers and drops.
/// Returns the drop index if the player clicks a line in the legend.
#[allow(clippy::too_many_arguments)]
fn paint_place(
    painter: &egui::Painter,
    theme: &UiTheme,
    session: &GameSession,
    place: &Place,
    stage: Rect,
    turn: f64,
    pointer_pos: Option<Pos2>,
    primary_clicked: bool,
    scale: f32,
) -> Option<usize> {
    let columns = if place.lines.len() > 8 && stage.width() >= 460.0 * scale {
        3
    } else {
        2
    };
    let rows = place.lines.len().div_ceil(columns).max(1);
    let row_h = 20.0 * scale;
    let units = session.settings.units;
    let (low, high) = place.heights;
    let stats = painter.layout(
        format!(
            "{}   •   TOP {}   •   {} VERT   •   {} LONG",
            place.kind,
            units.height_text(high),
            units.height_text(high - low),
            units.distance_text(place.size.y),
        )
        .to_uppercase(),
        FontId::monospace(11.5 * scale),
        theme.accent_warm(),
        stage.width(),
    );
    let about = painter.layout(
        place.about.clone(),
        FontId::proportional(13.5 * scale),
        theme.text_primary(),
        stage.width(),
    );
    let credit = (!place.credit.is_empty()).then(|| {
        painter.layout(
            place.credit.clone(),
            FontId::proportional(10.5 * scale),
            theme.text_muted(),
            stage.width(),
        )
    });
    let credit_h = credit.as_ref().map_or(0.0, |g| g.size().y + 6.0 * scale);
    let title_h = wordmark_height(&place.name, 30.0 * scale, stage.width());
    let text_h = title_h
        + 10.0 * scale
        + stats.size().y
        + 8.0 * scale
        + about.size().y
        + 12.0 * scale
        + 18.0 * scale
        + rows as f32 * row_h
        + credit_h;
    let (left, mut y) = (stage.left(), stage.bottom() - text_h);
    let column = stage.width() / columns as f32;
    let legend_top =
        y + title_h + 10.0 * scale + stats.size().y + 8.0 * scale + about.size().y + 30.0 * scale;

    // Detect if the pointer is hovering a specific drop in the legend below.
    let mut hovered_line = None;
    if let Some(ptr) = pointer_pos {
        for i in 0..place.lines.len() {
            let row_rect = Rect::from_min_size(
                pos2(
                    left + (i / rows) as f32 * column,
                    legend_top + (i % rows) as f32 * row_h,
                ),
                vec2(column - 6.0 * scale, row_h),
            );
            if row_rect.contains(ptr) {
                hovered_line = Some(i);
                break;
            }
        }
    }

    let model = Rect::from_min_max(stage.min, pos2(stage.right(), y - 8.0 * scale));
    if let Some(relief) = &place.relief {
        let view = relief.view(model, turn);
        // Subtle alpine atmosphere halo behind the model summit.
        let glow_c = pos2(model.center().x, model.center().y - model.height() * 0.06);
        painter.circle_filled(
            glow_c,
            model.width().min(model.height()) * 0.36,
            Color32::from_rgba_unmultiplied(36, 92, 168, 22),
        );

        relief.paint(painter, &view, 1);

        // 1. Lift cables and towers suspended above the snow.
        for lift in &place.lifts {
            let steps = (lift.towers + 1).max(6);
            let mut cable = Vec::with_capacity(steps + 1);
            let rope_col = if lift.gondola {
                Color32::from_rgba_unmultiplied(195, 220, 248, 155)
            } else {
                Color32::from_rgba_unmultiplied(145, 165, 192, 115)
            };
            for s in 0..=steps {
                let t = s as f64 / steps as f64;
                let xz = lift.from.lerp(lift.to, t);
                let (ground, seen) = relief.ground(&view, xz.x, xz.y);
                let end_taper = if s == 0 || s == steps { 0.35 } else { 1.0 };
                let top = ground + DVec3::Y * (lift.height * end_taper);
                let p_top = view.at(top);
                cable.push(p_top);
                if seen && (s == 0 || s == steps || s % 2 == 1) {
                    painter.line_segment(
                        [view.at(ground), p_top],
                        Stroke::new(1.0 * scale, rope_col.gamma_multiply(0.65)),
                    );
                }
            }
            painter.add(Shape::line(cable, Stroke::new(1.1 * scale, rope_col)));
        }

        // 2. Huts, refuges, churches and summit landmarks.
        for lm in &place.landmarks {
            let (at, seen) = relief.ground(&view, lm.at.x, lm.at.y);
            if !seen {
                continue;
            }
            let pt = view.at(at + DVec3::Y * 3.0);
            let col = if lm.shelter {
                Color32::from_rgba_unmultiplied(255, 196, 98, 220)
            } else {
                Color32::from_rgba_unmultiplied(160, 234, 255, 200)
            };
            painter.circle_filled(pt, 2.2 * scale, col);
        }

        // 3. Ski routes with dark casing, occlusion dimming and hover emphasis.
        for (idx, (_, line)) in place.lines.iter().enumerate() {
            let kind = place
                .line_kinds
                .get(idx)
                .copied()
                .unwrap_or(LineKind::Freeride);
            let active = hovered_line == Some(idx);
            let dimmed = hovered_line.is_some() && !active;
            let base_ink = line_color(theme, kind);
            let ink = if dimmed {
                base_ink.gamma_multiply(0.36)
            } else {
                base_ink
            };
            let width = if active { 2.9 } else { 1.85 } * scale;

            let points: Vec<_> = (line.iter())
                .map(|p| {
                    let (at, seen) = relief.ground(&view, p.x, p.y);
                    (view.at(at + DVec3::Y * 1.2), seen)
                })
                .collect();
            let mut from = 0;
            for part in points.chunk_by(|a, b| a.1 == b.1) {
                let to = (from + part.len()).min(points.len() - 1);
                let path: Vec<Pos2> = points[from..=to].iter().map(|p| p.0).collect();
                let visible = part[0].1;
                if visible && !dimmed {
                    painter.add(Shape::line(
                        path.clone(),
                        Stroke::new(
                            width + 1.8 * scale,
                            Color32::from_rgba_unmultiplied(
                                6,
                                13,
                                30,
                                if active { 215 } else { 145 },
                            ),
                        ),
                    ));
                }
                let seg_ink = if visible {
                    ink
                } else {
                    ink.gamma_multiply(0.22)
                };
                painter.add(Shape::line(path, Stroke::new(width, seg_ink)));
                from += part.len();
            }
        }

        let mut dots: Vec<Pos2> = (place.lines.iter())
            .map(|(_, line)| view.at(relief.ground(&view, line[0].x, line[0].y).0 + DVec3::Y * 2.0))
            .collect();
        spread(&mut dots, 18.0 * scale);
        for (i, &at) in dots.iter().enumerate() {
            let kind = place
                .line_kinds
                .get(i)
                .copied()
                .unwrap_or(LineKind::Freeride);
            number_styled(
                painter,
                theme,
                at,
                i + 1,
                line_color(theme, kind),
                hovered_line == Some(i),
                scale,
            );
        }
    } else {
        painter.text(
            model.center(),
            Align2::CENTER_CENTER,
            "No picture yet",
            FontId::proportional(14.0 * scale),
            theme.text_muted(),
        );
    }

    paint_italic_wordmark(
        painter,
        pos2(left, y),
        &place.name,
        title_h,
        theme.text_primary(),
        Color32::from_black_alpha(160),
    );
    y += title_h + 10.0 * scale;
    let stats_h = stats.size().y;
    painter.galley(pos2(left, y), stats, theme.accent_warm());
    y += stats_h + 8.0 * scale;
    let about_h = about.size().y;
    painter.galley(pos2(left, y), about, theme.text_primary());
    y += about_h + 12.0 * scale;
    painter.text(
        pos2(left, y + 6.0 * scale),
        Align2::LEFT_CENTER,
        place.lines_are,
        FontId::proportional(11.5 * scale),
        theme.accent(),
    );
    y += 18.0 * scale;
    for (i, (name, _)) in place.lines.iter().enumerate() {
        let active = hovered_line == Some(i);
        let kind = place
            .line_kinds
            .get(i)
            .copied()
            .unwrap_or(LineKind::Freeride);
        let col_left = left + (i / rows) as f32 * column;
        let at = pos2(
            col_left + 8.0 * scale,
            y + ((i % rows) as f32 + 0.5) * row_h,
        );
        if active {
            let hi = Rect::from_min_size(
                pos2(col_left, at.y - 0.5 * row_h),
                vec2(column - 10.0 * scale, row_h),
            );
            painter.rect_filled(
                hi,
                3.0 * scale,
                Color32::from_rgba_unmultiplied(42, 92, 160, 75),
            );
        }
        number_styled(
            painter,
            theme,
            at,
            i + 1,
            line_color(theme, kind),
            active,
            scale,
        );
        let name_clip = Rect::from_min_max(
            pos2(at.x + 14.0 * scale, at.y - 0.5 * row_h),
            pos2(col_left + column - 8.0 * scale, at.y + 0.5 * row_h),
        );
        painter.with_clip_rect(name_clip).text(
            at + vec2(15.0 * scale, 0.0),
            Align2::LEFT_CENTER,
            name,
            FontId::proportional(12.5 * scale),
            if active {
                line_color(theme, kind)
            } else {
                theme.text_primary()
            },
        );
    }
    if let Some(credit) = credit {
        let ch = credit.size().y;
        painter.galley(
            pos2(left, stage.bottom() - ch - 2.0 * scale),
            credit,
            theme.text_muted(),
        );
    }
    if primary_clicked { hovered_line } else { None }
}

/// Pushes dots that cover each other apart until they are `room` away from each
/// other. Lines often start close together.
fn spread(dots: &mut [Pos2], room: f32) {
    for _ in 0..24 {
        for i in 0..dots.len() {
            for j in i + 1..dots.len() {
                let apart = dots[j] - dots[i];
                let near = room - apart.length();
                if near > 0.0 {
                    let way = if apart.length() > 0.01 {
                        apart.normalized()
                    } else {
                        vec2(1.0, 0.0)
                    };
                    dots[i] -= way * near * 0.5;
                    dots[j] += way * near * 0.5;
                }
            }
        }
    }
}

fn number_styled(
    painter: &egui::Painter,
    theme: &UiTheme,
    at: Pos2,
    n: usize,
    ring: Color32,
    active: bool,
    scale: f32,
) {
    let r = if active { 9.2 } else { 8.0 } * scale;
    let fill = if active { ring } else { theme.text_dark() };
    let text = if active {
        theme.text_dark()
    } else {
        theme.text_primary()
    };
    painter.circle(at, r, fill, Stroke::new(1.5 * scale, ring));
    painter.text(
        at,
        Align2::CENTER_CENTER,
        n,
        FontId::proportional(10.5 * scale),
        text,
    );
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::{game::loader::tests::dummy, settings::UiSize};

    /// More places than fit on any screen, one of them without a picture.
    fn a_dozen() -> Vec<Place> {
        let mut places = vec![Place::new(&dummy("Dummy", "Not in the game"))];
        for i in 1..14 {
            let mut place = Place::new(&firn_world::mountains()[0]);
            place.name = format!("Mountain {i}");
            place.about = "Long words about its character, ".repeat(4);
            place.credit = "Whoever measured it".into();
            places.push(place);
        }
        places
    }

    #[test]
    fn a_dozen_places_fit_and_the_list_follows_the_focus() {
        let places = a_dozen();
        let mut session = GameSession::new_sync(Default::default(), false).unwrap();
        session.transition_t = 1.0;
        for size in [vec2(960.0, 600.0), vec2(1280.0, 720.0), vec2(1512.0, 945.0)] {
            for ui_size in [UiSize::Small, UiSize::Normal, UiSize::Large] {
                session.settings.ui_size = ui_size;
                let ctx = egui::Context::default();
                for focus in [0, 7, 13, 0] {
                    session.places_focus = focus;
                    session.scroll_to_focus = true;
                    let mut texts = vec![];
                    // Lists glide to where they are sent.
                    for _ in 0..90 {
                        let device = InputDevice::KeyboardMouse;
                        let draw = |ctx: &_, theme: &_, session: &mut _, scale| {
                            draw_places(ctx, theme, session, &places, device, scale)
                        };
                        (texts, _) = painted_by(&ctx, &mut session, size, vec![], draw);
                    }
                    let window = Rect::from_min_size(Pos2::ZERO, size).expand(0.5);
                    texts.retain(|(t, _)| !t.is_empty());
                    for (text, rect) in &texts {
                        assert!(
                            window.contains_rect(*rect),
                            "{text:?} at {size:?} {ui_size:?}"
                        );
                    }
                    let find = |name: &str| {
                        let found = texts.iter().find(|(t, _)| t == name);
                        found.unwrap_or_else(|| panic!("no {name}")).1
                    };
                    let row = find(&places[focus].name.to_uppercase());
                    assert!(row.top() > 40.0);
                    assert!(row.bottom() < find("GO THERE").top());
                    let drop = find(&places[focus].lines[0].0);
                    assert!(drop.left() > find("BACK").right());
                    assert_eq!(texts.iter().any(|(t, _)| t == "No picture yet"), focus == 0);
                }
            }
        }
    }

    #[test]
    fn numbers_never_cover_each_other() {
        let at = |x: f32, y: f32| pos2(x, y);
        let mut dots = [
            at(0.0, 0.0),
            at(0.0, 0.0),
            at(3.0, 1.0),
            at(8.0, 9.0),
            at(90.0, 0.0),
        ];
        spread(&mut dots, 18.0);
        for (i, a) in dots.iter().enumerate() {
            for b in &dots[..i] {
                assert!(a.distance(*b) > 17.0, "{dots:?}");
            }
        }
        assert_eq!(dots[4], at(90.0, 0.0));
    }

    #[test]
    fn the_pointer_picks_a_place_and_goes_there() {
        let mut session = GameSession::new_sync(Default::default(), false).unwrap();
        session.apply_command(UiCommand::GoPlaces);
        session.transition_t = 1.0;
        let ctx = egui::Context::default();
        let size = vec2(1280.0, 720.0);
        let click = |session: &mut GameSession, name: &str| {
            painted(&ctx, session, size, vec![]);
            let (texts, _) = painted(&ctx, session, size, vec![]);
            let at = texts.iter().find(|(t, _)| t == name).unwrap().1.center();
            let press = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            painted(&ctx, session, size, vec![egui::Event::PointerMoved(at)]);
            painted(&ctx, session, size, vec![press(true)]);
            painted(&ctx, session, size, vec![press(false)]).1
        };
        // It comes after every mountain and park, too far down for this window.
        // Keys have been there and gone back up, so the list is scrolled to it.
        let last = firn_world::mountains().len();
        let hill = UiCommand::SelectPlace(last);
        session.places_focus = last;
        session.scroll_to_focus = true;
        for _ in 0..90 {
            painted(&ctx, &mut session, size, vec![]);
        }
        session.places_focus = 0;
        assert_eq!(click(&mut session, "TEST HILL"), hill);
        session.apply_command(hill);
        assert_eq!(click(&mut session, "GO THERE"), UiCommand::ChoosePlace);
        assert_eq!(click(&mut session, "BACK"), UiCommand::Back);
    }
}
