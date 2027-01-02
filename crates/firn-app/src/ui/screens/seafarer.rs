//! The artist's signature on the title and the original print with the track.
use egui::{Color32, ColorImage, Id, Painter, Rect, TextureHandle, TextureOptions, pos2};

fn texture(
    painter: &Painter,
    name: &'static str,
    pixels: impl FnOnce() -> ColorImage,
) -> TextureHandle {
    let ctx = painter.ctx();
    let id = Id::unique(name);
    ctx.data(|d| d.get_temp::<TextureHandle>(id))
        .unwrap_or_else(|| {
            let image = ctx.load_texture(name, pixels(), TextureOptions::LINEAR);
            ctx.data_mut(|d| d.insert_temp(id, image.clone()));
            image
        })
}

pub(super) fn wordmark(painter: &Painter, credit: Rect, scale: f32, color: Color32) {
    let name = texture(painter, "Seafarer wordmark", || {
        let ink = include_bytes!(concat!(env!("OUT_DIR"), "/seafarer.alpha"));
        ColorImage::new(
            [150, 18],
            ink.iter().copied().map(Color32::from_white_alpha).collect(),
        )
    });
    let at = credit.right_center() + egui::vec2(77., 0.) * scale;
    painter.image(
        name.id(),
        Rect::from_center_size(at, egui::vec2(144., 17.28) * scale),
        Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
        color,
    );
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn cover(painter: &Painter, row: Rect) {
    let print = texture(painter, "Seafarer cover", || {
        let rgb = include_bytes!(concat!(env!("OUT_DIR"), "/seafarer.rgb"));
        ColorImage::from_rgb([90, 90], rgb)
    });
    // Keep a narrow paper margin around all the lettering and contours.
    painter.image(
        print.id(),
        row,
        Rect::from_min_max(pos2(0.15, 0.14), pos2(0.85, 0.84)),
        Color32::WHITE,
    );
}
