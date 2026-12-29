//! Saving a clip: the button, the wait and the result. Native only.
use super::*;
use crate::{game::playback::ClipState, ui::prompts::paint_badge};

/// The key sits outside the filled part, where its own shape stays readable.
/// Both are one target. Return the left edge of the description and the click.
pub(super) fn save_button(
    ui: &Ui,
    theme: &UiTheme,
    at: &Layout,
    device: InputDevice,
    pad: PadStyle,
) -> (f32, bool) {
    let s = at.s;
    let p = ui.painter();
    let label = p.layout_no_wrap(
        "Save clip".to_owned(),
        FontId::proportional(15. * s),
        theme.text_dark(),
    );
    let key = PromptGlyph::MapStart.width(device, pad, s);
    let y = at.header.center().y + s;
    let right = at.header.right();
    let button = Rect::from_min_max(
        pos2(right - label.size().x - 24. * s, y - 11.5 * s),
        pos2(right, y + 11.5 * s),
    );
    let target = Rect::from_min_max(
        pos2(button.left() - key - 14. * s, at.header.top()),
        at.header.right_bottom(),
    );
    let response = ui
        .interact(
            target,
            ui.scope_id().with("save_clip"),
            egui::Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let fill = if response.hovered() {
        theme.text_primary()
    } else {
        theme.accent()
    };
    paint_badge(
        p,
        theme,
        pos2(target.left() + 6. * s, y),
        PromptGlyph::MapStart,
        device,
        pad,
        s,
    );
    p.rect_filled(button, 5., fill);
    p.galley(
        button.center() - label.size() * 0.5,
        label,
        theme.text_dark(),
    );
    let right = target.left() - 10. * s;
    let description = p.text(
        pos2(right, at.header_y()),
        Align2::RIGHT_CENTER,
        "Up to 12 s centered on this frame",
        FontId::proportional(14. * s),
        theme.text_primary(),
    );
    let destination = p.text(
        pos2(right, at.header_y() + 18. * s),
        Align2::RIGHT_CENTER,
        "Silent MP4   ·   Pictures/Firn",
        FontId::proportional(13. * s),
        theme.text_muted(),
    );
    (
        description.left().min(destination.left()),
        response.clicked(),
    )
}

/// Takes the place of the whole transport. Cancel sits where Exit was, away
/// from Save, so a double click cannot start and stop the same clip.
pub(super) fn draw_export(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &GameSession,
    device: InputDevice,
    at: &Layout,
) -> UiCommand {
    let s = at.s;
    let (label, progress) = match &session.playback.clip {
        ClipState::Saving(p) if p.is_finite() => ("Saving clip", Some(p.clamp(0., 1.))),
        ClipState::Saving(_) => ("Saving clip", None),
        ClipState::Cancel => ("Cancelling", None),
        _ => ("Preparing clip", None),
    };
    let cancel = [(PromptGlyph::Back, "Cancel", UiCommand::ReplayCancelClip)];
    let row = ActionRow::new(ctx, theme, device, session.pad_style(), &cancel, s);
    egui::Area::new(egui::Id::unique("replay_transport"))
        .order(egui::Order::Foreground)
        .fade_in(false)
        .fixed_pos(at.panel.min)
        .default_size(at.panel.size())
        .show(ctx, |ui| {
            ui.set_min_size(at.panel.size());
            let p = ui.painter();
            p.rect_filled(at.panel, 8., theme.bar_bg());
            let y = at.header.center().y;
            p.text(
                pos2(at.header.left(), y),
                Align2::LEFT_CENTER,
                label,
                FontId::proportional(15. * s),
                theme.text_primary(),
            );
            let track = Rect::from_center_size(at.track.center(), vec2(at.track.width(), 5. * s));
            p.rect_filled(track, 2.5 * s, theme.outline());
            if let Some(done) = progress {
                // Never round up to 100% while frames are still being written.
                p.text(
                    pos2(at.header.right(), y),
                    Align2::RIGHT_CENTER,
                    format!("{:.0}%", (done * 100.).floor()),
                    FontId::monospace(15. * s),
                    theme.text_primary(),
                );
                let bar =
                    Rect::from_min_size(track.min, vec2(track.width() * done, track.height()));
                p.rect_filled(bar, 2.5 * s, theme.accent());
            }
            if session.playback.clip == ClipState::Cancel {
                return UiCommand::None;
            }
            let area = Rect::from_min_max(
                pos2(at.actions.right() - row.desired, at.actions.top()),
                at.actions.max,
            );
            row.draw(ui, area)
        })
        .inner
}

/// Where the clip went, or why it did not. Beside the middle, clear of the
/// skier, and above the time label while the pointer is on the timeline.
pub(super) fn draw_notice(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &GameSession,
    at: &Layout,
    seeking: bool,
) -> bool {
    let reduced = session.settings.reduced_motion;
    let Some((text, failed, opacity)) = session.playback.notice(reduced) else {
        return false;
    };
    let s = at.s;
    let mut p = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("replay_notice"),
    ));
    p.set_opacity(opacity);
    let mut job = egui::text::LayoutJob::simple(
        text.to_owned(),
        FontId::proportional(15. * s),
        theme.text_primary(),
        at.panel.width() * 0.40 - 50. * s,
    );
    job.wrap.max_rows = 4;
    let text = p.layout_job(job);
    let action = if cfg!(target_os = "macos") {
        "Show in Finder"
    } else {
        "Show in folder"
    };
    let extra = if failed { 0. } else { 23. * s };
    let size = vec2(
        text.size().x.max(115. * s) + 50. * s,
        text.size().y + 16. * s + extra,
    );
    let bottom = at.panel.top() - if seeking { 38. } else { 8. } * s;
    let plate = Rect::from_min_max(
        pos2(at.panel.right() - size.x, bottom - size.y),
        pos2(at.panel.right(), bottom),
    );
    p.rect_filled(plate, 6., theme.panel_bg());
    // The shape tells success from failure without the colour.
    let mark = plate.left_top() + vec2(19., 17.) * s;
    let point = |x: f32, y: f32| mark + vec2(x, y) * s;
    if failed {
        let stroke = Stroke::new(2. * s, theme.accent_alert());
        p.line_segment([point(-4., -4.), point(4., 4.)], stroke);
        p.line_segment([point(-4., 4.), point(4., -4.)], stroke);
    } else {
        p.add(Shape::line(
            vec![point(-5., 0.), point(-1.5, 3.5), point(5., -4.)],
            Stroke::new(2. * s, theme.accent()),
        ));
    }
    p.galley(
        pos2(plate.left() + 34. * s, plate.top() + 8. * s),
        text,
        theme.text_primary(),
    );
    if failed {
        return false;
    }
    let clicked = egui::Area::new(egui::Id::unique("reveal_clip"))
        .order(egui::Order::Foreground)
        .fixed_pos(plate.min)
        .constrain(false)
        .fade_in(false)
        .show(ctx, |ui| {
            ui.allocate_exact_size(plate.size(), egui::Sense::click())
                .1
                .on_hover_cursor(egui::CursorIcon::PointingHand)
        })
        .inner;
    p.text(
        plate.left_bottom() + vec2(34., -8.) * s,
        Align2::LEFT_BOTTOM,
        action,
        FontId::proportional(15. * s),
        if clicked.hovered() {
            theme.text_primary()
        } else {
            theme.accent()
        },
    );
    clicked.clicked()
}
