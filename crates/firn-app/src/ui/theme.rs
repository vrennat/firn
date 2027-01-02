//! Firn's vector wordmark, glacier colours, typography and focus treatments.
//! Keep the scene visible, with dark surfaces behind text on bright snow.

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
    pub bar_thickness: f32,
    pub slide_px: f32,
}

impl Default for UiTheme {
    fn default() -> Self {
        Self {
            panel_bg: (16, 26, 33, 243),
            panel_hi: (42, 60, 68, 255),
            bar_bg: (13, 22, 28, 238),
            accent: (184, 222, 216, 255),
            accent_warm: (255, 185, 121, 255),
            accent_alert: (255, 153, 141, 255),
            text_primary: (246, 248, 247, 255),
            text_muted: (186, 201, 207, 255),
            text_dark: (13, 31, 35, 255),
            bar_thickness: 2.0,
            slide_px: 12.0,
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
        Color32::from_rgba_unmultiplied(6, 13, 18, 169)
    }
    /// Recessed fill for tracks and unselected choices.
    pub fn well(&self) -> Color32 {
        Color32::from_rgba_unmultiplied(38, 51, 59, 242)
    }
    pub fn outline(&self) -> Color32 {
        Color32::from_rgba_unmultiplied(185, 209, 216, 55)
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
        let linear = screen.height() / 720.;
        let scale = if linear > 1.5 {
            1.5 + (linear - 1.5) * 0.65
        } else {
            linear
        };
        scale.clamp(0.92, 2.5) * size.factor()
    }

    /// Smooth cubic ease-out slide offset in logical pixels for snappy menu entries.
    pub fn slide_offset(&self, transition_t: f32, scale: f32) -> f32 {
        let t = transition_t.clamp(0.0, 1.0);
        let ease = 1.0 - (1.0 - t).powi(3);
        (1.0 - ease) * self.slide_px * scale
    }

    /// Configures egui's global visuals for standard widgets inside the hand-drawn screens.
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
        style.visuals.extreme_bg_color = self.bar_bg();
        style.visuals.selection.bg_fill = self.accent();
        style.visuals.selection.stroke = Stroke::new(1.5, self.text_dark());
        style.visuals.widgets.inactive.bg_fill = self.well();
        style.visuals.widgets.inactive.weak_bg_fill = self.well();
        style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, self.outline());
        style.visuals.widgets.hovered.bg_fill = self.panel_hi();
        style.visuals.widgets.hovered.weak_bg_fill = self.panel_hi();
        style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.5, self.text_primary());
        style.visuals.widgets.active.weak_bg_fill = self.accent();
        style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.5, self.accent());
        style.visuals.widgets.active.bg_fill = self.accent();
        style.visuals.widgets.active.fg_stroke = Stroke::new(1.5, self.text_dark());
        ctx.set_global_style(style);
    }
}

/// Space after a letter of a wordmark, for a height of 1.
const GLYPH_GAP: f32 = 0.16;

/// Width of a letter of a wordmark, for a height of 1.
pub(crate) fn glyph_width(upper: char) -> f32 {
    0.62 * match upper {
        'I' | '1' => 0.45,
        'M' | 'W' => 1.15,
        '/' | '-' | ' ' => 0.55,
        _ => 1.0,
    }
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
    let thick = (height * 0.155).max(2.2);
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

/// A choice previews a place, run or weather preset. Only the selection
/// carries a marker. Hovering a different row must not change the preview.
pub fn choice_row(
    ui: &mut Ui,
    theme: &UiTheme,
    size: egui::Vec2,
    selected: bool,
    scale: f32,
) -> egui::Response {
    let (r, response) = ui.allocate_exact_size(size, egui::Sense::click());
    if selected {
        ui.painter().rect_filled(r, 5., theme.panel_hi());
        let mark = Rect::from_min_size(
            r.min + vec2(0., 9.) * scale,
            vec2(3. * scale, r.height() - 18. * scale),
        );
        ui.painter().rect_filled(mark, 2., theme.accent());
    } else if response.hovered() {
        ui.painter().rect_filled(r, 5., theme.well());
    }
    response
}

/// Mark the current row in the margin. Its geometry stays visible even
/// when a player cannot distinguish the focus colour.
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
    let (r, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let p = ui.painter().with_clip_rect(r);
    let active = active && ui.is_enabled();
    let ink = if active {
        theme.text_primary()
    } else {
        theme.text_muted()
    };
    if active {
        let at = r.left_center() + vec2(3., 0.) * scale;
        p.add(Shape::line(
            vec![
                at + vec2(-2., -5.) * scale,
                at + vec2(3., 0.) * scale,
                at + vec2(-2., 5.) * scale,
            ],
            Stroke::new(2.4 * scale, accent),
        ));
    }
    let mut at = r.left_center() + vec2(15. * scale, 0.);
    if let Some(sub) = subtitle {
        let s = scale.min(r.height() / 42.);
        at.y -= 9. * s;
        p.text(
            at,
            egui::Align2::LEFT_CENTER,
            label,
            FontId::proportional(17. * s),
            ink,
        );
        let mut job = egui::text::LayoutJob::simple(
            sub.to_owned(),
            FontId::proportional(13. * s),
            ink,
            (r.right() - at.x).max(0.),
        );
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let detail = p.layout_job(job);
        let pos = at + vec2(0., 20. * s - detail.size().y * 0.5);
        p.galley(pos, detail, ink);
    } else {
        let font = (if active { 22. } else { 19. } * scale).min(r.height() * 0.65);
        p.text(
            at,
            egui::Align2::LEFT_CENTER,
            label,
            FontId::proportional(font),
            ink,
        );
    }
    response
}

/// Fixed actions map to the prompts under the list, independent of row focus.
pub fn action_button(
    ui: &mut Ui,
    theme: &UiTheme,
    size: egui::Vec2,
    label: &str,
    primary: bool,
    scale: f32,
) -> egui::Response {
    let (r, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let (fill, ink) = match (primary, response.hovered()) {
        (true, true) => (theme.text_primary(), theme.text_dark()),
        (true, false) => (theme.accent(), theme.text_dark()),
        (false, true) => (theme.panel_hi(), theme.text_primary()),
        (false, false) => (theme.well(), theme.text_primary()),
    };
    ui.painter().rect_filled(r, 5., fill);
    ui.painter().text(
        r.center(),
        egui::Align2::CENTER_CENTER,
        label,
        FontId::proportional(17. * scale),
        ink,
    );
    response
}

/// Compact tabs and secondary actions.
pub fn tab_button(
    ui: &mut Ui,
    theme: &UiTheme,
    label: &str,
    selected: bool,
    scale: f32,
) -> egui::Response {
    let color = if selected {
        theme.accent()
    } else {
        theme.text_primary()
    };
    let galley =
        ui.painter()
            .layout_no_wrap(label.to_owned(), FontId::proportional(14. * scale), color);
    let size = vec2(galley.size().x + 24. * scale, 32. * scale);
    let (r, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, 4., theme.panel_hi());
    }
    if selected {
        ui.painter().hline(
            r.x_range().shrink(11. * scale),
            r.bottom() - scale,
            Stroke::new(theme.bar_thickness * scale, color),
        );
    }
    ui.painter()
        .galley(r.center() - galley.size() * 0.5, galley, color);
    resp
}

/// Vector stroke segments in normalized `[0, 1] x [0, 1]` glyph space for our
/// geometric bold-italic display headers.
pub(crate) fn glyph_segments(ch: char) -> &'static [((f32, f32), (f32, f32))] {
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
