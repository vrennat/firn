use super::*;

pub(super) fn draw_skiing(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();
    let aspect = screen.width() / screen.height().max(1.0);
    let mut cmd = UiCommand::None;

    // 1. 3D Pin beacon marker in the world.
    if let Some(pin) = session.ride.pin() {
        let pin_y = session.ride.hill.height(pin.x, pin.z);
        let pin_world = DVec3::new(pin.x, pin_y + 1.5, pin.z);
        let dist = (session.last_snapshot.com - DVec3::new(pin.x, pin_y, pin.z)).length();
        if let Some((u, v)) = session.last_view.project_uv(pin_world, aspect)
            && (0.02..=0.98).contains(&u)
            && (0.04..=0.92).contains(&v)
        {
            let px = pos2(
                screen.left() + u * screen.width(),
                screen.top() + v * screen.height(),
            );
            paint_world_beacon(
                ctx,
                theme,
                px,
                "PIN",
                &format!("{:.0} m", dist),
                theme.accent_warm(),
                scale,
            );
        }
    }

    let fg = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("skiing_hud"),
    ));

    // 2. Minimal HUD (speed and slope angle) when enabled.
    if session.settings.hud == HudMode::Minimal && session.camera.mode != CamMode::Scout {
        let speed_kmh = (session.last_snapshot.velocity.length() * 3.6).round() as i32;
        let surf = session
            .ride
            .hill
            .surface(session.last_snapshot.com.x, session.last_snapshot.com.z);
        let slope_deg = surf.dhdx.hypot(surf.dhdz).atan().to_degrees().round() as i32;

        let hud_w = 216.0 * scale;
        let hud_h = 66.0 * scale;
        let rect = Rect::from_min_size(
            pos2(
                screen.left() + 24.0 * scale,
                screen.bottom() - hud_h - 48.0 * scale,
            ),
            vec2(hud_w, hud_h),
        );
        paint_slant_rect(
            &fg,
            rect,
            theme.slant * 0.75 * scale,
            theme.panel_bg(),
            Stroke::new(1.5, Color32::from_rgba_unmultiplied(64, 174, 240, 145)),
        );
        let stripe = Rect::from_min_max(rect.min, pos2(rect.left() + 6.0 * scale, rect.max.y));
        paint_slant_rect(
            &fg,
            stripe,
            theme.slant * 0.75 * scale,
            theme.accent(),
            Stroke::NONE,
        );

        // Speed number + label.
        fg.text(
            pos2(rect.left() + 22.0 * scale, rect.top() + 28.0 * scale),
            Align2::LEFT_CENTER,
            format!("{speed_kmh:02}"),
            FontId::monospace(30.0 * scale),
            theme.text_primary(),
        );
        fg.text(
            pos2(rect.left() + 22.0 * scale, rect.bottom() - 12.0 * scale),
            Align2::LEFT_CENTER,
            "KM/H",
            FontId::proportional(10.5 * scale),
            theme.accent(),
        );

        // Divider + slope angle.
        let div_x = rect.left() + 114.0 * scale;
        fg.line_segment(
            [
                pos2(div_x + 4.0 * scale, rect.top() + 12.0 * scale),
                pos2(div_x, rect.bottom() - 12.0 * scale),
            ],
            Stroke::new(1.2, Color32::from_rgba_unmultiplied(110, 160, 220, 110)),
        );
        fg.text(
            pos2(div_x + 16.0 * scale, rect.top() + 28.0 * scale),
            Align2::LEFT_CENTER,
            format!("{slope_deg}°"),
            FontId::monospace(26.0 * scale),
            theme.accent_warm(),
        );
        fg.text(
            pos2(div_x + 16.0 * scale, rect.bottom() - 12.0 * scale),
            Align2::LEFT_CENTER,
            "SLOPE",
            FontId::proportional(10.5 * scale),
            theme.text_muted(),
        );
    }

    // 3. Scout mode badge.
    if session.camera.mode == CamMode::Scout {
        let badge = Rect::from_min_size(
            pos2(screen.left() + 26.0 * scale, screen.top() + 22.0 * scale),
            vec2(210.0 * scale, 38.0 * scale),
        );
        paint_slant_rect(
            &fg,
            badge,
            theme.slant * 0.65 * scale,
            theme.panel_bg(),
            Stroke::new(1.5, theme.accent()),
        );
        fg.text(
            badge.center(),
            Align2::CENTER_CENTER,
            "SCOUT CAMERA",
            FontId::proportional(14.0 * scale),
            theme.accent(),
        );
    }

    // 4. Pin toast or status banner.
    let toast = if session.pin_toast_timer > 0.0 {
        Some(("PIN SET", theme.accent_warm()))
    } else {
        session
            .status_banner
            .as_ref()
            .map(|(msg, _)| (msg.as_str(), theme.accent()))
    };
    if let Some((msg, color)) = toast {
        let w = (msg.len() as f32 * 9.0 + 42.0) * scale;
        let rect = Rect::from_center_size(
            pos2(screen.center().x, screen.top() + 44.0 * scale),
            vec2(w, 34.0 * scale),
        );
        paint_slant_rect(
            &fg,
            rect,
            theme.slant * 0.6 * scale,
            theme.panel_bg(),
            Stroke::new(1.8 * scale, color),
        );
        fg.text(
            rect.center(),
            Align2::CENTER_CENTER,
            msg.to_uppercase(),
            FontId::proportional(13.5 * scale),
            color,
        );
    }

    // 5. Hold-to-restart radial ring (SPEC 14, shell.md #3).
    if session.restart_hold_progress > 0.01 {
        let center = pos2(screen.center().x, screen.bottom() - 128.0 * scale);
        let radius = 32.0 * scale;
        fg.circle_filled(center, radius + 6.0 * scale, theme.panel_bg());
        fg.circle_stroke(
            center,
            radius,
            Stroke::new(
                5.0 * scale,
                Color32::from_rgba_unmultiplied(64, 102, 152, 160),
            ),
        );
        let steps = 40;
        let sweep = session.restart_hold_progress.clamp(0.0, 1.0) * TAU;
        let mut pts = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let a = -std::f32::consts::FRAC_PI_2 + sweep * t;
            pts.push(pos2(
                center.x + a.cos() * radius,
                center.y + a.sin() * radius,
            ));
        }
        fg.add(Shape::line(
            pts,
            Stroke::new(5.5 * scale, theme.accent_warm()),
        ));
        let label = if session.ride.pin().is_some() {
            "RETURN TO PIN"
        } else {
            "RESTART"
        };
        fg.text(
            center,
            Align2::CENTER_CENTER,
            format!("{:2.0}%", session.restart_hold_progress * 100.0),
            FontId::monospace(13.0 * scale),
            theme.text_primary(),
        );
        let label_w = (label.len() as f32 * 8.2 + 22.0) * scale;
        let label_rect = Rect::from_center_size(
            pos2(center.x, center.y + radius + 20.0 * scale),
            vec2(label_w, 24.0 * scale),
        );
        paint_slant_rect(
            &fg,
            label_rect,
            4.5 * scale,
            Color32::from_rgba_unmultiplied(8, 18, 40, 232),
            Stroke::new(1.2, theme.accent_warm()),
        );
        fg.text(
            label_rect.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(11.5 * scale),
            theme.accent_warm(),
        );
    }

    // 6. Crash banner with instant Replay & Restart buttons.
    if !session.scout_from_overview && session.last_snapshot.mode == SkierMode::Crashed {
        let bw = 420.0 * scale;
        let bh = 96.0 * scale;
        let rect = Rect::from_center_size(
            pos2(screen.center().x, screen.bottom() - 104.0 * scale),
            vec2(bw, bh),
        );
        paint_slant_rect(
            &fg,
            rect,
            theme.slant * 0.7 * scale,
            theme.panel_bg(),
            Stroke::new(2.0 * scale, theme.accent_alert()),
        );
        paint_italic_wordmark(
            &fg,
            pos2(rect.left() + 22.0 * scale, rect.top() + 14.0 * scale),
            "CRASHED",
            22.0 * scale,
            theme.accent_alert(),
            Color32::from_rgba_unmultiplied(0, 0, 0, 180),
        );
        egui::Area::new(egui::Id::unique("crash_actions"))
            .fade_in(false)
            .fixed_pos(pos2(rect.left() + 20.0 * scale, rect.top() + 50.0 * scale))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if slant_tab(ui, theme, "RESTART NOW", true, scale).clicked() {
                        cmd = UiCommand::RestartRun;
                    }
                    if slant_tab(ui, theme, "WATCH REPLAY", false, scale).clicked() {
                        cmd = UiCommand::EnterReplay;
                    }
                    if slant_tab(ui, theme, "LOOK BACK", false, scale).clicked() {
                        cmd = UiCommand::EnterLookBack;
                    }
                });
            });
    }

    // 7. Device-aware prompt bar.
    if session.camera.mode == CamMode::Scout && session.scout_from_overview {
        paint_prompt_bar(
            ctx,
            theme,
            device,
            session.pad_style(),
            &[
                (PromptGlyph::Orbit, "Fly / Look"),
                (PromptGlyph::Zoom, "Up / Down"),
                (PromptGlyph::Confirm, "Drop In"),
                (PromptGlyph::Back, "Back to Overview"),
            ],
            scale,
        );
    } else if session.last_snapshot.mode == SkierMode::Crashed {
        paint_prompt_bar(
            ctx,
            theme,
            device,
            session.pad_style(),
            &[
                (PromptGlyph::HoldRestart, "Restart"),
                (PromptGlyph::ActionY, "Watch Replay"),
                (PromptGlyph::LookBack, "Look Back"),
                (PromptGlyph::Pause, "Pause"),
            ],
            scale,
        );
    } else {
        paint_prompt_bar(
            ctx,
            theme,
            device,
            session.pad_style(),
            &[
                (PromptGlyph::SetPin, "Set Pin"),
                (PromptGlyph::HoldRestart, "Return to Pin"),
                (PromptGlyph::Camera, "Camera"),
                (PromptGlyph::LookBack, "Look Back"),
                (PromptGlyph::Pause, "Pause"),
            ],
            scale,
        );
    }

    cmd
}
