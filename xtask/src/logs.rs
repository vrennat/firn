//! `cargo xtask logs <folder>`: reads a `Firn` folder copied from a Mac (`sessions/`,
//! `runs/`, `notes.log`, `marks/`) and prints:
//! 1. All player feedback notes first, with their picture, session, run, tick, and
//!    surrounding frame times.
//! 2. One summary line per session and per run (fps, share of frames within refresh,
//!    slow stretches, unclean/panic/error endings).
//! 3. Every slow stretch and hitch with its most likely cause and everything that
//!    changed within 3 s before it (including volume changes within 2 s).
//! 4. The volume question by name: frame times 3 s before, during, and after every
//!    system volume change, plus any hitches within 2 s and their drawable/GPU/CPU split.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

/// Parsed key-value event from `Firn/sessions/session-*.log`.
#[derive(Clone, Debug)]
pub struct SessionEvent {
    pub ms: u64,
    pub kind: String,
    pub fields: BTreeMap<String, String>,
}

impl SessionEvent {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields.get(key).map(String::as_str)
    }

    pub fn get_f64(&self, key: &str) -> Option<f64> {
        self.get(key)?.parse().ok()
    }

    pub fn get_u64(&self, key: &str) -> Option<u64> {
        self.get(key)?.parse().ok()
    }
}

/// One parsed session log file.
#[derive(Clone, Debug)]
pub struct ParsedSession {
    pub file_name: String,
    pub refresh_hz: f64,
    pub events: Vec<SessionEvent>,
    /// `(session_ms_at_run_start, run_file_name)`
    pub runs: Vec<(u64, String)>,
}

/// Per-frame timing sample reconstructed from a `run-*.csv` file.
#[derive(Clone, Copy, Debug)]
pub struct RunFrame {
    pub tick: u64,
    /// Offset in ms from the start of this run.
    pub rel_ms: f64,
    /// Real frame duration in ms (`frame_ms` column when present, else `dtick`).
    pub frame_ms: f64,
    pub gpu_ms: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct ParsedRun {
    pub file_name: String,
    pub place: String,
    pub screen_hz: Option<f64>,
    pub frames: Vec<RunFrame>,
    pub stretches: Vec<RunStretch>,
}

#[derive(Clone, Copy, Debug)]
pub struct RunStretch {
    pub start_rel_ms: f64,
    pub end_rel_ms: f64,
    pub usual_ms: f64,
    pub mean_ms: f64,
    pub max_ms: f64,
    pub mean_gpu_ms: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct ParsedNote {
    pub stamp: String,
    pub session: String,
    pub text: String,
    pub picture: String,
    pub run: String,
    pub tick: Option<u64>,
    pub place: String,
    pub screen: String,
    pub skier: String,
    pub before_10s: String,
}

pub fn run(args: &[String]) -> Result<(), String> {
    let Some(folder) = args.first() else {
        return Err("usage: cargo xtask logs <Firn-folder>".into());
    };
    if args.len() > 1 {
        return Err("expected one folder path: cargo xtask logs <Firn-folder>".into());
    }
    let report = analyze_folder(Path::new(folder))?;
    print!("{report}");
    Ok(())
}

pub fn analyze_folder(root: &Path) -> Result<String, String> {
    if !root.exists() {
        return Err(format!("{}: no such folder", root.display()));
    }

    let mut sessions = Vec::new();
    let sessions_dir = root.join("sessions");
    let running_marker = fs::read_to_string(sessions_dir.join("running"))
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());

    if let Ok(entries) = fs::read_dir(&sessions_dir) {
        let mut paths: Vec<PathBuf> = entries
            .filter_map(|e| Some(e.ok()?.path()))
            .filter(|p| {
                let n = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                n.starts_with("session-") && n.ends_with(".log")
            })
            .collect();
        paths.sort();
        for path in paths {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("session.log")
                .to_owned();
            if let Ok(text) = fs::read_to_string(&path) {
                sessions.push(parse_session(&name, &text));
            }
        }
    }

    let mut runs_map: BTreeMap<String, ParsedRun> = BTreeMap::new();
    for dir in [
        root.to_path_buf(),
        root.join("runs"),
        root.join("marks").join("runs"),
    ] {
        if let Ok(entries) = fs::read_dir(&dir) {
            let mut paths: Vec<PathBuf> = entries
                .filter_map(|e| Some(e.ok()?.path()))
                .filter(|p| {
                    let n = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                    n.starts_with("run-") && n.ends_with(".csv")
                })
                .collect();
            paths.sort();
            for path in paths {
                let name = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("run.csv")
                    .to_owned();
                if runs_map.contains_key(&name) {
                    continue;
                }
                if let Ok(text) = fs::read_to_string(&path) {
                    runs_map.insert(name.clone(), parse_run(&name, &text));
                }
            }
        }
    }

    let notes_text = fs::read_to_string(root.join("notes.log")).unwrap_or_default();
    let mut notes = parse_notes(&notes_text);
    if notes.is_empty() {
        for s in &sessions {
            for ev in s.events.iter().filter(|e| e.kind == "note") {
                notes.push(note_from_event(&s.file_name, ev));
            }
        }
    }

    Ok(render_report(
        Some(root),
        &sessions,
        &runs_map,
        &notes,
        running_marker.as_deref(),
    ))
}

pub fn parse_kv_map(rest: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let bytes = rest.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i] == b' ' {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let key_start = i;
        while i < bytes.len() && bytes[i] != b'=' && bytes[i] != b' ' {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            while i < bytes.len() && bytes[i] != b' ' {
                i += 1;
            }
            continue;
        }
        let key = rest[key_start..i].to_owned();
        i += 1;
        let val = if i < bytes.len() && bytes[i] == b'"' {
            i += 1;
            let mut out = String::new();
            while i < bytes.len() {
                let ch = rest[i..].chars().next().unwrap();
                i += ch.len_utf8();
                match ch {
                    '"' => break,
                    '\\' if i < bytes.len() => {
                        let esc = rest[i..].chars().next().unwrap();
                        i += esc.len_utf8();
                        match esc {
                            'n' => out.push('\n'),
                            other => out.push(other),
                        }
                    }
                    other => out.push(other),
                }
            }
            out
        } else {
            let val_start = i;
            while i < bytes.len() && bytes[i] != b' ' {
                i += 1;
            }
            rest[val_start..i].to_owned()
        };
        map.insert(key, val);
    }
    map
}

pub fn parse_session(file_name: &str, text: &str) -> ParsedSession {
    let mut events = Vec::new();
    let mut refresh_hz = 120.0f64;
    let mut runs = Vec::new();

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.splitn(3, ' ');
        let Some(ms_tok) = parts.next() else {
            continue;
        };
        let Ok(ms) = ms_tok.parse::<u64>() else {
            continue;
        };
        let Some(kind) = parts.next() else {
            continue;
        };
        let rest = parts.next().unwrap_or("");
        let fields = parse_kv_map(rest);
        if kind == "session" {
            if let Some(hz) = fields.get("refresh_hz").and_then(|v| v.parse().ok()) {
                refresh_hz = hz;
            }
        } else if kind == "mac_state" {
            if let Some(hz) = fields.get("refresh_hz").and_then(|v| v.parse().ok()) {
                refresh_hz = hz;
            } else if fields.get("key").is_some_and(|k| k == "refresh_hz")
                && let Some(hz) = fields.get("value").and_then(|v| v.parse().ok())
            {
                refresh_hz = hz;
            }
        } else if kind == "run"
            && let Some(f) = fields.get("file")
            && f != "none"
        {
            let again = fields.get("again").is_some_and(|v| v == "true");
            if !again || !runs.iter().any(|(_, existing)| existing == f) {
                runs.push((ms, f.clone()));
            }
        }
        events.push(SessionEvent {
            ms,
            kind: kind.to_owned(),
            fields,
        });
    }

    ParsedSession {
        file_name: file_name.to_owned(),
        refresh_hz,
        events,
        runs,
    }
}

pub fn parse_notes(text: &str) -> Vec<ParsedNote> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.splitn(3, ' ');
        let Some(stamp) = parts.next() else {
            continue;
        };
        let Some(kind) = parts.next() else {
            continue;
        };
        if kind != "note" {
            continue;
        }
        let fields = parse_kv_map(parts.next().unwrap_or(""));
        out.push(ParsedNote {
            stamp: stamp.to_owned(),
            session: fields
                .get("session")
                .cloned()
                .unwrap_or_else(|| "unknown".into()),
            text: fields.get("text").cloned().unwrap_or_default(),
            picture: fields
                .get("picture")
                .cloned()
                .unwrap_or_else(|| "none".into()),
            run: fields.get("run").cloned().unwrap_or_else(|| "none".into()),
            tick: fields.get("tick").and_then(|t| t.parse().ok()),
            place: fields.get("place").cloned().unwrap_or_else(|| "-".into()),
            screen: fields.get("screen").cloned().unwrap_or_else(|| "-".into()),
            skier: fields.get("skier").cloned().unwrap_or_else(|| "-".into()),
            before_10s: fields.get("before_10s").cloned().unwrap_or_default(),
        });
    }
    out
}

fn note_from_event(session_file: &str, ev: &SessionEvent) -> ParsedNote {
    ParsedNote {
        stamp: format!("{}ms", ev.ms),
        session: session_file.to_owned(),
        text: ev.get("text").unwrap_or("").to_owned(),
        picture: ev.get("picture").unwrap_or("none").to_owned(),
        run: ev.get("run").unwrap_or("none").to_owned(),
        tick: ev.get_u64("tick"),
        place: ev.get("place").unwrap_or("-").to_owned(),
        screen: ev.get("screen").unwrap_or("-").to_owned(),
        skier: ev.get("skier").unwrap_or("-").to_owned(),
        before_10s: ev.get("before_10s").unwrap_or("").to_owned(),
    }
}

pub fn parse_run(file_name: &str, text: &str) -> ParsedRun {
    let mut place = String::from("test-hill");
    let mut screen_hz = None;
    let mut col_tick = Some(0usize);
    let mut col_frame_ms = None;
    let mut col_gpu_ms = None;

    let mut raw_rows: Vec<(u64, Option<f64>, Option<f64>)> = Vec::new();

    for line in text.lines() {
        if let Some(ron) = line.strip_prefix("# ") {
            if let Some(p_idx) = ron.find("place:\"") {
                let after = &ron[p_idx + 7..];
                if let Some(end) = after.find('"') {
                    place = after[..end].to_owned();
                }
            }
            if let Some(hz_idx) = ron.find("screen_hz:") {
                let after = &ron[hz_idx + 10..];
                let end = after
                    .find(|c: char| !c.is_ascii_digit() && c != '.')
                    .unwrap_or(after.len());
                screen_hz = after[..end].parse().ok();
            }
            continue;
        }
        if line.starts_with('+') || line.trim().is_empty() {
            continue;
        }
        let cells: Vec<&str> = line.split(',').collect();
        if cells.first() == Some(&"tick") {
            col_tick = cells.iter().position(|&c| c == "tick");
            col_frame_ms = cells.iter().position(|&c| c == "frame_ms");
            col_gpu_ms = cells.iter().position(|&c| c == "gpu_ms");
            continue;
        }
        let Some(tick) = col_tick
            .and_then(|i| cells.get(i))
            .and_then(|s| s.parse::<u64>().ok())
        else {
            continue;
        };
        if tick == 0 {
            continue;
        }
        let parse_col = |col: Option<usize>| {
            col.and_then(|i| cells.get(i))
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|v| *v > 0.0)
        };
        raw_rows.push((tick, parse_col(col_frame_ms), parse_col(col_gpu_ms)));
    }

    let has_real_frame_ms = raw_rows.iter().any(|r| r.1.is_some());
    let mut frames = Vec::with_capacity(raw_rows.len());
    let mut elapsed_ms = 0.0f64;
    let mut prev_tick: Option<u64> = None;

    for &(tick, f_ms, gpu) in &raw_rows {
        let dt_ms = if has_real_frame_ms {
            f_ms.unwrap_or_else(|| {
                prev_tick
                    .filter(|&p| tick > p)
                    .map_or(8.33, |p| (tick - p) as f64)
            })
        } else {
            match prev_tick {
                Some(p) if tick > p => (tick - p) as f64,
                _ => {
                    prev_tick = Some(tick);
                    continue;
                }
            }
        };
        prev_tick = Some(tick);
        if dt_ms >= 500.0 {
            continue;
        }
        elapsed_ms += dt_ms;
        let rel_ms = if has_real_frame_ms {
            elapsed_ms
        } else {
            tick as f64
        };
        frames.push(RunFrame {
            tick,
            rel_ms,
            frame_ms: dt_ms,
            gpu_ms: gpu,
        });
    }

    let stretches = detect_run_stretches(&frames);
    ParsedRun {
        file_name: file_name.to_owned(),
        place,
        screen_hz,
        frames,
        stretches,
    }
}

fn median(vals: &[f64]) -> f64 {
    if vals.is_empty() {
        return 0.0;
    }
    let mut s = vals.to_vec();
    s.sort_unstable_by(f64::total_cmp);
    s[s.len() / 2]
}

fn percentile(vals: &[f64], p: f64) -> f64 {
    if vals.is_empty() {
        return 0.0;
    }
    let mut s = vals.to_vec();
    s.sort_unstable_by(f64::total_cmp);
    let idx = ((s.len() - 1) as f64 * p).round() as usize;
    s[idx.min(s.len() - 1)]
}

fn detect_run_stretches(frames: &[RunFrame]) -> Vec<RunStretch> {
    if frames.len() < 16 {
        return Vec::new();
    }
    let all_ms: Vec<f64> = frames.iter().map(|f| f.frame_ms).collect();
    let usual = median(&all_ms);
    if usual <= 0.0 {
        return Vec::new();
    }
    let thresh = usual * 1.25;

    let mut out = Vec::new();
    let mut start_idx: Option<usize> = None;
    let mut last_slow_idx = 0usize;
    let mut calm = 0usize;

    for i in 0..frames.len() {
        let win_start = i.saturating_sub(7);
        let mean8 = frames[win_start..=i].iter().map(|f| f.frame_ms).sum::<f64>()
            / (i - win_start + 1) as f64;
        let slow = frames[i].frame_ms >= thresh || (i >= 7 && mean8 >= thresh);
        if slow {
            if start_idx.is_none() {
                start_idx = Some(i);
            }
            last_slow_idx = i;
            calm = 0;
        } else if let Some(s_idx) = start_idx {
            calm += 1;
            if calm >= 4 {
                push_if_long_enough(&mut out, frames, s_idx, last_slow_idx, usual);
                start_idx = None;
                calm = 0;
            }
        }
    }
    if let Some(s_idx) = start_idx {
        push_if_long_enough(&mut out, frames, s_idx, last_slow_idx, usual);
    }
    out
}

fn push_if_long_enough(
    out: &mut Vec<RunStretch>,
    frames: &[RunFrame],
    s_idx: usize,
    e_idx: usize,
    usual_ms: f64,
) {
    let slice = &frames[s_idx..=e_idx];
    if slice.is_empty() {
        return;
    }
    let start_rel = (slice[0].rel_ms - slice[0].frame_ms).max(0.0);
    let end_rel = slice[slice.len() - 1].rel_ms;
    if end_rel - start_rel < 500.0 {
        return;
    }
    let sum: f64 = slice.iter().map(|f| f.frame_ms).sum();
    let max_ms = slice.iter().map(|f| f.frame_ms).fold(0.0, f64::max);
    let gpus: Vec<f64> = slice.iter().filter_map(|f| f.gpu_ms).collect();
    let mean_gpu = (!gpus.is_empty()).then(|| gpus.iter().sum::<f64>() / gpus.len() as f64);
    out.push(RunStretch {
        start_rel_ms: start_rel,
        end_rel_ms: end_rel,
        usual_ms,
        mean_ms: sum / slice.len() as f64,
        max_ms,
        mean_gpu_ms: mean_gpu,
    });
}

/// Formats the complete `cargo xtask logs` output from parsed structures (pure & unit-tested).
pub fn render_report(
    root: Option<&Path>,
    sessions: &[ParsedSession],
    runs: &BTreeMap<String, ParsedRun>,
    notes: &[ParsedNote],
    running_marker: Option<&str>,
) -> String {
    let mut out = String::with_capacity(4096);

    // 1. NOTES FIRST
    let _ = writeln!(out, "=== FEEDBACK NOTES ({}) ===", notes.len());
    if notes.is_empty() {
        let _ = writeln!(out, "  none");
    } else {
        for (i, n) in notes.iter().enumerate() {
            let pic_status = match root {
                Some(r) if n.picture != "none" => {
                    if r.join(&n.picture).exists() {
                        format!("{} (exists)", n.picture)
                    } else {
                        format!("{} (missing)", n.picture)
                    }
                }
                _ => n.picture.clone(),
            };
            let text_shown = if n.text.is_empty() {
                "(marked without text)"
            } else {
                n.text.as_str()
            };
            let tick_str = n.tick.map_or_else(|| "none".into(), |t| format!("{t}"));
            let _ = writeln!(
                out,
                "  {}. [{}] \"{}\" | picture={} | session={} run={} tick={} | place={} screen={} skier={}",
                i + 1,
                n.stamp,
                text_shown,
                pic_status,
                n.session,
                n.run,
                tick_str,
                n.place,
                n.screen,
                n.skier,
            );
            if let Some(run_data) = runs.get(&n.run)
                && let Some(tick) = n.tick
            {
                let around = summarize_run_window_by_tick(run_data, tick, 3000);
                let _ = writeln!(out, "     frames around tick {tick} (+/-3s): {around}");
            } else if !n.before_10s.is_empty() {
                let _ = writeln!(out, "     10s before note: {}", n.before_10s);
            }
        }
    }

    // 2. SESSIONS AND RUNS
    let _ = writeln!(
        out,
        "\n=== SESSIONS ({}) & RUNS ({}) ===",
        sessions.len(),
        runs.len()
    );
    let mut shown_runs = BTreeSet::new();
    for s in sessions {
        let head = s.events.iter().find(|e| e.kind == "session");
        let model = head.and_then(|h| h.get("model")).unwrap_or("Mac");
        let chip = head.and_then(|h| h.get("chip")).unwrap_or("-");
        let os = head.and_then(|h| h.get("os")).unwrap_or("-");
        let commit = head.and_then(|h| h.get("commit")).unwrap_or("-");
        let last_ms = s.events.last().map_or(0, |e| e.ms);
        let ended = if let Some(p) = s.events.iter().find(|e| e.kind == "panic") {
            format!(
                "PANIC at {} ({})",
                p.get("at").unwrap_or("?"),
                p.get("message").unwrap_or("")
            )
        } else if let Some(end) = s.events.iter().rev().find(|e| e.kind == "end") {
            format!("clean ({})", end.get("reason").unwrap_or("clean"))
        } else if running_marker == Some(s.file_name.as_str()) {
            "UNCLEAN (running marker left behind)".into()
        } else {
            "incomplete (no clean end line)".into()
        };
        let errors = s.events.iter().filter(|e| e.kind == "error").count();
        let hitches = s.events.iter().filter(|e| e.kind == "hitch").count();
        let stretches = s
            .events
            .iter()
            .filter(|e| e.kind == "slow_stretch" && e.get("state") == Some("end"))
            .count();
        let prev_unclean = s.events.iter().any(|e| e.kind == "prev_session");
        let prev_note = if prev_unclean {
            " [prev session ended badly]"
        } else {
            ""
        };
        let _ = writeln!(
            out,
            "  session {}: {:.1}s | {model} ({chip}, {os}, {:.0} Hz, commit {commit}) | runs={} hitches={hitches} slow_stretches={stretches} errors={errors} | end={ended}{prev_note}",
            s.file_name,
            last_ms as f64 / 1000.0,
            s.refresh_hz,
            s.runs.len(),
        );
        for err_ev in s.events.iter().filter(|e| e.kind == "error") {
            let _ = writeln!(
                out,
                "    error at {:.2}s: source={} detail={}",
                err_ev.ms as f64 / 1000.0,
                err_ev.get("source").unwrap_or("?"),
                err_ev.get("detail").unwrap_or("?")
            );
        }
        for (start_ms, run_name) in &s.runs {
            shown_runs.insert(run_name.clone());
            if let Some(r) = runs.get(run_name) {
                let hz = r.screen_hz.unwrap_or(s.refresh_hz);
                let line = format_run_summary_line(r, hz, Some(*start_ms));
                let _ = writeln!(out, "    {line}");
            } else {
                let _ = writeln!(
                    out,
                    "    run {run_name} (started at {:.2}s): file not present in runs/",
                    *start_ms as f64 / 1000.0
                );
            }
        }
    }
    for (name, r) in runs {
        if !shown_runs.contains(name) {
            let hz = r.screen_hz.unwrap_or(120.0);
            let _ = writeln!(out, "  {}", format_run_summary_line(r, hz, None));
        }
    }

    // 3. SLOW STRETCHES & HITCHES WITH LIKELY CAUSE & CHANGES WITHIN 3s BEFORE
    let _ = writeln!(out, "\n=== SLOW STRETCHES & HITCHES ===");
    let mut any_anomaly = false;
    for s in sessions {
        for ev in &s.events {
            if ev.kind == "hitch" || (ev.kind == "slow_stretch" && ev.get("state") == Some("end")) {
                any_anomaly = true;
                let anchor_ms = if ev.kind == "slow_stretch" {
                    ev.get_u64("start_ms").unwrap_or(ev.ms)
                } else {
                    ev.ms
                };
                let recent = changes_before(&s.events, anchor_ms, 3000);
                let cause = infer_likely_cause(ev, &recent);
                if ev.kind == "slow_stretch" {
                    let _ = writeln!(
                        out,
                        "  [{} {:.2}s..{:.2}s ({:.2}s)] slow stretch: mean={}ms max={}ms (usual={}ms, verdict={}, bottleneck={}, wait={}ms, gpu={}ms, cpu={}ms) | likely_cause={} | within_3s_before=[{}]",
                        s.file_name,
                        anchor_ms as f64 / 1000.0,
                        ev.ms as f64 / 1000.0,
                        ev.get_f64("duration_ms").unwrap_or(0.0) / 1000.0,
                        ev.get("mean_ms").unwrap_or("?"),
                        ev.get("max_ms").unwrap_or("?"),
                        ev.get("usual_ms").unwrap_or("?"),
                        ev.get("verdict").unwrap_or("?"),
                        ev.get("bottleneck").unwrap_or("?"),
                        ev.get("drawable_wait_ms").unwrap_or("?"),
                        ev.get("gpu_ms").unwrap_or("?"),
                        ev.get("own_cpu_ms").unwrap_or("?"),
                        cause,
                        format_recent_list(&recent),
                    );
                } else {
                    let _ = writeln!(
                        out,
                        "  [{} {:.2}s] hitch: frame_ms={}ms (usual={}ms, verdict={}, bottleneck={}, wait={}ms, gpu={}ms, cpu={}ms, happened={}) | likely_cause={} | within_3s_before=[{}]",
                        s.file_name,
                        ev.ms as f64 / 1000.0,
                        ev.get("frame_ms").unwrap_or("?"),
                        ev.get("usual_ms").unwrap_or("?"),
                        ev.get("verdict").unwrap_or("?"),
                        ev.get("bottleneck").unwrap_or("?"),
                        ev.get("drawable_wait_ms").unwrap_or("?"),
                        ev.get("gpu_ms").unwrap_or("?"),
                        ev.get("own_cpu_ms").unwrap_or("?"),
                        ev.get("happened").unwrap_or("none"),
                        cause,
                        format_recent_list(&recent),
                    );
                }
            }
        }
        let has_logged_stretches = s.events.iter().any(|e| e.kind == "slow_stretch");
        if !has_logged_stretches {
            for &(run_start_ms, ref run_name) in &s.runs {
                if let Some(r) = runs.get(run_name) {
                    for st in &r.stretches {
                        any_anomaly = true;
                        let abs_start = run_start_ms + st.start_rel_ms.round() as u64;
                        let abs_end = run_start_ms + st.end_rel_ms.round() as u64;
                        let recent = changes_before(&s.events, abs_start, 3000);
                        let shown_late = st.mean_gpu_ms.is_some_and(|g| g <= st.usual_ms * 1.15);
                        let cause = infer_run_stretch_cause(shown_late, &recent);
                        let _ = writeln!(
                            out,
                            "  [{} / {} {:.2}s..{:.2}s ({:.2}s)] slow stretch: mean={:.1}ms max={:.1}ms (usual={:.1}ms{}) | likely_cause={} | within_3s_before=[{}]",
                            s.file_name,
                            r.file_name,
                            abs_start as f64 / 1000.0,
                            abs_end as f64 / 1000.0,
                            (st.end_rel_ms - st.start_rel_ms) / 1000.0,
                            st.mean_ms,
                            st.max_ms,
                            st.usual_ms,
                            st.mean_gpu_ms
                                .map_or_else(String::new, |g| format!(", gpu={g:.1}ms")),
                            cause,
                            format_recent_list(&recent),
                        );
                    }
                }
            }
        }
    }
    for (name, r) in runs {
        if !shown_runs.contains(name) {
            for st in &r.stretches {
                any_anomaly = true;
                let shown_late = st.mean_gpu_ms.is_some_and(|g| g <= st.usual_ms * 1.15);
                let cause = infer_run_stretch_cause(shown_late, &[]);
                let _ = writeln!(
                    out,
                    "  [{} {:.2}s..{:.2}s ({:.2}s)] slow stretch: mean={:.1}ms max={:.1}ms (usual={:.1}ms{}) | likely_cause={}",
                    r.file_name,
                    st.start_rel_ms / 1000.0,
                    st.end_rel_ms / 1000.0,
                    (st.end_rel_ms - st.start_rel_ms) / 1000.0,
                    st.mean_ms,
                    st.max_ms,
                    st.usual_ms,
                    st.mean_gpu_ms
                        .map_or_else(String::new, |g| format!(", gpu={g:.1}ms")),
                    cause,
                );
            }
        }
    }
    if !any_anomaly {
        let _ = writeln!(out, "  none");
    }

    // 4. VOLUME QUESTION BY NAME
    let _ = writeln!(
        out,
        "\n=== SYSTEM VOLUME CHANGES (3s before / during / after) ==="
    );
    let mut vol_count = 0usize;
    for s in sessions {
        for ev in s.events.iter().filter(|e| e.kind == "volume") {
            vol_count += 1;
            let at_ms = ev.ms;
            let level = ev.get("level").unwrap_or("?");
            let prev = ev.get("prev").unwrap_or("?");
            let muted = ev.get("muted").unwrap_or("false");
            let audio_out = ev.get("audio_out").unwrap_or("?");
            let _ = writeln!(
                out,
                "  {}. [{} at {:.2}s] volume {} -> {} (muted={muted}, audio_out={audio_out})",
                vol_count,
                s.file_name,
                at_ms as f64 / 1000.0,
                prev,
                level
            );
            if let Some((run_start_ms, run_data)) = active_run_at(s, runs, at_ms) {
                let rel_ms = at_ms.saturating_sub(run_start_ms) as f64;
                let during_end = run_data
                    .stretches
                    .iter()
                    .find(|st| {
                        (st.start_rel_ms - rel_ms).abs() <= 600.0
                            || (st.start_rel_ms <= rel_ms && st.end_rel_ms >= rel_ms)
                    })
                    .map_or(rel_ms + 2000.0, |st| st.end_rel_ms.max(rel_ms + 500.0));
                let during_dur_s = (during_end - rel_ms) / 1000.0;
                let before_stats =
                    summarize_frames_range(&run_data.frames, (rel_ms - 3000.0).max(0.0), rel_ms);
                let during_stats = summarize_frames_range(&run_data.frames, rel_ms, during_end);
                let after_stats = summarize_frames_range(
                    &run_data.frames,
                    during_end,
                    during_end + 3000.0,
                );
                let _ = writeln!(out, "     3s before : {before_stats}");
                let _ = writeln!(out, "     during ({during_dur_s:.2}s): {during_stats}");
                let _ = writeln!(out, "     3s after  : {after_stats}");
            }
            let nearby: Vec<String> = s
                .events
                .iter()
                .filter(|e| {
                    let anchor = if e.kind == "slow_stretch" {
                        e.get_u64("start_ms").unwrap_or(e.ms)
                    } else {
                        e.ms
                    };
                    (e.kind == "hitch"
                        || (e.kind == "slow_stretch" && e.get("state") == Some("end")))
                        && anchor.abs_diff(at_ms) <= 2000
                })
                .map(|e| {
                    format!(
                        "{} (frame/mean={}ms, max={}ms, verdict={}, bottleneck={}, wait={}ms, gpu={}ms, cpu={}ms)",
                        e.kind,
                        e.get("mean_ms").or_else(|| e.get("frame_ms")).unwrap_or("?"),
                        e.get("max_ms").or_else(|| e.get("frame_ms")).unwrap_or("?"),
                        e.get("verdict").unwrap_or("?"),
                        e.get("bottleneck").unwrap_or("?"),
                        e.get("drawable_wait_ms").unwrap_or("?"),
                        e.get("gpu_ms").unwrap_or("?"),
                        e.get("own_cpu_ms").unwrap_or("?"),
                    )
                })
                .collect();
            if !nearby.is_empty() {
                let _ = writeln!(out, "     within 2s : {}", nearby.join("; "));
            } else if active_run_at(s, runs, at_ms).is_none() {
                let _ = writeln!(
                    out,
                    "     no active run log or hitches within 2s of {:.2}s",
                    at_ms as f64 / 1000.0
                );
            }
        }
    }
    if vol_count == 0 {
        let _ = writeln!(out, "  no system volume changes recorded");
    }

    out
}

fn active_run_at<'a>(
    s: &ParsedSession,
    runs: &'a BTreeMap<String, ParsedRun>,
    at_ms: u64,
) -> Option<(u64, &'a ParsedRun)> {
    let mut chosen: Option<(u64, &str)> = None;
    for (start_ms, name) in &s.runs {
        if *start_ms <= at_ms + 500 {
            chosen = Some((*start_ms, name.as_str()));
        }
    }
    let (start_ms, name) = chosen?;
    Some((start_ms, runs.get(name)?))
}

fn format_run_summary_line(r: &ParsedRun, refresh_hz: f64, start_ms: Option<u64>) -> String {
    let prefix = match start_ms {
        Some(ms) => format!(
            "run {} (at {:.1}s, {})",
            r.file_name,
            ms as f64 / 1000.0,
            r.place
        ),
        None => format!("run {} ({})", r.file_name, r.place),
    };
    if r.frames.is_empty() {
        return format!("{prefix}: 0 frames");
    }
    let total_ms: f64 = r.frames.iter().map(|f| f.frame_ms).sum();
    let fps = 1000.0 * r.frames.len() as f64 / total_ms.max(1.0);
    let refresh_ms = if refresh_hz > 0.0 {
        1000.0 / refresh_hz
    } else {
        8.33
    };
    let within = r
        .frames
        .iter()
        .filter(|f| f.frame_ms <= refresh_ms * 1.12)
        .count();
    let within_pct = 100.0 * within as f64 / r.frames.len() as f64;
    let all: Vec<f64> = r.frames.iter().map(|f| f.frame_ms).collect();
    format!(
        "{prefix}: {} frames, {fps:.1} fps, {within_pct:.0}% within {refresh_hz:.0} Hz ({refresh_ms:.2}ms), p50={:.2}ms p95={:.2}ms max={:.2}ms, slow_stretches={}",
        r.frames.len(),
        median(&all),
        percentile(&all, 0.95),
        percentile(&all, 1.0),
        r.stretches.len(),
    )
}

fn summarize_run_window_by_tick(r: &ParsedRun, tick: u64, radius_ms: u64) -> String {
    let lo = tick.saturating_sub(radius_ms);
    let hi = tick + radius_ms;
    let slice: Vec<&RunFrame> = r
        .frames
        .iter()
        .filter(|f| f.tick >= lo && f.tick <= hi)
        .collect();
    if slice.is_empty() {
        return "no frames in tick window".into();
    }
    let vals: Vec<f64> = slice.iter().map(|f| f.frame_ms).collect();
    let mean = vals.iter().sum::<f64>() / vals.len() as f64;
    format!(
        "n={} mean={:.2}ms p50={:.2}ms p95={:.2}ms max={:.2}ms",
        vals.len(),
        mean,
        median(&vals),
        percentile(&vals, 0.95),
        percentile(&vals, 1.0)
    )
}

fn summarize_frames_range(frames: &[RunFrame], lo_ms: f64, hi_ms: f64) -> String {
    let slice: Vec<&RunFrame> = frames
        .iter()
        .filter(|f| f.rel_ms > lo_ms && f.rel_ms <= hi_ms)
        .collect();
    if slice.is_empty() {
        return "no frames".into();
    }
    let vals: Vec<f64> = slice.iter().map(|f| f.frame_ms).collect();
    let mean = vals.iter().sum::<f64>() / vals.len() as f64;
    let fps = 1000.0 / mean.max(0.01);
    let gpus: Vec<f64> = slice.iter().filter_map(|f| f.gpu_ms).collect();
    let gpu_part = if gpus.is_empty() {
        String::new()
    } else {
        format!(
            ", gpu_mean={:.2}ms",
            gpus.iter().sum::<f64>() / gpus.len() as f64
        )
    };
    format!(
        "{} frames, mean={:.2}ms ({fps:.1} fps), p50={:.2}ms, p95={:.2}ms, max={:.2}ms{gpu_part}",
        vals.len(),
        mean,
        median(&vals),
        percentile(&vals, 0.95),
        percentile(&vals, 1.0)
    )
}

fn changes_before<'a>(
    events: &'a [SessionEvent],
    anchor_ms: u64,
    window_ms: u64,
) -> Vec<&'a SessionEvent> {
    let lo = anchor_ms.saturating_sub(window_ms);
    events
        .iter()
        .filter(|e| {
            // Allow up to +400 ms after `anchor_ms` so a volume press polled 180 ms later aligns cleanly.
            e.ms >= lo
                && e.ms <= anchor_ms + 400
                && !matches!(
                    e.kind.as_str(),
                    "session" | "hitch" | "slow_stretch" | "memory" | "end" | "note"
                )
        })
        .collect()
}

fn format_recent_list(recent: &[&SessionEvent]) -> String {
    if recent.is_empty() {
        return "nothing".into();
    }
    recent
        .iter()
        .map(|e| match e.kind.as_str() {
            "volume" => format!(
                "volume({}->{})@{:.2}s",
                e.get("prev").unwrap_or("?"),
                e.get("level").unwrap_or("?"),
                e.ms as f64 / 1000.0
            ),
            "audio_out" => format!(
                "audio_out({}->{})@{:.2}s",
                e.get("prev").unwrap_or("?"),
                e.get("kind").unwrap_or("?"),
                e.ms as f64 / 1000.0
            ),
            "mac_state" => format!(
                "mac:{}={}@{:.2}s",
                e.get("key").unwrap_or("init"),
                e.get("value").unwrap_or("ok"),
                e.ms as f64 / 1000.0
            ),
            "setting" => format!(
                "setting:{}({}->{})@{:.2}s",
                e.get("key").unwrap_or("?"),
                e.get("old").unwrap_or("?"),
                e.get("new").unwrap_or("?"),
                e.ms as f64 / 1000.0
            ),
            "place" => format!(
                "place({})@{:.2}s",
                e.get("id").unwrap_or("?"),
                e.ms as f64 / 1000.0
            ),
            "screen" => format!(
                "screen(->{})@{:.2}s",
                e.get("to").unwrap_or("?"),
                e.ms as f64 / 1000.0
            ),
            "picture_size" => format!(
                "scale({})@{:.2}s",
                e.get("scale").unwrap_or("?"),
                e.ms as f64 / 1000.0
            ),
            "window" => format!(
                "window({})@{:.2}s",
                e.get("state").unwrap_or("?"),
                e.ms as f64 / 1000.0
            ),
            other => format!("{other}@{:.2}s", e.ms as f64 / 1000.0),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn infer_likely_cause(ev: &SessionEvent, recent: &[&SessionEvent]) -> String {
    let happened = ev.get("happened").unwrap_or("none");
    let verdict = ev.get("verdict").unwrap_or("");
    let bottleneck = ev.get("bottleneck").unwrap_or("");
    let near_vol = ev.get("near_volume_ms").is_some() || recent.iter().any(|r| r.kind == "volume");
    if near_vol && verdict == "shown_late" {
        return format!(
            "system volume overlay ({bottleneck}, shown_late after volume change)"
        );
    }
    if near_vol {
        return format!("volume change + {bottleneck}");
    }
    if recent.iter().any(|r| r.kind == "audio_out") {
        return "audio output device switch".into();
    }
    if happened.contains("shader_made") {
        return "shader/pipeline compilation".into();
    }
    if happened.contains("place_loaded") || recent.iter().any(|r| r.kind == "place") {
        return "world / mountain load".into();
    }
    if happened.contains("texture_resized") {
        return "render target / surface resize".into();
    }
    if happened.contains("snow_tiles:") && bottleneck == "upload" {
        return format!("snow tile GPU upload ({happened})");
    }
    if recent
        .iter()
        .any(|r| r.kind == "mac_state" && r.get("key") == Some("thermal"))
    {
        return "macOS thermal throttling transition".into();
    }
    if verdict == "shown_late" {
        return format!("shown late despite finishing work in time ({bottleneck})");
    }
    if !bottleneck.is_empty() {
        return format!("our own {bottleneck} exceeded frame budget");
    }
    "frame budget exceeded".into()
}

fn infer_run_stretch_cause(shown_late: bool, recent: &[&SessionEvent]) -> &'static str {
    if recent.iter().any(|r| r.kind == "volume") {
        if shown_late {
            "system volume overlay / compositor wait (shown_late after volume change)"
        } else {
            "system volume overlay + GPU contention after volume change"
        }
    } else if recent.iter().any(|r| r.kind == "audio_out") {
        "audio output route change"
    } else if recent
        .iter()
        .any(|r| r.kind == "mac_state" && r.get("key") == Some("thermal"))
    {
        "macOS thermal state change"
    } else if shown_late {
        "shown late by display/compositor while own GPU stayed within budget"
    } else {
        "sustained GPU/scene load above refresh budget"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn made_up_session_with_volume_change_and_two_seconds_at_16_7_ms_is_reported_as_that() {
        let session_log = "\
0 session wall=2026-12-26T17:31:22.000Z unix_ms=1798306282000 file=session-1798306282000.log version=0.1.0 bundle_version=0.5.0 commit=2366631 os=\"macOS 27.0.1\" model=Mac14,5 chip=\"Apple M2 Max\" gpu_cores=30 ram_mb=32768 screen=3024x1964 refresh_hz=120.0 window=3024x1964
0 mac_state volume=0.50 muted=false audio_out=builtin thermal=nominal low_power=false power=battery refresh_hz=120.0
100 run file=run-1798306282100.csv start=1 again=false clean=false place=cinderbank drop=3 tick=0
4100 volume level=0.56 prev=0.50 muted=false prev_muted=false audio_out=builtin
4620 slow_stretch state=begin start_ms=4100 duration_ms=520 frames=31 mean_ms=16.70 max_ms=16.80 usual_ms=8.33 verdict=shown_late bottleneck=drawable_wait near_volume_ms=0 drawable_wait_ms=9.40 gpu_ms=6.90 own_cpu_ms=2.40 event_loop_ms=0.12 happened=none neighbours=none omitted=0
6100 slow_stretch state=end start_ms=4100 duration_ms=2000 frames=120 mean_ms=16.70 max_ms=16.80 usual_ms=8.33 verdict=shown_late bottleneck=drawable_wait near_volume_ms=0 drawable_wait_ms=9.40 gpu_ms=6.90 own_cpu_ms=2.40 event_loop_ms=0.12 happened=none omitted=0
7500 note text=\"frames dropped on volume key\" picture=marks/mark-1798306289500-7500.png run=run-1798306282100.csv tick=7400 screen=Skiing place=cinderbank drop=3 pos=120.0,1800.0,340.0 speed_mps=21.40 skier=skiing camera=Action(57deg) weather=\"Bluebird powder\" sun=\"Low Sun\" fps=119.8 limit=Unlimited refresh_hz=120.0 picture_size=2419x1571/3024x1964@0.800 before_10s=slow=120/900,hitches=0,usual_ms=8.33,max_ms=16.80
10100 end reason=clean hitches_omitted=0
";

        let mut run_csv = String::from(
            "# (version:4,place:\"cinderbank\",picture:Some((screen_hz:120.0,vsync:false)))\n\
             tick,time,frame_ms,cpu_ms,gpu_ms,room_ms,size\n",
        );
        let mut tick_f = 0.0f64;
        for _ in 0..480 {
            tick_f += 8.3333;
            let t = tick_f.round() as u64;
            let _ = writeln!(
                run_csv,
                "{t},{:.3},8.33,2.40,6.90,8.33,0.800",
                tick_f / 1000.0
            );
        }
        for _ in 0..120 {
            tick_f += 16.70;
            let t = tick_f.round() as u64;
            let _ = writeln!(
                run_csv,
                "{t},{:.3},16.70,2.40,6.90,8.33,0.800",
                tick_f / 1000.0
            );
        }
        for _ in 0..480 {
            tick_f += 8.3333;
            let t = tick_f.round() as u64;
            let _ = writeln!(
                run_csv,
                "{t},{:.3},8.33,2.40,6.90,8.33,0.800",
                tick_f / 1000.0
            );
        }

        let session = parse_session("session-1798306282000.log", session_log);
        let run = parse_run("run-1798306282100.csv", &run_csv);
        let mut runs = BTreeMap::new();
        runs.insert(run.file_name.clone(), run);
        let notes: Vec<ParsedNote> = session
            .events
            .iter()
            .filter(|e| e.kind == "note")
            .map(|e| note_from_event(&session.file_name, e))
            .collect();

        let out = render_report(None, &[session], &runs, &notes, None);

        let notes_pos = out.find("=== FEEDBACK NOTES").unwrap();
        let sessions_pos = out.find("=== SESSIONS").unwrap();
        assert!(notes_pos < sessions_pos, "{out}");
        assert!(
            out.contains("\"frames dropped on volume key\"")
                && out.contains("picture=marks/mark-1798306289500-7500.png")
                && out.contains("run=run-1798306282100.csv tick=7400"),
            "{out}"
        );
        assert!(
            out.contains("(2.00s)] slow stretch: mean=16.70ms")
                && out.contains("verdict=shown_late")
                && out.contains("bottleneck=drawable_wait")
                && out.contains("volume(0.50->0.56)")
                && out.contains("system volume overlay"),
            "{out}"
        );
        assert!(
            out.contains("volume 0.50 -> 0.56")
                && out.contains("3s before :")
                && out.contains("mean=8.33ms")
                && out.contains("during (2.00s):")
                && out.contains("mean=16.70ms")
                && out.contains("3s after  :")
                && out.contains("within 2s : slow_stretch"),
            "{out}"
        );
    }
}
