//! Early-2000s console sports visual theme: slanted bars, bold italic vector
//! wordmarks (zero bundled fonts), cobalt-navy panels, electric cyan & alpine
//! gold accents, and responsive sizing for 720p through Retina displays.

use crate::settings::UiSize;
use egui::emath::GuiRounding;
use egui::{Color32, FontId, Pos2, Rect, Shape, Stroke, Ui, pos2, vec2};
use serde::{Deserialize, Serialize};

pub const DEFAULT_UI_RON: &str = include_str!("../../../../data/ui.ron");

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct UiTheme {
    pub panel_bg: (u8, u8, u8, u8),
    pub panel_hi: (u8, u8, u8, u8),
    pub bar_bg: (u8, u8, u8, u8),
    pub accent: (u8, u8, u8, u8),
    pub accent_warm: (u8, u8, u8, u8),
    pub accent_alert: (u8, u8, u8, u8),
    pub text_primary: (u8, u8, u8, u8),
    pub text_muted: (u8, u8, u8, u8),
    pub text_dark: (u8, u8, u8, u8),
    pub slant: f32,
    pub bar_thickness: f32,
    pub slide_px: f32,
}

impl Default for UiTheme {
    fn default() -> Self {
        Self {
            panel_bg: (10, 20, 42, 214),
            panel_hi: (20, 40, 78, 232),
            bar_bg: (8, 16, 34, 224),
            accent: (38, 218, 255, 255),
            accent_warm: (255, 178, 36, 255),
            accent_alert: (255, 76, 86, 255),
            text_primary: (246, 250, 255, 255),
            text_muted: (176, 204, 234, 255),
            text_dark: (10, 18, 36, 255),
            slant: 10.0,
            bar_thickness: 5.0,
            slide_px: 34.0,
        }
    }
}

impl UiTheme {
    pub fn load_embedded() -> Self {
        ron::from_str(DEFAULT_UI_RON).unwrap_or_default()
    }
    pub fn c(rgba: (u8, u8, u8, u8)) -> Color32 {
        Color32::from_rgba_unmultiplied(rgba.0, rgba.1, rgba.2, rgba.3)
    }

    pub fn panel_bg(&self) -> Color32 {
        Self::c(self.panel_bg)
    }
    pub fn panel_hi(&self) -> Color32 {
        Self::c(self.panel_hi)
    }
    pub fn bar_bg(&self) -> Color32 {
        Self::c(self.bar_bg)
    }
    /// Panel fill for dialogs, which must hide what is behind them.
    pub fn panel_solid(&self) -> Color32 {
        self.panel_bg().to_opaque()
    }
    /// Dims the scene behind a panel.
    pub fn scrim(&self) -> Color32 {
        Color32::from_rgba_unmultiplied(6, 14, 30, 170)
    }
    /// Recessed fill for tracks and unselected choices.
    pub fn well(&self) -> Color32 {
        Color32::from_rgba_unmultiplied(22, 42, 82, 220)
    }
    pub fn outline(&self) -> Color32 {
        Color32::from_rgba_unmultiplied(92, 148, 214, 140)
    }
    pub fn accent(&self) -> Color32 {
        Self::c(self.accent)
    }
    pub fn accent_warm(&self) -> Color32 {
        Self::c(self.accent_warm)
    }
    pub fn accent_alert(&self) -> Color32 {
        Self::c(self.accent_alert)
    }
    pub fn text_primary(&self) -> Color32 {
        Self::c(self.text_primary)
    }
    pub fn text_muted(&self) -> Color32 {
        Self::c(self.text_muted)
    }
    pub fn text_dark(&self) -> Color32 {
        Self::c(self.text_dark)
    }

    /// Computes a gentle responsive scale factor from logical viewport height
    /// so menus stay crisp and readable from 720p (`1.0`) up to 3024x1964.
    pub fn scale_for(screen: Rect, size: UiSize) -> f32 {
        (screen.height() / 720.0).clamp(0.92, 1.45) * size.factor()
    }

    /// Smooth cubic ease-out slide offset in logical pixels for snappy menu entries.
    pub fn slide_offset(&self, transition_t: f32, scale: f32) -> f32 {
        let t = transition_t.clamp(0.0, 1.0);
        let ease = 1.0 - (1.0 - t).powi(3);
        (1.0 - ease) * self.slide_px * scale
    }

    /// Configures egui's global visuals to match our cobalt-slate alpine theme.
    pub fn apply_to_ctx(&self, ctx: &egui::Context, scale: f32) {
        let mut style = (*ctx.global_style()).clone();
        // Trailing space in a scroll area inherits this offset from the last widget.
        style.spacing.item_spacing = vec2(8.0 * scale, 6.0 * scale).round_ui();
        style.spacing.button_padding = vec2(12.0 * scale, 6.0 * scale);
        style.spacing.slider_width = 160.0 * scale;
        style.visuals.dark_mode = true;
        style.visuals.override_text_color = Some(self.text_primary());
        style.visuals.panel_fill = self.panel_bg();
        style.visuals.window_fill = self.panel_bg();
        style.visuals.extreme_bg_color = Color32::from_rgba_unmultiplied(6, 12, 26, 235);
        style.visuals.selection.bg_fill = self.accent();
        style.visuals.selection.stroke = Stroke::new(1.5, self.text_dark());
        style.visuals.widgets.inactive.bg_fill = Color32::from_rgba_unmultiplied(22, 42, 82, 220);
        style.visuals.widgets.inactive.weak_bg_fill =
            Color32::from_rgba_unmultiplied(22, 42, 82, 210);
        style.visuals.widgets.inactive.bg_stroke =
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(92, 148, 214, 140));
        style.visuals.widgets.hovered.bg_fill = Color32::from_rgba_unmultiplied(34, 72, 128, 240);
        style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.5, self.accent());
        style.visuals.widgets.active.bg_fill = self.accent();
        style.visuals.widgets.active.fg_stroke = Stroke::new(1.5, self.text_dark());
        ctx.set_global_style(style);
    }
}

/// Paints a right-leaning slanted parallelogram (top edge shifted right by `slant`).
pub fn paint_slant_rect(
    painter: &egui::Painter,
    rect: Rect,
    slant: f32,
    fill: Color32,
    stroke: Stroke,
) {
    let pts = vec![
        pos2(rect.left() + slant, rect.top()),
        pos2(rect.right() + slant, rect.top()),
        pos2(rect.right(), rect.bottom()),
        pos2(rect.left(), rect.bottom()),
    ];
    painter.add(Shape::convex_polygon(pts, fill, stroke));
}

/// Paints a thick two-tone slanted sports accent bar (primary cyan + warm gold tip).
pub fn paint_accent_bar(
    painter: &egui::Painter,
    rect: Rect,
    slant: f32,
    primary: Color32,
    secondary: Color32,
) {
    let split = rect.left() + rect.width() * 0.78;
    let left_rect = Rect::from_min_max(rect.min, pos2(split - 3.0, rect.max.y));
    let right_rect = Rect::from_min_max(pos2(split + 3.0, rect.min.y), rect.max);
    paint_slant_rect(painter, left_rect, slant * 0.45, primary, Stroke::NONE);
    paint_slant_rect(painter, right_rect, slant * 0.45, secondary, Stroke::NONE);
}

/// Space after a letter of a wordmark, for a height of 1.
const GLYPH_GAP: f32 = 0.16;

/// Width of a letter of a wordmark, for a height of 1.
fn glyph_width(upper: char) -> f32 {
    0.62 * match upper {
        'I' | '1' => 0.45,
        'M' | 'W' => 1.15,
        '/' | '-' | ' ' => 0.55,
        _ => 1.0,
    }
}

/// The height, up to `height`, at which a wordmark is no wider than `room`.
pub fn wordmark_height(text: &str, height: f32, room: f32) -> f32 {
    let wide = |ch: char| glyph_width(ch.to_ascii_uppercase()) + GLYPH_GAP;
    let width: f32 = text.chars().map(wide).sum();
    height.min(room / width.max(1.0))
}

/// Paints a custom bold-italic geometric display wordmark using only vector
/// strokes (no external font files). Sharp at both 720p and Retina DPI.
pub fn paint_italic_wordmark(
    painter: &egui::Painter,
    origin: Pos2,
    text: &str,
    height: f32,
    color: Color32,
    shadow: Color32,
) -> f32 {
    let gap = height * GLYPH_GAP;
    let shear = 0.22;
    let thick = (height * 0.155).clamp(2.2, 11.0);
    let mut x = origin.x;

    let mut paths = Vec::new();
    for ch in text.chars() {
        let up = ch.to_ascii_uppercase();
        if up == ' ' {
            x += glyph_width(up) * height;
            continue;
        }
        let w = glyph_width(up) * height;
        for path in join_segments(glyph_segments(up)) {
            paths.push(
                path.into_iter()
                    .map(|(nx, ny)| {
                        pos2(
                            x + nx * w + (1.0 - ny) * height * shear,
                            origin.y + ny * height,
                        )
                    })
                    .collect::<Vec<_>>(),
            );
        }
        x += w + gap;
    }
    // Every shadow goes under every stroke, or it would cut into its neighbour.
    let offset = vec2(thick, thick) * 0.45;
    for (shift, ink) in [(offset, shadow), (vec2(0.0, 0.0), color)] {
        for path in &paths {
            let mut points: Vec<Pos2> = path.iter().map(|p| *p + shift).collect();
            let stroke = Stroke::new(thick, ink);
            painter.add(if points.len() > 2 && points.first() == points.last() {
                points.pop();
                Shape::closed_line(points, stroke)
            } else {
                Shape::line(points, stroke)
            });
        }
    }
    x - origin.x
}

type GlyphPoint = (f32, f32);

/// Joins strokes that share an end into continuous paths, so corners are
/// mitred instead of showing a notch where two butt ends meet.
fn join_segments(segments: &[(GlyphPoint, GlyphPoint)]) -> Vec<Vec<GlyphPoint>> {
    let mut paths: Vec<Vec<GlyphPoint>> = segments.iter().map(|&(a, b)| vec![a, b]).collect();
    let mut i = 0;
    while i < paths.len() {
        let end = *paths[i].last().unwrap();
        let start = paths[i][0];
        let next = (i + 1..paths.len()).find(|&j| {
            start != end
                && [start, end]
                    .iter()
                    .any(|p| *p == paths[j][0] || Some(p) == paths[j].last())
        });
        let Some(j) = next else {
            i += 1;
            continue;
        };
        let mut other = paths.remove(j);
        if start == other[0] || Some(&start) == other.last() {
            paths[i].reverse();
        }
        if paths[i].last() != Some(&other[0]) {
            other.reverse();
        }
        paths[i].extend_from_slice(&other[1..]);
    }
    paths
}

/// True on frames where the pointer moved. A pointer at rest must not take the
/// focus back from the keyboard or pad.
pub fn pointer_moved(ui: &Ui) -> bool {
    ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO)
}

/// Draws a slanted button that highlights subtly under the pointer while keeping
/// `focused` visually distinct as the current selection.
pub fn slant_menu_button(
    ui: &mut Ui,
    theme: &UiTheme,
    width: f32,
    height: f32,
    label: &str,
    subtitle: Option<&str>,
    focused: bool,
    accent: Color32,
    scale: f32,
) -> egui::Response {
    let hovered = ui.rect_contains_pointer(Rect::from_min_size(
        ui.next_widget_position(),
        vec2(width, height),
    ));
    draw_menu_button(
        ui,
        theme,
        vec2(width, height),
        label,
        subtitle,
        focused,
        hovered,
        accent,
        scale,
    )
}

/// Draws a slanted menu button, highlighted only when `active`.
pub fn menu_button(
    ui: &mut Ui,
    theme: &UiTheme,
    size: egui::Vec2,
    label: &str,
    subtitle: Option<&str>,
    active: bool,
    accent: Color32,
    scale: f32,
) -> egui::Response {
    draw_menu_button(
        ui, theme, size, label, subtitle, active, false, accent, scale,
    )
}

fn draw_menu_button(
    ui: &mut Ui,
    theme: &UiTheme,
    size: egui::Vec2,
    label: &str,
    subtitle: Option<&str>,
    focused: bool,
    hovered: bool,
    accent: Color32,
    scale: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let slant = theme.slant * scale * 0.85;
    let fill = if focused {
        theme.panel_hi()
    } else if hovered {
        Color32::from_rgba_unmultiplied(16, 33, 64, 224)
    } else {
        theme.panel_bg()
    };
    let border = if focused {
        Stroke::new(2.0 * scale, accent)
    } else if hovered {
        Stroke::new(1.25 * scale, accent.gamma_multiply(0.6))
    } else {
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(110, 160, 220, 85))
    };
    let draw_rect = rect.shrink2(vec2(slant * 0.5, 0.0));
    paint_slant_rect(ui.painter(), draw_rect, slant, fill, border);

    // Thick left focus stripe.
    let stripe_w = if focused {
        8.0
    } else if hovered {
        5.5
    } else {
        4.0
    };
    let stripe = Rect::from_min_max(
        draw_rect.min,
        pos2(draw_rect.left() + stripe_w * scale, draw_rect.max.y),
    );
    paint_slant_rect(
        ui.painter(),
        stripe,
        slant,
        if focused {
            accent
        } else if hovered {
            accent.gamma_multiply(0.65)
        } else {
            Color32::from_rgba_unmultiplied(80, 130, 195, 110)
        },
        Stroke::NONE,
    );

    let text_x = draw_rect.left() + 20.0 * scale + slant * 0.35;
    let right_pad = if focused { 28.0 } else { 12.0 } * scale;
    let avail_w = (draw_rect.right() - right_pad - text_x).max(24.0);
    let text_clip = Rect::from_min_max(
        pos2(text_x, draw_rect.top()),
        pos2(text_x + avail_w, draw_rect.bottom()),
    );
    let text_painter = ui.painter().with_clip_rect(text_clip);
    let title_col = if focused || hovered {
        theme.text_primary()
    } else {
        Color32::from_rgba_unmultiplied(218, 232, 248, 235)
    };
    if let Some(sub) = subtitle {
        text_painter.text(
            pos2(text_x, draw_rect.top() + draw_rect.height() * 0.33),
            egui::Align2::LEFT_CENTER,
            label,
            FontId::proportional(16.0 * scale),
            title_col,
        );
        // Scale down gently so long descriptions fit cleanly instead of clipping mid-letter.
        let mut sub_size = 11.5 * scale;
        let measured = ui
            .painter()
            .layout_no_wrap(sub.to_owned(), FontId::proportional(sub_size), theme.text_muted());
        if measured.size().x > avail_w {
            sub_size = (sub_size * (avail_w / measured.size().x)).max(8.2 * scale);
        }
        let mut galley = ui
            .painter()
            .layout_no_wrap(sub.to_owned(), FontId::proportional(sub_size), theme.text_muted());
        if galley.size().x > avail_w {
            let mut trimmed = sub.to_owned();
            while trimmed.len() > 4 {
                trimmed.pop();
                let candidate = format!("{}…", trimmed.trim_end());
                let g = ui.painter().layout_no_wrap(
                    candidate,
                    FontId::proportional(sub_size),
                    theme.text_muted(),
                );
                if g.size().x <= avail_w {
                    galley = g;
                    break;
                }
            }
        }
        let sub_y = draw_rect.top() + draw_rect.height() * 0.72 - galley.size().y * 0.5;
        text_painter.galley(pos2(text_x, sub_y), galley, theme.text_muted());
    } else {
        let title_size = (16.5 * scale).min(draw_rect.height() * 0.50);
        text_painter.text(
            pos2(text_x, draw_rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            FontId::proportional(title_size),
            title_col,
        );
    }

    // Active focus chevron on the right edge (only on the selected item).
    if focused {
        let cx = draw_rect.right() - 16.0 * scale;
        let cy = draw_rect.center().y;
        let r = 5.0 * scale;
        ui.painter().line_segment(
            [pos2(cx - r, cy - r), pos2(cx + r * 0.4, cy)],
            Stroke::new(2.4 * scale, accent),
        );
        ui.painter().line_segment(
            [pos2(cx + r * 0.4, cy), pos2(cx - r, cy + r)],
            Stroke::new(2.4 * scale, accent),
        );
    }

    resp
}

/// Compact pill button for tabs and quick actions.
pub fn slant_tab(
    ui: &mut Ui,
    theme: &UiTheme,
    label: &str,
    selected: bool,
    scale: f32,
) -> egui::Response {
    let color = if selected {
        theme.text_dark()
    } else {
        theme.text_primary()
    };
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_owned(), FontId::proportional(12.5 * scale), color);
    let width = galley.size().x + 30.0 * scale;
    let height = 30.0 * scale;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), egui::Sense::click());
    let slant = theme.slant * 0.55 * scale;
    let fill = if selected {
        theme.accent()
    } else if resp.hovered() {
        theme.panel_hi()
    } else {
        theme.bar_bg()
    };
    paint_slant_rect(
        ui.painter(),
        rect.shrink2(vec2(slant * 0.5, 0.0)),
        slant,
        fill,
        Stroke::new(
            1.0,
            if selected {
                theme.accent()
            } else {
                Color32::from_rgba_unmultiplied(110, 160, 220, 100)
            },
        ),
    );
    let tpos = pos2(
        rect.center().x + slant * 0.25 - galley.size().x * 0.5,
        rect.center().y - galley.size().y * 0.5,
    );
    ui.painter().galley(tpos, galley, Color32::WHITE);
    resp
}

/// Vector stroke segments in normalized `[0, 1] x [0, 1]` glyph space for our
/// geometric bold-italic display headers.
fn glyph_segments(ch: char) -> &'static [((f32, f32), (f32, f32))] {
    match ch {
        'A' => &[
            ((0.05, 1.0), (0.5, 0.0)),
            ((0.5, 0.0), (0.95, 1.0)),
            ((0.22, 0.66), (0.78, 0.66)),
        ],
        'B' => &[
            ((0.1, 0.0), (0.1, 1.0)),
            ((0.1, 0.0), (0.75, 0.0)),
            ((0.75, 0.0), (0.9, 0.22)),
            ((0.9, 0.22), (0.72, 0.48)),
            ((0.1, 0.48), (0.78, 0.48)),
            ((0.78, 0.48), (0.95, 0.74)),
            ((0.95, 0.74), (0.75, 1.0)),
            ((0.1, 1.0), (0.75, 1.0)),
        ],
        'C' => &[
            ((0.92, 0.14), (0.72, 0.0)),
            ((0.72, 0.0), (0.24, 0.0)),
            ((0.24, 0.0), (0.08, 0.22)),
            ((0.08, 0.22), (0.08, 0.78)),
            ((0.08, 0.78), (0.24, 1.0)),
            ((0.24, 1.0), (0.72, 1.0)),
            ((0.72, 1.0), (0.92, 0.86)),
        ],
        'D' => &[
            ((0.1, 0.0), (0.1, 1.0)),
            ((0.1, 0.0), (0.68, 0.0)),
            ((0.68, 0.0), (0.92, 0.24)),
            ((0.92, 0.24), (0.92, 0.76)),
            ((0.92, 0.76), (0.68, 1.0)),
            ((0.68, 1.0), (0.1, 1.0)),
        ],
        'E' => &[
            ((0.12, 0.0), (0.12, 1.0)),
            ((0.12, 0.0), (0.92, 0.0)),
            ((0.12, 0.48), (0.76, 0.48)),
            ((0.12, 1.0), (0.92, 1.0)),
        ],
        'F' => &[
            ((0.12, 0.0), (0.12, 1.0)),
            ((0.12, 0.0), (0.94, 0.0)),
            ((0.12, 0.48), (0.76, 0.48)),
        ],
        'G' => &[
            ((0.92, 0.14), (0.72, 0.0)),
            ((0.72, 0.0), (0.24, 0.0)),
            ((0.24, 0.0), (0.08, 0.24)),
            ((0.08, 0.24), (0.08, 0.76)),
            ((0.08, 0.76), (0.24, 1.0)),
            ((0.24, 1.0), (0.86, 1.0)),
            ((0.86, 1.0), (0.86, 0.52)),
            ((0.52, 0.52), (0.92, 0.52)),
        ],
        'H' => &[
            ((0.1, 0.0), (0.1, 1.0)),
            ((0.9, 0.0), (0.9, 1.0)),
            ((0.1, 0.48), (0.9, 0.48)),
        ],
        'I' => &[
            ((0.5, 0.0), (0.5, 1.0)),
            ((0.15, 0.0), (0.85, 0.0)),
            ((0.15, 1.0), (0.85, 1.0)),
        ],
        'K' => &[
            ((0.12, 0.0), (0.12, 1.0)),
            ((0.92, 0.0), (0.14, 0.52)),
            ((0.36, 0.38), (0.94, 1.0)),
        ],
        'L' => &[((0.14, 0.0), (0.14, 1.0)), ((0.14, 1.0), (0.92, 1.0))],
        'M' => &[
            ((0.06, 1.0), (0.06, 0.0)),
            ((0.06, 0.0), (0.5, 0.62)),
            ((0.5, 0.62), (0.94, 0.0)),
            ((0.94, 0.0), (0.94, 1.0)),
        ],
        'J' => &[
            ((0.86, 0.0), (0.86, 0.78)),
            ((0.86, 0.78), (0.68, 1.0)),
            ((0.68, 1.0), (0.26, 1.0)),
            ((0.26, 1.0), (0.08, 0.78)),
        ],
        'Q' => &[
            ((0.24, 0.0), (0.76, 0.0)),
            ((0.76, 0.0), (0.92, 0.22)),
            ((0.92, 0.22), (0.92, 0.78)),
            ((0.92, 0.78), (0.76, 1.0)),
            ((0.76, 1.0), (0.24, 1.0)),
            ((0.24, 1.0), (0.08, 0.78)),
            ((0.08, 0.78), (0.08, 0.22)),
            ((0.08, 0.22), (0.24, 0.0)),
            ((0.58, 0.68), (0.98, 1.08)),
        ],
        'Z' => &[
            ((0.08, 0.0), (0.92, 0.0)),
            ((0.92, 0.0), (0.08, 1.0)),
            ((0.08, 1.0), (0.92, 1.0)),
        ],
        'N' => &[
            ((0.1, 1.0), (0.1, 0.0)),
            ((0.1, 0.0), (0.9, 1.0)),
            ((0.9, 1.0), (0.9, 0.0)),
        ],
        'O' | '0' => &[
            ((0.24, 0.0), (0.76, 0.0)),
            ((0.76, 0.0), (0.92, 0.22)),
            ((0.92, 0.22), (0.92, 0.78)),
            ((0.92, 0.78), (0.76, 1.0)),
            ((0.76, 1.0), (0.24, 1.0)),
            ((0.24, 1.0), (0.08, 0.78)),
            ((0.08, 0.78), (0.08, 0.22)),
            ((0.08, 0.22), (0.24, 0.0)),
        ],
        'P' => &[
            ((0.12, 1.0), (0.12, 0.0)),
            ((0.12, 0.0), (0.76, 0.0)),
            ((0.76, 0.0), (0.92, 0.22)),
            ((0.92, 0.22), (0.76, 0.52)),
            ((0.76, 0.52), (0.12, 0.52)),
        ],
        'R' => &[
            ((0.12, 1.0), (0.12, 0.0)),
            ((0.12, 0.0), (0.76, 0.0)),
            ((0.76, 0.0), (0.92, 0.22)),
            ((0.92, 0.22), (0.76, 0.50)),
            ((0.76, 0.50), (0.12, 0.50)),
            ((0.52, 0.50), (0.94, 1.0)),
        ],
        'S' => &[
            ((0.90, 0.14), (0.74, 0.0)),
            ((0.74, 0.0), (0.24, 0.0)),
            ((0.24, 0.0), (0.10, 0.20)),
            ((0.10, 0.20), (0.22, 0.46)),
            ((0.22, 0.46), (0.78, 0.54)),
            ((0.78, 0.54), (0.92, 0.78)),
            ((0.92, 0.78), (0.76, 1.0)),
            ((0.76, 1.0), (0.22, 1.0)),
            ((0.22, 1.0), (0.08, 0.86)),
        ],
        'T' => &[((0.04, 0.0), (0.96, 0.0)), ((0.5, 0.0), (0.5, 1.0))],
        'U' => &[
            ((0.1, 0.0), (0.1, 0.78)),
            ((0.1, 0.78), (0.28, 1.0)),
            ((0.28, 1.0), (0.72, 1.0)),
            ((0.72, 1.0), (0.9, 0.78)),
            ((0.9, 0.78), (0.9, 0.0)),
        ],
        'V' => &[((0.06, 0.0), (0.5, 1.0)), ((0.5, 1.0), (0.94, 0.0))],
        'W' => &[
            ((0.04, 0.0), (0.24, 1.0)),
            ((0.24, 1.0), (0.5, 0.42)),
            ((0.5, 0.42), (0.76, 1.0)),
            ((0.76, 1.0), (0.96, 0.0)),
        ],
        'X' => &[((0.08, 0.0), (0.92, 1.0)), ((0.92, 0.0), (0.08, 1.0))],
        'Y' => &[
            ((0.06, 0.0), (0.5, 0.5)),
            ((0.94, 0.0), (0.5, 0.5)),
            ((0.5, 0.5), (0.5, 1.0)),
        ],
        '-' => &[((0.12, 0.52), (0.88, 0.52))],
        '/' => &[((0.15, 1.0), (0.85, 0.0))],
        _ => &[],
    }
}

#[test]
fn glyph_strokes_join_into_continuous_paths() {
    // O is one closed loop, F a corner plus its crossbar.
    let o = join_segments(glyph_segments('O'));
    assert_eq!(o.len(), 1);
    assert_eq!(o[0].first(), o[0].last());
    assert_eq!(join_segments(glyph_segments('F')).len(), 2);
    for ch in "ABCDEFGHIJKLMNOPQRSTUVWXYZ".chars() {
        let segments = glyph_segments(ch);
        assert!(!segments.is_empty(), "{ch} has no strokes");
        let joined = join_segments(segments);
        let strokes: usize = joined.iter().map(|p| p.len() - 1).sum();
        assert_eq!(strokes, segments.len(), "{ch} lost a stroke");
    }
}
