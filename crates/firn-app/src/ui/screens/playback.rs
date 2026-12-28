use super::*;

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
