//! Keep the centre clear as a station comes into reach. Use the same corner
//! and run-clock fade as coaching, with direct actions for a pointer.
use super::*;
use crate::{game::hints::ease, ui::prompts::ActionRow};

pub(super) fn draw(
    ctx: &egui::Context,
    theme: &UiTheme,
    game: &GameSession,
    device: InputDevice,
    s: f32,
    drop: usize,
) -> UiCommand {
    if !game.settings.ui.button_hints {
        return UiCommand::None;
    }
    let name = &game.mapped_place().lines[drop].0;
    let park = game
        .ride
        .hill
        .world()
        .is_some_and(|w| w.mountain().drops.get(drop).is_some_and(|d| d.freestyle));
    let label = if park {
        format!("Chairlift to {name}")
    } else {
        format!("Gondola to {name}")
    };
    let items = [
        (PromptGlyph::Gondola, label.as_str(), UiCommand::Gondola),
        (PromptGlyph::MountainMap, "Map", UiCommand::EnterMountainMap),
        (PromptGlyph::Pause, "Pause", UiCommand::Pause),
    ];
    let actions = ActionRow::new(ctx, theme, device, game.pad_style(), &items, s);
    let screen = ctx.content_rect();
    let w = actions.desired.min(screen.width() - 302. * s);
    let end = screen.right_bottom();
    let area = Rect::from_min_size(end - vec2(w, 52. * s), vec2(w, 46. * s));
    let available = game.nearby_lift().is_some_and(|lift| lift.drop == drop);
    egui::Area::new(egui::Id::unique("lift_actions"))
        .order(egui::Order::Foreground)
        .fade_in(false)
        .fixed_pos(area.min)
        .default_size(area.size())
        .show(ctx, |ui| {
            ui.set_min_size(area.size());
            ui.set_opacity(ease(game.hints.opacity));
            // A quick pass can leave the apron before the cue fades.
            if !available {
                ui.disable();
            }
            corner::on_snow(&ui.painter().clone(), s, || actions.draw(ui, area))
        })
        .inner
}
