//! Tabbed settings. Rows come from [`crate::options`]; this file only draws them.

use super::*;
use crate::options::{Control, OptionId, OptionsTab, Value};

const ROW_H: f32 = 44.0;

pub(super) fn draw_settings(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &mut GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let mut cmd = UiCommand::None;
    let (panel, bg) = paint_panel(ctx, theme, "SETTINGS", session.transition_t, scale);
    let tab = session.options_tab;
    let left = panel.left() + 26.0 * scale;
    let width = panel.width() - 52.0 * scale;

    egui::Area::new(egui::Id::unique("settings_tabs"))
        .fade_in(false)
        .fixed_pos(pos2(left, panel.top() + 66.0 * scale))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = (6.0 * scale).round_ui();
                for t in OptionsTab::ALL {
                    if slant_tab(ui, theme, t.label(), t == tab, scale).clicked() {
                        cmd = UiCommand::SelectOptionsTab(t);
                    }
                }
            });
        });

    // Rows scroll if a small window cannot hold them all.
    let rows_top = panel.top() + 112.0 * scale;
    let footer_h = 92.0 * scale;
    let rows_h = (panel.bottom() - footer_h - rows_top).max(ROW_H * scale);
    let scroll = std::mem::take(&mut session.scroll_to_focus);
    egui::Area::new(egui::Id::unique("settings_rows"))
        .fade_in(false)
        .fixed_pos(pos2(left, rows_top))
        .default_size(vec2(width, rows_h))
        .show(ctx, |ui| {
            ui.set_width(width);
            egui::ScrollArea::vertical()
                .id_salt(tab)
                .min_scrolled_height(rows_h)
                .max_height(rows_h)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = (3.0 * scale).round_ui();
                    let moved = pointer_moved(ui);
                    for (i, &id) in tab.options().iter().enumerate() {
                        let focused = session.options_focus == i;
                        let control = id.control(&session.settings);
                        #[cfg(not(target_arch = "wasm32"))]
                        let control = with_screen(control, id, session);
                        let (row, value) = option_row(
                            ui,
                            theme,
                            id,
                            control,
                            focused,
                            width - 14.0 * scale,
                            scale,
                        );
                        if focused && scroll {
                            ui.scroll_to_rect(row, None);
                        }
                        if moved && ui.rect_contains_pointer(row) {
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

    // Help for the focused row, then the actions.
    let focus = tab.options()[session.options_focus.min(tab.options().len() - 1)];
    let help_y = panel.bottom() - footer_h + 12.0 * scale;
    bg.line_segment(
        [
            pos2(left, help_y - 8.0 * scale),
            pos2(left + width, help_y - 8.0 * scale),
        ],
        Stroke::new(1.0, theme.outline()),
    );
    let help = bg.layout(
        focus.help().to_owned(),
        FontId::proportional(13.0 * scale),
        theme.text_muted(),
        width,
    );
    bg.galley(pos2(left, help_y), help, theme.text_muted());
    egui::Area::new(egui::Id::unique("settings_actions"))
        .fade_in(false)
        .fixed_pos(pos2(left, panel.bottom() - 46.0 * scale))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                if slant_tab(ui, theme, "DONE", true, scale).clicked() {
                    cmd = UiCommand::Back;
                }
                if tab == OptionsTab::Controls
                    && slant_tab(ui, theme, "VIEW CONTROLS", false, scale).clicked()
                {
                    cmd = UiCommand::OpenControls;
                }
                if slant_tab(ui, theme, "RESET TO DEFAULTS", false, scale).clicked() {
                    cmd = UiCommand::Ask(Confirm::ResetOptions(tab));
                }
            });
        });

    let mut prompts = vec![
        (PromptGlyph::Tabs, "Section"),
        (PromptGlyph::Navigate, "Choose & Adjust"),
        (PromptGlyph::ActionX, "Defaults"),
    ];
    if tab == OptionsTab::Controls {
        prompts.push((PromptGlyph::ActionY, "View Controls"));
    }
    prompts.push((PromptGlyph::Back, "Back"));
    paint_prompt_bar(ctx, theme, device, session.pad_style(), &prompts, scale);

    cmd
}

/// Draws one option and returns its area and any value the pointer picked.
fn option_row(
    ui: &mut Ui,
    theme: &UiTheme,
    id: OptionId,
    control: Control,
    focused: bool,
    width: f32,
    scale: f32,
) -> (Rect, Option<Value>) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, ROW_H * scale), egui::Sense::hover());
    if focused {
        let slant = theme.slant * 0.5 * scale;
        let body = Rect::from_min_max(rect.min, pos2(rect.right() - slant, rect.bottom()));
        paint_slant_rect(ui.painter(), body, slant, theme.panel_hi(), Stroke::NONE);
        let stripe = Rect::from_min_size(body.min, vec2(5.0 * scale, body.height()));
        paint_slant_rect(ui.painter(), stripe, slant, theme.accent(), Stroke::NONE);
    }
    let cy = rect.center().y;
    ui.painter().text(
        pos2(rect.left() + 20.0 * scale, cy),
        Align2::LEFT_CENTER,
        id.label(),
        FontId::proportional(15.0 * scale),
        if focused {
            theme.text_primary()
        } else {
            theme.text_muted()
        },
    );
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
            let track_w = (width * 0.36).min(280.0 * scale);
            let track = Rect::from_center_size(
                pos2(right - value_w - track_w * 0.5, cy),
                vec2(track_w, 8.0 * scale),
            );
            let id = ui.scope_id().with(id);
            slant_slider(ui, theme, id, track, slider.fraction(), focused, scale)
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
    let slant = 4.0 * scale;
    if labels.len() > 3 {
        let (step_w, box_w, gap, h) = (28.0 * scale, 156.0 * scale, 4.0 * scale, 28.0 * scale);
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
            paint_slant_rect(
                ui.painter(),
                rect,
                slant,
                fill,
                Stroke::new(1.0, theme.outline()),
            );
            ui.painter().text(
                rect.center() + vec2(slant * 0.35, -0.5 * scale),
                Align2::CENTER_CENTER,
                glyph,
                FontId::proportional(16.0 * scale),
                ink,
            );
            if resp.clicked() {
                clicked = Some((selected + delta) % labels.len());
            }
        }
        paint_slant_rect(
            ui.painter(),
            val_r,
            slant,
            theme.panel_hi(),
            Stroke::new(1.2, theme.accent()),
        );
        let label = labels.get(selected).copied().unwrap_or("");
        ui.painter().text(
            val_r.center() + vec2(slant * 0.4, 0.0),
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
            FontId::proportional(13.0 * scale),
            color,
        );
        let w = (galley.size().x + 24.0 * scale).max(52.0 * scale);
        let rect = Rect::from_center_size(pos2(x - w * 0.5, right.y), vec2(w, 28.0 * scale));
        let resp = ui.interact(rect, ui.scope_id().with((id, i)), egui::Sense::click());
        let fill = if on {
            theme.accent()
        } else if resp.hovered() {
            theme.panel_hi()
        } else {
            theme.well()
        };
        paint_slant_rect(
            ui.painter(),
            rect,
            slant,
            fill,
            Stroke::new(1.0, theme.outline()),
        );
        let at = rect.center() - galley.size() * 0.5 + vec2(slant * 0.5, 0.0);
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
