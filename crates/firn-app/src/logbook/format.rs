//! Pure text formatting, privacy scrubbing, settings change detection, and file
//! pruning rules for the session logbook. Contains no OS or hardware calls.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::game::{PostLoadTarget, ReturnTo, Screen};
use crate::settings::{
    CameraPreset, FrameRate, GraphicsTier, HudMode, Tracks, UiSize, Units, UserSettings,
};
use firn_sim::{ski::SkiPreset, skier::SkierSize};

/// Maximum session files kept in `Firn/sessions/` (excluding sessions protected by notes).
pub const KEEP_SESSIONS: usize = 40;
/// Maximum note pictures kept in `Firn/marks/` (and notes whose runs/sessions are protected).
pub const KEEP_MARKS: usize = 200;
/// Maximum bytes written to a single session log (20 MB).
pub const MAX_SESSION_BYTES: usize = 20 * 1024 * 1024;

/// Formats a Unix millisecond timestamp as UTC `YYYY-MM-DDTHH:MM:SS.mmmZ`.
pub fn format_utc_ms(unix_ms: u64) -> String {
    let total_secs = (unix_ms / 1000) as i64;
    let millis = unix_ms % 1000;
    let days = total_secs.div_euclid(86_400);
    let sod = total_secs.rem_euclid(86_400);
    let hour = sod / 3600;
    let min = (sod % 3600) / 60;
    let sec = sod % 60;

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

/// Replaces user home paths (`/Users/<name>`, `/home/<name>`, `C:\Users\<name>`,
/// and `home_dir` if known) with `~`, and redacts IPv4/IPv6 network addresses.
pub fn scrub_privacy(input: &str, home_dir: Option<&str>) -> String {
    let mut s = input.replace(['\r', '\n'], " ");
    if let Some(home) = home_dir
        .map(|h| h.trim_end_matches(['/', '\\']))
        .filter(|h| !h.is_empty())
    {
        s = s.replace(home, "~");
    }
    s = scrub_user_roots(&s, "/Users/");
    s = scrub_user_roots(&s, "/home/");
    s = scrub_user_roots(&s, "C:\\Users\\");
    scrub_addresses(&s)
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

fn scrub_addresses(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for (i, token) in input.split(' ').enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let (lead, core, trail) = trim_punct(token);
        if looks_like_ipv4(core) || looks_like_ipv6(core) {
            out.push_str(lead);
            out.push_str("<addr>");
            out.push_str(trail);
        } else {
            out.push_str(token);
        }
    }
    out
}

fn trim_punct(s: &str) -> (&str, &str, &str) {
    let is_wrap = |c: char| matches!(c, '(' | ')' | '[' | ']' | '"' | '\'' | ',' | ';');
    let start = s
        .char_indices()
        .find(|&(_, c)| !is_wrap(c))
        .map_or(s.len(), |(i, _)| i);
    let end = s[start..]
        .char_indices()
        .rev()
        .find(|&(_, c)| !is_wrap(c))
        .map_or(start, |(i, c)| start + i + c.len_utf8());
    (&s[..start], &s[start..end], &s[end..])
}

fn looks_like_ipv4(token: &str) -> bool {
    // Allow optional `:port` at the end.
    let host = match token.rsplit_once(':') {
        Some((h, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => h,
        _ => token,
    };
    let mut parts = host.split('.');
    let Some(a) = parts.next().and_then(|p| p.parse::<u8>().ok()) else {
        return false;
    };
    let Some(b) = parts.next().and_then(|p| p.parse::<u8>().ok()) else {
        return false;
    };
    let Some(_c) = parts.next().and_then(|p| p.parse::<u8>().ok()) else {
        return false;
    };
    let Some(_d) = parts.next().and_then(|p| p.parse::<u8>().ok()) else {
        return false;
    };
    if parts.next().is_some() {
        return false;
    }
    // Common IPv4 prefixes or port-suffixed addresses; avoids scrubbing 3-part OS versions like 27.0.1.
    token.contains(':') || matches!(a, 10 | 127 | 169 | 172 | 192) || (a > 0 && b > 0)
}

fn looks_like_ipv6(token: &str) -> bool {
    // At least two colons, only hex digits, colons, dots, or zone-id `%`, and not a Rust `::` path.
    if token.contains("::")
        && token
            .chars()
            .any(|c| c.is_ascii_alphabetic() && !c.is_ascii_hexdigit())
    {
        return false;
    }
    let colons = token.bytes().filter(|&b| b == b':').count();
    if colons < 2 {
        return false;
    }
    let body = token.split('%').next().unwrap_or(token);
    body.bytes()
        .all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.')
        && body.bytes().any(|b| b.is_ascii_hexdigit())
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

/// Formats one complete log line `<ms> <kind> <kvs...>\n`.
pub fn format_line(ms: u64, kind: &str, kvs: &[(&str, &str)]) -> String {
    let mut line = String::with_capacity(96);
    let _ = write!(line, "{ms} {kind}");
    for &(k, v) in kvs {
        push_kv(&mut line, k, v);
    }
    line.push('\n');
    line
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
        Screen::Settings {
            return_to: ReturnTo::Title,
        } => "Settings(Title)",
        Screen::Settings {
            return_to: ReturnTo::Overview,
        } => "Settings(Overview)",
        Screen::Settings {
            return_to: ReturnTo::Pause,
        } => "Settings(Pause)",
        Screen::Controls { .. } => "Controls",
        Screen::Wardrobe { .. } => "Wardrobe",
    }
}

/// Allocation-free snapshot of user settings that touch picture and feel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SettingsSnap {
    pub camera: CameraPreset,
    pub fov_x10: i32,
    pub tier: GraphicsTier,
    pub frame_rate: FrameRate,
    pub fullscreen: bool,
    pub show_fps: bool,
    pub hud: HudMode,
    pub ui_size: UiSize,
    pub units: Units,
    pub button_hints: bool,
    pub reduced_motion: bool,
    pub motion_blur_pct: i32,
    pub camera_shake_pct: i32,
    pub lens_curve_pct: i32,
    pub lens_snow_pct: i32,
    pub rumble_pct: i32,
    pub invert_look_x: bool,
    pub invert_look_y: bool,
    pub look_sens_pct: i32,
    pub deadzone_pct: i32,
    pub pause_on_focus_loss: bool,
    pub tracks: Tracks,
    pub ski: SkiPreset,
    pub skier_size: SkierSize,
    pub weather_index: usize,
    pub time_of_day: crate::settings::TimeOfDay,
    pub vol_master_pct: i32,
    pub vol_snow_pct: i32,
    pub vol_wind_pct: i32,
    pub vol_ambience_pct: i32,
    pub vol_ui_pct: i32,
}

impl SettingsSnap {
    pub fn of(s: &UserSettings) -> Self {
        let pct = |v: f32| (v * 100.0).round() as i32;
        Self {
            camera: s.camera,
            fov_x10: (s.fov * 10.0).round() as i32,
            tier: s.tier,
            frame_rate: s.frame_rate,
            fullscreen: s.fullscreen,
            show_fps: s.show_fps,
            hud: s.hud,
            ui_size: s.ui_size,
            units: s.units,
            button_hints: s.button_hints,
            reduced_motion: s.reduced_motion,
            motion_blur_pct: pct(s.motion_blur),
            camera_shake_pct: pct(s.camera_shake),
            lens_curve_pct: pct(s.lens_curve),
            lens_snow_pct: pct(s.lens_snow),
            rumble_pct: pct(s.rumble),
            invert_look_x: s.invert_look_x,
            invert_look_y: s.invert_look_y,
            look_sens_pct: pct(s.look_sensitivity),
            deadzone_pct: pct(s.stick_deadzone),
            pause_on_focus_loss: s.pause_on_focus_loss,
            tracks: s.tracks,
            ski: s.ski,
            skier_size: s.skier_size,
            weather_index: s.weather_index,
            time_of_day: s.time_of_day,
            vol_master_pct: pct(s.volumes.master),
            vol_snow_pct: pct(s.volumes.snow),
            vol_wind_pct: pct(s.volumes.wind),
            vol_ambience_pct: pct(s.volumes.ambience),
            vol_ui_pct: pct(s.volumes.ui),
        }
    }

    /// Appends picture-and-feel settings to the session header line.
    pub fn write_head(&self, out: &mut String) {
        let pct = |v: i32| format!("{:.2}", f64::from(v) / 100.0);
        push_kv(out, "tier", &format!("{:?}", self.tier));
        push_kv(out, "frame_rate", &format!("{:?}", self.frame_rate));
        push_kv(out, "fullscreen", &self.fullscreen.to_string());
        push_kv(out, "show_fps", &self.show_fps.to_string());
        push_kv(out, "camera", &format!("{:?}", self.camera));
        push_kv(
            out,
            "fov",
            &format!("{:.1}", f64::from(self.fov_x10) / 10.0),
        );
        push_kv(out, "motion_blur", &pct(self.motion_blur_pct));
        push_kv(out, "camera_shake", &pct(self.camera_shake_pct));
        push_kv(out, "lens_curve", &pct(self.lens_curve_pct));
        push_kv(out, "lens_snow", &pct(self.lens_snow_pct));
        push_kv(out, "reduced_motion", &self.reduced_motion.to_string());
        push_kv(out, "hud", &format!("{:?}", self.hud));
        push_kv(out, "ui_size", &format!("{:?}", self.ui_size));
        push_kv(out, "rumble", &pct(self.rumble_pct));
        push_kv(out, "sensitivity", &pct(self.look_sens_pct));
        push_kv(out, "deadzone", &pct(self.deadzone_pct));
        push_kv(out, "invert_x", &self.invert_look_x.to_string());
        push_kv(out, "invert_y", &self.invert_look_y.to_string());
        push_kv(out, "tracks", &format!("{:?}", self.tracks));
        push_kv(out, "ski", &format!("{:?}", self.ski));
        push_kv(out, "skier_size", &format!("{:?}", self.skier_size));
        push_kv(out, "time_of_day", &format!("{:?}", self.time_of_day));
        push_kv(out, "weather_index", &self.weather_index.to_string());
        push_kv(out, "vol_master", &pct(self.vol_master_pct));
    }

    /// Returns `(key, old, new)` for every setting that changed between `self` and `next`.
    pub fn diff(&self, next: &Self) -> Vec<(&'static str, String, String)> {
        if self == next {
            return Vec::new();
        }
        let mut out = Vec::new();
        macro_rules! check_dbg {
            ($field:ident, $name:expr) => {
                if self.$field != next.$field {
                    out.push((
                        $name,
                        format!("{:?}", self.$field),
                        format!("{:?}", next.$field),
                    ));
                }
            };
        }
        macro_rules! check_pct {
            ($field:ident, $name:expr) => {
                if self.$field != next.$field {
                    out.push((
                        $name,
                        format!("{:.2}", f64::from(self.$field) / 100.0),
                        format!("{:.2}", f64::from(next.$field) / 100.0),
                    ));
                }
            };
        }
        check_dbg!(camera, "camera");
        if self.fov_x10 != next.fov_x10 {
            out.push((
                "fov",
                format!("{:.1}", f64::from(self.fov_x10) / 10.0),
                format!("{:.1}", f64::from(next.fov_x10) / 10.0),
            ));
        }
        check_dbg!(tier, "tier");
        check_dbg!(frame_rate, "frame_rate");
        check_dbg!(fullscreen, "fullscreen");
        check_dbg!(show_fps, "show_fps");
        check_dbg!(hud, "hud");
        check_dbg!(ui_size, "ui_size");
        check_dbg!(units, "units");
        check_dbg!(button_hints, "button_hints");
        check_dbg!(reduced_motion, "reduced_motion");
        check_pct!(motion_blur_pct, "motion_blur");
        check_pct!(camera_shake_pct, "camera_shake");
        check_pct!(lens_curve_pct, "lens_curve");
        check_pct!(lens_snow_pct, "lens_snow");
        check_pct!(rumble_pct, "rumble");
        check_dbg!(invert_look_x, "invert_look_x");
        check_dbg!(invert_look_y, "invert_look_y");
        check_pct!(look_sens_pct, "look_sensitivity");
        check_pct!(deadzone_pct, "stick_deadzone");
        check_dbg!(pause_on_focus_loss, "pause_on_focus_loss");
        check_dbg!(tracks, "tracks");
        check_dbg!(ski, "ski");
        check_dbg!(skier_size, "skier_size");
        check_dbg!(weather_index, "weather_index");
        check_dbg!(time_of_day, "time_of_day");
        check_pct!(vol_master_pct, "vol_master");
        check_pct!(vol_snow_pct, "vol_snow");
        check_pct!(vol_wind_pct, "vol_wind");
        check_pct!(vol_ambience_pct, "vol_ambience");
        check_pct!(vol_ui_pct, "vol_ui");
        out
    }
}

/// Extracts `(sessions, pictures, runs)` referenced by the newest `keep_notes` lines of `notes.log`.
pub fn protected_by_notes(
    notes_text: &str,
    keep_notes: usize,
) -> (BTreeSet<String>, BTreeSet<String>, BTreeSet<String>) {
    let lines: Vec<&str> = notes_text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let start = lines.len().saturating_sub(keep_notes);
    let mut sessions = BTreeSet::new();
    let mut pictures = BTreeSet::new();
    let mut runs = BTreeSet::new();
    for &line in &lines[start..] {
        if let Some(s) = extract_kv(line, "session")
            && s != "none"
        {
            sessions.insert(s);
        }
        if let Some(p) = extract_kv(line, "picture")
            && p != "none"
        {
            let name = p.rsplit('/').next().unwrap_or(&p).to_owned();
            pictures.insert(name);
        }
        if let Some(r) = extract_kv(line, "run")
            && r != "none"
        {
            let name = r.rsplit('/').next().unwrap_or(&r).to_owned();
            runs.insert(name);
        }
    }
    (sessions, pictures, runs)
}

/// Reads a single `key=value` or `key="value"` field from a log line.
pub fn extract_kv(line: &str, key: &str) -> Option<String> {
    let needle = format!("{key}=");
    let mut search = line;
    while let Some(pos) = search.find(&needle) {
        let ok_boundary = pos == 0 || search.as_bytes()[pos - 1] == b' ';
        let after = &search[pos + needle.len()..];
        if ok_boundary {
            if let Some(quoted) = after.strip_prefix('"') {
                let mut out = String::new();
                let mut chars = quoted.chars();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => return Some(out),
                        '\\' => {
                            if let Some(n) = chars.next() {
                                match n {
                                    'n' => out.push('\n'),
                                    other => out.push(other),
                                }
                            }
                        }
                        other => out.push(other),
                    }
                }
                return Some(out);
            }
            let end = after.find(' ').unwrap_or(after.len());
            return Some(after[..end].to_owned());
        }
        search = after;
    }
    None
}

/// Given sorted file names (oldest first), returns which names should be deleted so
/// at most `keep` remain, while never deleting any name in `protected`.
pub fn files_to_prune(
    sorted_names: &[String],
    keep: usize,
    protected: &BTreeSet<String>,
) -> Vec<String> {
    if sorted_names.len() <= keep {
        return Vec::new();
    }
    let cutoff = sorted_names.len() - keep;
    sorted_names[..cutoff]
        .iter()
        .filter(|name| !protected.contains(*name))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_clock_formats_known_timestamps() {
        assert_eq!(format_utc_ms(0), "1970-01-01T00:00:00.000Z");
        // 2026-12-26T17:31:22.123Z -> 1798306282123
        assert_eq!(format_utc_ms(1_798_306_282_123), "2026-12-26T17:31:22.123Z");
    }

    #[test]
    fn privacy_scrubber_strips_usernames_and_network_addresses() {
        let raw = "failed at /Users/tester/Library/Application Support/Firn/runs/run-1.csv from 192.168.1.42:7777 and fe80::1a2b:3c4d on macOS 27.0.1";
        let clean = scrub_privacy(raw, Some("/Users/tester"));
        assert!(!clean.contains("tester"), "{clean}");
        assert!(!clean.contains("192.168.1.42"), "{clean}");
        assert!(!clean.contains("fe80::1a2b"), "{clean}");
        assert!(
            clean.contains("~/Library/Application Support/Firn/runs/run-1.csv"),
            "{clean}"
        );
        assert!(clean.contains("macOS 27.0.1"), "{clean}");

        let other = scrub_privacy(
            "panic at /Users/someone_else/.cargo/registry/src/lib.rs:12",
            None,
        );
        assert!(!other.contains("someone_else"), "{other}");
        assert!(other.contains("~/.cargo/registry"), "{other}");
    }

    #[test]
    fn settings_diff_reports_only_changed_fields_with_old_and_new() {
        let mut s = UserSettings::default();
        let a = SettingsSnap::of(&s);
        assert!(a.diff(&a).is_empty());
        s.frame_rate = FrameRate::Display;
        s.fov = 64.5;
        s.volumes.master = 0.55;
        let b = SettingsSnap::of(&s);
        let changes = a.diff(&b);
        assert_eq!(
            changes,
            vec![
                ("fov", "57.0".into(), "64.5".into()),
                ("frame_rate", "Unlimited".into(), "Display".into()),
                ("vol_master", "0.90".into(), "0.55".into()),
            ]
        );
    }

    #[test]
    fn pruning_keeps_newest_and_protects_noted_sessions_and_runs() {
        let notes = "1200 note session=session-002.log run=run-10.csv picture=marks/mark-002.png text=\"pop\"\n\
                     3400 note session=session-005.log run=none picture=marks/mark-005.png text=\"menu\"\n";
        let (sessions, pics, runs) = protected_by_notes(notes, KEEP_MARKS);
        assert!(sessions.contains("session-002.log"));
        assert!(sessions.contains("session-005.log"));
        assert!(pics.contains("mark-002.png"));
        assert!(runs.contains("run-10.csv"));

        let all: Vec<String> = (1..=45).map(|i| format!("session-{i:03}.log")).collect();
        let doomed = files_to_prune(&all, 40, &sessions);
        // Oldest 5 are 001..=005, but 002 and 005 are referenced by notes!
        assert_eq!(
            doomed,
            vec!["session-001.log", "session-003.log", "session-004.log"]
        );
    }
}
