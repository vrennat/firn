//! Tabbed settings. Rows come from [`crate::options`]; this file only draws them.

use super::*;
use crate::options::{Control, OptionId, OptionsTab, Value};

const ROW_H: f32 = 54.0;

pub(super) fn draw_settings(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &mut GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let mut cmd = UiCommand::None;
    let scale = scale
        .min(ctx.content_rect().width() / 882.)
        .min(ctx.content_rect().height() / 508.);
    let (panel, bg) = paint_panel(ctx, theme, "Settings", session.transition_t, scale);
    let tab = session.options_tab;
    let left = panel.left() + 26.0 * scale;
    let width = panel.width() - 52.0 * scale;
    if tab == OptionsTab::Controls
        && let Some(name) = session.controller_name()
    {
        bg.text(
            panel.right_top() + vec2(-26., 33.) * scale,
            Align2::RIGHT_CENTER,
            format_controller_label(name),
            FontId::proportional(14. * scale),
            theme.text_muted(),
        );
    }

    egui::Area::new(egui::Id::unique("settings_tabs"))
        .fade_in(false)
        .fixed_pos(pos2(left, panel.top() + 66.0 * scale))
        .show(ctx, |ui| {
            if session.confirm.is_some() {
                ui.disable();
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = (6.0 * scale).round_ui();
                for t in OptionsTab::ALL {
                    if tab_button(ui, theme, t.label(), t == tab, scale).clicked() {
                        cmd = UiCommand::SelectOptionsTab(t);
                    }
                }
            });
        });

    // Rows scroll if a small window cannot hold them all.
    let rows_top = panel.top() + 112.0 * scale;
    let footer_h = 68.0 * scale;
    let rows_h = (panel.bottom() - footer_h - rows_top).max(ROW_H * scale);
    // On short screens give the focused explanation a single stable place
    // beside Done. Moving the pointer never changes the positions of the rows.
    let gap = (3. * scale).round_ui();
    let count = tab.options().len() as f32;
    let available = ((rows_h + gap) / count - gap).floor();
    let compact = available < ROW_H * scale;
    let row_h = if compact {
        available.max(32. * scale)
    } else {
        ROW_H * scale
    };
    let scroll = std::mem::take(&mut session.scroll_to_focus);
    egui::Area::new(egui::Id::unique("settings_rows"))
        .fade_in(false)
        .fixed_pos(pos2(left, rows_top))
        .default_size(vec2(width, rows_h))
        .show(ctx, |ui| {
            if session.confirm.is_some() {
                ui.disable();
            }
            ui.set_width(width);
            egui::ScrollArea::vertical()
                .id_salt(tab)
                .animated(false)
                .min_scrolled_height(rows_h)
                .max_height(rows_h)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = gap;
                    let moved = pointer_moved(ui);
                    for (i, &id) in tab.options().iter().enumerate() {
                        let focused = session.confirm.is_none() && session.options_focus == i;
                        let control = id.control(&session.settings);
                        #[cfg(not(target_arch = "wasm32"))]
                        let control = with_screen(control, id, session);
                        let (row, value) = option_row(
                            ui,
                            theme,
                            id,
                            control,
                            focused,
                            vec2(width - 14.0 * scale, row_h),
                            scale,
                        );
                        if focused && scroll {
                            ui.scroll_to_rect(row, None);
                        }
                        if ui.is_enabled() && moved && ui.rect_contains_pointer(row) {
                            session.options_focus = i;
                        }
                        if let Some(value) = value {
                            id.set(&mut session.settings, value);
                            session.options_focus = i;
                            cmd = UiCommand::OptionChanged(id);
                        }
                    }
                });
        });

    bg.hline(
        left..=left + width,
        panel.bottom() - 61. * scale,
        Stroke::new(1., theme.outline()),
    );
    egui::Area::new(egui::Id::unique("settings_actions"))
        .fade_in(false)
        .fixed_pos(pos2(left, panel.bottom() - 48.0 * scale))
        .show(ctx, |ui| {
            if session.confirm.is_some() {
                ui.disable();
            }
            ui.horizontal(|ui| {
                if action_button(ui, theme, vec2(94., 34.) * scale, "Done", true, scale).clicked() {
                    cmd = UiCommand::Back;
                }
                if tab == OptionsTab::Controls
                    && tab_button(ui, theme, "View controls", false, scale).clicked()
                {
                    cmd = UiCommand::OpenControls;
                }
                if tab_button(ui, theme, "Reset to defaults", false, scale).clicked() {
                    cmd = UiCommand::Ask(Confirm::ResetOptions(tab));
                }
                if compact && let Some(id) = tab.options().get(session.options_focus) {
                    let start = ui.next_widget_position().x + 14. * scale;
                    let help = ui.painter().layout(
                        id.help().to_owned(),
                        FontId::proportional(14. * scale),
                        theme.text_muted(),
                        (left + width - start).max(1.),
                    );
                    let y = panel.bottom() - 31. * scale - help.size().y * 0.5;
                    ui.painter()
                        .galley(pos2(start, y), help, theme.text_muted());
                }
            });
        });

    let mut prompts = vec![
        (PromptGlyph::Tabs, "Section"),
        (PromptGlyph::Navigate, "Choose & adjust"),
        (PromptGlyph::ActionX, "Defaults"),
    ];
    if tab == OptionsTab::Controls {
        prompts.push((PromptGlyph::ActionY, "View controls"));
    }
    prompts.push((PromptGlyph::Back, "Back"));
    if session.confirm.is_none() {
        paint_prompt_bar(ctx, theme, device, session.pad_style(), &prompts, scale);
    }

    cmd
}

/// Draws one option and returns its area and any value the pointer picked.
fn option_row(
    ui: &mut Ui,
    theme: &UiTheme,
    id: OptionId,
    control: Control,
    focused: bool,
    size: egui::Vec2,
    scale: f32,
) -> (Rect, Option<Value>) {
    // Keep each explanation with its value. Wrapped descriptions make
    // the row taller rather than shrinking the text or covering the control.
    let width = size.x;
    let pad = 16. * scale;
    let track_w = (width * 0.31).min(246. * scale);
    let controls_w = match control {
        Control::Slider(_) => track_w + 72. * scale,
        Control::Choice(..) => 252. * scale,
    };
    let room = (width - controls_w - pad * 3.).max(120. * scale);
    let help = (size.y >= ROW_H * scale).then(|| {
        ui.painter().layout(
            id.help().to_owned(),
            FontId::proportional(13.5 * scale),
            theme.text_muted(),
            room,
        )
    });
    let h = help
        .as_ref()
        .map_or(size.y, |g| size.y.max(g.size().y + 37. * scale));
    let (rect, _) = ui.allocate_exact_size(vec2(width, h), egui::Sense::hover());
    if focused {
        ui.painter().rect_filled(rect, 5., theme.panel_hi());
        let mark = Rect::from_min_size(
            rect.min + vec2(0., 8.) * scale,
            vec2(3. * scale, h - 16. * scale),
        );
        ui.painter().rect_filled(mark, 2., theme.accent());
    }
    let cy = rect.center().y;
    let at = rect.min + vec2(pad, 7. * scale);
    let (pos, align) = if help.is_some() {
        (at, Align2::LEFT_TOP)
    } else {
        (pos2(at.x, cy), Align2::LEFT_CENTER)
    };
    ui.painter().text(
        pos,
        align,
        id.label(),
        FontId::proportional(17. * scale),
        theme.text_primary(),
    );
    if let Some(help) = help {
        ui.painter()
            .galley(at + vec2(0., 23. * scale), help, theme.text_muted());
    }
    let right = rect.right() - 18.0 * scale;
    let picked = match control {
        Control::Choice(labels, selected) => {
            choice(ui, theme, id, labels, selected, pos2(right, cy), scale).map(Value::Index)
        }
        Control::Slider(slider) => {
            let value_w = 56.0 * scale;
            ui.painter().text(
                pos2(right, cy),
                Align2::RIGHT_CENTER,
                slider.text(),
                FontId::monospace(14.0 * scale),
                theme.text_primary(),
            );
            let track = Rect::from_center_size(
                pos2(right - value_w - track_w * 0.5, cy),
                vec2(track_w, 8.0 * scale),
            );
            let id = ui.scope_id().with(id);
            slider_track(ui, theme, id, track, slider.fraction(), focused, scale)
                .map(|f| slider.at_fraction(f))
                .filter(|v| *v != slider.value)
                .map(Value::Number)
        }
    };
    (rect, picked)
}

/// A joined strip of choices ending at `right`, or a compact `< label >` stepper
/// when there are more than three choices so wide option sets never crowd the row.
fn choice(
    ui: &mut Ui,
    theme: &UiTheme,
    id: OptionId,
    labels: &[&str],
    selected: usize,
    right: Pos2,
    scale: f32,
) -> Option<usize> {
    if labels.len() > 3 {
        let (step_w, box_w, gap, h) = (31.0 * scale, 156.0 * scale, 4.0 * scale, 31.0 * scale);
        let next_r = Rect::from_center_size(pos2(right.x - step_w * 0.5, right.y), vec2(step_w, h));
        let val_r = Rect::from_center_size(
            pos2(next_r.left() - gap - box_w * 0.5, right.y),
            vec2(box_w, h),
        );
        let prev_r = Rect::from_center_size(
            pos2(val_r.left() - gap - step_w * 0.5, right.y),
            vec2(step_w, h),
        );
        let mut clicked = None;
        for (rect, tag, glyph, delta) in [
            (prev_r, "prev", "‹", labels.len() - 1),
            (next_r, "next", "›", 1),
        ] {
            let resp = ui.interact(rect, ui.scope_id().with((id, tag)), egui::Sense::click());
            let (fill, ink) = if resp.hovered() {
                (theme.accent(), theme.text_dark())
            } else {
                (theme.well(), theme.text_primary())
            };
            ui.painter().rect_filled(rect, 4., fill);
            ui.painter().text(
                rect.center(),
                Align2::CENTER_CENTER,
                glyph,
                FontId::proportional(16.0 * scale),
                ink,
            );
            if resp.clicked() {
                clicked = Some((selected + delta) % labels.len());
            }
        }
        ui.painter().rect_filled(val_r, 4., theme.well());
        let label = labels.get(selected).copied().unwrap_or("");
        ui.painter().text(
            val_r.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(13.5 * scale),
            theme.text_primary(),
        );
        return clicked;
    }
    let mut picked = None;
    let mut x = right.x;
    for (i, label) in labels.iter().enumerate().rev() {
        let on = i == selected;
        let color = if on {
            theme.text_dark()
        } else {
            theme.text_primary()
        };
        let galley = ui.painter().layout_no_wrap(
            (*label).to_owned(),
            FontId::proportional(14. * scale),
            color,
        );
        let w = (galley.size().x + 24.0 * scale).max(52.0 * scale);
        let rect = Rect::from_center_size(pos2(x - w * 0.5, right.y), vec2(w, 31.0 * scale));
        let resp = ui.interact(rect, ui.scope_id().with((id, i)), egui::Sense::click());
        let fill = if on {
            theme.accent()
        } else if resp.hovered() {
            theme.panel_hi()
        } else {
            theme.well()
        };
        ui.painter().rect_filled(rect, 4., fill);
        let at = rect.center() - galley.size() * 0.5;
        ui.painter().galley(at, galley, color);
        if resp.clicked() && !on {
            picked = Some(i);
        }
        x = rect.left() - 4.0 * scale;
    }
    picked
}

/// Puts the refresh rate of the screen, which only the window knows, into the choices.
#[cfg(not(target_arch = "wasm32"))]
fn with_screen(control: Control, id: OptionId, session: &GameSession) -> Control {
    match (id, control, &session.pacing) {
        (OptionId::FrameRate, Control::Choice(_, index), Some(pacing)) => {
            let vsync = session.settings.vsync != Some(false);
            let hz = pacing.goal.refresh.recip();
            Control::Choice(crate::options::frame_rates(vsync, Some(hz)), index)
        }
        (_, control, _) => control,
    }
}
