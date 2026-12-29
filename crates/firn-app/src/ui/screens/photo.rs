//! The same keycaps, shoulder labels and pointer targets as the replay bar.
use super::*;
use crate::{
    camera::photo::FOV,
    game::photo::Command,
    ui::prompts::{ActionRow, paint_badge},
};

pub(super) fn draw(
    ctx: &egui::Context,
    theme: &UiTheme,
    session: &GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    use Command::*;
    use UiCommand::Photo;
    let photo = session.photo.as_ref().unwrap();
    if photo.hidden {
        return if ctx.input(|i| i.pointer.primary_clicked()) {
            Photo(Hide)
        } else {
            UiCommand::None
        };
    }
    let screen = ctx.content_rect();
    if photo.grid {
        thirds(ctx, screen);
    }
    let s = scale.min(screen.width() / 1056.);
    let size = vec2(1024., 86.) * s;
    let panel = Rect::from_center_size(
        screen.center_bottom() - vec2(0., size.y * 0.5 + 8. * s),
        size,
    );
    let camera = &photo.camera;
    let replay = session.replay_player.as_ref();
    let view = camera.view;
    let pad = session.pad_style();
    let controls = [
        (
            PromptGlyph::Fly,
            if camera.orbit { "Dolly" } else { "Move" },
            UiCommand::None,
        ),
        (
            PromptGlyph::Orbit,
            if camera.orbit { "Orbit" } else { "Look" },
            UiCommand::None,
        ),
        (PromptGlyph::Zoom, "Height", UiCommand::None),
    ];
    let actions = [
        (PromptGlyph::Confirm, "Save photo", Photo(Save)),
        (
            PromptGlyph::FreeOrbit,
            if camera.orbit {
                "Free camera"
            } else {
                "Orbit skier"
            },
            Photo(Orbit),
        ),
        (
            PromptGlyph::PhotoFine,
            if photo.fine { "Fine on" } else { "Fine off" },
            Photo(Fine),
        ),
        (
            PromptGlyph::PhotoGrid,
            if photo.grid { "No grid" } else { "Grid" },
            Photo(Grid),
        ),
        (PromptGlyph::PhotoReset, "Reset", Photo(Reset)),
        (PromptGlyph::PhotoTools, "Hide tools", Photo(Hide)),
        (
            PromptGlyph::Back,
            if replay.is_some() {
                "Back to replay"
            } else {
                "Back"
            },
            UiCommand::Back,
        ),
    ];
    let movement = ActionRow::new(ctx, theme, device, pad, &controls, s);
    let commands = ActionRow::new(ctx, theme, device, pad, &actions, s);
    egui::Area::new(egui::Id::unique("photo_tools"))
        .order(egui::Order::Foreground)
        .fade_in(false)
        .fixed_pos(panel.min)
        .default_size(size)
        .show(ctx, |ui| {
            ui.set_min_size(size);
            let p = ui.painter().clone();
            p.rect_filled(panel, 8., theme.bar_bg());
            let top = Rect::from_min_size(panel.min, vec2(size.x, size.y * 0.5));
            let y = top.center().y;
            let left = |x: f32| top.left() + x * s;
            let mode = if camera.orbit {
                format!("Orbit   {:.1} m", camera.distance())
            } else {
                "Free camera".into()
            };
            let mut label = pos2(left(22.), y);
            if let Some(player) = replay {
                let t = player.replay_time() - player.clip().start_time();
                p.text(
                    label + vec2(0., 9. * s),
                    Align2::LEFT_CENTER,
                    format!("{t:.3} s"),
                    FontId::monospace(13. * s),
                    theme.text_muted(),
                );
                label.y -= 8. * s;
            }
            p.text(
                label,
                Align2::LEFT_CENTER,
                mode,
                FontId::proportional(16. * s),
                theme.accent(),
            );
            let mut adjust = |x, glyph, label, value: f64, [low, high]: [f64; 2]| {
                let width = paint_badge(&p, theme, pos2(left(x), y), glyph, device, pad, s);
                // A level replay camera can carry a tiny negative roll.
                let degrees = if value.abs() < 0.05 { 0. } else { value };
                p.text(
                    pos2(left(x + 8.) + width, y),
                    Align2::LEFT_CENTER,
                    format!("{label}  {degrees:.1}°"),
                    FontId::proportional(15. * s),
                    theme.text_primary(),
                );
                let track = Rect::from_min_max(pos2(left(x + 169.), y), pos2(left(x + 245.), y));
                slider_track(
                    ui,
                    theme,
                    ui.scope_id().with(label),
                    track,
                    ((value - low) / (high - low)) as f32,
                    true,
                    s,
                )
                .map(|t| low + (high - low) * f64::from(t))
            };
            let fov = adjust(140., PromptGlyph::PhotoFov, "FOV", view.fov, FOV);
            let roll = adjust(
                415.,
                PromptGlyph::Tabs,
                "Roll",
                view.roll.to_degrees(),
                [-180., 180.],
            );
            movement.draw(ui, Rect::from_min_max(pos2(left(673.), top.top()), top.max));
            p.line_segment(
                [
                    pos2(left(22.), top.bottom()),
                    pos2(left(1002.), top.bottom()),
                ],
                Stroke::new(1., theme.outline()),
            );
            let command = commands.draw(ui, Rect::from_min_max(top.left_bottom(), panel.max));
            if let Some(value) = fov {
                Photo(Fov(value))
            } else if let Some(value) = roll {
                Photo(Roll(value.to_radians()))
            } else {
                command
            }
        })
        .inner
}

fn thirds(ctx: &egui::Context, screen: Rect) {
    let p = ctx.layer_painter(egui::LayerId::background());
    for t in [1. / 3., 2. / 3.] {
        let at = screen.min + screen.size() * t;
        for line in [
            [pos2(at.x, screen.top()), pos2(at.x, screen.bottom())],
            [pos2(screen.left(), at.y), pos2(screen.right(), at.y)],
        ] {
            p.line_segment(line, Stroke::new(2., Color32::from_black_alpha(72)));
            p.line_segment(line, Stroke::new(1., Color32::from_white_alpha(150)));
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn photo_buttons_leave_the_stamp_and_return_to_the_selected_frame() {
    let mut game = GameSession::new_sync(Default::default(), false).unwrap();
    game.settings.reduced_motion = true;
    game.settings.ui_size = crate::settings::UiSize::Large;
    game.apply_command(UiCommand::DropTestHill);
    for _ in 0..90 {
        game.step_frame(
            1. / 60.,
            Default::default(),
            Default::default(),
            Default::default(),
        );
    }
    game.focus_lost();
    let ctx = egui::Context::default();
    let size = vec2(960., 540.);
    let click = |game: &mut GameSession, name| click_label(&ctx, game, size, name);
    click(&mut game, "Photo mode");
    click(&mut game, "Orbit skier");
    click(&mut game, "Grid");
    click(&mut game, "Save photo");
    let photo = game.photo.as_ref().unwrap();
    assert!(photo.camera.orbit && photo.grid && photo.shutter);
    click(&mut game, "Hide tools");
    let (lines, _) = painted(&ctx, &mut game, size, vec![]);
    assert_eq!(lines.len(), 1);
    assert_eq!(&lines[0].0, crate::version::SCREEN_LABEL.as_str());
    let command = click_at(&ctx, &mut game, size, pos2(350., 145.));
    game.apply_command(command);
    click(&mut game, "Back");
    assert!(game.photo.is_none());
    assert_eq!(game.screen, Screen::Pause);
    click(&mut game, "Watch replay");
    click(&mut game, "Pause");
    let start = game.replay_player.as_ref().unwrap().clip().start_time();
    game.apply_command(UiCommand::ReplayScrub(start + 0.375));
    click(&mut game, "Photo");
    assert!(game.photo.is_some());
    let (lines, _) = painted(&ctx, &mut game, size, vec![]);
    assert!(lines.iter().any(|(s, _)| s == "0.375 s"));
    click(&mut game, "Back to replay");
    assert_eq!(game.screen, Screen::Replay);
    let player = game.replay_player.as_ref().unwrap();
    assert!(player.is_paused());
    assert_eq!(player.replay_time(), start + 0.375);
}
