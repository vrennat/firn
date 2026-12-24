//! Device-aware button prompt strip shown on every screen, switching cleanly
//! between gamepad glyphs and keyboard keycaps based on the last-used device.

use crate::controls::InputDevice;
use crate::ui::theme::{UiTheme, paint_slant_rect};
use egui::{Align2, Color32, FontId, Rect, Stroke, pos2};

#[derive(Clone, Copy, Debug)]
pub enum PromptGlyph {
    Confirm,
    Back,
    ActionX,
    ActionY,
    HoldRestart,
    SetPin,
    Pause,
    Tabs,
    Navigate,
    Camera,
    LookBack,
    Orbit,
    Zoom,
    Scrub,
    SlowMo,
    FreeOrbit,
}

impl PromptGlyph {
    fn badge(self, device: InputDevice) -> (&'static str, Color32, bool) {
        match device {
            InputDevice::Gamepad => match self {
                Self::Confirm => ("A", Color32::from_rgb(56, 214, 142), true),
                Self::Back => ("B", Color32::from_rgb(246, 92, 96), true),
                Self::ActionX | Self::HoldRestart | Self::SlowMo => {
                    ("X", Color32::from_rgb(76, 168, 255), true)
                }
                Self::ActionY | Self::SetPin | Self::FreeOrbit => {
                    ("Y", Color32::from_rgb(255, 194, 52), true)
                }
                Self::Pause => ("START", Color32::from_rgb(164, 196, 230), false),
                Self::Tabs => ("LB / RB", Color32::from_rgb(164, 196, 230), false),
                Self::Navigate => ("D-PAD", Color32::from_rgb(164, 196, 230), false),
                Self::Camera => ("RB", Color32::from_rgb(164, 196, 230), false),
                Self::LookBack => ("VIEW", Color32::from_rgb(164, 196, 230), false),
                Self::Orbit => ("RS", Color32::from_rgb(164, 196, 230), false),
                Self::Zoom => ("LT / RT", Color32::from_rgb(164, 196, 230), false),
                Self::Scrub => ("LS", Color32::from_rgb(164, 196, 230), false),
            },
            InputDevice::KeyboardMouse => match self {
                Self::Confirm => ("ENTER", Color32::from_rgb(56, 214, 142), false),
                Self::Back | Self::Pause => ("ESC", Color32::from_rgb(246, 92, 96), false),
                Self::ActionX => ("X", Color32::from_rgb(76, 168, 255), false),
                Self::HoldRestart => ("HOLD R", Color32::from_rgb(76, 168, 255), false),
                Self::ActionY => ("Y", Color32::from_rgb(255, 194, 52), false),
                Self::SetPin => ("P", Color32::from_rgb(255, 194, 52), false),
                Self::Tabs => ("Q / E", Color32::from_rgb(164, 196, 230), false),
                Self::Navigate => ("ARROWS", Color32::from_rgb(164, 196, 230), false),
                Self::Camera => ("C", Color32::from_rgb(164, 196, 230), false),
                Self::LookBack => ("L", Color32::from_rgb(164, 196, 230), false),
                Self::Orbit => ("WASD / ARROWS", Color32::from_rgb(164, 196, 230), false),
                Self::Zoom => ("SPACE / SHIFT", Color32::from_rgb(164, 196, 230), false),
                Self::Scrub => ("LEFT / RIGHT", Color32::from_rgb(164, 196, 230), false),
                Self::SlowMo => ("T", Color32::from_rgb(76, 168, 255), false),
                Self::FreeOrbit => ("F", Color32::from_rgb(255, 194, 52), false),
            },
        }
    }
}

/// Paints a sleek full-width bottom prompt strip with vector keycaps / gamepad buttons.
pub fn paint_prompt_bar(
    ctx: &egui::Context,
    theme: &UiTheme,
    device: InputDevice,
    items: &[(PromptGlyph, &str)],
    scale: f32,
) {
    let screen = ctx.content_rect();
    let bar_h = 36.0 * scale;
    let bar = Rect::from_min_max(
        pos2(screen.left(), screen.bottom() - bar_h),
        pos2(screen.right(), screen.bottom()),
    );
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("firn_prompt_bar"),
    ));
    painter.rect_filled(bar, 0.0, theme.bar_bg());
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
        let (key_txt, accent, round) = glyph.badge(device);
        let key_w = if round {
            21.0 * scale
        } else {
            (key_txt.len() as f32 * 7.0 + 14.0) * scale
        };
        let key_h = 21.0 * scale;
        let krect = Rect::from_center_size(pos2(x + key_w * 0.5, cy), egui::vec2(key_w, key_h));
        if round {
            painter.circle_filled(krect.center(), key_h * 0.5, accent);
            painter.text(
                krect.center(),
                Align2::CENTER_CENTER,
                key_txt,
                FontId::proportional(11.5 * scale),
                theme.text_dark(),
            );
        } else {
            paint_slant_rect(
                &painter,
                krect,
                3.5 * scale,
                Color32::from_rgba_unmultiplied(24, 44, 82, 240),
                Stroke::new(1.2 * scale, accent),
            );
            painter.text(
                pos2(krect.center().x + 1.5 * scale, krect.center().y),
                Align2::CENTER_CENTER,
                key_txt,
                FontId::proportional(10.5 * scale),
                theme.text_primary(),
            );
        }
        x += key_w + 7.0 * scale;
        let galley = ctx.fonts_mut(|f| {
            f.layout_no_wrap(
                label.to_string(),
                FontId::proportional(12.0 * scale),
                theme.text_muted(),
            )
        });
        let lw = galley.size().x;
        painter.galley(pos2(x, cy - galley.size().y * 0.5), galley, Color32::WHITE);
        x += lw + 18.0 * scale;
        if x > bar.right() - 120.0 * scale {
            break;
        }
    }

    // Device badge on right corner so it's unmistakable which prompts are active.
    let dev_label = match device {
        InputDevice::Gamepad => "GAMEPAD",
        InputDevice::KeyboardMouse => "KEY / MOUSE",
    };
    painter.text(
        pos2(bar.right() - 18.0 * scale, cy),
        Align2::RIGHT_CENTER,
        dev_label,
        FontId::proportional(11.0 * scale),
        Color32::from_rgba_unmultiplied(166, 204, 240, 225),
    );
}
