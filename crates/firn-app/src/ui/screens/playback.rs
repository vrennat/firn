use super::*;

pub(super) fn draw_look_back(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();
    let aspect = screen.width() / screen.height().max(1.0);
    let mut cmd = UiCommand::None;

    // 1. Project and paint the recorded skied line over the mountain face!
    let line_painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("lookback_line"),
    ));
    let pts = session.trail.points();
    for pair in pts.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if a.segment != b.segment {
            continue;
        }
        let Some((ua, va)) = session
            .last_view
            .project_uv(a.pos + DVec3::Y * 0.25, aspect)
        else {
            continue;
        };
        let Some((ub, vb)) = session
            .last_view
            .project_uv(b.pos + DVec3::Y * 0.25, aspect)
        else {
            continue;
        };
        let pa = pos2(
            screen.left() + ua * screen.width(),
            screen.top() + va * screen.height(),
        );
        let pb = pos2(
            screen.left() + ub * screen.width(),
            screen.top() + vb * screen.height(),
        );
        let rgba = Trail::color_for(b, session.overlay);
        let col = Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3]);
        line_painter.line_segment(
            [pa, pb],
            Stroke::new(6.0 * scale, Color32::from_rgba_unmultiplied(8, 16, 36, 175)),
        );
        line_painter.line_segment([pa, pb], Stroke::new(3.2 * scale, col));
    }

    // Start & finish endpoints on the line (avoid overlapping if close on screen).
    if let Some((_, _, start, end)) = session.trail.summary() {
        let s_uv = session.last_view.project_uv(start + DVec3::Y * 1.2, aspect);
        let e_uv = session.last_view.project_uv(end + DVec3::Y * 1.2, aspect);
        let s_px = s_uv.map(|(u, v)| {
            pos2(
                screen.left() + u * screen.width(),
                screen.top() + v * screen.height(),
            )
        });
        let e_px = e_uv.map(|(u, v)| {
            pos2(
                screen.left() + u * screen.width(),
                screen.top() + v * screen.height(),
            )
        });
        let distinct = match (s_px, e_px) {
            (Some(a), Some(b)) => a.distance(b) > 54.0 * scale,
            _ => true,
        };
        if let Some(a) = s_px
            && distinct
        {
            paint_world_beacon(ctx, theme, a, "START", "", theme.accent(), scale * 0.85);
        }
        if let Some(b) = e_px {
            paint_world_beacon(
                ctx,
                theme,
                b,
                "FINISH",
                "",
                theme.accent_warm(),
                scale * 0.85,
            );
        }
    }

    // 2. Top-left header + overlay legend card.
    let card_w = 340.0 * scale;
    let card_h = 152.0 * scale;
    let card = Rect::from_min_size(
        pos2(screen.left() + 24.0 * scale, screen.top() + 20.0 * scale),
        vec2(card_w, card_h),
    );
    let bg = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("lookback_card_bg"),
    ));
    paint_slant_rect(
        &bg,
        card,
        theme.slant * 0.65 * scale,
        theme.panel_bg(),
        Stroke::new(1.5, theme.accent()),
    );
    paint_italic_wordmark(
        &bg,
        pos2(card.left() + 18.0 * scale, card.top() + 14.0 * scale),
        "LOOK BACK",
        22.0 * scale,
        theme.text_primary(),
        Color32::from_rgba_unmultiplied(0, 0, 0, 160),
    );
    bg.text(
        pos2(card.left() + 18.0 * scale, card.top() + 48.0 * scale),
        Align2::LEFT_CENTER,
        format!(
            "OVERLAY: {}",
            session.overlay.label(session.settings.units).to_uppercase()
        ),
        FontId::proportional(12.5 * scale),
        theme.accent_warm(),
    );

    // Gradient scale bar matching the active LineOverlay.
    let grad_rect = Rect::from_min_size(
        pos2(card.left() + 18.0 * scale, card.top() + 62.0 * scale),
        vec2(card_w - 36.0 * scale, 12.0 * scale),
    );
    let segs = 24;
    for i in 0..segs {
        let t = i as f32 / (segs - 1) as f32;
        let sample = crate::game::trail::TrailPoint {
            pos: DVec3::ZERO,
            speed: t * 25.0,
            load: t * 1800.0,
            slip: t * 8.0,
            segment: 0,
        };
        let rgba = Trail::color_for(&sample, session.overlay);
        let x0 = grad_rect.left() + (i as f32 / segs as f32) * grad_rect.width();
        let x1 = grad_rect.left() + ((i + 1) as f32 / segs as f32) * grad_rect.width();
        bg.rect_filled(
            Rect::from_min_max(pos2(x0, grad_rect.top()), pos2(x1, grad_rect.bottom())),
            0.0,
            Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], 245),
        );
    }
    let (lo_lbl, hi_lbl) = session.overlay.range_labels(session.settings.units);
    bg.text(
        pos2(grad_rect.left(), grad_rect.bottom() + 10.0 * scale),
        Align2::LEFT_CENTER,
        lo_lbl,
        FontId::monospace(10.5 * scale),
        theme.text_muted(),
    );
    bg.text(
        pos2(grad_rect.right(), grad_rect.bottom() + 10.0 * scale),
        Align2::RIGHT_CENTER,
        hi_lbl,
        FontId::monospace(10.5 * scale),
        theme.text_muted(),
    );

    egui::Area::new(egui::Id::unique("lookback_actions"))
        .fade_in(false)
        .fixed_pos(pos2(card.left() + 16.0 * scale, card.top() + 106.0 * scale))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                if slant_tab(ui, theme, "OVERLAY", true, scale).clicked() {
                    cmd = UiCommand::CycleOverlay;
                }
                if slant_tab(ui, theme, "REPLAY", false, scale).clicked() {
                    cmd = UiCommand::EnterReplay;
                }
                if slant_tab(ui, theme, "CLEAR", false, scale).clicked() {
                    cmd = UiCommand::Ask(Confirm::ClearTracks);
                }
                if slant_tab(ui, theme, "BACK", false, scale).clicked() {
                    cmd = UiCommand::Back;
                }
            });
        });

    paint_prompt_bar(
        ctx,
        theme,
        device,
        session.pad_style(),
        &[
            (PromptGlyph::Orbit, "Orbit Face"),
            (PromptGlyph::Zoom, "Zoom"),
            (PromptGlyph::ActionY, "Overlay"),
            (PromptGlyph::ActionX, "Replay"),
            (PromptGlyph::Back, "Return"),
        ],
        scale,
    );

    cmd
}

pub(super) fn draw_replay(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();
    let mut cmd = UiCommand::None;

    let bg = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("replay_hud_bg"),
    ));

    // Top-left REPLAY badge + active shot label.
    let shot_label = session
        .last_replay_frame
        .as_ref()
        .map(|f| {
            if f.free_orbit {
                "FREE ORBIT".into()
            } else if let Some(camera) = &session.replay_camera {
                camera.mode.label().to_uppercase()
            } else {
                shot_kind_name(f.shot_kind).into()
            }
        })
        .unwrap_or_else(|| "DIRECTOR".into());
    let speed = session
        .last_replay_frame
        .as_ref()
        .map_or(1.0, |f| f.playback_speed);
    let paused = session
        .replay_player
        .as_ref()
        .is_some_and(|p| p.is_paused());
    let speed_str = if paused {
        "PAUSED".to_string()
    } else if speed < 0.85 {
        format!("{speed:.2}x SLOW-MO")
    } else {
        format!("{speed:.1}x")
    };

    let hdr = Rect::from_min_size(
        pos2(screen.left() + 24.0 * scale, screen.top() + 20.0 * scale),
        vec2(280.0 * scale, 64.0 * scale),
    );
    paint_slant_rect(
        &bg,
        hdr,
        theme.slant * 0.65 * scale,
        theme.panel_bg(),
        Stroke::new(1.5, theme.accent_warm()),
    );
    paint_italic_wordmark(
        &bg,
        pos2(hdr.left() + 18.0 * scale, hdr.top() + 10.0 * scale),
        "REPLAY",
        20.0 * scale,
        theme.text_primary(),
        Color32::from_rgba_unmultiplied(0, 0, 0, 160),
    );
    bg.text(
        pos2(hdr.left() + 18.0 * scale, hdr.top() + 46.0 * scale),
        Align2::LEFT_CENTER,
        format!("{shot_label}   •   {speed_str}"),
        FontId::monospace(11.0 * scale),
        theme.accent(),
    );

    // Bottom transport & scrub bar.
    if let Some(player) = &session.replay_player {
        let clip = player.clip();
        let start = clip.start_time();
        let end = clip.end_time().max(start + 0.01);
        let mut t = player.replay_time();

        let bar_w = (screen.width() - 64.0 * scale).min(860.0 * scale);
        let bar_h = 74.0 * scale;
        let bar_rect = Rect::from_center_size(
            pos2(
                screen.center().x,
                screen.bottom() - bar_h * 0.5 - 46.0 * scale,
            ),
            vec2(bar_w, bar_h),
        );
        paint_slant_rect(
            &bg,
            bar_rect,
            theme.slant * 0.6 * scale,
            theme.panel_bg(),
            Stroke::new(1.5, Color32::from_rgba_unmultiplied(80, 160, 230, 140)),
        );

        egui::Area::new(egui::Id::unique("replay_transport"))
            .fade_in(false)
            .fixed_pos(pos2(
                bar_rect.left() + 20.0 * scale,
                bar_rect.top() + 10.0 * scale,
            ))
            .show(ctx, |ui| {
                let inner_w = bar_w - 40.0 * scale;
                ui.set_min_width(inner_w);
                ui.set_max_width(inner_w);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{:.1}s", t - start))
                            .monospace()
                            .size(12.0 * scale)
                            .color(theme.accent()),
                    );
                    let slider = egui::Slider::new(&mut t, start..=end)
                        .show_value(false)
                        .trailing_fill(true);
                    ui.spacing_mut().slider_width = (inner_w - 115.0 * scale).max(160.0);
                    if ui.add(slider).changed() {
                        cmd = UiCommand::ReplayScrub(t);
                    }
                    ui.label(
                        RichText::new(format!("{:.1}s", end - start))
                            .monospace()
                            .size(12.0 * scale)
                            .color(theme.text_muted()),
                    );
                });
                ui.add_space(4.0 * scale);
                ui.horizontal(|ui| {
                    let pp = if paused { "PLAY" } else { "PAUSE" };
                    if slant_tab(ui, theme, pp, true, scale).clicked() {
                        cmd = UiCommand::ReplayTogglePause;
                    }
                    if slant_tab(ui, theme, "SLOW-MO", speed < 0.85 && !paused, scale).clicked() {
                        cmd = UiCommand::ReplayToggleSlowMo;
                    }
                    if slant_tab(ui, theme, "PREV SHOT", false, scale).clicked() {
                        cmd = UiCommand::ReplayPrevShot;
                    }
                    if slant_tab(ui, theme, "NEXT SHOT", false, scale).clicked() {
                        cmd = UiCommand::ReplayNextShot;
                    }
                    let own = session.replay_camera.is_some();
                    if slant_tab(ui, theme, "VIEW", own, scale).clicked() {
                        cmd = UiCommand::ReplayNextView;
                    }
                    if slant_tab(ui, theme, "FREE ORBIT", player.is_free_orbit(), scale).clicked() {
                        cmd = UiCommand::ReplayToggleOrbit;
                    }
                    if slant_tab(ui, theme, "EXIT", false, scale).clicked() {
                        cmd = UiCommand::ExitReplay;
                    }
                });
            });
    }

    paint_prompt_bar(
        ctx,
        theme,
        device,
        session.pad_style(),
        &[
            (PromptGlyph::Confirm, "Play/Pause"),
            (PromptGlyph::Scrub, "Scrub"),
            (PromptGlyph::SlowMo, "Slow-Mo"),
            (PromptGlyph::Tabs, "Shot"),
            (PromptGlyph::ReplayView, "View"),
            (PromptGlyph::FreeOrbit, "Free Orbit"),
            (PromptGlyph::Back, "Exit"),
        ],
        scale,
    );

    cmd
}

fn shot_kind_name(kind: ShotKind) -> &'static str {
    match kind {
        ShotKind::LongLensFollow => "LONG LENS FOLLOW",
        ShotKind::LowTracksidePan => "LOW TRACKSIDE PAN",
        ShotKind::HelicopterOrbit => "HELICOPTER ORBIT",
        ShotKind::SprayInLens => "SPRAY IN LENS",
        ShotKind::LandingFromBelow => "LANDING FROM BELOW",
        ShotKind::SkiTip => "SKI TIP",
        ShotKind::Helmet => "HELMET CAM",
    }
}
