//! Device-aware button prompt strip shown on every screen, switching cleanly
//! between gamepad glyphs (Xbox or PlayStation) and keyboard keycaps based on
//! the last-used device.

use crate::settings::SkiControls;
use crate::ui::theme::UiTheme;
use crate::{controls::InputDevice, game::UiCommand};
use egui::{Align2, Color32, FontId, Rect, pos2, vec2};

mod glyphs;
pub use glyphs::paint_badge;

/// Face-button and shoulder/trigger naming style for gamepad prompts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PadStyle {
    #[default]
    Xbox,
    PlayStation,
}

impl PadStyle {
    /// Infers Xbox or PlayStation glyph style from a controller's display name
    /// or product category (e.g. `"DualSense Wireless Controller"`,
    /// `"DualShock 4"`, `"Sony Interactive Entertainment..."`, or a Web Gamepad
    /// ID containing Sony's USB vendor id `054c`).
    pub fn from_controller_name(name: &str) -> Self {
        let lower = name.to_ascii_lowercase();
        if lower.contains("xbox") || lower.contains("microsoft") {
            return Self::Xbox;
        }
        if lower.contains("dualsense")
            || lower.contains("dualshock")
            || lower.contains("playstation")
            || lower.contains("sony")
            || lower.contains("054c")
            || lower.contains("ps5")
            || lower.contains("ps4")
            || lower.contains("ps3")
            || lower.trim() == "wireless controller"
        {
            Self::PlayStation
        } else {
            Self::Xbox
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PromptGlyph {
    /// A paired gesture with no single key equivalent.
    BothTurn,
    BothPop,
    BothStand,
    LeftPivot,
    LeftGrab,
    RightSpin,
    RightFlip,
    Tuck,
    SkiLead,
    Pressure,
    Confirm,
    Back,
    ActionX,
    ActionY,
    HoldRestart,
    TapRestart,
    SetPin,
    Pause,
    Tabs,
    Navigate,
    Horizontal,
    Vertical,
    SettingUp,
    SettingDown,
    Fullscreen,
    Volume,
    PrevOutfit,
    NextOutfit,
    Camera,
    ReplayView,
    ReplayStep,
    PhotoMode,
    PhotoGrid,
    PhotoFine,
    PhotoReset,
    PhotoTools,
    PhotoFov,
    PrevShot,
    NextShot,
    Orbit,
    Fly,
    Zoom,
    Scrub,
    SlowMo,
    FreeOrbit,
    #[cfg(not(target_arch = "wasm32"))]
    Feedback,
    Turn,
    Switch,
    MountainMap,
    MapRuns,
    MapSkier,
    MapStart,
    MapTurn,
    Gondola,
    Spin,
    Flip,
    Grab,
    Pop,
    Shift,
    Go,
    Slow,
    Stand,
    Look,
    LookBehind,
}

impl PromptGlyph {
    /// Only remap live skiing. Replay, the map and the wardrobe own the
    /// same buttons while open, and keyboard prompts never move.
    pub fn skiing(self, layout: SkiControls, device: InputDevice) -> Self {
        if layout == SkiControls::Classic || device != InputDevice::Gamepad {
            return self;
        }
        match (layout, self) {
            (SkiControls::TriggerTurns, Self::Turn) => Self::Pressure,
            (SkiControls::TwoFeet, Self::Turn) => Self::BothTurn,
            (_, Self::Camera) => Self::ReplayView,
            (SkiControls::TriggerTurns, Self::Go) => Self::Confirm,
            (SkiControls::Carve, Self::Pressure) => Self::Slow,
            (SkiControls::TriggerTurns | SkiControls::Carve, Self::Slow) => Self::NextShot,
            (SkiControls::TriggerTurns, Self::Shift) => Self::LeftPivot,
            (SkiControls::TriggerTurns, Self::Spin) => Self::RightSpin,
            (SkiControls::TriggerTurns, Self::Flip) => Self::RightFlip,
            (SkiControls::TriggerTurns, Self::Grab) => Self::LeftGrab,
            (SkiControls::TwoFeet, Self::Pop) => Self::BothPop,
            (SkiControls::TwoFeet, Self::Stand) => Self::BothStand,
            _ => self,
        }
    }
}
fn bar_painter(ctx: &egui::Context) -> egui::Painter {
    ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("firn_prompt_bar"),
    ))
}

/// The title already has a shaded margin. Keep its two hints there.
pub fn paint_title_prompts(
    ctx: &egui::Context,
    theme: &UiTheme,
    device: InputDevice,
    pad_style: PadStyle,
    items: &[(PromptGlyph, &str)],
    left: f32,
    scale: f32,
) {
    let screen = ctx.content_rect();
    let mut x = left;
    let y = screen.bottom() - 38. * scale;
    let painter = bar_painter(ctx);
    for &(glyph, text) in items {
        x += paint_badge(&painter, theme, pos2(x, y), glyph, device, pad_style, scale) + 8. * scale;
        let r = painter.text(
            pos2(x, y),
            Align2::LEFT_CENTER,
            text,
            FontId::proportional(14. * scale),
            theme.text_muted(),
        );
        x = r.right() + 24. * scale;
    }
}

/// Paint the active input device's controls.
pub fn paint_prompt_bar(
    ctx: &egui::Context,
    theme: &UiTheme,
    device: InputDevice,
    pad_style: PadStyle,
    items: &[(PromptGlyph, &str)],
    scale: f32,
) {
    let painter = bar_painter(ctx);
    let screen = ctx.content_rect();
    paint_strip(
        &painter,
        screen,
        theme,
        theme.bar_bg(),
        device,
        pad_style,
        items,
        scale,
    );
}

/// Paints a dialog's own prompts, hiding the strip of the screen behind it.
pub fn paint_prompt_bar_over(
    painter: &egui::Painter,
    screen: Rect,
    theme: &UiTheme,
    device: InputDevice,
    pad_style: PadStyle,
    items: &[(PromptGlyph, &str)],
    scale: f32,
) {
    let fill = theme.bar_bg().to_opaque();
    paint_strip(
        painter, screen, theme, fill, device, pad_style, items, scale,
    );
}

fn paint_strip(
    painter: &egui::Painter,
    screen: Rect,
    theme: &UiTheme,
    fill: Color32,
    device: InputDevice,
    pad_style: PadStyle,
    items: &[(PromptGlyph, &str)],
    scale: f32,
) {
    // Measure the whole strip so the final action (often Back) survives
    // narrow windows, large UI and longer device-specific key names.
    let inset = 22. * scale;
    let total: f32 = items
        .iter()
        .map(|&(glyph, label)| {
            let badge = glyph.width(device, pad_style, scale);
            let text = painter.layout_no_wrap(
                label.to_owned(),
                FontId::proportional(14. * scale),
                theme.text_primary(),
            );
            badge + text.size().x + 30. * scale
        })
        .sum();
    let s = scale * ((screen.width() - inset * 2.) / total.max(1.)).clamp(0.1, 1.);
    let cy = screen.bottom() - 26. * scale;
    let width = total * s / scale;
    let bar = Rect::from_center_size(
        pos2(screen.center().x, cy),
        vec2(width + 8. * s, 38. * scale),
    );
    painter.rect_filled(bar, 7., fill);
    let mut x = bar.left() + 15. * s;
    for &(glyph, label) in items {
        let key_w = paint_badge(painter, theme, pos2(x, cy), glyph, device, pad_style, s);
        x += key_w + 8. * s;
        let text = painter.text(
            pos2(x, cy),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(14. * s),
            theme.text_primary(),
        );
        x = text.right() + 22. * s;
    }
}

/// A row of shortcuts is also a set of pointer targets. Directional hints
/// have no click action. Every command goes through the same session handler.
pub fn action_bar(
    ctx: &egui::Context,
    theme: &UiTheme,
    device: InputDevice,
    style: PadStyle,
    items: &[(PromptGlyph, &str, UiCommand)],
    scale: f32,
) -> UiCommand {
    let screen = ctx.content_rect();
    let actions = ActionRow::new(ctx, theme, device, style, items, scale);
    let area = Rect::from_center_size(
        pos2(screen.center().x, screen.bottom() - 42. * scale),
        vec2(
            actions.desired.min(screen.width() - 32. * scale),
            52. * scale,
        ),
    );
    egui::Area::new(egui::Id::unique("scene_actions"))
        .order(egui::Order::Foreground)
        .fade_in(false)
        .fixed_pos(area.min)
        .default_size(area.size())
        .show(ctx, |ui| {
            ui.set_min_size(area.size());
            ui.painter().rect_filled(area, 8., theme.bar_bg());
            actions.draw(ui, area)
        })
        .inner
}

/// A row may also share a panel with a timeline. Measuring the same glyphs
/// and text that will be painted keeps pointer targets on their labels.
pub(super) struct ActionRow<'a> {
    theme: &'a UiTheme,
    device: InputDevice,
    style: PadStyle,
    items: &'a [(PromptGlyph, &'a str, UiCommand)],
    scale: f32,
    widths: Vec<f32>,
    pub(super) desired: f32,
}

impl<'a> ActionRow<'a> {
    pub(super) fn new(
        ctx: &egui::Context,
        theme: &'a UiTheme,
        device: InputDevice,
        style: PadStyle,
        items: &'a [(PromptGlyph, &'a str, UiCommand)],
        scale: f32,
    ) -> Self {
        let painter = bar_painter(ctx);
        let widths: Vec<_> = items
            .iter()
            .map(|&(key, label, _)| {
                let text = painter.layout_no_wrap(
                    label.to_owned(),
                    FontId::proportional(16. * scale),
                    theme.text_primary(),
                );
                key.width(device, style, scale) + text.size().x + 40. * scale
            })
            .collect();
        let desired = widths.iter().sum::<f32>() + 12. * scale;
        Self {
            theme,
            device,
            style,
            items,
            scale,
            widths,
            desired,
        }
    }

    pub(super) fn draw(self, ui: &mut egui::Ui, area: Rect) -> UiCommand {
        let theme = self.theme;
        let ratio = (area.width() / self.desired).clamp(0., 1.);
        let s = self.scale * ratio;
        let gap = (area.width() - self.desired).max(0.) / self.items.len().max(1) as f32;
        let mut command = UiCommand::None;
        let mut x = area.left() + 6. * s;
        for ((glyph, label, action), width) in self.items.iter().zip(self.widths) {
            let row = Rect::from_min_size(
                pos2(x, area.top()),
                vec2(width * ratio + gap, area.height()),
            );
            let clickable = *action != UiCommand::None;
            if clickable {
                let hit = ui
                    .interact(row, ui.scope_id().with(label), egui::Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if hit.hovered() {
                    ui.painter().rect_filled(
                        row.shrink2(vec2(0., 5.) * self.scale),
                        5.,
                        theme.panel_hi(),
                    );
                }
                if hit.clicked() {
                    command = action.clone();
                }
            }
            let at = row.left_center() + vec2(16. * s + gap * 0.5, 0.);
            let badge = paint_badge(ui.painter(), theme, at, *glyph, self.device, self.style, s);
            ui.painter().text(
                at + vec2(badge + 8. * s, 0.),
                Align2::LEFT_CENTER,
                label,
                FontId::proportional(16. * s),
                if clickable {
                    theme.text_primary()
                } else {
                    theme.text_muted()
                },
            );
            x = row.right();
        }
        command
    }
}
