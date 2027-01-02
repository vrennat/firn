//! Saving a clip: the button, the wait and the result. Native only.
use super::*;
use crate::{game::playback::ClipState, ui::prompts::paint_badge};

#[derive(Clone, Copy)]
pub(super) enum Highlight {
    Run,
    Jump,
    Mark,
    Trim(f64),
}

impl Highlight {
    pub(super) fn for_session(session: &GameSession) -> Self {
        use crate::game::playback::Trim;
        match session.replay.playback.trim {
            Trim::From(_) => Self::Mark,
            Trim::Selected { start, end } => Self::Trim(end - start),
            Trim::Off if session.jump_clip().is_some() => Self::Jump,
            Trim::Off => Self::Run,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Run => "Save run",
            Self::Jump => "Save jump",
            Self::Mark => "Mark end",
            Self::Trim(_) => "Save trim",
        }
    }

    fn span(self, short: bool) -> String {
        match self {
            Self::Mark => "Scrub to end".into(),
            Self::Trim(seconds) => format!("{seconds:.2} s at 1×"),
            Self::Jump if short => "Jump at 1×".into(),
            Self::Jump => "Takeoff to landing at 1×".into(),
            Self::Run => "At replay speed".into(),
        }
    }
}

#[derive(Clone, Copy)]
enum Save {
    Highlight(Highlight),
    Full,
}

/// The key and label share a click target. The current run or marked section is the primary action.
fn button(
    ui: &Ui,
    theme: &UiTheme,
    at: &Layout,
    (device, pad): (InputDevice, PadStyle),
    right: Pos2,
    save: Save,
) -> (Rect, bool) {
    let s = at.s;
    let p = ui.painter();
    let (id, text, glyph, ink) = match save {
        Save::Highlight(kind) => (
            "save_clip",
            kind.label(),
            PromptGlyph::ActionG,
            theme.text_dark(),
        ),
        Save::Full => (
            "save_full_replay",
            "Save full replay",
            PromptGlyph::MapSkier,
            theme.text_primary(),
        ),
    };
    let label = p.layout_no_wrap(text.to_owned(), FontId::proportional(15. * s), ink);
    let key = glyph.width(device, pad, s);
    let Pos2 { x, y } = right;
    let button = Rect::from_min_max(
        pos2(x - label.size().x - 24. * s, y - 11.5 * s),
        pos2(x, y + 11.5 * s),
    );
    let target = Rect::from_min_max(
        pos2(button.left() - key - 14. * s, at.header.top()),
        pos2(x, at.header.bottom()),
    );
    let response = ui
        .interact(target, ui.scope_id().with(id), egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let fill = match (save, response.hovered()) {
        (Save::Highlight(_), true) => theme.text_primary(),
        (Save::Highlight(_), false) => theme.accent(),
        (Save::Full, true) => theme.outline(),
        (Save::Full, false) => theme.panel_solid(),
    };
    paint_badge(
        p,
        theme,
        pos2(target.left() + 6. * s, y),
        glyph,
        device,
        pad,
        s,
    );
    p.rect_filled(button, 5., fill);
    p.galley(button.center() - label.size() * 0.5, label, ink);
    (target, response.clicked())
}

pub(super) fn save_button(
    ui: &Ui,
    theme: &UiTheme,
    at: &Layout,
    device: InputDevice,
    pad: PadStyle,
    kind: Highlight,
    file: &str,
) -> (f32, bool) {
    let s = at.s;
    let p = ui.painter();
    let (target, clicked) = button(
        ui,
        theme,
        at,
        (device, pad),
        pos2(at.header.right(), at.header.center().y + s),
        Save::Highlight(kind),
    );
    let right = target.left() - 10. * s;
    let description = p.text(
        pos2(right, at.header_y()),
        Align2::RIGHT_CENTER,
        kind.span(false),
        FontId::proportional(14. * s),
        theme.text_primary(),
    );
    let destination = p.text(
        pos2(right, at.header_y() + 18. * s),
        Align2::RIGHT_CENTER,
        file,
        FontId::proportional(13. * s),
        theme.text_muted(),
    );
    (description.left().min(destination.left()), clicked)
}

/// Offer the full replay at 1× when it differs from the primary action.
pub(super) fn save_buttons(
    ui: &Ui,
    theme: &UiTheme,
    at: &Layout,
    device: InputDevice,
    session: &GameSession,
) -> (f32, bool, bool) {
    let kind = Highlight::for_session(session);
    let pad = session.pad_style();
    let file = if session.friend_status().is_some() {
        "MP4   ·   Your skier only"
    } else {
        "MP4   ·   Pictures/Firn"
    };
    let Some(duration) = session.full_replay_duration() else {
        let (left, clicked) = save_button(ui, theme, at, device, pad, kind, file);
        return (left, clicked, false);
    };
    let s = at.s;
    let y = at.header_y();
    let input = (device, pad);
    let (highlight, save_clip) = button(
        ui,
        theme,
        at,
        input,
        pos2(at.header.right(), y),
        Save::Highlight(kind),
    );
    let (full, save_full) = button(
        ui,
        theme,
        at,
        input,
        pos2(highlight.left() - 10. * s, y),
        Save::Full,
    );
    let p = ui.painter();
    let below = y + 18. * s;
    let end = full.left() - 10. * s;
    for (right, label) in [
        (highlight.right(), kind.span(true)),
        (full.right(), format!("{duration:.1} s at 1×")),
        (end, file.into()),
    ] {
        p.text(
            pos2(right, below),
            Align2::RIGHT_CENTER,
            label,
            FontId::proportional(13. * s),
            theme.text_muted(),
        );
    }
    (end, save_clip, save_full)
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
    let (label, progress) = match &session.replay.playback.clip {
        ClipState::Saving(p) if p.is_finite() => ("Saving clip", Some(p.clamp(0., 1.))),
        ClipState::Saving(_) => ("Saving clip", None),
        ClipState::Cancel => ("Cancelling", None),
        _ => ("Preparing clip", None),
    };
    let actions = [
        (PromptGlyph::Feedback, "Note", UiCommand::ReplayNote),
        (PromptGlyph::Back, "Cancel", UiCommand::ReplayCancelClip),
    ];
    let row = ActionRow::new(ctx, theme, device, session.pad_style(), &actions, s);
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
            if session.replay.playback.clip == ClipState::Cancel {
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
    let reduced = session.settings.ui.reduced_motion;
    let Some((text, failed, opacity)) = session.replay.playback.notice(reduced) else {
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
