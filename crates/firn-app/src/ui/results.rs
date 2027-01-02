//! How a song went, at the bottom right of its finish screen.
use super::theme::UiTheme;
use crate::game::Results;
use egui::{Align2, FontId, Painter, Rect, vec2};

pub(super) fn paint(
    p: &Painter,
    theme: &UiTheme,
    results: &Results,
    named: bool,
    screen: Rect,
    s: f32,
) {
    let size = vec2(368., 226.) * s;
    let card = Rect::from_min_size(screen.right_bottom() - size - vec2(28., 66.) * s, size);
    p.rect_filled(card, 7., theme.panel_bg());
    let text = |x: f32, y: f32, size: f32, color, words: &str| {
        let mut job = egui::text::LayoutJob::simple(
            words.to_owned(),
            FontId::proportional(size * s),
            color,
            (346. - x) * s,
        );
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let line = p.layout_job(job);
        let at = card.min + vec2(x, y) * s - vec2(0., line.size().y * 0.5);
        p.galley(at, line, color);
    };
    if named {
        text(22., 26., 18., theme.text_primary(), &results.title);
        text(22., 48., 13.5, theme.accent(), &results.artist);
    }
    text(22., 81., 13., theme.text_muted(), "Score");
    p.text(
        card.min + vec2(22., 112.) * s,
        Align2::LEFT_CENTER,
        results.score.to_string(),
        FontId::monospace(40. * s),
        theme.text_primary(),
    );
    if results.beaten() {
        text(246., 81., 18., theme.accent(), "New best");
        if let Some(best) = results.best {
            let words = format!("was {best}");
            text(246., 112., 15., theme.text_muted(), &words);
        }
    } else if let Some(best) = results.best {
        text(246., 81., 13., theme.text_muted(), "Best");
        text(246., 112., 18., theme.text_primary(), &best.to_string());
    }
    let seconds = results.seconds as u64;
    for (i, (label, value)) in [
        ("Moves", results.moves.to_string()),
        ("Best chain", results.chain.to_string()),
        ("Song", format!("{}:{:02}", seconds / 60, seconds % 60)),
    ]
    .into_iter()
    .enumerate()
    {
        let x = 22. + i as f32 * 112.;
        text(x, 166., 13., theme.text_muted(), label);
        text(x, 188., 18., theme.text_primary(), &value);
    }
}
