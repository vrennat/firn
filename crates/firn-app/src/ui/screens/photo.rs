//! The same keycaps, shoulder labels and pointer targets as the replay bar.
use super::*;
use crate::{
    camera::photo::FOV,
    game::photo::{APERTURES, Command, FAR, LensChoice, Plane},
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
    let s = scale
        .min(screen.width() / 1056.)
        .min(screen.height() / 450.);
    let lens_row = if photo.focus.tools { 0. } else { 40. * s };
    let size = vec2(1024., 86.) * s + vec2(0., lens_row);
    let panel = Rect::from_center_size(
        screen.center_bottom() - vec2(0., size.y * 0.5 + 8. * s),
        size,
    );
    let camera = &photo.camera;
    let focus = &photo.focus;
    let tools = focus.tools;
    let viewport = ctx.viewport_rect();
    if tools {
        let spot = focus.pick.or_else(|| {
            let (u, v) = camera
                .view
                .project_uv(photo.target()?, viewport.aspect_ratio())?;
            Some([u, v])
        });
        viewfinder(ctx, theme, viewport, spot, s);
    }
    let cursor = ctx
        .input(|i| i.pointer.interact_pos())
        .filter(|&at| screen.contains(at) && !panel.contains(at));
    if tools && cursor.is_some() {
        ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
    }
    let replay = session.replay.player.as_ref();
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
            PromptGlyph::MapSkier, // N / left stick click
            if tools { "Camera" } else { "Focus" },
            Photo(FocusTools),
        ),
        (
            PromptGlyph::FreeOrbit,
            if tools {
                "Auto focus"
            } else if camera.orbit {
                "Free camera"
            } else {
                "Orbit skier"
            },
            Photo(if tools { Auto } else { Orbit }),
        ),
        (
            PromptGlyph::PhotoFine,
            if photo.fine { "Fine on" } else { "Fine off" },
            Photo(Fine),
        ),
        (
            PromptGlyph::PhotoGrid,
            if tools {
                if focus.peaking {
                    "Peaking on"
                } else {
                    "Peaking off"
                }
            } else if photo.grid {
                "No grid"
            } else {
                "Grid"
            },
            Photo(if tools { Peaking } else { Grid }),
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
    let center = [(
        PromptGlyph::LookBehind,
        "Focus center",
        Photo(Spot([0.5; 2])),
    )];
    let movement = ActionRow::new(
        ctx,
        theme,
        device,
        pad,
        if tools { &center } else { &controls },
        s,
    );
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
            if !tools {
                let y = panel.top() + lens_row * 0.5;
                let start = pos2(panel.left() + 22. * s, y);
                let w = paint_badge(&p, theme, start, PromptGlyph::PhotoLens, device, pad, s);
                p.text(
                    start + vec2(w + 8. * s, 0.),
                    Align2::LEFT_CENTER,
                    "Lens",
                    FontId::proportional(15. * s),
                    theme.text_primary(),
                );
                for (i, lens) in LensChoice::ALL.into_iter().enumerate() {
                    let center = pos2(panel.left() + (214. + 105. * i as f32) * s, y);
                    let rect = Rect::from_center_size(center, vec2(101., 30.) * s);
                    let hit = ui
                        .interact(rect, ui.scope_id().with(("lens", i)), egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    let selected = photo.lens == lens;
                    if selected || hit.hovered() {
                        p.rect_filled(
                            rect,
                            5.,
                            if selected {
                                theme.panel_hi()
                            } else {
                                theme.well()
                            },
                        );
                    }
                    p.text(
                        center,
                        Align2::CENTER_CENTER,
                        lens.label(),
                        FontId::proportional(15. * s),
                        if selected {
                            theme.accent()
                        } else {
                            theme.text_primary()
                        },
                    );
                    if hit.clicked() {
                        return Photo(FitLens(lens));
                    }
                }
            }
            let top = Rect::from_min_size(panel.min + vec2(0., lens_row), vec2(size.x, 43. * s));
            let y = top.center().y;
            let left = |x: f32| top.left() + x * s;
            let mode = if tools {
                match focus.plane {
                    _ if focus.pick.is_some() => "Focusing…",
                    Plane::Auto if photo.distance() < FAR => "Auto skier",
                    Plane::Auto => "Auto",
                    Plane::Spot(_) => "Spot",
                    Plane::Manual(_) => "Manual",
                }
                .into()
            } else if camera.orbit {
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
            let mut adjust =
                |x, glyph, label: &str, display: String, fraction, [start, end]: [f32; 2]| {
                    let width = paint_badge(&p, theme, pos2(left(x), y), glyph, device, pad, s);
                    p.text(
                        pos2(left(x + 8.) + width, y),
                        Align2::LEFT_CENTER,
                        display,
                        FontId::proportional(15. * s),
                        theme.text_primary(),
                    );
                    let track = Rect::from_min_max(pos2(left(start), y), pos2(left(end), y));
                    slider_track(
                        ui,
                        theme,
                        ui.scope_id().with(label),
                        track,
                        fraction,
                        true,
                        s,
                    )
                };
            let (first, second, tail) = if tools {
                let m = photo.distance();
                let distance = adjust(
                    118.,
                    PromptGlyph::PhotoFov,
                    "Distance",
                    metres(m),
                    Plane::fraction(m),
                    [276., 464.],
                )
                .map(|t| Distance(Plane::metres(t)));
                let stop = APERTURES[focus.stop];
                let last = (APERTURES.len() - 1) as f32;
                let aperture = adjust(
                    488.,
                    PromptGlyph::Tabs,
                    "Aperture",
                    if stop == 0. {
                        "Aperture  Off".into()
                    } else {
                        format!("Aperture  f/{stop}")
                    },
                    focus.stop as f32 / last,
                    [688., 773.],
                )
                .map(|t| Aperture((t * last).round() as usize));
                let mut tail = Rect::from_min_max(pos2(left(788.), top.top()), top.max);
                if device == InputDevice::KeyboardMouse {
                    tail.max.x = left(925.);
                    p.text(
                        pos2(left(1002.), y),
                        Align2::RIGHT_CENTER,
                        "Click a spot",
                        FontId::proportional(14. * s),
                        theme.text_muted(),
                    );
                }
                (distance, aperture, tail)
            } else {
                let mut angle = |x, glyph, label, degrees: f64, [low, high]: [f64; 2]| {
                    // A level replay camera can carry a tiny negative roll.
                    let shown = if degrees.abs() < 0.05 { 0. } else { degrees };
                    adjust(
                        x,
                        glyph,
                        label,
                        format!("{label}  {shown:.1}°"),
                        ((degrees - low) / (high - low)) as f32,
                        [x + 169., x + 245.],
                    )
                    .map(|t| low + (high - low) * f64::from(t))
                };
                let fov = angle(140., PromptGlyph::PhotoFov, "FOV", view.fov, FOV).map(Fov);
                let roll = angle(
                    415.,
                    PromptGlyph::Tabs,
                    "Roll",
                    view.roll.to_degrees(),
                    [-180., 180.],
                )
                .map(|v| Roll(v.to_radians()));
                (
                    fov,
                    roll,
                    Rect::from_min_max(pos2(left(673.), top.top()), top.max),
                )
            };
            let spot = movement.draw(ui, tail);
            p.line_segment(
                [
                    pos2(left(22.), top.bottom()),
                    pos2(left(1002.), top.bottom()),
                ],
                Stroke::new(1., theme.outline()),
            );
            let command = commands.draw(ui, Rect::from_min_max(top.left_bottom(), panel.max));
            if let Some(change) = first.or(second) {
                Photo(change)
            } else if spot != UiCommand::None {
                spot
            } else if let Some(at) = cursor
                && ctx.input(|i| i.pointer.primary_clicked())
            {
                let uv = (at - viewport.min) / viewport.size();
                Photo(Spot([uv.x, uv.y]))
            } else {
                command
            }
        })
        .inner
}

fn metres(m: f64) -> String {
    if m >= FAR {
        "∞".into()
    } else if m >= 1000. {
        format!("{:.2} km", m / 1000.)
    } else if m >= 10. {
        format!("{m:.1} m")
    } else {
        format!("{m:.2} m")
    }
}

fn viewfinder(ctx: &egui::Context, theme: &UiTheme, screen: Rect, spot: Option<[f32; 2]>, s: f32) {
    let p = ctx.layer_painter(egui::LayerId::background());
    let center = screen.center();
    let spot = spot.map(|[u, v]| screen.min + screen.size() * vec2(u, v));
    for ink in [
        Stroke::new(3.5 * s, Color32::from_black_alpha(145)),
        Stroke::new(1.7 * s, theme.accent()),
    ] {
        for (x, y) in [(1., 1.), (-1., 1.), (-1., -1.), (1., -1.)] {
            let axis = if x == y { vec2(x, 0.) } else { vec2(0., y) };
            if spot.is_none_or(|at| at.distance(center) > 30. * s) {
                p.line_segment([center + axis * (3. * s), center + axis * (8. * s)], ink);
            }
            if let Some(at) = spot {
                let corner = at + vec2(x, y) * (13. * s);
                p.line_segment([corner, corner - vec2(x, 0.) * (7. * s)], ink);
                p.line_segment([corner, corner - vec2(0., y) * (7. * s)], ink);
            }
        }
    }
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
    game.settings.ui.reduced_motion = true;
    game.settings.ui.ui_size = crate::settings::UiSize::Large;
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
    click(&mut game, "Tilt 50");
    assert_eq!(game.photo.as_ref().unwrap().lens, LensChoice::Tilt);
    click(&mut game, "Orbit skier");
    click(&mut game, "Grid");
    click(&mut game, "Focus");
    assert!(game.view().shot.focus.peaking);
    let spot = click_at(&ctx, &mut game, size, pos2(240., 135.));
    assert_eq!(spot, UiCommand::Photo(Command::Spot([0.25; 2])));
    game.apply_command(spot);
    click(&mut game, "Focus center");
    assert_eq!(game.photo.as_ref().unwrap().focus.pick, Some([0.5; 2]));
    click(&mut game, "Peaking on");
    assert!(!game.view().shot.focus.peaking);
    click(&mut game, "Auto focus");
    assert!(game.photo.as_ref().unwrap().focus.pick.is_none());
    click(&mut game, "Camera");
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
    let start = game.replay.player.as_ref().unwrap().clip().start_time();
    game.apply_command(UiCommand::ReplayScrub(start + 0.375));
    click(&mut game, "Photo");
    assert!(game.photo.is_some());
    let (lines, _) = painted(&ctx, &mut game, size, vec![]);
    assert!(lines.iter().any(|(s, _)| s == "0.375 s"));
    click(&mut game, "Back to replay");
    assert_eq!(game.screen, Screen::Replay);
    let player = game.replay.player.as_ref().unwrap();
    assert!(player.is_paused());
    assert_eq!(player.replay_time(), start + 0.375);
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn focus_tools_fit_the_large_hud_and_leave_the_center_clear() {
    let mut game = GameSession::new_sync(Default::default(), false).unwrap();
    game.settings.ui.ui_size = crate::settings::UiSize::Large;
    game.apply_command(UiCommand::DropTestHill);
    game.apply_command(UiCommand::Pause);
    game.apply_command(UiCommand::Photo(Command::Open));
    game.apply_command(UiCommand::Photo(Command::FocusTools));
    game.apply_command(UiCommand::Photo(Command::Distance(999.9)));
    game.apply_command(UiCommand::Photo(Command::Aperture(0)));
    for size in [
        vec2(640., 360.),
        vec2(960., 540.),
        vec2(1280., 720.),
        vec2(1920., 450.),
    ] {
        for device in [InputDevice::KeyboardMouse, InputDevice::Gamepad] {
            let ctx = egui::Context::default();
            let mut paint = || {
                painted_by(&ctx, &mut game, size, vec![], |ctx, theme, game, s| {
                    draw(ctx, theme, game, device, s)
                })
            };
            paint();
            let (lines, _) = paint();
            assert!(lines.iter().any(|(t, _)| t == "999.9 m"));
            assert!(lines.iter().any(|(t, _)| t == "Aperture  f/1.4"));
            let labels: Vec<_> = lines.iter().filter(|(t, _)| t.len() > 3).collect();
            for (i, (name, rect)) in labels.iter().enumerate() {
                assert!(Rect::from_min_size(Pos2::ZERO, size).contains_rect(*rect));
                assert!(rect.top() > size.y * 0.7);
                for (other, next) in &labels[..i] {
                    assert!(
                        !rect.intersects(*next),
                        "{name} overlaps {other} at {size:?}"
                    );
                }
            }
        }
    }
}
