//! Device-aware button prompt strip shown on every screen, switching cleanly
//! between gamepad glyphs (Xbox or PlayStation) and keyboard keycaps based on
//! the last-used device.

use crate::controls::InputDevice;
use crate::ui::theme::{UiTheme, paint_slant_rect};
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
    Pill(&'static str, Color32),
}

#[derive(Clone, Copy, Debug)]
pub enum PromptGlyph {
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
    LookBack,
    Orbit,
    Zoom,
    Scrub,
    SlowMo,
    FreeOrbit,
    Turn,
    Spin,
    Flip,
    Pop,
    Shift,
    Go,
    Slow,
    Stand,
    Look,
}

impl PromptGlyph {
    fn badge(self, device: InputDevice, style: PadStyle) -> Badge {
        const NEUTRAL: Color32 = Color32::from_rgb(164, 196, 230);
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
                Self::Pause => Badge::Pill("START", NEUTRAL),
                Self::Tabs => Badge::Pill("LB / RB", NEUTRAL),
                Self::Navigate => Badge::Pill("D-PAD", NEUTRAL),
                Self::Camera => Badge::Pill("RB", NEUTRAL),
                Self::ReplayView => Badge::Pill("D-PAD UP", NEUTRAL),
                Self::LookBack => Badge::Pill("VIEW", NEUTRAL),
                Self::Orbit => Badge::Pill("RS", NEUTRAL),
                Self::Zoom => Badge::Pill("LT / RT", NEUTRAL),
                Self::Scrub => Badge::Pill("LS", NEUTRAL),
                Self::Go => Badge::Pill("RT", NEUTRAL),
                Self::Slow => Badge::Pill("LT", NEUTRAL),
                Self::Turn | Self::Spin => Badge::Pill("LS LEFT / RIGHT", NEUTRAL),
                Self::Flip => Badge::Pill("LS DOWN / UP", NEUTRAL),
                Self::Pop => Badge::Pill("RS DOWN, UP", NEUTRAL),
                Self::Shift => Badge::Pill("RS LEFT / RIGHT", NEUTRAL),
                Self::Stand => Badge::Pill("RS UP", NEUTRAL),
                Self::Look => Badge::Pill("LB + RS", NEUTRAL),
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
                Self::Pause => Badge::Pill("OPTIONS", NEUTRAL),
                Self::Tabs => Badge::Pill("L1 / R1", NEUTRAL),
                Self::Navigate => Badge::Pill("D-PAD", NEUTRAL),
                Self::Camera => Badge::Pill("R1", NEUTRAL),
                Self::ReplayView => Badge::Pill("D-PAD UP", NEUTRAL),
                Self::LookBack => Badge::Pill("CREATE", NEUTRAL),
                Self::Orbit => Badge::Pill("RS", NEUTRAL),
                Self::Zoom => Badge::Pill("L2 / R2", NEUTRAL),
                Self::Scrub => Badge::Pill("LS", NEUTRAL),
                Self::Go => Badge::Pill("R2", NEUTRAL),
                Self::Slow => Badge::Pill("L2", NEUTRAL),
                Self::Turn | Self::Spin => Badge::Pill("LS LEFT / RIGHT", NEUTRAL),
                Self::Flip => Badge::Pill("LS DOWN / UP", NEUTRAL),
                Self::Pop => Badge::Pill("RS DOWN, UP", NEUTRAL),
                Self::Shift => Badge::Pill("RS LEFT / RIGHT", NEUTRAL),
                Self::Stand => Badge::Pill("RS UP", NEUTRAL),
                Self::Look => Badge::Pill("L1 + RS", NEUTRAL),
            },
            (InputDevice::KeyboardMouse, _) => match self {
                Self::Confirm => Badge::Pill("ENTER", Color32::from_rgb(56, 214, 142)),
                Self::Back | Self::Pause => Badge::Pill("ESC", Color32::from_rgb(246, 92, 96)),
                Self::ActionX => Badge::Pill("X", Color32::from_rgb(76, 168, 255)),
                Self::HoldRestart => Badge::Pill("HOLD R", Color32::from_rgb(76, 168, 255)),
                Self::TapRestart => Badge::Pill("R", Color32::from_rgb(76, 168, 255)),
                Self::ActionY => Badge::Pill("Y", Color32::from_rgb(255, 194, 52)),
                Self::SetPin => Badge::Pill("P", Color32::from_rgb(255, 194, 52)),
                Self::Tabs => Badge::Pill("Q / E", NEUTRAL),
                Self::Navigate => Badge::Pill("ARROWS", NEUTRAL),
                Self::Camera | Self::ReplayView => Badge::Pill("C", NEUTRAL),
                Self::LookBack => Badge::Pill("L", NEUTRAL),
                Self::Orbit => Badge::Pill("WASD / ARROWS", NEUTRAL),
                Self::Zoom => Badge::Pill("SPACE / SHIFT", NEUTRAL),
                Self::Scrub => Badge::Pill("LEFT / RIGHT", NEUTRAL),
                Self::SlowMo => Badge::Pill("T", Color32::from_rgb(76, 168, 255)),
                Self::FreeOrbit => Badge::Pill("F", Color32::from_rgb(255, 194, 52)),
                Self::Go => Badge::Pill("W", NEUTRAL),
                Self::Slow => Badge::Pill("S / SHIFT", NEUTRAL),
                Self::Turn | Self::Spin => Badge::Pill("A / D", NEUTRAL),
                Self::Flip => Badge::Pill("S / W", NEUTRAL),
                Self::Pop => Badge::Pill("SPACE, LET GO", NEUTRAL),
                Self::Shift => Badge::Pill("PAD ONLY", NEUTRAL),
                Self::Stand => Badge::Pill("E", NEUTRAL),
                Self::Look => Badge::Pill("ARROWS / RIGHT-DRAG", NEUTRAL),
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
    let key_h = 21.0 * scale;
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
        Badge::Pill(key_txt, accent) => {
            let galley = painter.layout_no_wrap(
                key_txt.to_owned(),
                FontId::proportional(10.5 * scale),
                theme.text_primary(),
            );
            let key_w = galley.size().x + 16.0 * scale;
            let krect =
                Rect::from_center_size(pos2(left.x + key_w * 0.5, left.y), vec2(key_w, key_h));
            paint_slant_rect(
                painter,
                krect,
                3.5 * scale,
                Color32::from_rgba_unmultiplied(24, 44, 82, 240),
                Stroke::new(1.2 * scale, accent),
            );
            let at = krect.center() - galley.size() * 0.5 + vec2(1.5 * scale, 0.0);
            painter.galley(at, galley, Color32::WHITE);
            key_w
        }
    }
}

/// Paints a sleek full-width bottom prompt strip with vector keycaps / gamepad buttons.
pub fn paint_prompt_bar(
    ctx: &egui::Context,
    theme: &UiTheme,
    device: InputDevice,
    pad_style: PadStyle,
    items: &[(PromptGlyph, &str)],
    scale: f32,
) {
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("firn_prompt_bar"),
    ));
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
    let bar_h = 36.0 * scale;
    let bar = Rect::from_min_max(
        pos2(screen.left(), screen.bottom() - bar_h),
        pos2(screen.right(), screen.bottom()),
    );
    painter.rect_filled(bar, 0.0, fill);
    painter.line_segment(
        [pos2(bar.left(), bar.top()), pos2(bar.right(), bar.top())],
        Stroke::new(
            1.5 * scale,
            Color32::from_rgba_unmultiplied(56, 168, 235, 150),
        ),
    );

    let mut x = bar.left() + 20.0 * scale;
    let cy = bar.center().y;
    for &(glyph, label) in items {
        let key_w = paint_badge(painter, theme, pos2(x, cy), glyph, device, pad_style, scale);
        x += key_w + 7.0 * scale;
        let galley = painter.layout_no_wrap(
            label.to_string(),
            FontId::proportional(12.0 * scale),
            theme.text_muted(),
        );
        let lw = galley.size().x;
        painter.galley(pos2(x, cy - galley.size().y * 0.5), galley, Color32::WHITE);
        x += lw + 18.0 * scale;
        // Room for one more, clear of the name of the device.
        if x > bar.right() - 220.0 * scale {
            break;
        }
    }

    // Device badge on right corner so it's unmistakable which prompts are active.
    let dev_label = match (device, pad_style) {
        (InputDevice::Gamepad, PadStyle::PlayStation) => "PLAYSTATION",
        (InputDevice::Gamepad, PadStyle::Xbox) => "GAMEPAD",
        (InputDevice::KeyboardMouse, _) => "KEY / MOUSE",
    };
    painter.text(
        pos2(bar.right() - 18.0 * scale, cy),
        Align2::RIGHT_CENTER,
        dev_label,
        FontId::proportional(11.0 * scale),
        Color32::from_rgba_unmultiplied(166, 204, 240, 225),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pad_style_detects_playstation_and_xbox_controllers() {
        for name in [
            "DualSense Wireless Controller",
            "DualSense",
            "DualSense Edge Wireless Controller",
            "DUALSHOCK 4 Wireless Controller",
            "DualShock 4",
            "Sony Interactive Entertainment Wireless Controller",
            "PlayStation 5 Controller",
            "Wireless Controller (STANDARD GAMEPAD Vendor: 054c Product: 0ce6)",
            "Wireless Controller",
        ] {
            assert_eq!(
                PadStyle::from_controller_name(name),
                PadStyle::PlayStation,
                "expected PlayStation for '{name}'"
            );
        }
        for name in [
            "Xbox Wireless Controller",
            "Xbox Series X Controller",
            "Microsoft X-Box One pad",
            "8BitDo Pro 2",
            "",
        ] {
            assert_eq!(
                PadStyle::from_controller_name(name),
                PadStyle::Xbox,
                "expected Xbox for '{name}'"
            );
        }
    }

    #[test]
    fn playstation_badges_use_strokes_and_ps_shoulder_names() {
        let ps = |g: PromptGlyph| g.badge(InputDevice::Gamepad, PadStyle::PlayStation);
        assert!(matches!(
            ps(PromptGlyph::Confirm),
            Badge::PlayStationFace(PlayStationSymbol::Cross, _)
        ));
        assert!(matches!(
            ps(PromptGlyph::Back),
            Badge::PlayStationFace(PlayStationSymbol::Circle, _)
        ));
        assert!(matches!(
            ps(PromptGlyph::ActionX),
            Badge::PlayStationFace(PlayStationSymbol::Square, _)
        ));
        assert!(matches!(
            ps(PromptGlyph::ActionY),
            Badge::PlayStationFace(PlayStationSymbol::Triangle, _)
        ));
        assert!(matches!(ps(PromptGlyph::Tabs), Badge::Pill("L1 / R1", _)));
        assert!(matches!(ps(PromptGlyph::Camera), Badge::Pill("R1", _)));
        assert!(matches!(ps(PromptGlyph::Zoom), Badge::Pill("L2 / R2", _)));
        assert!(matches!(ps(PromptGlyph::Pause), Badge::Pill("OPTIONS", _)));
        assert!(matches!(
            ps(PromptGlyph::LookBack),
            Badge::Pill("CREATE", _)
        ));
    }

    #[test]
    fn playstation_prompt_bar_paints_shapes_instead_of_face_letters() {
        let ctx = egui::Context::default();
        let theme = UiTheme::default();
        let mut output = ctx.run_pass(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 720.0))),
                ..Default::default()
            },
            |ctx| {
                paint_prompt_bar(
                    ctx,
                    &theme,
                    InputDevice::Gamepad,
                    PadStyle::PlayStation,
                    &[
                        (PromptGlyph::Confirm, "Confirm"),
                        (PromptGlyph::Back, "Back"),
                        (PromptGlyph::ActionX, "Restart"),
                        (PromptGlyph::ActionY, "Pin"),
                        (PromptGlyph::Tabs, "Tabs"),
                        (PromptGlyph::Zoom, "Zoom"),
                        (PromptGlyph::LookBack, "Look Back"),
                        (PromptGlyph::Pause, "Pause"),
                    ],
                    1.0,
                );
            },
        );
        let texts: Vec<String> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect();
        for forbidden in ["A", "B", "X", "Y", "LB / RB", "LT / RT", "START", "VIEW"] {
            assert!(
                !texts.iter().any(|t| t == forbidden),
                "PlayStation prompt bar must not paint Xbox label '{forbidden}': {texts:?}"
            );
        }
        for required in ["L1 / R1", "L2 / R2", "CREATE", "OPTIONS", "PLAYSTATION"] {
            assert!(
                texts.iter().any(|t| t == required),
                "PlayStation prompt bar missing '{required}': {texts:?}"
            );
        }
        // Verify vector strokes were emitted for Cross (LineSegment), Circle (Circle),
        // Square (Rect), and Triangle (Path).
        let has_line = output
            .shapes
            .iter()
            .any(|s| matches!(s.shape, Shape::LineSegment { .. }));
        let has_circle = output
            .shapes
            .iter()
            .any(|s| matches!(s.shape, Shape::Circle(_)));
        let has_path = output
            .shapes
            .iter()
            .any(|s| matches!(s.shape, Shape::Path(_)));
        assert!(has_line && has_circle && has_path);
        output.textures_delta.clear();
    }
}
