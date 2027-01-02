//! In-run navigation on the place chooser's 3D model. Previewing a
//! different route never changes the live run.
use super::*;
use crate::game::{
    map::{MountainMap, Target},
    places::LineKind,
};
use crate::ui::relief::{Projection, Relief};
use egui::Painter;
use glam::DVec2;

mod ink;
mod near;
mod park;
mod trails;
pub(super) use near::draw as minimap;
mod key;
mod relief;
pub(crate) use relief::Charts;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use relief::prepare_chart;
mod stretch;
use stretch::steepest;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

/// Wheel and pinch keep the ground under the pointer steady. Dragging at
/// full extent moves the cursor. At higher magnification it pans the sheet.
fn pointer(
    ctx: &egui::Context,
    room: Rect,
    map: &mut MountainMap,
    model: &Relief,
    view: &Projection,
) -> UiCommand {
    ctx.input(|i| {
        let Some(p) = i.pointer.interact_pos().filter(|&p| room.contains(p)) else {
            return UiCommand::None;
        };
        let steps = (f64::from(i.smooth_scroll_delta.y) / 180. + f64::from(i.zoom_delta()).log2())
            .clamp(-1., 1.);
        if steps == 0.
            && !i.pointer.primary_down()
            && !i.pointer.primary_clicked()
            && !i.pointer.secondary_clicked()
        {
            return UiCommand::None;
        }
        let pointed = view.point(p);
        let point = pointed.clamp(DVec2::ZERO, map.size);
        let inside = point.distance_squared(pointed) < 0.01;
        if steps != 0. && inside {
            map.cursor = point;
            map.magnify(steps);
            let zoomed = Projection::fit(room, model, map.centre, map.zoom, map.turn);
            let anchor = zoomed.at(point) + (room.center() - p);
            map.centre = zoomed.point(anchor).clamp(DVec2::ZERO, map.size);
        } else if i.pointer.primary_down()
            && i.pointer.is_decidedly_dragging()
            && i.pointer
                .press_origin()
                .is_some_and(|pos| room.contains(pos))
        {
            if map.zoom <= 1. {
                map.point(point);
            } else {
                map.point(view.point(room.center() - i.pointer.delta()));
            }
        } else if inside && i.pointer.primary_clicked() {
            map.cursor = point;
            if i.pointer
                .button_double_clicked(egui::PointerButton::Primary)
            {
                map.magnify(1.);
            }
        } else if inside && i.pointer.secondary_clicked() {
            map.cursor = point;
            return UiCommand::MapMark;
        }
        UiCommand::None
    })
}

/// An opt-in visual target, also visible at the screen edge when turning away.
/// Never displace the skier's restart pin or draw a line through the world.
pub(super) fn bearing(ctx: &egui::Context, theme: &UiTheme, g: &GameSession, s: f32) {
    let Some(q) = g.map.waypoint else {
        return;
    };
    let v = g.map.terrain(q);
    let pos = DVec3::new(v.x, g.ride.hill.height(v.x, v.y) + 1.4, v.y);
    let here = g.last_snapshot.com;
    let dist = v.distance(DVec2::new(here.x, here.z));
    if dist < 6. {
        return;
    }
    let Some((at, d)) = company::place(
        &g.last_view,
        pos,
        ctx.content_rect(),
        vec2(64., 108.) * s,
        true,
    ) else {
        return;
    };
    let p = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::unique("map_target"),
    ));
    let side = d.rot90();
    let anchor = at - d * 24. * s;
    let text = p.layout_no_wrap(
        g.settings.ui.units.distance_text(dist),
        FontId::proportional(14. * s),
        ink::MARK,
    );
    let rect = Align2::CENTER_CENTER.anchor_size(anchor, text.size());
    let plate = rect.expand2(vec2(9., 5.) * s);
    p.rect_filled(plate, 4., theme.bar_bg());
    p.galley(rect.min, text, ink::MARK);
    let end = anchor
        + d * ((plate.width() * 0.5 * d.x.abs() + plate.height() * 0.5 * d.y.abs()) + 4. * s);
    p.add(Shape::convex_polygon(
        vec![end + d * 9. * s, end - side * 5. * s, end + side * 5. * s],
        ink::MARK,
        Stroke::new(1.1 * s, ink::INK),
    ));
}

pub(super) fn sheet_scale(screen: Rect, scale: f32) -> f32 {
    scale
        .min(screen.width() / 1130.)
        .min(screen.height() / 620.)
}

pub(super) fn draw(
    ctx: &egui::Context,
    theme: &UiTheme,
    game: &mut GameSession,
    device: InputDevice,
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();
    let s = sheet_scale(screen, scale);
    let layer = egui::LayerId::new(egui::Order::Background, egui::Id::unique("ski_map"));
    let p = ctx.layer_painter(layer);
    p.rect_filled(screen, 0., theme.bar_bg().to_opaque());
    let frame = Rect::from_min_max(
        screen.min + vec2(28., 23.) * s,
        screen.max - vec2(28., 84.) * s,
    );
    let list = Rect::from_min_size(frame.min, vec2(285. * s, frame.height()));
    let key = Rect::from_min_max(frame.right_top() - vec2(216. * s, 0.), frame.max);
    let room = Rect::from_min_max(
        list.right_top() + vec2(24. * s, 0.),
        key.left_bottom() - vec2(24. * s, 0.),
    );
    let sheet = relief::sheet(ctx, game);
    let (centre, zoom) = game
        .map
        .ascent
        .map_or((game.map.centre, game.map.zoom), |ride| ride.framing());
    let view = Projection::fit(room, &sheet.model, centre, zoom, game.map.turn);
    let paint = p.with_clip_rect(room);
    paint.rect_filled(room, 0., relief::PAPER);
    view.paint(&paint, sheet.texture.id());
    let mut cmd = if let Some(hit) = ink::paint(&paint, game, &view, s, theme.accent_warm()) {
        hit
    } else if game.confirm.is_none() && game.map.ascent.is_none() {
        pointer(ctx, room, &mut game.map, &sheet.model, &view)
    } else {
        UiCommand::None
    };
    let info = key::Legend {
        p: &p,
        theme,
        game,
        device,
        s,
    };
    let route = info.runs(list);
    if route != UiCommand::None {
        cmd = route;
    }
    let action = info.readings(key, &view);
    if action != UiCommand::None {
        cmd = action;
    }
    if game.confirm.is_some() {
        return UiCommand::None;
    }
    if game.map.ascent.is_some() {
        return action_bar(
            ctx,
            theme,
            device,
            game.pad_style(),
            &[
                (PromptGlyph::Confirm, "Skip ride", UiCommand::Gondola),
                (PromptGlyph::Back, "Cancel", UiCommand::Back),
            ],
            s,
        );
    }
    let mark = if game.map.on_mark() {
        "Remove"
    } else if game.map.waypoint.is_some() {
        "Move mark"
    } else {
        "Mark"
    };
    let centre = if game.map.zoom <= 1. && !game.map.from_title {
        "Find me"
    } else {
        "Fit map"
    };
    let mut actions = vec![
        (PromptGlyph::Fly, "Pan", UiCommand::None),
        (PromptGlyph::MapTurn, "Rotate", UiCommand::None),
        (PromptGlyph::Zoom, "Zoom", UiCommand::None),
        (PromptGlyph::PrevShot, centre, UiCommand::MapCentre),
    ];
    if game.choosing_run() {
        let label = match game.map.target {
            Target::Rider(_) => "Drop nearby",
            Target::Lost => "Select run",
            _ => "Drop in",
        };
        let start = match game.map.target {
            Target::Rider(seat) => UiCommand::RideNearby(seat),
            Target::Lost => UiCommand::None,
            _ => UiCommand::MapStart,
        };
        actions.push((PromptGlyph::Confirm, label, start));
    } else {
        actions.push((PromptGlyph::MapMark, mark, UiCommand::MapMark));
    }
    if game.can_set_up_run() {
        actions.push((PromptGlyph::ActionX, "Run setup", UiCommand::GoOverview));
    } else {
        actions.push((PromptGlyph::ActionX, "Replay", UiCommand::EnterReplay));
    }
    if game.expedition.is_none() && !game.map.from_title {
        actions.push((
            PromptGlyph::Camera,
            "Clear tracks",
            UiCommand::Ask(Confirm::ClearTracks),
        ));
    }
    actions.push((PromptGlyph::Back, "Back", UiCommand::Back));
    let bar = action_bar(ctx, theme, device, game.pad_style(), &actions, s);
    if bar != UiCommand::None {
        return bar;
    }
    cmd
}
