use super::*;
use crate::game::places::Place;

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
    paint_italic_wordmark(
        &bg,
        title,
        "MOUNTAINS",
        26.0 * scale,
        theme.text_primary(),
        Color32::from_black_alpha(160),
    );
    paint_accent_bar(
        &bg,
        Rect::from_min_size(title + vec2(0.0, 36.0 * scale), vec2(inner, 4.0 * scale)),
        theme.slant * scale,
        theme.accent(),
        theme.accent_warm(),
    );

    let footer = 46.0 * scale;
    let list_h = panel.height() - 124.0 * scale - footer * 0.5;
    egui::Area::new(egui::Id::unique("places_list"))
        .fade_in(false)
        .fixed_pos(title + vec2(0.0, 50.0 * scale))
        .show(ctx, |ui| {
            ui.set_width(inner);
            let scroll = std::mem::take(&mut session.scroll_to_focus);
            egui::ScrollArea::vertical()
                // Keep the buttons below in one place however long the list is.
                .auto_shrink(false)
                .min_scrolled_height(list_h)
                .max_height(list_h)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = (6.0 * scale).round_ui();
                    let width = inner - 14.0 * scale;
                    for (i, place) in places.iter().enumerate() {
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
        let turn = if session.settings.reduced_motion {
            0.5
        } else {
            (0.22 * ctx.input(|i| i.time)).sin()
        };
        paint_place(&bg, theme, session, place, stage, turn, scale);
    }

    paint_prompt_bar(
        ctx,
        theme,
        device,
        session.pad_style(),
        &[
            (PromptGlyph::Navigate, "Choose"),
            (PromptGlyph::Confirm, "Go There"),
            (PromptGlyph::Back, "Title"),
        ],
        scale,
    );
    cmd
}

/// A row of the list with a small picture.
fn place_row(
    ui: &mut Ui,
    theme: &UiTheme,
    place: &Place,
    width: f32,
    focused: bool,
    session: &GameSession,
    scale: f32,
) -> egui::Response {
    let height = 66.0 * scale;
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
        top + vec2(18.0, 5.0) * scale,
        vec2(92.0 * scale, height - 10.0 * scale),
    );
    if let Some(relief) = &place.relief {
        relief.paint(painter, &relief.view(picture, 0.9), 5);
    }
    let left = picture.right() + 14.0 * scale;
    painter.text(
        pos2(left, top.y + height * 0.32),
        Align2::LEFT_CENTER,
        place.name.to_uppercase(),
        FontId::proportional(16.0 * scale),
        theme.text_primary(),
    );
    let units = session.settings.units;
    let (low, high) = place.heights;
    let vertical = units.height_text(high - low);
    painter.text(
        pos2(left, top.y + height * 0.68),
        Align2::LEFT_CENTER,
        if here {
            format!("YOU ARE HERE  •  {vertical} vert")
        } else {
            let (count, are) = (place.lines.len(), place.lines_are.to_lowercase());
            format!("{vertical} vert  •  {count} {are}")
        },
        FontId::proportional(11.5 * scale),
        if here {
            theme.accent_warm()
        } else {
            theme.text_muted()
        },
    );
    response
}

/// The model with its lines, over the name, character, numbers and drops.
fn paint_place(
    painter: &egui::Painter,
    theme: &UiTheme,
    session: &GameSession,
    place: &Place,
    stage: Rect,
    turn: f64,
    scale: f32,
) {
    let columns = 2;
    let rows = place.lines.len().div_ceil(columns);
    let row_h = 21.0 * scale;
    let credit_h = if place.credit.is_empty() {
        0.0
    } else {
        18.0 * scale
    };
    let about = painter.layout(
        place.about.clone(),
        FontId::proportional(14.0 * scale),
        theme.text_primary(),
        stage.width(),
    );
    let text_h = 104.0 * scale + about.size().y + rows as f32 * row_h + credit_h;
    let (left, mut y) = (stage.left(), stage.bottom() - text_h);

    let model = Rect::from_min_max(stage.min, pos2(stage.right(), y - 8.0 * scale));
    if let Some(relief) = &place.relief {
        let view = relief.view(model, turn);
        relief.paint(painter, &view, 1);
        let ink = theme.accent_warm();
        for (_, line) in &place.lines {
            let points: Vec<_> = (line.iter())
                .map(|p| {
                    let (at, seen) = relief.ground(&view, p.x, p.y);
                    (view.at(at), seen)
                })
                .collect();
            // Faint where the ground hides it.
            let mut from = 0;
            for part in points.chunk_by(|a, b| a.1 == b.1) {
                let to = (from + part.len()).min(points.len() - 1);
                let path = points[from..=to].iter().map(|p| p.0).collect();
                let ink = if part[0].1 {
                    ink
                } else {
                    ink.gamma_multiply(0.22)
                };
                painter.add(Shape::line(path, Stroke::new(1.8 * scale, ink)));
                from += part.len();
            }
        }
        let mut dots: Vec<Pos2> = (place.lines.iter())
            .map(|(_, line)| view.at(relief.ground(&view, line[0].x, line[0].y).0))
            .collect();
        spread(&mut dots, 18.0 * scale);
        for (n, &at) in (1..).zip(&dots) {
            number(painter, theme, at, n, scale);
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
        wordmark_height(&place.name, 30.0 * scale, stage.width()),
        theme.text_primary(),
        Color32::from_black_alpha(160),
    );
    y += 40.0 * scale;
    let units = session.settings.units;
    let (low, high) = place.heights;
    painter.text(
        pos2(left, y + 8.0 * scale),
        Align2::LEFT_CENTER,
        format!(
            "{}   •   TOP {}   •   {} VERT   •   {} LONG",
            place.kind,
            units.height_text(high),
            units.height_text(high - low),
            units.distance_text(place.size.y),
        )
        .to_uppercase(),
        FontId::monospace(12.0 * scale),
        theme.accent_warm(),
    );
    y += 22.0 * scale;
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
    y += 20.0 * scale;
    let column = stage.width() / columns as f32;
    for (i, (name, _)) in place.lines.iter().enumerate() {
        let at = pos2(
            left + (i / rows) as f32 * column + 8.0 * scale,
            y + ((i % rows) as f32 + 0.5) * row_h,
        );
        number(painter, theme, at, i + 1, scale);
        painter.text(
            at + vec2(16.0 * scale, 0.0),
            Align2::LEFT_CENTER,
            name,
            FontId::proportional(13.0 * scale),
            theme.text_primary(),
        );
    }
    if !place.credit.is_empty() {
        painter.text(
            pos2(left, stage.bottom() - 6.0 * scale),
            Align2::LEFT_CENTER,
            &place.credit,
            FontId::proportional(10.5 * scale),
            theme.text_muted(),
        );
    }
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

/// A numbered dot, on the model and in the list of drops.
fn number(painter: &egui::Painter, theme: &UiTheme, at: Pos2, n: usize, scale: f32) {
    painter.circle(
        at,
        8.0 * scale,
        theme.text_dark(),
        Stroke::new(1.4 * scale, theme.accent_warm()),
    );
    painter.text(
        at,
        Align2::CENTER_CENTER,
        n,
        FontId::proportional(10.5 * scale),
        theme.text_primary(),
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
