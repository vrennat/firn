//! Pure text formatting, username/path privacy scrubbing, unified `(kind, key, value)`
//! change-only diffing, and storage pruning rules. Contains no OS or hardware calls.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::game::{PostLoadTarget, Screen};

pub const KEEP_SESSIONS: usize = 40;
pub const KEEP_MARKS: usize = 200;
pub const MAX_SESSION_BYTES: usize = 20 * 1024 * 1024;

/// Formats a Unix millisecond timestamp as UTC `YYYY-MM-DDTHH:MM:SS.mmmZ`.
pub fn format_utc_ms(unix_ms: u64) -> String {
    let total_secs = (unix_ms / 1000) as i64;
    let millis = unix_ms % 1000;
    let days = total_secs.div_euclid(86_400);
    let sod = total_secs.rem_euclid(86_400);
    let (hour, min, sec) = (sod / 3600, (sod % 3600) / 60, sod % 60);

    // Howard Hinnant's civil-from-days conversion (proleptic Gregorian).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 {
        y += 1;
    }
    format!("{y:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}.{millis:03}Z")
}

/// Replaces user home paths (`$HOME`, `/Users/<name>`, `/home/<name>`, `C:\Users\<name>`)
/// with `~` so personal or computer account names never enter a log line.
pub fn scrub_privacy(input: &str, home_dir: Option<&str>) -> String {
    let mut s = input.replace(['\r', '\n'], " ");
    if let Some(home) = home_dir
        .map(|h| h.trim_end_matches(['/', '\\']))
        .filter(|h| !h.is_empty())
    {
        s = s.replace(home, "~");
    }
    for prefix in ["/Users/", "/home/", "C:\\Users\\"] {
        s = scrub_user_roots(&s, prefix);
    }
    s
}

fn scrub_user_roots(input: &str, prefix: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(idx) = rest.find(prefix) {
        out.push_str(&rest[..idx]);
        let after = &rest[idx + prefix.len()..];
        let end = after
            .find(|c: char| matches!(c, '/' | '\\' | ' ' | '"' | '\'' | ':' | ')' | ']'))
            .unwrap_or(after.len());
        if end > 0 {
            out.push('~');
            rest = &after[end..];
        } else {
            out.push_str(prefix);
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// Appends `key=value` to a log line, quoting and escaping strings when needed.
pub fn push_kv(line: &mut String, key: &str, value: &str) {
    if !line.is_empty() {
        line.push(' ');
    }
    line.push_str(key);
    line.push('=');
    let safe_bare = !value.is_empty()
        && value.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b'/' | b':' | b'~' | b'%')
        });
    if safe_bare {
        line.push_str(value);
    } else {
        line.push('"');
        for ch in value.chars() {
            match ch {
                '"' => line.push_str("\\\""),
                '\\' => line.push_str("\\\\"),
                '\n' => line.push_str("\\n"),
                '\r' => {}
                '\t' => line.push(' '),
                c => line.push(c),
            }
        }
        line.push('"');
    }
}

pub fn screen_name(screen: Screen) -> &'static str {
    match screen {
        Screen::Loading {
            next: PostLoadTarget::Title,
        } => "Loading(Title)",
        Screen::Loading {
            next: PostLoadTarget::Overview,
        } => "Loading(Overview)",
        Screen::Loading {
            next: PostLoadTarget::DropIn,
        } => "Loading(DropIn)",
        Screen::Title => "Title",
        Screen::Places => "Places",
        Screen::Expedition => "Expedition",
        Screen::Overview => "Overview",
        Screen::Skiing => "Skiing",
        Screen::LookBack => "LookBack",
        Screen::Replay => "Replay",
        Screen::Pause => "Pause",
        Screen::Settings { .. } => "Settings",
        Screen::Controls { .. } => "Controls",
        Screen::Wardrobe { .. } => "Wardrobe",
    }
}

/// Unified table of `(kind, key, value)` triples for all "changes only" events.
#[derive(Default)]
pub struct Watched {
    entries: Vec<(&'static str, &'static str, String)>,
}

impl Watched {
    pub fn new(entries: Vec<(&'static str, &'static str, String)>) -> Self {
        Self { entries }
    }

    pub fn write_kind(&self, kind: &'static str, out: &mut String) {
        for (k, key, val) in &self.entries {
            if *k == kind {
                push_kv(out, key, val);
            }
        }
    }

    /// Emits `{ms} {kind} key={key} value={new} prev={old}\n` for every entry that changed.
    pub fn diff(
        &mut self,
        ms: u64,
        next: Vec<(&'static str, &'static str, String)>,
        out: &mut String,
    ) {
        for (kind, key, new_val) in &next {
            let old = self
                .entries
                .iter()
                .find(|(k, kk, _)| k == kind && kk == key)
                .map(|(_, _, v)| v.as_str());
            if old != Some(new_val.as_str()) {
                let _ = write!(out, "{ms} {kind}");
                push_kv(out, "key", key);
                push_kv(out, "value", new_val);
                if let Some(prev) = old {
                    push_kv(out, "prev", prev);
                }
                out.push('\n');
            }
        }
        self.entries = next;
    }
}

/// Extracts `(sessions, pictures, runs)` referenced by the newest `keep_notes` lines of `notes.log`.
pub fn protected_by_notes(
    notes_text: &str,
    keep_notes: usize,
) -> (BTreeSet<String>, BTreeSet<String>, BTreeSet<String>) {
    let lines: Vec<&str> = notes_text.lines().filter(|l| !l.trim().is_empty()).collect();
    let (mut sessions, mut pictures, mut runs) =
        (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    for &line in &lines[lines.len().saturating_sub(keep_notes)..] {
        for tok in line.split_whitespace() {
            if let Some(v) = tok.strip_prefix("session=").filter(|v| *v != "none") {
                sessions.insert(v.to_owned());
            } else if let Some(v) = tok.strip_prefix("picture=").filter(|v| *v != "none") {
                pictures.insert(v.rsplit('/').next().unwrap_or(v).to_owned());
            } else if let Some(v) = tok.strip_prefix("run=").filter(|v| *v != "none") {
                runs.insert(v.rsplit('/').next().unwrap_or(v).to_owned());
            }
        }
    }
    (sessions, pictures, runs)
}

pub fn files_to_prune(
    sorted_names: &[String],
    keep: usize,
    protected: &BTreeSet<String>,
) -> Vec<String> {
    let cutoff = sorted_names.len().saturating_sub(keep);
    sorted_names[..cutoff]
        .iter()
        .filter(|name| !protected.contains(*name))
        .cloned()
        .collect()
}
