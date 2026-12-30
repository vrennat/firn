//! Read a copied profile. Only this command interprets the timing evidence.
use crate::frames;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

pub fn run(args: &[String]) -> Result<(), String> {
    let [dir] = args else {
        return Err("usage: cargo xtask logs <Firn folder>".into());
    };
    print!("{}", report(Path::new(dir)).map_err(|e| e.to_string())?);
    Ok(())
}

// The only free text is the last field of a note. It cannot set a key.
fn field<'a>(line: &'a str, key: &str) -> &'a str {
    line.split(" text=")
        .next()
        .unwrap_or_default()
        .split_ascii_whitespace()
        .filter_map(|word| word.split_once('='))
        .find_map(|(k, v)| (k == key).then_some(v))
        .unwrap_or("")
}

fn number(line: &str, key: &str) -> f64 {
    field(line, key).parse().unwrap_or_default()
}

#[derive(Clone, Copy)]
struct Event<'a> {
    ms: u64,
    kind: &'a str,
    line: &'a str,
}

impl<'a> Event<'a> {
    fn parse(line: &'a str) -> Option<Self> {
        let mut words = line.split_whitespace();
        Some(Self {
            ms: words.next()?.parse().ok()?,
            kind: words.next()?,
            line,
        })
    }
    fn start(self) -> u64 {
        field(self.line, "start_ms").parse().unwrap_or(self.ms)
    }
}

#[derive(Default)]
struct Stats {
    count: usize,
    on_time: usize,
    total: f64,
    peak: f64,
}

impl Stats {
    fn add(&mut self, n: usize, on: usize, total: f64, peak: f64) {
        self.count += n;
        self.on_time += on;
        self.total += total;
        self.peak = self.peak.max(peak);
    }
    fn window(&self) -> String {
        if self.count == 0 {
            return "no samples".into();
        }
        format!(
            "{:.2} ms mean, {:.2} peak (n={})",
            self.total / self.count as f64,
            self.peak,
            self.count
        )
    }
    fn summary(&self, hz: f64) -> String {
        if self.count == 0 || self.total <= 0. {
            return "no timed frames".into();
        }
        let rate = 1000. * self.count as f64 / self.total;
        let mut s = format!("{rate:.1} fps, {} frames", self.count);
        if hz > 0. {
            let _ = write!(
                s,
                ", {:.1}% within {hz:.0} Hz",
                100. * self.on_time as f64 / self.count as f64
            );
        }
        s
    }
}

fn samples(events: &[Event], from: u64, to: u64) -> Stats {
    let mut s = Stats::default();
    for e in events
        .iter()
        .filter(|e| e.kind == "frames" && e.ms > from && e.ms <= to)
    {
        let n = |k| number(e.line, k);
        s.add(
            n("n") as usize,
            n("within") as usize,
            n("total_ms"),
            n("max_ms"),
        );
    }
    s
}

fn cause(line: &str, offscreen: bool) -> String {
    let ms = |k| number(line, k);
    let usual = ms("usual_ms");
    let (key, label) = [
        ("wait_ms", "drawable wait"),
        ("present_ms", "present"),
        ("cpu_ms", "CPU"),
        ("gpu_ms", "GPU"),
        (
            "event_ms",
            if offscreen {
                "offscreen sync / other"
            } else {
                "outside measured work"
            },
        ),
        ("sleep_ms", "pacing"),
    ]
    .into_iter()
    .max_by(|a, b| ms(a.0).total_cmp(&ms(b.0)))
    .unwrap();
    let mut why = if !matches!(key, "event_ms" | "sleep_ms")
        && ms("cpu_ms") <= usual
        && ms("gpu_ms") <= usual
        && ms("wait_ms").max(ms("present_ms")) < usual * 0.4
    {
        "unexplained interval".to_owned()
    } else {
        format!("{label} {:.2} ms", ms(key))
    };
    if key == "cpu_ms" {
        let stage = ["sim_ms", "skier_ms", "upload_ms", "encode_ms", "submit_ms"]
            .into_iter()
            .max_by(|a, b| ms(a).total_cmp(&ms(b)))
            .unwrap();
        if ms(stage) > 0. {
            let _ = write!(
                why,
                ", {} {:.2} ms",
                stage.trim_end_matches("_ms"),
                ms(stage)
            );
        }
    }
    let gpu = if ms("gpu_ms") > 0. {
        format!("{:.2}", ms("gpu_ms"))
    } else {
        "n/a".into()
    };
    format!(
        "{why} (CPU {:.2}, GPU {gpu}, drawable {:.2} ms)",
        ms("cpu_ms"),
        ms("wait_ms")
    )
}

fn detail(out: &mut String, e: Event, events: &[Event], offscreen: bool) {
    let start = e.start();
    let what = if e.kind == "slow_stretch" {
        format!(
            "slow stretch {:.2} s at {:.2} ms",
            number(e.line, "duration_ms") / 1000.,
            number(e.line, "mean_ms")
        )
    } else {
        format!("hitch {:.2} ms", number(e.line, "frame_ms"))
    };
    let _ = write!(
        out,
        "  {:.3}s {what}, likely {}",
        start as f64 / 1000.,
        cause(e.line, offscreen)
    );
    for key in ["run", "tick", "events", "prev_ms"] {
        let v = field(e.line, key);
        if !matches!(
            v,
            "" | "none" | "tiles:0,resize:false" | "tiles:0,shader:false,resize:false"
        ) {
            let _ = write!(out, " {key}={v}");
        }
    }
    let mut recent = BTreeMap::new();
    let mut delayed = false;
    for c in events.iter().filter(|c| {
        c.ms > 0
            && c.ms >= start.saturating_sub(3000)
            && (c.ms <= start || (c.kind == "volume" && c.ms - start <= 500))
    }) {
        delayed |= c.ms > start;
        match c.kind {
            "change" | "volume" => {
                recent.insert(field(c.line, "key"), field(c.line, "value"));
            }
            "place" => {
                recent.insert("place", field(c.line, "id"));
            }
            "window" => {
                recent.insert("window", field(c.line, "state"));
            }
            "error" => {
                recent.insert("error", field(c.line, "source"));
            }
            _ => {}
        }
    }
    if !recent.is_empty() {
        out.push_str(if delayed {
            " / preceding 3s + volume poll"
        } else {
            " / preceding 3s"
        });
        for (k, v) in recent {
            let _ = write!(out, " {k}={v}");
        }
    }
    out.push('\n');
}

fn volume(out: &mut String, e: Event, events: &[Event]) {
    // The poll can arrive just after the first late frame, and one press after another
    // makes one long stretch.
    let stretch = events
        .iter()
        .find(|s| s.kind == "slow_stretch" && s.start() <= e.ms + 500 && s.ms + 200 >= e.ms);
    let (start, end) = stretch.map_or((e.ms.saturating_sub(200), e.ms.saturating_add(200)), |s| {
        (s.start(), s.ms)
    });
    let before = samples(events, start.saturating_sub(3000), start);
    let during = samples(events, start, end);
    let after = samples(events, end, end.saturating_add(3000));
    let _ = writeln!(
        out,
        "  {:.3}s system volume {} {} -> {}\n    3s before {}\n    during ({:.2}s) {}\n    3s after  {}",
        e.ms as f64 / 1000.,
        field(e.line, "key"),
        field(e.line, "prev"),
        field(e.line, "value"),
        before.window(),
        end.saturating_sub(start) as f64 / 1000.,
        during.window(),
        after.window()
    );
}

fn files(
    root: &Path,
    dir: &str,
    prefix: &str,
    suffix: &str,
) -> std::io::Result<BTreeMap<String, PathBuf>> {
    let mut files = BTreeMap::new();
    let folder = root.join(dir);
    if folder.try_exists()? {
        for file in fs::read_dir(folder)? {
            let file = file?;
            let name = file.file_name().to_string_lossy().into_owned();
            if name.starts_with(prefix) && name.ends_with(suffix) && file.file_type()?.is_file() {
                files.insert(name, file.path());
            }
        }
    }
    Ok(files)
}

fn report(root: &Path) -> std::io::Result<String> {
    fs::metadata(root)?;
    let sessions = files(root, "sessions", "session-", ".log")?;
    let mut runs = files(root, "marks/runs", "run-", ".csv")?;
    runs.extend(files(root, "runs", "run-", ".csv")?);
    let mut notes = String::from("Feedback notes\n");
    let mut summary = String::from("\nSessions and runs\n");
    let mut details = String::from("\nTiming and errors\n");
    let mut stretches = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let path = root.join("notes.log");
    let saved = if path.try_exists()? {
        String::from_utf8_lossy(&fs::read(path)?).into_owned()
    } else {
        String::new()
    };
    let mut note = |line: &str, header: &str, events: &[Event]| {
        let id = (
            field(line, "session").to_owned(),
            field(line, "session_ms").to_owned(),
        );
        if !seen.insert(id) {
            return;
        }
        let text = line.split_once(" text=").map_or("", |(_, s)| s);
        let v = |key| field(line, key);
        let ms = number(line, "session_ms") as u64;
        let commit = match (v("commit"), field(header, "commit")) {
            ("", "") => "unknown",
            ("", old) => old,
            (stamp, _) => stamp,
        };
        let layout = match v("ski_controls") {
            "" => "unknown",
            layout => layout,
        };
        // Look up a filename only in the inventory, never open a path from a note.
        let status = match v("run") {
            "" | "none" => "unavailable",
            name if runs.contains_key(name) => "available",
            _ => "missing",
        };
        let _ = writeln!(
            notes,
            "  {} +{ms}ms {text}\n    picture={} run={} tick={} run_status={status} commit={commit} ski_controls={layout} place={} skier={} camera={}\n    preceding 10s {}",
            v("session"),
            v("picture"),
            v("run"),
            v("tick"),
            v("place"),
            v("skier"),
            v("camera"),
            v("before_10s")
        );
        if !events.is_empty() {
            let before = samples(events, ms.saturating_sub(3000), ms);
            let after = samples(events, ms, ms.saturating_add(3000));
            let _ = writeln!(
                notes,
                "    3s before {} / after {}",
                before.window(),
                after.window()
            );
        }
    };
    for (name, path) in sessions {
        let text = fs::read_to_string(path)?;
        let mut events: Vec<_> = text.lines().filter_map(Event::parse).collect();
        events.sort_by_key(|e| e.ms);
        let header = text.lines().next().unwrap_or("");
        let mut body = String::new();
        let offscreen = field(header, "offscreen") == "true";
        let info = if offscreen {
            "offscreen benchmark, "
        } else {
            ""
        };
        let stats = samples(&events, 0, u64::MAX);
        if let Some(level) = events
            .iter()
            .find(|e| e.kind == "initial" && field(e.line, "key") == "level")
            && field(level.line, "value") == "unknown"
        {
            let output = events
                .iter()
                .find(|e| field(e.line, "key") == "audio_out")
                .map_or("unknown", |e| field(e.line, "value"));
            let _ = writeln!(body, "  System volume unavailable on {output} output");
        }
        let mut slow = 0;
        let mut end = "no clean end".to_owned();
        for &e in &events {
            match e.kind {
                "hitch" | "slow_stretch" => {
                    if e.kind == "slow_stretch" {
                        slow += 1;
                        *stretches
                            .entry(field(e.line, "run").to_owned())
                            .or_insert(0) += 1;
                    }
                    detail(&mut body, e, &events, offscreen);
                }
                "note" => note(e.line, header, &events),
                "volume" => volume(&mut body, e, &events),
                "error" | "panic" | "prev_session" | "limit" | "dropped" => {
                    let _ = writeln!(body, "  {}", e.line);
                }
                "end" => {
                    end = format!(
                        "clean end at {:.2}s, {} reports omitted",
                        e.ms as f64 / 1000.,
                        field(e.line, "hitches_omitted")
                    )
                }
                _ => {}
            }
        }
        let _ = writeln!(
            summary,
            "  {name} {} {info}{}, slow stretches {slow}, {end}",
            field(header, "commit"),
            stats.summary(number(header, "refresh_hz"))
        );
        if !body.is_empty() {
            let _ = writeln!(details, "{name}\n{}", body.trim_end());
        }
    }
    for line in saved.lines() {
        note(line, "", &[]);
    }
    if seen.is_empty() {
        notes.push_str("  none\n");
    }
    for (name, path) in runs {
        let csv = fs::read_to_string(path)?;
        let rows = frames::rows(&csv);
        let header = csv.lines().next().unwrap_or("");
        let hz = header
            .split_once("screen_hz:")
            .and_then(|(_, s)| s.split([',', ')']).next()?.parse::<f64>().ok())
            .unwrap_or(0.);
        let mut stats = Stats::default();
        // Retain long real intervals. Only legacy tick deltas need the pause filter.
        let measured: Vec<_> = rows
            .iter()
            .filter_map(|r| r[1])
            .filter(|t| *t > 0.)
            .collect();
        let times = if measured.is_empty() {
            frames::times(&rows)
        } else {
            measured
        };
        for ms in times {
            stats.add(1, usize::from(ms <= 1000. / hz + 0.005), ms, ms);
        }
        let slow = stretches.get(name.as_str()).copied().unwrap_or(0);
        let _ = writeln!(
            summary,
            "  {name} {}, logged slow stretches {slow}",
            stats.summary(hz)
        );
    }
    Ok(notes + &summary + &details)
}

#[cfg(test)]
#[path = "../../crates/firn-app/src/logbook/hitch.rs"]
mod hitch;

#[cfg(test)]
mod tests;
