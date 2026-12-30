//! Keep live technique in the corner and the landed trick below the skis.
//! Only a time-critical release belongs near the skier's sightline.
use super::*;
use crate::game::hints::{Cue, ease};
use crate::ui::prompts::paint_badge;

mod landing;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

/// A mouse look can momentarily own the camera while the pad still
/// controls the skis. A key press or a disconnect takes effect at once.
fn prompt_device(ctx: &egui::Context, game: &GameSession, device: InputDevice) -> InputDevice {
    let id = egui::Id::unique("ski_technique_device");
    if device == InputDevice::KeyboardMouse
        && game.controller_name().is_some()
        && ctx.input(|i| {
            (i.pointer.any_down()
                || i.events.iter().any(|e| {
                    matches!(e, egui::Event::PointerMoved(_) | egui::Event::MouseMoved(_))
                }))
                && !i.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key { pressed: true, .. } | egui::Event::Text(_)
                    )
                })
        })
        && ctx.data(|data| data.get_temp::<InputDevice>(id)) == Some(InputDevice::Gamepad)
    {
        return InputDevice::Gamepad;
    }
    ctx.data_mut(|data| data.insert_temp(id, device));
    device
}

fn controls(
    cue: Cue,
    device: InputDevice,
    layout: crate::settings::SkiControls,
) -> &'static [(PromptGlyph, &'static str)] {
    use PromptGlyph::*;
    match cue {
        Cue::Start
            if device == InputDevice::Gamepad && layout == crate::settings::SkiControls::Carve =>
        {
            &[
                (Turn, "Turn"),
                (Pressure, "Carve"),
                (Go, "Go"),
                (Slow, "Brake"),
            ]
        }
        Cue::Start
            if device == InputDevice::Gamepad
                && layout == crate::settings::SkiControls::TriggerTurns =>
        {
            &[
                (Turn, "Turn"),
                (Go, "Push"),
                (Tuck, "Tuck"),
                (Slow, "Brake"),
            ]
        }
        Cue::Start => &[(Turn, "Turn"), (Go, "Go"), (Slow, "Brake")],
        Cue::Push => &[(Go, "Push off")],
        Cue::Pin => &[(HoldRestart, "Hold to return")],
        Cue::Forward => &[(Switch, "Face forward")],
        Cue::Air => &[(Spin, "Spin"), (Flip, "Flip"), (Grab, "Grab")],
        Cue::Grab => &[(Grab, "Grab")],
        Cue::Rail if device == InputDevice::KeyboardMouse => {
            &[(Turn, "Tap to turn"), (Pop, "Hold, release to pop off")]
        }
        Cue::Rail => &[(Turn, "Tap to turn"), (Pop, "Pop off")],
        Cue::Lift(_) => &[], // The clickable boarding cue owns the corner.
        Cue::Pop if device == InputDevice::KeyboardMouse => &[(Pop, "Release to pop")],
        Cue::Pop => &[(Stand, "Flick up to pop")],
        Cue::Runout => &[(HoldRestart, "Hold for another run"), (Pause, "Pause")],
    }
}

struct ResultLine {
    name: String,
    detail: String,
    ink: Color32,
    opacity: f32,
}

fn live_result(game: &GameSession, theme: &UiTheme) -> Option<ResultLine> {
    if game.settings.hud == HudMode::Off {
        return None;
    }
    let snap = &game.last_snapshot;
    let air = &game.hints.flight;
    let [spin, flip] = air.turned;
    let over = flip.abs() > TURNED_OVER;
    if (air.on && (spin.abs() > 0.5 || over)) || air.grab.is_some() {
        let name = if over && flip.abs() > spin.abs() {
            if flip < 0. {
                "Backflip".into()
            } else {
                "Frontflip".into()
            }
        } else if spin.abs() > 0.5 {
            let degrees = (spin.to_degrees().abs() / 15.).floor() * 15.;
            format!("{degrees:.0}°")
        } else {
            "Air".into()
        };
        let detail = if game.lets_go_now() && !game.says_let_go() {
            "Let go".to_owned()
        } else {
            air.grab
                .map_or_else(String::new, |g| landing::title(g.name()))
        };
        return Some(ResultLine {
            name,
            detail,
            ink: theme.accent(),
            opacity: 1.,
        });
    }
    if let Some(slide) = game.slide
        && slide.metres > 0.1
    {
        let name = slide
            .rail
            .and_then(|i| game.ride.hill.rails().get(i))
            .map_or("Rail", |r| r.plan.name.as_str())
            .to_owned();
        let (label, opacity) = match slide.exit {
            Some((exit, at)) => {
                let word = match exit {
                    Exit::Pop => "Pop out",
                    Exit::Side => "Step off",
                    Exit::End => "Ride off",
                    Exit::Lost => "Slip",
                };
                (word, ease(((1.15 - (snap.time - at)) / 0.3) as f32))
            }
            None if snap.grind.yaw.sin().abs() > 0.68 => ("Slide", 1.),
            None => ("50-50", 1.),
        };
        let (length, unit) = game.settings.units.height(slide.metres);
        let detail = format!("{label}   {length:.1} {unit}");
        return Some(ResultLine {
            name,
            detail,
            ink: theme.accent(),
            opacity,
        });
    }
    None
}

pub(super) fn draw(
    p: &egui::Painter,
    theme: &UiTheme,
    game: &GameSession,
    device: InputDevice,
    scale: f32,
) {
    let device = prompt_device(p.ctx(), game, device);
    let screen = p.clip_rect();
    if game.settings.button_hints && game.hints.release > 0. {
        let mut p = p.clone();
        p.set_opacity(ease(game.hints.release));
        let text = p.layout_no_wrap(
            "Let go to land".to_owned(),
            FontId::proportional(18. * scale),
            theme.text_primary(),
        );
        let at = pos2(screen.center().x, screen.top() + screen.height() * 0.26);
        let r = Rect::from_center_size(at, text.size() + vec2(55., 14.) * scale);
        p.rect_filled(r, r.height() / 2., theme.bar_bg());
        p.galley(at - text.size() * 0.5, text, theme.text_primary());
        for side in [-1., 1.] {
            let c = at + vec2(side * (r.width() / 2. - 12. * scale), 0.);
            p.add(Shape::line(
                vec![
                    c - vec2(side * 4., 5.) * scale,
                    c,
                    c - vec2(side * 4., -5.) * scale,
                ],
                Stroke::new(1.8 * scale, theme.accent()),
            ));
        }
    }

    let result = live_result(game, theme);
    let landing = game.trick_note.filter(|_| {
        game.settings.hud != HudMode::Off
            && game.last_snapshot.mode == SkierMode::Skiing
            && result.is_none()
    });
    let hint = game.hints.cue.filter(|&cue| match cue {
        Cue::Pin => game.ride.pin().is_some(),
        Cue::Runout => true,
        _ => game.settings.button_hints,
    });
    if result.is_none() && hint.is_none() && landing.is_none() {
        return;
    }
    let hands = game.pad_style();
    let items = match hint {
        None => &[][..],
        Some(Cue::Pin) if !game.settings.button_hints => &[],
        Some(cue) => controls(cue, device, game.settings.ski_controls),
    };
    let opacity = if hint.is_some() {
        ease(game.hints.opacity)
    } else {
        0.
    };
    let origin = screen.right_bottom();
    let mut content = Vec::with_capacity(items.len());
    let mut w = 0.;
    for &(glyph, label) in items.iter().rev() {
        let glyph = glyph.skiing(game.settings.ski_controls, device);
        let text = p.layout_no_wrap(
            label.into(),
            FontId::proportional(16. * scale),
            theme.text_primary(),
        );
        w += if w > 0. { 22. * scale } else { 0. };
        let offset = w + text.size().x;
        w = offset + 8. * scale + glyph.width(device, hands, scale);
        content.push((glyph, text, offset, w));
    }
    let pin = (hint == Some(Cue::Pin)).then(|| {
        let label = p.layout_no_wrap(
            "Pin set".into(),
            FontId::proportional(16. * scale),
            theme.accent_warm(),
        );
        if w > 0. {
            w += 22. * scale;
        }
        w += label.size().x + 20. * scale;
        (w, label)
    });
    let note = result.map(|r| {
        let name = p.layout_no_wrap(
            r.name,
            FontId::proportional(23. * scale),
            theme.text_primary(),
        );
        let detail = p.layout_no_wrap(r.detail, FontId::proportional(16. * scale), r.ink);
        (name, detail, r.opacity * ease(game.hints.feature))
    });
    if let Some(grade) = landing {
        landing::draw(p, theme, grade, game.hints.feature, w, scale);
    }

    if note.is_none() && hint.is_none() {
        return;
    }
    corner::on_snow(p, scale, || {
        let right = origin - vec2(29., 33.) * scale;
        if let Some((name, detail, alpha)) = note {
            let mut ink = p.clone();
            ink.set_opacity(alpha);
            let at = right - vec2(0., 32.) * scale;
            let gap = if detail.text().is_empty() {
                0.
            } else {
                14. * scale
            };
            let x = detail.size().x;
            ink.galley(at - vec2(x, detail.size().y * 0.5), detail, Color32::WHITE);
            ink.galley(
                at - vec2(x + gap + name.size().x, name.size().y * 0.5 + 2. * scale),
                name,
                Color32::WHITE,
            );
        }
        let mut ink = p.clone();
        ink.set_opacity(opacity);
        if let Some((width, label)) = pin {
            let c = right - vec2(width, 0.);
            let warm = theme.accent_warm();
            let flag = |x, y| c + vec2(x, y) * scale;
            ink.line_segment(
                [flag(1., -8.), flag(1., 8.)],
                Stroke::new(1.6 * scale, warm),
            );
            ink.add(Shape::convex_polygon(
                vec![flag(1., -8.), flag(12., -4.), flag(1., 0.)],
                warm,
                Stroke::NONE,
            ));
            ink.galley(c + vec2(20. * scale, -label.size().y * 0.5), label, warm);
        }
        for (glyph, text, offset, width) in content {
            let left = right - vec2(width, 0.);
            paint_badge(&ink, theme, left, glyph, device, hands, scale);
            ink.galley(
                right - vec2(offset, text.size().y * 0.5),
                text,
                Color32::WHITE,
            );
        }
    });
}
