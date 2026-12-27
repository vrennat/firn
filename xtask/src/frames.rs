//! `cargo xtask frames run.csv ...`: how even the frames of logged runs were, how large
//! they were drawn, and what kept them from the rate of the screen.

/// The columns that are needed, in the order of [`Row`].
const COLUMNS: [&str; 7] = [
    "tick", "frame_ms", "cpu_ms", "gpu_ms", "room_ms", "size", "wait_ms",
];

/// Numbers of one frame. Logs from before 2026-12-26 only have the first.
type Row = [Option<f64>; COLUMNS.len()];

pub(super) fn rows(text: &str) -> Vec<Row> {
    let mut at = [None; COLUMNS.len()];
    let mut rows = Vec::new();
    for line in text.lines().filter(|l| !l.starts_with(['#', '+'])) {
        let cells: Vec<&str> = line.split(',').collect();
        if cells[0] == "tick" {
            at = COLUMNS.map(|name| cells.iter().position(|c| *c == name));
        } else {
            rows.push(at.map(|i| cells.get(i?)?.parse().ok()));
        }
    }
    rows
}

/// A picture that stood for longer than this was a pause, ms.
const PAUSE: f64 = 500.0;

/// How long each picture stood, ms: as measured, or in older logs by the clock of the
/// skier, which is evened out a little.
pub(super) fn times(rows: &[Row]) -> Vec<f64> {
    let real = |r: &Row| r[1].filter(|ms| *ms > 0.0);
    let ticks = |w: &[Row]| Some(w[1][0]? - w[0][0]?).filter(|ms| *ms > 0.0);
    let times: Vec<f64> = if rows.iter().any(|r| real(r).is_some()) {
        rows.iter().filter_map(real).collect()
    } else {
        rows.windows(2).filter_map(ticks).collect()
    };
    times.into_iter().filter(|ms| *ms < PAUSE).collect()
}

fn at(sorted: &[f64], share: f64) -> f64 {
    let last = sorted.len().saturating_sub(1);
    (sorted.get((sorted.len() as f64 * share) as usize))
        .or(sorted.get(last))
        .copied()
        .unwrap_or(0.0)
}

fn sorted(values: impl Iterator<Item = f64>) -> Vec<f64> {
    let mut v: Vec<f64> = values.collect();
    v.sort_unstable_by(f64::total_cmp);
    v
}

/// Stretches where frames took at least a quarter longer than in the two seconds before,
/// while our own work on the graphics chip did not. Something else was in the way then,
/// such as the volume display of macOS.
fn held_up(rows: &[Row]) -> Vec<String> {
    let rows: Vec<[f64; 7]> = (rows.iter())
        .filter(|r| r[1].is_some_and(|ms| ms > 0.0 && ms < PAUSE) && r[3].is_some())
        .map(|r| r.map(|v| v.unwrap_or(0.0)))
        .collect();
    let middle = |rows: &[[f64; 7]], i: usize| at(&sorted(rows.iter().map(|r| r[i])), 0.5);
    let start = rows.first().map_or(0.0, |r| r[0]);
    let mut out = Vec::new();
    let mut i = 0;
    while i < rows.len() {
        let after = |t: f64| rows.partition_point(|r| r[0] < t);
        let here = |i: usize| &rows[i..(i + 9).min(rows.len())];
        let before = &rows[after(rows[i][0] - 2000.0)..i];
        let [usual, own] = [1, 3].map(|c| middle(before, c));
        let slow = |i: usize| {
            middle(here(i), 1) > 1.25 * usual && middle(here(i), 3) < 1.25 * own.max(1.0)
        };
        if before.len() < 30 || !slow(i) {
            i += 1;
            continue;
        }
        let end = (i..rows.len()).find(|j| !slow(*j)).unwrap_or(rows.len());
        let part = &rows[i..end];
        let [from, to] = [part[0][0], part[part.len() - 1][0]].map(|t| (t - start) * 1e-3);
        if to - from > 0.2 {
            let longest = part.iter().map(|r| r[1]).fold(0.0, f64::max);
            out.push(format!(
                "{from:.1} s, for {:.1} s: {:.1} ms from frame to frame after {usual:.1}, \
                 {longest:.0} at most; graphics chip {:.1} after {own:.1}, waited {:.1}; \
                 picture {:.0}% at least",
                to - from,
                middle(part, 1),
                middle(part, 3),
                middle(part, 6),
                100.0 * part.iter().map(|r| r[5]).fold(1.0, f64::min),
            ));
        }
        i = end.max(i + 1);
    }
    out
}

fn summary(text: &str) -> Option<String> {
    let rows = rows(text);
    let times = times(&rows);
    if times.is_empty() {
        return None;
    }
    let all = sorted(times.iter().copied());
    let changes = times.windows(2).filter(|w| (w[0] - w[1]).abs() > 3.0);
    let share = |n: usize| 100.0 * n as f64 / times.len() as f64;
    let mut out = format!(
        "{} frames, {:.1} a second; ms: half under {:.1}, 95 of 100 under {:.1}, 99 under {:.1}; \
         {:.0}% uneven, {} over 20, longest {:.0}",
        times.len(),
        1e3 * times.len() as f64 / times.iter().sum::<f64>(),
        at(&all, 0.5),
        at(&all, 0.95),
        at(&all, 0.99),
        share(changes.count()),
        all.iter().filter(|ms| **ms > 20.0).count(),
        at(&all, 1.0),
    );
    let head = text.lines().next().unwrap_or("");
    if let Some(from) = head.find("picture:Some((") {
        let rest = &head[from + 14..];
        out += &format!(
            "\n  {}",
            &rest[..rest.find("))").map_or(rest.len(), |i| i + 1)]
        );
    }
    let column = |i: usize| sorted(rows.iter().filter_map(|r| r[i]).filter(|v| *v > 0.0));
    let [cpu, gpu, room, size] = [2, 3, 4, 5].map(column);
    if !gpu.is_empty() {
        out += &format!(
            "\n  work, half and 95 of 100 under: processor {:.1} and {:.1} ms, graphics chip \
             {:.1} and {:.1} ms\n  aimed for {:.1} ms at least and {:.1} ms at most; picture {:.0}% \
             in the middle, {:.0}% at least",
            at(&cpu, 0.5),
            at(&cpu, 0.95),
            at(&gpu, 0.5),
            at(&gpu, 0.95),
            at(&room, 0.0),
            at(&room, 1.0),
            100.0 * at(&size, 0.5),
            100.0 * at(&size, 0.0),
        );
        let sizes = rows.windows(2).filter(|w| w[0][5] != w[1][5]).count();
        out += &format!(", {sizes} changes");
        let slow = held_up(&rows);
        if !slow.is_empty() {
            out += "\n  slow, but not by our own work on the graphics chip:";
        }
        for stretch in slow {
            out += &format!("\n    at {stretch}");
        }
    }
    Some(out)
}

pub fn run(args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        return Err("name one or more run logs".into());
    }
    for file in args {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
        let what = summary(&text).unwrap_or("no frames".into());
        println!("{file}: {what}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_and_old_logs_are_summed_up() {
        let old =
            "# (version:4)\n# (spawn:())\ntick,time\n16,0.016\n33,0.033\n+3 clear\n50,0.050\n";
        assert!(summary(old).unwrap().starts_with("2 frames, 58.8 a second"));
        let new = "# (version:4,picture:Some((screen_hz:120.0,vsync:true)))\n\
            tick,time,frame_ms,cpu_ms,gpu_ms,room_ms,size\n\
            8,0.008,8.33,3.0,7.0,8.33,0.820\n16,0.016,8.33,3.0,7.2,8.33,0.765\n";
        let new = summary(new).unwrap();
        assert!(
            new.contains("120.0 a second") && new.contains("1 changes"),
            "{new}"
        );
        assert!(new.contains("screen_hz:120.0,vsync:true)"), "{new}");
        assert_eq!(summary("# nothing\n"), None);
    }

    #[test]
    fn a_stretch_held_up_by_others_is_listed() {
        let mut text = String::from("tick,frame_ms,cpu_ms,gpu_ms,wait_ms,room_ms,size\n");
        let (mut tick, mut n) = (0.0, 0);
        while tick < 12_000.0 {
            // Others for a second at 4 s, more work of our own for a second at 8 s.
            let second = (tick / 1000.0) as u32;
            let (frame, gpu, wait) = match second {
                4 => (if n % 10 == 0 { 50.0 } else { 16.7 }, 7.2, 12.0),
                8 => (16.7, 14.0, 9.0),
                _ => (8.33, 7.0, 3.0),
            };
            tick += frame;
            n += 1;
            text += &format!("{tick:.0},{frame},3.0,{gpu},{wait},8.33,1.0\n");
        }
        let all = summary(&text).unwrap();
        let slow: Vec<&str> = all.lines().filter(|l| l.contains("    at ")).collect();
        assert_eq!(slow.len(), 1, "{all}");
        assert!(all.contains("5 over 20, longest 50"), "{all}");
        assert!(slow[0].contains("at 4.0 s, for 0.9 s: 16.7 ms"), "{all}");
        assert!(
            slow[0].contains("50 at most") && slow[0].contains("waited 12.0"),
            "{all}"
        );
    }
}
