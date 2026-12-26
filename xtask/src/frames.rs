//! `cargo xtask frames run.csv ...`: how even the frames of logged runs were, how large
//! they were drawn, and what kept them from the rate of the screen.

/// The columns that are needed, in the order of [`Row`].
const COLUMNS: [&str; 6] = ["tick", "frame_ms", "cpu_ms", "gpu_ms", "room_ms", "size"];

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
    // Longer ones are pauses.
    times.into_iter().filter(|ms| *ms < 99.0).collect()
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
         {:.0}% uneven",
        times.len(),
        1e3 * times.len() as f64 / times.iter().sum::<f64>(),
        at(&all, 0.5),
        at(&all, 0.95),
        at(&all, 0.99),
        share(changes.count()),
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
}
