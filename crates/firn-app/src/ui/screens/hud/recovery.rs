//! A hold fills around the key the player is pressing. After a fall the
//! recovery controls have fixed pointer targets as each becomes available.
use super::*;
use crate::{game::hints::ease, ui::prompts::paint_badge};

pub(super) fn restart(
    p: &egui::Painter,
    theme: &UiTheme,
    game: &GameSession,
    device: InputDevice,
    scale: f32,
) {
    let progress = game.restart_hold_progress.clamp(0., 1.);
    let mut p = p.clone();
    p.set_opacity(ease(progress / 0.18));
    let origin = p.clip_rect().right_bottom();
    let key = PromptGlyph::HoldRestart;
    let style = game.pad_style();
    let width = key.width(device, style, scale);
    let label = if game.ride.pin().is_some() {
        "Return to pin"
    } else {
        "Restart"
    };
    let text = p.layout_no_wrap(
        label.into(),
        FontId::proportional(17. * scale),
        theme.text_primary(),
    );
    corner::shade(
        &p,
        origin,
        vec2(-text.size().x - 96. * scale, 74. * scale),
        scale,
    );
    let c = origin - vec2(51., 45.) * scale;
    let r = 20. * scale;
    p.circle_stroke(c, r, Stroke::new(3. * scale, theme.outline()));
    let n = (progress * 64.).ceil() as usize;
    let arc = (0..=n)
        .map(|i| {
            let a = TAU * (progress * i as f32 / n as f32 - 0.25);
            c + vec2(a.cos(), a.sin()) * r
        })
        .collect();
    p.add(Shape::line(
        arc,
        Stroke::new(3. * scale, theme.accent_warm()),
    ));
    paint_badge(
        &p,
        theme,
        c - vec2(width * 0.5, 0.),
        key,
        device,
        style,
        scale,
    );
    p.galley(
        c - vec2(text.size().x + 34. * scale, text.size().y / 2.),
        text,
        Color32::WHITE,
    );
}

pub(super) fn fall(
    ctx: &egui::Context,
    theme: &UiTheme,
    game: &GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let mut command = UiCommand::None;
    let hands = game.pad_style();
    let age = game.crash_timer as f32;
    let opacity = ease((age - 0.35) / 0.22);
    let area = Rect::from_min_size(
        ctx.content_rect().right_bottom() - vec2(346., 110.) * scale,
        vec2(330., 90.) * scale,
    );
    egui::Area::new(egui::Id::unique("fall_controls"))
        .fixed_pos(area.min)
        .default_size(area.size())
        .order(egui::Order::Foreground)
        .fade_in(false)
        .show(ctx, |ui| {
            ui.set_min_size(area.size());
            let mut shade = ui.painter().clone();
            shade.set_opacity(opacity);
            corner::shade(
                &shade,
                ctx.content_rect().right_bottom(),
                vec2(-346., 110.) * scale,
                scale,
            );
            for (i, (key, label, action)) in [
                (PromptGlyph::Confirm, "Get up", UiCommand::GetUp),
                (PromptGlyph::ActionY, "Watch replay", UiCommand::EnterReplay),
                (PromptGlyph::TapRestart, "Restart", UiCommand::RestartRun),
                (PromptGlyph::Pause, "Pause", UiCommand::Pause),
            ]
            .into_iter()
            .enumerate()
            {
                if (i == 1 && game.crash_timer <= 0.6) || (i == 2 && game.expedition.is_some()) {
                    continue;
                }
                let col = i % 2;
                let at = area.min + vec2(144. * col as f32, 45. * (i / 2) as f32) * scale;
                let w = if col == 0 { 144. } else { 186. };
                let row = Rect::from_min_size(at, vec2(w, 45.) * scale);
                let hit = ui
                    .interact(row, ui.scope_id().with(label), egui::Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                let mut p = ui.painter().clone();
                p.set_opacity(if i == 1 {
                    ease((age - 0.6) / 0.18)
                } else {
                    opacity
                });
                if hit.hovered() {
                    p.rect_filled(row.shrink(2. * scale), 6., theme.panel_hi());
                }
                if hit.clicked() {
                    command = action;
                }
                let at = row.left_center() + vec2(11. * scale, 0.);
                let badge = paint_badge(&p, theme, at, key, device, hands, scale);
                p.text(
                    at + vec2(badge + 9. * scale, 0.),
                    Align2::LEFT_CENTER,
                    label,
                    FontId::proportional(if i == 0 { 19. * scale } else { 16. * scale }),
                    if i == 0 {
                        theme.accent()
                    } else {
                        theme.text_primary()
                    },
                );
            }
        });
    command
}
