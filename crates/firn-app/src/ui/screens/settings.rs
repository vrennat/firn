use super::*;

pub(super) fn draw_settings(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &mut GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();
    let slide = theme.slide_offset(session.transition_t, scale);
    let mut cmd = UiCommand::None;

    let bg = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("settings_scrim"),
    ));
    bg.rect_filled(screen, 0.0, Color32::from_rgba_unmultiplied(6, 14, 30, 178));

    let panel_w = (880.0 * scale).min(screen.width() - 56.0 * scale);
    let panel_h = (screen.height() - 96.0 * scale).min(580.0 * scale);
    let panel_rect = Rect::from_center_size(
        pos2(
            screen.center().x - slide * 0.5,
            screen.center().y - 12.0 * scale,
        ),
        vec2(panel_w, panel_h),
    );
    paint_slant_rect(
        &bg,
        panel_rect,
        theme.slant * 0.65 * scale,
        theme.panel_bg(),
        Stroke::new(1.5, theme.accent()),
    );

    egui::Area::new(egui::Id::unique("settings_area"))
        .fade_in(false)
        .fixed_pos(pos2(
            panel_rect.left() + 26.0 * scale,
            panel_rect.top() + 18.0 * scale,
        ))
        .default_size(vec2(panel_w - 52.0 * scale, panel_h - 36.0 * scale))
        .show(ctx, |ui| {
            let inner_w = panel_w - 52.0 * scale;
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            ui.set_min_height(panel_h - 36.0 * scale);

            let (hdr, _) =
                ui.allocate_exact_size(vec2(inner_w, 36.0 * scale), egui::Sense::hover());
            paint_italic_wordmark(
                ui.painter(),
                hdr.min,
                "SETTINGS",
                26.0 * scale,
                theme.text_primary(),
                Color32::from_rgba_unmultiplied(0, 0, 0, 160),
            );
            paint_accent_bar(
                ui.painter(),
                Rect::from_min_size(
                    pos2(hdr.left(), hdr.bottom() - 4.0 * scale),
                    vec2(inner_w, 4.0 * scale),
                ),
                theme.slant * scale,
                theme.accent(),
                theme.accent_warm(),
            );
            ui.add_space(12.0 * scale);

            let mut changed = false;
            let s = &mut session.settings;
            let focus = session.settings_focus;

            let body_h = (panel_h - 116.0 * scale).max(260.0);
            egui::ScrollArea::vertical()
                .min_scrolled_height(body_h)
                .max_height(body_h)
                .show(ui, |ui| {
                    ui.columns(2, |cols| {
                        cols[0].spacing_mut().slider_width = 128.0 * scale;
                        cols[1].spacing_mut().slider_width = 148.0 * scale;
                        // Left column: Gameplay & Camera
                        cols[0].label(
                            RichText::new("GAMEPLAY & CAMERA")
                                .size(12.5 * scale)
                                .strong()
                                .color(theme.accent()),
                        );
                        cols[0].add_space(6.0 * scale);

                        changed |= setting_enum_row(
                            &mut cols[0],
                            theme,
                            "Assist Level",
                            focus == 0,
                            scale,
                            &[
                                (Assist::Raw, "Raw"),
                                (Assist::SkilledLegs, "Skilled"),
                                (Assist::TrainingWheels, "Assisted"),
                            ],
                            &mut s.assist,
                        );
                        changed |= setting_enum_row(
                            &mut cols[0],
                            theme,
                            "Control Scheme",
                            focus == 1,
                            scale,
                            &[
                                (ControlScheme::ExtendFlex, "A: Extend/Flex"),
                                (ControlScheme::PopDrift, "B: Pop/Drift"),
                            ],
                            &mut s.scheme,
                        );
                        changed |= setting_enum_row(
                            &mut cols[0],
                            theme,
                            "Camera",
                            focus == 2,
                            scale,
                            &[
                                (CameraPreset::Chase, "Chase"),
                                (CameraPreset::Close, "Close"),
                                (CameraPreset::First, "First"),
                            ],
                            &mut s.camera,
                        );
                        changed |= setting_slider_row(
                            &mut cols[0],
                            theme,
                            "Field of View",
                            focus == 3,
                            scale,
                            &mut s.fov,
                            42.0..=95.0,
                            "°",
                        );
                        changed |= setting_enum_row(
                            &mut cols[0],
                            theme,
                            "Graphics Tier",
                            focus == 4,
                            scale,
                            &[
                                (GraphicsTier::High, "High"),
                                (GraphicsTier::Medium, "Medium"),
                            ],
                            &mut s.tier,
                        );
                        changed |= setting_enum_row(
                            &mut cols[0],
                            theme,
                            "HUD Display",
                            focus == 11,
                            scale,
                            &[(HudMode::Off, "Off"), (HudMode::Minimal, "Speed + Slope")],
                            &mut s.hud,
                        );
                        changed |= setting_toggle_row(
                            &mut cols[0],
                            theme,
                            "Reduced Motion",
                            focus == 12,
                            scale,
                            &mut s.reduced_motion,
                        );
                        changed |= setting_toggle_row(
                            &mut cols[0],
                            theme,
                            "Invert Look Y",
                            focus == 13,
                            scale,
                            &mut s.invert_look_y,
                        );
                        changed |= setting_toggle_row(
                            &mut cols[0],
                            theme,
                            "Invert Look X",
                            focus == 14,
                            scale,
                            &mut s.invert_look_x,
                        );

                        // Right column: Audio & Rumble
                        cols[1].label(
                            RichText::new("AUDIO & HAPTICS")
                                .size(12.5 * scale)
                                .strong()
                                .color(theme.accent_warm()),
                        );
                        cols[1].add_space(6.0 * scale);

                        changed |= setting_slider_row(
                            &mut cols[1],
                            theme,
                            "Master Volume",
                            focus == 5,
                            scale,
                            &mut s.volumes.master,
                            0.0..=1.0,
                            "",
                        );
                        changed |= setting_slider_row(
                            &mut cols[1],
                            theme,
                            "Snow Volume",
                            focus == 6,
                            scale,
                            &mut s.volumes.snow,
                            0.0..=1.0,
                            "",
                        );
                        changed |= setting_slider_row(
                            &mut cols[1],
                            theme,
                            "Wind Volume",
                            focus == 7,
                            scale,
                            &mut s.volumes.wind,
                            0.0..=1.0,
                            "",
                        );
                        changed |= setting_slider_row(
                            &mut cols[1],
                            theme,
                            "Ambience Volume",
                            focus == 8,
                            scale,
                            &mut s.volumes.ambience,
                            0.0..=1.0,
                            "",
                        );
                        changed |= setting_slider_row(
                            &mut cols[1],
                            theme,
                            "UI Volume",
                            focus == 9,
                            scale,
                            &mut s.volumes.ui,
                            0.0..=1.0,
                            "",
                        );
                        changed |= setting_slider_row(
                            &mut cols[1],
                            theme,
                            "Rumble Strength",
                            focus == 10,
                            scale,
                            &mut s.rumble,
                            0.0..=1.0,
                            "",
                        );
                    });
                });

            if changed {
                cmd = UiCommand::SaveSettings;
            }
            ui.add_space(10.0 * scale);
            if slant_tab(ui, theme, "DONE / BACK", true, scale).clicked() {
                cmd = UiCommand::Back;
            }
        });

    paint_prompt_bar(
        ctx,
        theme,
        device,
        session.pad_style(),
        &[
            (PromptGlyph::Navigate, "Adjust"),
            (PromptGlyph::Back, "Save & Back"),
        ],
        scale,
    );

    cmd
}

fn setting_pill(
    ui: &mut Ui,
    theme: &UiTheme,
    label: &str,
    selected: bool,
    scale: f32,
) -> egui::Response {
    let fill = if selected {
        theme.accent()
    } else {
        Color32::from_rgba_unmultiplied(22, 42, 80, 225)
    };
    let text_col = if selected {
        theme.text_dark()
    } else {
        theme.text_primary()
    };
    let stroke = if selected {
        Stroke::new(1.2, theme.accent())
    } else {
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(92, 148, 214, 140))
    };
    ui.add(
        egui::Button::new(
            RichText::new(label)
                .size(12.0 * scale)
                .strong()
                .color(text_col),
        )
        .fill(fill)
        .stroke(stroke)
        .corner_radius(3.0 * scale),
    )
}

fn setting_enum_row<T: Copy + PartialEq>(
    ui: &mut Ui,
    theme: &UiTheme,
    label: &str,
    focused: bool,
    scale: f32,
    choices: &[(T, &str)],
    value: &mut T,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let col = if focused {
            theme.accent()
        } else {
            theme.text_primary()
        };
        ui.label(RichText::new(label).size(13.0 * scale).color(col));
        ui.add_space(6.0 * scale);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(14.0 * scale);
            for &(v, txt) in choices.iter().rev() {
                if setting_pill(ui, theme, txt, *value == v, scale).clicked() {
                    *value = v;
                    changed = true;
                }
            }
        });
    });
    ui.add_space(4.0 * scale);
    changed
}

fn setting_slider_row(
    ui: &mut Ui,
    theme: &UiTheme,
    label: &str,
    focused: bool,
    scale: f32,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    suffix: &str,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let col = if focused {
            theme.accent()
        } else {
            theme.text_primary()
        };
        ui.label(RichText::new(label).size(13.0 * scale).color(col));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(14.0 * scale);
            let slider = egui::Slider::new(value, range)
                .suffix(suffix)
                .max_decimals(if suffix.is_empty() { 2 } else { 0 });
            if ui.add(slider).changed() {
                changed = true;
            }
        });
    });
    ui.add_space(4.0 * scale);
    changed
}

fn setting_toggle_row(
    ui: &mut Ui,
    theme: &UiTheme,
    label: &str,
    focused: bool,
    scale: f32,
    value: &mut bool,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let col = if focused {
            theme.accent()
        } else {
            theme.text_primary()
        };
        ui.label(RichText::new(label).size(13.0 * scale).color(col));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(14.0 * scale);
            let txt = if *value { "ON" } else { "OFF" };
            if setting_pill(ui, theme, txt, *value, scale).clicked() {
                *value = !*value;
                changed = true;
            }
        });
    });
    ui.add_space(4.0 * scale);
    changed
}
