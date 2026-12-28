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
        let visible = |point: Pos2| screen.shrink2(vec2(8., 78.) * scale).contains(point);
        if let Some(a) = s_px
            && visible(a)
            && distinct
        {
            paint_world_beacon(ctx, theme, a, "Start", "", theme.accent(), scale * 0.85);
        }
        if let Some(b) = e_px.filter(|p| visible(*p)) {
            paint_world_beacon(
                ctx,
                theme,
                b,
                "Finish",
                "",
                theme.accent_warm(),
                scale * 0.85,
            );
        }
    }

    let plain = session.overlay == crate::game::trail::LineOverlay::Plain;
    let card_w = 315. * scale;
    let card = Rect::from_min_size(
        screen.min + vec2(22., 20.) * scale,
        vec2(card_w, if plain { 44. } else { 94. } * scale),
    );
    let bg = line_painter;
    bg.rect_filled(card, 7., theme.panel_bg());
    bg.text(
        card.min + vec2(17., 22.) * scale,
        Align2::LEFT_CENTER,
        "Look back",
        FontId::proportional(20. * scale),
        theme.text_primary(),
    );
    bg.text(
        card.right_top() + vec2(-17., 22.) * scale,
        Align2::RIGHT_CENTER,
        session.overlay.label(session.settings.units),
        FontId::proportional(14. * scale),
        theme.text_muted(),
    );

    if !plain {
        // Gradient scale bar matching the active LineOverlay.
        let grad_rect = Rect::from_min_size(
            pos2(card.left() + 18.0 * scale, card.top() + 46.0 * scale),
            vec2(card_w - 36.0 * scale, 7.0 * scale),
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
            pos2(grad_rect.left(), grad_rect.bottom() + 18.0 * scale),
            Align2::LEFT_CENTER,
            lo_lbl,
            FontId::proportional(13.5 * scale),
            theme.text_muted(),
        );
        bg.text(
            pos2(grad_rect.right(), grad_rect.bottom() + 18.0 * scale),
            Align2::RIGHT_CENTER,
            hi_lbl,
            FontId::proportional(13.5 * scale),
            theme.text_muted(),
        );
    }
    if session.confirm.is_some() {
        return UiCommand::None;
    }
    action_bar(
        ctx,
        theme,
        device,
        session.pad_style(),
        &[
            (PromptGlyph::Orbit, "Orbit", UiCommand::None),
            (PromptGlyph::Zoom, "Zoom", UiCommand::None),
            (PromptGlyph::ActionY, "Overlay", UiCommand::CycleOverlay),
            (PromptGlyph::ActionX, "Replay", UiCommand::EnterReplay),
            (
                PromptGlyph::Camera,
                "Clear tracks",
                UiCommand::Ask(Confirm::ClearTracks),
            ),
            (PromptGlyph::Back, "Back", UiCommand::Back),
        ],
        scale,
    )
}

pub(super) fn draw_replay(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();

    let bg = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("replay_hud_bg"),
    ));

    let Some(player) = &session.replay_player else {
        return UiCommand::None;
    };
    let orbit = player.is_free_orbit();
    let shot = if orbit {
        "Free orbit"
    } else if let Some(camera) = &session.replay_camera {
        camera.mode.label()
    } else {
        session
            .last_replay_frame
            .as_ref()
            .map_or("Director", |f| shot_kind_name(f.shot_kind))
    };
    let speed = session
        .last_replay_frame
        .as_ref()
        .map_or(1., |f| f.playback_speed);
    let paused = player.is_paused();
    let rate = if paused {
        "Paused".to_owned()
    } else if speed < 0.85 {
        format!("{speed:.2}×")
    } else {
        format!("{speed:.1}×")
    };
    let title = bg.layout_no_wrap(
        format!("Replay   /   {shot}   /   {rate}"),
        FontId::proportional(16. * scale),
        theme.text_primary(),
    );
    let hdr = Rect::from_min_size(
        screen.min + vec2(22., 20.) * scale,
        title.size() + vec2(32., 22.) * scale,
    );
    bg.rect_filled(hdr, 7., theme.panel_bg());
    bg.galley(
        hdr.center() - title.size() * 0.5,
        title,
        theme.text_primary(),
    );

    let clip = player.clip();
    let start = clip.start_time();
    let duration = (clip.end_time() - start).max(0.01);
    let t = player.replay_time() - start;
    let w = (screen.width() - 48. * scale).min(810. * scale);
    let bar = Rect::from_center_size(
        pos2(screen.center().x, screen.bottom() - 96. * scale),
        vec2(w, 40. * scale),
    );
    bg.rect_filled(bar, 7., theme.bar_bg());
    let time = |x, align, sec: f64| {
        bg.text(
            pos2(x, bar.center().y),
            align,
            format!("{sec:.1}s"),
            FontId::monospace(13. * scale),
            theme.text_primary(),
        )
    };
    let left = time(bar.left() + 14. * scale, Align2::LEFT_CENTER, t);
    let right = time(bar.right() - 14. * scale, Align2::RIGHT_CENTER, duration);
    let track = Rect::from_min_max(
        pos2(left.right() + 18. * scale, bar.top()),
        pos2(right.left() - 18. * scale, bar.bottom()),
    );
    let mut cmd = UiCommand::None;
    egui::Area::new(egui::Id::unique("replay_transport"))
        .fade_in(false)
        .fixed_pos(bar.min)
        .default_size(bar.size())
        .show(ctx, |ui| {
            ui.set_min_size(bar.size());
            if let Some(f) = slider_track(
                ui,
                theme,
                ui.scope_id().with("time"),
                track,
                (t / duration).clamp(0., 1.) as f32,
                false,
                scale,
            ) {
                cmd = UiCommand::ReplayScrub(start + f64::from(f) * duration);
            }
        });

    let mut actions = vec![
        (
            PromptGlyph::Confirm,
            if paused { "Play" } else { "Pause" },
            UiCommand::ReplayTogglePause,
        ),
        (
            PromptGlyph::SlowMo,
            if player.manual_slow_motion() {
                "Auto speed"
            } else {
                "Slow"
            },
            UiCommand::ReplayToggleSlowMo,
        ),
        (PromptGlyph::PrevShot, "Previous", UiCommand::ReplayPrevShot),
        (PromptGlyph::NextShot, "Next", UiCommand::ReplayNextShot),
        (PromptGlyph::ReplayView, "View", UiCommand::ReplayNextView),
        (
            PromptGlyph::FreeOrbit,
            if orbit { "Follow" } else { "Free orbit" },
            UiCommand::ReplayToggleOrbit,
        ),
    ];
    if orbit {
        actions.extend([
            (PromptGlyph::Orbit, "Orbit", UiCommand::None),
            (PromptGlyph::Zoom, "Zoom", UiCommand::None),
        ]);
    } else {
        actions.push((PromptGlyph::Scrub, "Scrub", UiCommand::None));
    }
    actions.push((PromptGlyph::Back, "Exit", UiCommand::ExitReplay));
    let action = action_bar(ctx, theme, device, session.pad_style(), &actions, scale);
    if action == UiCommand::None {
        cmd
    } else {
        action
    }
}

fn shot_kind_name(kind: ShotKind) -> &'static str {
    match kind {
        ShotKind::LongLensFollow => "Long lens follow",
        ShotKind::LowTracksidePan => "Low trackside pan",
        ShotKind::HelicopterOrbit => "Helicopter orbit",
        ShotKind::SprayInLens => "Spray in lens",
        ShotKind::LandingFromBelow => "Landing from below",
        ShotKind::SkiTip => "Ski tip",
        ShotKind::Helmet => "Helmet cam",
    }
}
