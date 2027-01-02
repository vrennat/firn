//! Fixed editor under the preset list. Moving the focus between sliders must
//! never scroll the selected control out of the window.
use super::*;

pub(super) fn draw(
    ui: &mut Ui,
    theme: &UiTheme,
    session: &mut GameSession,
    height: f32,
    scroll: bool,
    scale: f32,
) -> UiCommand {
    let custom = session.custom_weather_index();
    let selected = session.settings.run.weather_index;
    let editing = selected == custom;
    let width = ui.available_width() - 14. * scale;
    if session.lobby.shared {
        let ink = theme.text_primary();
        let mut at = ui.next_widget_position() + vec2(14., 10.) * scale;
        let mut line = |text: &str, size, color, gap| {
            let block = ui.painter().layout(
                text.to_owned(),
                FontId::proportional(size * scale),
                color,
                width - 28. * scale,
            );
            let y = at.y + block.size().y;
            ui.painter().galley(at, block, color);
            at.y = y + gap * scale;
        };
        line("Shared mountain", 16., theme.accent(), 8.);
        if let Some(preset) = session.weather_presets.get(selected) {
            line(&preset.name, 23., ink, 4.);
        }
        if let Some((light, weather)) = session.shared_sky() {
            line(
                &format!("{light}  ·  {weather}"),
                18.,
                theme.text_primary(),
                18.,
            );
        }
        line(
            "A day lasts 40 minutes. Everyone sees the same light and weather.",
            16.,
            ink,
            12.,
        );
        line(
            "Snow showers pass through. The powder underfoot stays the same.",
            16.,
            ink,
            12.,
        );
        line(
            "To choose your own weather, disconnect in Session on the main menu.",
            16.,
            theme.text_muted(),
            0.,
        );
        return UiCommand::None;
    }
    let gap = (3. * scale).round_ui();
    let list_budget = if editing {
        height - (height * 0.76).min(258. * scale)
    } else {
        height - 48. * scale
    };
    let count = if editing {
        (list_budget / (39. * scale))
            .floor()
            .clamp(2., (custom + 1) as f32)
    } else {
        (custom + 1) as f32
    };
    let pitch = (list_budget / count).min(46. * scale).floor();
    let list_h = pitch * count - gap;
    let mut cmd = UiCommand::None;
    egui::ScrollArea::vertical()
        .id_salt("conditions")
        .auto_shrink(false)
        .animated(false)
        .min_scrolled_height(list_h)
        .max_height(list_h)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = gap;
            for i in 0..=custom {
                let on = i == selected;
                let label = session
                    .weather_presets
                    .get(i)
                    .map_or("Custom", |preset| preset.name.as_str());
                let response = choice_row(
                    ui,
                    theme,
                    vec2(width, pitch - gap),
                    on && session.menus.custom_focus == 0,
                    scale,
                );
                ui.painter().text(
                    response.rect.left_center() + vec2(14. * scale, 0.),
                    Align2::LEFT_CENTER,
                    label,
                    FontId::proportional(17. * scale),
                    if on {
                        theme.text_primary()
                    } else {
                        theme.text_muted()
                    },
                );
                if scroll && on {
                    response.scroll_to_me(None);
                }
                if response.clicked() {
                    cmd = UiCommand::SelectWeather(i);
                }
            }
        });
    if let Some(preset) = session.weather_presets.get(selected) {
        let at = ui.next_widget_position() + vec2(14., 5.) * scale;
        let desc = ui.painter().layout(
            preset.summary.clone(),
            FontId::proportional(15. * scale),
            theme.text_primary(),
            width - 28. * scale,
        );
        ui.painter().galley(at, desc, theme.text_primary());
        return cmd;
    }

    // An invited guest may still have a solo custom preset before meeting.
    // These controls write to settings directly, outside SelectWeather.
    if session.lobby.group_active() {
        ui.label("The host chooses snow and weather");
        return cmd;
    }
    ui.add_space(6. * scale);
    let slider_h = ((height - list_h - 45. * scale) / 6. - gap).min(32. * scale);
    let mut pointed = None;
    let cw = &mut session.settings.run.custom_weather;
    let mut edited = false;
    ui.spacing_mut().item_spacing.y = gap;
    let focus = |ui: &Ui, row, response: &egui::Response| {
        if session.menus.custom_focus == row {
            let at = response.rect.left_center() - vec2(4. * scale, 0.);
            let extent = vec2(0., response.rect.height() * 0.38);
            ui.painter().line_segment(
                [at - extent, at + extent],
                Stroke::new(3. * scale, theme.accent()),
            );
        }
    };
    // The horizontal layout reads its row height before measuring the label.
    ui.spacing_mut().interact_size = vec2(64., 27.) * scale;
    let seed = ui.horizontal(|ui| {
        // These two native egui controls share the slider scale, including
        // when the seed switches between a drag handle and text entry.
        let style = ui.style_mut();
        style.drag_value_text_style = egui::TextStyle::Monospace;
        style
            .text_styles
            .insert(egui::TextStyle::Monospace, FontId::monospace(13. * scale));
        style.spacing.button_padding = vec2(10., 5.) * scale;
        ui.add_space(4. * scale);
        ui.label(
            RichText::new("Seed")
                .size(14.0 * scale)
                .color(theme.text_primary()),
        );
        edited |= ui
            .add(egui::DragValue::new(&mut cw.seed).speed(1))
            .changed();
        if ui
            .button(RichText::new("Randomize").size(13. * scale))
            .clicked()
        {
            cw.seed = cw
                .seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407)
                % 100_000;
            edited = true;
        }
    });
    if seed.response.contains_pointer() && ui.input(|i| i.pointer.primary_pressed()) {
        pointed = Some(1);
    }
    focus(ui, 1, &seed.response);
    for (i, (label, value, range, step)) in crate::game::weather_sliders(cw).into_iter().enumerate()
    {
        let (rect, row) = ui.allocate_exact_size(vec2(width, slider_h), egui::Sense::hover());
        let focused = session.menus.custom_focus == i + 2;
        let cy = rect.center().y;
        ui.painter().text(
            pos2(rect.left() + 4.0 * scale, cy),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(13.0 * scale),
            if focused {
                theme.text_primary()
            } else {
                theme.text_muted()
            },
        );
        let decimals = match step {
            s if s >= 1.0 => 0,
            s if s >= 0.5 => 1,
            _ => 2,
        };
        ui.painter().text(
            pos2(rect.right() - 6.0 * scale, cy),
            Align2::RIGHT_CENTER,
            format!("{value:.decimals$}"),
            FontId::monospace(13.0 * scale),
            theme.text_primary(),
        );
        let track = Rect::from_min_max(
            pos2(rect.left() + rect.width() * 0.32, cy - 4.0 * scale),
            pos2(rect.right() - 66.0 * scale, cy + 4.0 * scale),
        );
        let (min, max) = (*range.start(), *range.end());
        let fraction = ((*value - min) / (max - min)) as f32;
        let id = ui.scope_id().with(label);
        if let Some(f) = slider_track(ui, theme, id, track, fraction, focused, scale) {
            pointed = Some(i + 2);
            let steps = (f64::from(f) * (max - min) / step).round();
            let picked = (min + steps * step).clamp(min, max);
            edited |= picked != *value;
            *value = picked;
        }
        focus(ui, i + 2, &row);
    }
    if let Some(row) = pointed {
        session.menus.custom_focus = row;
    }

    if edited { UiCommand::SaveSettings } else { cmd }
}
