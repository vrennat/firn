//! Device-aware button prompt strip shown on every screen, switching cleanly
//! between gamepad glyphs (Xbox or PlayStation) and keyboard keycaps based on
//! the last-used device.

use crate::settings::SkiControls;
use crate::ui::theme::UiTheme;
use crate::{controls::InputDevice, game::UiCommand};
use egui::{Align2, Color32, FontId, Rect, Shape, Stroke, StrokeKind, pos2, vec2};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PlayStationSymbol {
    Cross,
    Circle,
    Square,
    Triangle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Badge {
    RoundLetter(&'static str, Color32),
    PlayStationFace(PlayStationSymbol, Color32),
    Pill(&'static str),
}

#[derive(Clone, Copy, Debug)]
pub enum PromptGlyph {
    /// A paired gesture with no single key equivalent.
    Sticks(&'static str),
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
    Camera,
    ReplayView,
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
}

impl PromptGlyph {
    /// Only remap live skiing. Replay, the map and the wardrobe own the
    /// same buttons while open, and keyboard prompts never move.
    pub fn skiing(self, layout: SkiControls, device: InputDevice) -> Self {
        if layout == SkiControls::Classic || device != InputDevice::Gamepad {
            return self;
        }
        match (layout, self) {
            (_, Self::Turn) => Self::Sticks("LS + RS"),
            (SkiControls::TwoFeet, Self::Camera) => Self::ReplayView,
            (SkiControls::TwoFeet, Self::Go) => Self::Confirm,
            (SkiControls::TwoFeet, Self::Slow) => Self::NextShot,
            (SkiControls::TwoFeet, Self::Pop) => Self::Sticks("BOTH DOWN, UP"),
            (SkiControls::TwoFeet, Self::Stand) => Self::Sticks("BOTH UP"),
            _ => self,
        }
    }

    fn badge(self, device: InputDevice, style: PadStyle) -> Badge {
        if device == InputDevice::Gamepad
            && let Some(shared) = match self {
                Self::Sticks(label) => Some(label),
                Self::Navigate => Some("D-PAD"),
                Self::MapRuns => Some("D-PAD UP / DOWN"),
                Self::Gondola => Some("D-PAD RIGHT"),
                Self::ReplayView => Some("D-PAD UP"),
                Self::Orbit => Some("RS"),
                Self::Fly => Some("LS"),
                Self::Scrub => Some("LS"),
                Self::Switch => Some("D-PAD DOWN"),
                Self::Turn | Self::Spin => Some("LS LEFT / RIGHT"),
                Self::Flip => Some("LS DOWN / UP"),
                Self::Grab => Some("RS ANY WAY"),
                Self::Pop => Some("RS DOWN, UP"),
                Self::Shift => Some("RS LEFT / RIGHT"),
                Self::Stand => Some("RS UP"),
                _ => None,
            }
        {
            return Badge::Pill(shared);
        }
        match (device, style) {
            (InputDevice::Gamepad, PadStyle::Xbox) => match self {
                Self::Confirm => Badge::RoundLetter("A", Color32::from_rgb(56, 214, 142)),
                Self::Back => Badge::RoundLetter("B", Color32::from_rgb(246, 92, 96)),
                Self::ActionX | Self::HoldRestart | Self::TapRestart | Self::SlowMo => {
                    Badge::RoundLetter("X", Color32::from_rgb(76, 168, 255))
                }
                Self::ActionY | Self::SetPin | Self::FreeOrbit => {
                    Badge::RoundLetter("Y", Color32::from_rgb(255, 194, 52))
                }
                Self::Pause => Badge::Pill("START"),
                Self::MountainMap => Badge::Pill("D-PAD LEFT"),
                #[cfg(not(target_arch = "wasm32"))]
                Self::Feedback => Badge::Pill("VIEW"),
                Self::Tabs => Badge::Pill("LB / RB"),
                Self::PrevShot => Badge::Pill("LB"),
                Self::NextShot => Badge::Pill("RB"),
                Self::Camera => Badge::Pill("RB"),
                Self::Zoom | Self::Pressure => Badge::Pill("LT / RT"),
                Self::Go => Badge::Pill("RT"),
                Self::Slow => Badge::Pill("LT"),
                Self::Look => Badge::Pill("LB + RS"),
                _ => unreachable!(),
            },
            (InputDevice::Gamepad, PadStyle::PlayStation) => match self {
                Self::Confirm => Badge::PlayStationFace(
                    PlayStationSymbol::Cross,
                    Color32::from_rgb(122, 184, 255),
                ),
                Self::Back => Badge::PlayStationFace(
                    PlayStationSymbol::Circle,
                    Color32::from_rgb(255, 108, 118),
                ),
                Self::ActionX | Self::HoldRestart | Self::TapRestart | Self::SlowMo => {
                    Badge::PlayStationFace(
                        PlayStationSymbol::Square,
                        Color32::from_rgb(236, 134, 218),
                    )
                }
                Self::ActionY | Self::SetPin | Self::FreeOrbit => Badge::PlayStationFace(
                    PlayStationSymbol::Triangle,
                    Color32::from_rgb(66, 224, 174),
                ),
                Self::Pause => Badge::Pill("OPTIONS"),
                Self::MountainMap => Badge::Pill("TOUCHPAD"),
                #[cfg(not(target_arch = "wasm32"))]
                Self::Feedback => Badge::Pill("CREATE"),
                Self::Tabs => Badge::Pill("L1 / R1"),
                Self::PrevShot => Badge::Pill("L1"),
                Self::NextShot => Badge::Pill("R1"),
                Self::Camera => Badge::Pill("R1"),
                Self::Zoom | Self::Pressure => Badge::Pill("L2 / R2"),
                Self::Go => Badge::Pill("R2"),
                Self::Slow => Badge::Pill("L2"),
                Self::Look => Badge::Pill("L1 + RS"),
                _ => unreachable!(),
            },
            (InputDevice::KeyboardMouse, _) => match self {
                Self::Confirm => Badge::Pill("ENTER"),
                Self::MountainMap => Badge::Pill("M"),
                Self::Back | Self::Pause => Badge::Pill("ESC"),
                Self::ActionX => Badge::Pill("X"),
                Self::HoldRestart => Badge::Pill("HOLD R"),
                Self::TapRestart => Badge::Pill("R"),
                Self::ActionY => Badge::Pill("Y"),
                Self::SetPin => Badge::Pill("P"),
                Self::Tabs => Badge::Pill("Q / E"),
                Self::PrevShot => Badge::Pill("Q"),
                Self::NextShot => Badge::Pill("E"),
                Self::Navigate => Badge::Pill("ARROWS"),
                Self::MapRuns => Badge::Pill("UP / DOWN"),
                Self::Gondola => Badge::Pill("L"),
                Self::Camera | Self::ReplayView => Badge::Pill("C"),
                Self::Orbit => Badge::Pill("ARROWS"),
                Self::Fly => Badge::Pill("WASD"),
                Self::Zoom => Badge::Pill("SPACE / SHIFT"),
                Self::Scrub => Badge::Pill("LEFT / RIGHT"),
                Self::SlowMo => Badge::Pill("T"),
                Self::FreeOrbit => Badge::Pill("O"),
                #[cfg(not(target_arch = "wasm32"))]
                Self::Feedback => Badge::Pill("F"),
                Self::Go => Badge::Pill("W"),
                Self::Slow => Badge::Pill("S / SHIFT"),
                Self::Switch => Badge::Pill("V"),
                Self::Turn | Self::Spin => Badge::Pill("A / D"),
                Self::Flip => Badge::Pill("S / W"),
                Self::Grab => Badge::Pill("ARROWS"),
                Self::Pop => Badge::Pill("SPACE, LET GO"),
                Self::Shift | Self::Sticks(_) | Self::Pressure => Badge::Pill("PAD ONLY"),
                Self::Stand => Badge::Pill("E"),
                Self::Look => Badge::Pill("ARROWS / RIGHT-DRAG"),
            },
        }
    }
}

fn paint_ps_symbol(
    painter: &egui::Painter,
    center: egui::Pos2,
    radius: f32,
    symbol: PlayStationSymbol,
    accent: Color32,
    scale: f32,
) {
    painter.circle_filled(
        center,
        radius,
        Color32::from_rgba_unmultiplied(18, 30, 56, 245),
    );
    painter.circle_stroke(center, radius, Stroke::new(1.3 * scale, accent));
    let stroke = Stroke::new(1.9 * scale, accent);
    match symbol {
        PlayStationSymbol::Cross => {
            let d = radius * 0.43;
            painter.line_segment(
                [
                    pos2(center.x - d, center.y - d),
                    pos2(center.x + d, center.y + d),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(center.x - d, center.y + d),
                    pos2(center.x + d, center.y - d),
                ],
                stroke,
            );
        }
        PlayStationSymbol::Circle => {
            painter.circle_stroke(center, radius * 0.47, stroke);
        }
        PlayStationSymbol::Square => {
            let side = radius * 0.86;
            painter.rect_stroke(
                Rect::from_center_size(center, vec2(side, side)),
                0.0,
                stroke,
                StrokeKind::Middle,
            );
        }
        PlayStationSymbol::Triangle => {
            let top = pos2(center.x, center.y - radius * 0.52);
            let br = pos2(center.x + radius * 0.50, center.y + radius * 0.36);
            let bl = pos2(center.x - radius * 0.50, center.y + radius * 0.36);
            painter.add(Shape::closed_line(vec![top, br, bl], stroke));
        }
    }
}

fn key_text(
    painter: &egui::Painter,
    theme: &UiTheme,
    label: &str,
    scale: f32,
) -> std::sync::Arc<egui::Galley> {
    painter.layout_no_wrap(
        label.to_owned(),
        FontId::proportional(11.5 * scale),
        theme.text_primary(),
    )
}

fn badge_width(
    painter: &egui::Painter,
    theme: &UiTheme,
    glyph: PromptGlyph,
    device: InputDevice,
    style: PadStyle,
    scale: f32,
) -> f32 {
    match glyph.badge(device, style) {
        Badge::Pill(key) => key_text(painter, theme, key, scale).size().x + 14. * scale,
        _ => 22. * scale,
    }
}

/// Paints one keycap or controller button with its left edge at `left`, and
/// returns its width.
pub fn paint_badge(
    painter: &egui::Painter,
    theme: &UiTheme,
    left: egui::Pos2,
    glyph: PromptGlyph,
    device: InputDevice,
    pad_style: PadStyle,
    scale: f32,
) -> f32 {
    let badge = glyph.badge(device, pad_style);
    let key_h = 22.0 * scale;
    let round = |center: egui::Pos2| Rect::from_center_size(center, vec2(key_h, key_h));
    match badge {
        Badge::RoundLetter(key_txt, accent) => {
            let krect = round(pos2(left.x + key_h * 0.5, left.y));
            painter.circle_filled(krect.center(), key_h * 0.5, accent);
            painter.text(
                krect.center(),
                Align2::CENTER_CENTER,
                key_txt,
                FontId::proportional(11.5 * scale),
                theme.text_dark(),
            );
            key_h
        }
        Badge::PlayStationFace(sym, accent) => {
            let krect = round(pos2(left.x + key_h * 0.5, left.y));
            paint_ps_symbol(painter, krect.center(), key_h * 0.5, sym, accent, scale);
            key_h
        }
        Badge::Pill(key_txt) => {
            let galley = key_text(painter, theme, key_txt, scale);
            let key_w = galley.size().x + 14.0 * scale;
            let krect = Rect::from_min_size(left - vec2(0., key_h * 0.5), vec2(key_w, key_h));
            painter.rect(
                krect,
                4.,
                theme.well(),
                Stroke::new(1., theme.outline()),
                StrokeKind::Inside,
            );
            let at = krect.center() - galley.size() * 0.5;
            painter.galley(at, galley, Color32::WHITE);
            key_w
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
    paint_prompt_bar_with_opacity(ctx, theme, device, pad_style, items, scale, 1.);
}

pub(super) fn paint_prompt_bar_with_opacity(
    ctx: &egui::Context,
    theme: &UiTheme,
    device: InputDevice,
    pad_style: PadStyle,
    items: &[(PromptGlyph, &str)],
    scale: f32,
    opacity: f32,
) {
    let mut painter = bar_painter(ctx);
    painter.set_opacity(opacity);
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
            let badge = badge_width(painter, theme, glyph, device, pad_style, scale);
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
    let painter = bar_painter(ctx);
    let widths: Vec<_> = items
        .iter()
        .map(|&(key, label, _)| {
            let text = painter.layout_no_wrap(
                label.to_owned(),
                FontId::proportional(16. * scale),
                theme.text_primary(),
            );
            badge_width(&painter, theme, key, device, style, scale) + text.size().x + 40. * scale
        })
        .collect();
    let desired = widths.iter().sum::<f32>() + 12. * scale;
    let ratio = ((screen.width() - 32. * scale) / desired).min(1.);
    let s = scale * ratio;
    let area = Rect::from_center_size(
        pos2(screen.center().x, screen.bottom() - 42. * scale),
        vec2(desired * ratio, 52. * scale),
    );
    let mut command = UiCommand::None;
    egui::Area::new(egui::Id::unique("scene_actions"))
        .order(egui::Order::Foreground)
        .fade_in(false)
        .fixed_pos(area.min)
        .default_size(area.size())
        .show(ctx, |ui| {
            ui.set_min_size(area.size());
            ui.painter().rect_filled(area, 8., theme.bar_bg());
            let mut x = area.left() + 6. * s;
            for ((glyph, label, action), width) in items.iter().zip(widths) {
                let row =
                    Rect::from_min_size(pos2(x, area.top()), vec2(width * ratio, area.height()));
                let clickable = *action != UiCommand::None;
                if clickable {
                    let hit = ui
                        .interact(row, ui.scope_id().with(label), egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if hit.hovered() {
                        ui.painter().rect_filled(
                            row.shrink2(vec2(0., 5.) * scale),
                            5.,
                            theme.panel_hi(),
                        );
                    }
                    if hit.clicked() {
                        command = action.clone();
                    }
                }
                let at = row.left_center() + vec2(16. * s, 0.);
                let badge = paint_badge(ui.painter(), theme, at, *glyph, device, style, s);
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
        });
    command
}
