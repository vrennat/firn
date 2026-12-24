//! The clock on a race course: the time, the best one, what a missed gate cost and
//! how far behind the best run a split is. Nowhere else is anything counted.

use super::*;
use crate::game::race::{Bests, Note, RaceDay};
use crate::ui::prompts::{PadStyle, paint_badge};
use firn_world::course::clock::State;

/// Minutes, seconds and hundredths.
pub(super) fn time_text(seconds: f64) -> String {
    let all = (seconds.max(0.0) * 100.0).round() as u64;
    match all / 6000 {
        0 => format!("{}.{:02}", all / 100, all % 100),
        minutes => format!("{minutes}:{:02}.{:02}", all / 100 % 60, all % 100),
    }
}

fn gap_text(seconds: f64) -> String {
    let sign = if seconds < 0.0 { "-" } else { "+" };
    format!("{sign}{}", time_text(seconds.abs()))
}

pub(super) fn draw(
    p: &egui::Painter,
    theme: &UiTheme,
    day: &RaceDay,
    bests: &Bests,
    (device, pad): (InputDevice, PadStyle),
    scale: f32,
) {
    let Some((course, race)) = day.on() else {
        return;
    };
    let screen = p.clip_rect();
    let best = bests.get(&course.id).filter(|b| b.key == course.key);
    let rect = Rect::from_min_size(
        pos2(
            screen.center().x - 128.0 * scale,
            screen.top() + 20.0 * scale,
        ),
        vec2(256.0 * scale, 62.0 * scale),
    );
    let slant = theme.slant * 0.75 * scale;
    paint_slant_rect(p, rect, slant, theme.panel_bg(), Stroke::NONE);
    let stripe = Rect::from_min_max(rect.min, pos2(rect.left() + 6.0 * scale, rect.max.y));
    paint_slant_rect(p, stripe, slant, theme.accent(), Stroke::NONE);
    let text = |at: egui::Pos2, align, text: String, size: f32, color| {
        p.text(at, align, text, FontId::proportional(size * scale), color);
    };
    let left = rect.left() + 24.0 * scale;
    let right = rect.right() - 24.0 * scale;
    p.text(
        pos2(left, rect.top() + 25.0 * scale),
        Align2::LEFT_CENTER,
        time_text(race.time(course)),
        FontId::monospace(29.0 * scale),
        theme.text_primary(),
    );
    text(
        pos2(left, rect.bottom() - 12.0 * scale),
        Align2::LEFT_CENTER,
        course.name.to_uppercase(),
        10.5,
        theme.accent(),
    );
    if let Some(best) = best {
        text(
            pos2(right, rect.top() + 14.0 * scale),
            Align2::RIGHT_CENTER,
            "BEST".into(),
            10.5,
            theme.text_muted(),
        );
        text(
            pos2(right, rect.top() + 30.0 * scale),
            Align2::RIGHT_CENTER,
            time_text(best.time),
            16.0,
            theme.accent_warm(),
        );
    }
    let gates = format!("{} / {}", race.next, course.gates.len());
    text(
        pos2(right, rect.bottom() - 12.0 * scale),
        Align2::RIGHT_CENTER,
        gates,
        10.5,
        theme.text_muted(),
    );

    // One line under it: what just happened, or how the run went.
    let worse = |gap: f64| {
        if gap < 0.0 {
            Color32::from_rgb(120, 235, 150)
        } else {
            theme.accent_warm()
        }
    };
    let note = match (day.result(), day.note()) {
        (Some(r), _) if race.state == State::Done => Some(match r.behind {
            None => ("FIRST TIME ON THE BOARD".into(), theme.accent()),
            Some(gap) if gap < 0.0 => (format!("NEW BEST  {}", gap_text(gap)), worse(gap)),
            Some(gap) => (gap_text(gap), worse(gap)),
        }),
        (_, Some(Note::Missed(gate))) => {
            let cost = course.plan.penalty;
            Some((
                format!("GATE {gate} MISSED  +{cost:.0} s"),
                theme.accent_alert(),
            ))
        }
        (_, Some(Note::Split(gap))) => Some((gap_text(gap), worse(gap))),
        _ => None,
    };
    let middle = pos2(rect.center().x, rect.bottom() + 20.0 * scale);
    if let Some((words, color)) = note {
        let wide = (words.len() as f32 * 9.6 + 34.0) * scale;
        let line = Rect::from_center_size(middle, vec2(wide, 27.0 * scale));
        paint_slant_rect(p, line, 5.0 * scale, theme.panel_bg(), Stroke::NONE);
        text(middle, Align2::CENTER_CENTER, words, 15.0, color);
    }
    if race.state == State::Done {
        let row = middle + vec2(0.0, 30.0 * scale);
        let back = Rect::from_center_size(row, vec2(104.0 * scale, 27.0 * scale));
        paint_slant_rect(p, back, 5.0 * scale, theme.panel_bg(), Stroke::NONE);
        let line = row - vec2(37.0 * scale, 0.0);
        let size = paint_badge(p, theme, line, PromptGlyph::HoldRestart, device, pad, scale);
        text(
            line + vec2(size + 8.0 * scale, 0.0),
            Align2::LEFT_CENTER,
            "Again".into(),
            13.0,
            theme.text_primary(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_read_like_on_a_scoreboard() {
        assert_eq!(time_text(0.0), "0.00");
        assert_eq!(time_text(41.237), "41.24");
        assert_eq!(time_text(59.999), "1:00.00");
        assert_eq!(time_text(72.5), "1:12.50");
        assert_eq!(gap_text(-0.341), "-0.34");
        assert_eq!(gap_text(2.0), "+2.00");
    }
}
