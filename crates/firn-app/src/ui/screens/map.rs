//! The in-run map. Coordinates stay north-up, even for radial volcano
//! descents. A selected route is a preview and cannot change the live run.
use super::*;
use crate::game::{map::MountainMap, places::LineKind};
use egui::Painter;
use glam::DVec2;

mod ink;
mod key;
mod relief;

struct Projection {
    image: Rect,
    centre: DVec2,
    px: f32,
}

impl Projection {
    fn fit(room: Rect, map: &MountainMap) -> Self {
        let dims = map.size.as_vec2();
        let px = (room.width() / dims.x).min(room.height() / dims.y) * map.zoom as f32;
        let window = DVec2::new(room.width().into(), room.height().into()) / f64::from(px);
        let half = 0.5 * window.min(map.size);
        let centre = map.centre.clamp(half, map.size - half);
        let origin = room.center() - vec2(centre.x as f32, centre.y as f32) * px;
        let image = Rect::from_min_size(origin, vec2(dims.x, dims.y) * px);
        Self { image, centre, px }
    }

    fn at(&self, p: DVec2) -> Pos2 {
        self.image.min + vec2(p.x as f32, p.y as f32) * self.px
    }

    fn offset(&self, p: egui::Vec2) -> DVec2 {
        DVec2::new(p.x.into(), p.y.into()) / f64::from(self.px)
    }

    fn point(&self, p: Pos2) -> DVec2 {
        self.offset(p - self.image.min)
    }
}

/// Wheel and pinch keep the ground under the pointer steady. Dragging at
/// full extent moves the cursor. At higher magnification it pans the sheet.
fn pointer(ctx: &egui::Context, room: Rect, map: &mut MountainMap) -> UiCommand {
    let view = Projection::fit(room, map);
    ctx.input(|i| {
        let Some(p) = i.pointer.interact_pos().filter(|&p| room.contains(p)) else {
            return UiCommand::None;
        };
        let point = view.point(p).clamp(DVec2::ZERO, map.size);
        let steps = (f64::from(i.smooth_scroll_delta.y) / 180. + f64::from(i.zoom_delta()).log2())
            .clamp(-1., 1.);
        if steps != 0. && view.image.contains(p) {
            let before = map.zoom;
            map.magnify(steps);
            map.centre = point + (view.centre - point) * (before / map.zoom);
            map.cursor = point;
        } else if i.pointer.primary_down()
            && i.pointer.is_decidedly_dragging()
            && i.pointer
                .press_origin()
                .is_some_and(|pos| room.contains(pos))
        {
            if map.zoom <= 1. {
                map.point(point);
            } else {
                map.point(view.centre - view.offset(i.pointer.delta()));
            }
        } else if view.image.contains(p) && i.pointer.primary_clicked() {
            map.cursor = point;
            if i.pointer
                .button_double_clicked(egui::PointerButton::Primary)
            {
                map.magnify(1.);
            }
        } else if view.image.contains(p) && i.pointer.secondary_clicked() {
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
        g.settings.units.distance_text(dist),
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
    let view = Projection::fit(room, &game.map);
    let sheet = relief::texture(ctx, game);
    let visible = room.intersect(view.image);
    let paint = p.with_clip_rect(visible);
    paint.image(
        sheet.id(),
        view.image,
        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
        Color32::WHITE,
    );
    let mut cmd = if let Some(i) = ink::paint(&paint, game, &view, s) {
        UiCommand::MapRun(i)
    } else if game.confirm.is_none() && game.map.ascent.is_none() {
        pointer(ctx, room, &mut game.map)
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
    if let Some(index) = info.runs(list) {
        cmd = UiCommand::MapRun(index);
    }
    info.readings(key, &view);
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
    let centre = if game.map.zoom <= 1. {
        "Find me"
    } else {
        "Fit map"
    };
    let mut actions = vec![
        (PromptGlyph::Fly, "Pan", UiCommand::None),
        (PromptGlyph::Zoom, "Zoom", UiCommand::None),
        (PromptGlyph::PrevShot, centre, UiCommand::MapCentre),
        (PromptGlyph::Confirm, mark, UiCommand::MapMark),
        (PromptGlyph::ActionY, "Overlay", UiCommand::CycleOverlay),
        (PromptGlyph::ActionX, "Replay", UiCommand::EnterReplay),
    ];
    if game.expedition.is_none() {
        actions.push((
            PromptGlyph::Camera,
            "Clear tracks",
            UiCommand::Ask(Confirm::ClearTracks),
        ));
    }
    let label;
    if let Some(lift) = game.nearby_lift() {
        let stop = lift
            .change_at(game)
            .unwrap_or(&game.mapped_place().lines[lift.drop].0);
        label = format!("Lift to {stop}");
        actions.push((PromptGlyph::Gondola, &label, UiCommand::Gondola));
    }
    actions.push((PromptGlyph::Back, "Back", UiCommand::Back));
    let bar = action_bar(ctx, theme, device, game.pad_style(), &actions, s);
    if bar != UiCommand::None {
        return bar;
    }
    cmd
}
