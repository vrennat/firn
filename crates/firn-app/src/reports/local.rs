//! A player can make a copy without turning on sharing. No network path
//! accepts these files. The source files and their retention stay unchanged.
use crate::runlog::compact::{Tape, known_place};
use std::fmt::Write as _;
use std::fs;
use std::io::{self, BufRead, Read, Write};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Session {
    pub(super) ms: u64,
    pid: u32,
}

impl Session {
    fn name(self) -> String {
        format!("session-{}-{}.log", self.ms, self.pid)
    }
    fn parse(file: &str) -> Option<Self> {
        let (ms, pid) = file
            .strip_prefix("session-")?
            .strip_suffix(".log")?
            .split_once('-')?;
        let value = Self {
            ms: ms.parse().ok()?,
            pid: pid.parse().ok()?,
        };
        (file == value.name()).then_some(value)
    }
}

// A regular-looking junction can point outside the local profile on Windows.
pub(super) fn local(path: &Path, directory: bool) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
    }
    if (directory && meta.is_dir()) || (!directory && meta.is_file()) {
        Ok(())
    } else {
        Err(io::ErrorKind::InvalidInput.into())
    }
}

pub(super) fn recent(root: &Path) -> io::Result<Vec<Session>> {
    local(root, true)?;
    let dir = root.join("sessions");
    local(&dir, true)?;
    let mut sessions = Vec::new();
    for file in fs::read_dir(&dir)?.flatten() {
        if let Some(s) = file.file_name().to_str().and_then(Session::parse)
            && local(&file.path(), false).is_ok()
        {
            sessions.push(s);
        }
    }
    sessions.sort_unstable_by(|a, b| b.cmp(a));
    sessions.truncate(40);
    Ok(sessions)
}

fn read_rows(path: &Path, limit: u64, mut push: impl FnMut(&str) -> Option<()>) -> Option<()> {
    local(path, false).ok()?;
    let file = fs::File::open(path).ok()?;
    // Freeze the current end even when the game is still writing.
    let bytes = file.metadata().ok()?.len();
    if bytes == 0 || bytes > limit {
        return None;
    }
    let mut data = io::BufReader::new(file.take(bytes));
    let mut line = String::new();
    loop {
        line.clear();
        if data.by_ref().take(65537).read_line(&mut line).ok()? == 0 {
            break;
        }
        if line.len() > 65536 {
            return None;
        }
        if !line.ends_with('\n') {
            break;
        }
        push(line.trim_end())?;
    }
    Some(())
}

pub(super) fn recording(root: &Path, stamp: u128) -> Option<String> {
    for sub in ["runs", "marks/runs"] {
        let parent = root.join(sub);
        if sub == "marks/runs" && local(&root.join("marks"), true).is_err() {
            break;
        }
        if local(&parent, true).is_err() {
            continue;
        }
        let file = parent.join(format!("run-{stamp}.csv"));
        if !file.exists() {
            continue;
        }
        let mut tape = Tape::default();
        read_rows(&file, 128 << 20, |row| tape.push(row))?;
        return tape.finish();
    }
    None
}

#[derive(Default)]
struct Summary {
    text: String,
    run: Option<u128>,
    limited: bool,
}

impl Summary {
    // Use only the first occurrence of a typed field. Error strings, paths,
    // peer details, note text and unknown fields must not pass through.
    fn row(&mut self, line: &str) {
        let mut parts = line.split_ascii_whitespace();
        let Some(ms) = parts.next().and_then(|v| v.parse::<u64>().ok()) else {
            return;
        };
        let Some(kind) = parts.next() else { return };
        let numeric =
            |value: &str| value.len() <= 24 && value.parse::<f64>().is_ok_and(f64::is_finite);
        let mut row = format!("{ms} {kind}");
        let field = |name: &str| {
            parts.clone().find_map(|kv| {
                let (k, v) = kv.split_once('=')?;
                (k == name).then_some(v)
            })
        };
        match kind {
            "session" => {
                if let Some(v) = field("version").filter(|v| {
                    v.len() <= 14
                        && v.split('.').count() == 3
                        && v.split('.').all(|n| n.parse::<u16>().is_ok())
                }) {
                    let _ = write!(row, " version={v}");
                }
                if let Some(id) = field("commit").filter(|v| {
                    (7..=40).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_hexdigit())
                }) {
                    let _ = write!(row, " build={}", &id[..id.len().min(12)]);
                }
                if let Some(os) =
                    field("os").filter(|v| matches!(*v, "macos" | "windows" | "linux"))
                {
                    let _ = write!(row, " os={os}");
                }
                for key in ["screen", "window"] {
                    if let Some(dims) = field(key).and_then(|v| v.split_once('x'))
                        && let (Ok(w), Ok(h)) = (dims.0.parse::<u16>(), dims.1.parse::<u16>())
                    {
                        let _ = write!(row, " {key}={w}x{h}");
                    }
                }
            }
            "place" | "run" => {
                if let Some(place) =
                    field(if kind == "place" { "id" } else { "place" }).filter(|v| known_place(v))
                {
                    let _ = write!(row, " place={place}");
                }
                if kind == "run" {
                    self.run = field("file").and_then(|f| {
                        f.strip_prefix("run-")?
                            .strip_suffix(".csv")?
                            .parse::<u128>()
                            .ok()
                    });
                }
            }
            "change" | "initial" => {
                let Some(key) = field("key") else { return };
                let Some(val) = field("value") else { return };
                if !matches!(
                    key,
                    "scale"
                        | "refresh_hz"
                        | "room_ms"
                        | "rumble"
                        | "screen"
                        | "weather"
                        | "vsync"
                        | "ski_controls"
                        | "reduced_motion"
                        | "fullscreen"
                        | "graphics"
                        | "resolution"
                        | "input"
                        | "frame_rate"
                ) {
                    return;
                }
                if !numeric(val)
                    && !matches!(
                        val,
                        "true"
                            | "false"
                            | "Title"
                            | "Skiing"
                            | "Pause"
                            | "Settings"
                            | "MountainMap"
                            | "Replay"
                            | "Overview"
                            | "Loading(Title)"
                            | "Loading(DropIn)"
                            | "Loading(Overview)"
                            | "Controls"
                            | "Wardrobe"
                            | "Expedition"
                            | "Ski"
                            | "Low"
                            | "Medium"
                            | "High"
                            | "Classic"
                            | "Advanced"
                            | "Gamepad"
                            | "KeyboardMouse"
                            | "Auto"
                            | "Native"
                            | "Unlimited"
                    )
                {
                    return;
                }
                let _ = write!(row, " {key}={val}");
            }
            "error" => {
                if let Some(s) = field("source").filter(|s| {
                    matches!(
                        *s,
                        "surface_lost"
                            | "surface_validation"
                            | "surface_suboptimal"
                            | "surface_timeout"
                            | "surface_outdated"
                            | "wgpu_device_lost"
                            | "wgpu_oom"
                            | "wgpu_validation"
                            | "wgpu_internal"
                            | "run_missing"
                            | "run_link"
                            | "picture"
                            | "notes"
                            | "outfit"
                            | "audio"
                    )
                }) {
                    let _ = write!(row, " source={s}");
                }
            }
            "panic" | "prev_session" | "end" | "frames" | "hitch" | "slow_stretch" | "dropped"
            | "audio_started" | "limit" => {}
            _ => return,
        }
        for value in parts {
            if let Some((key, v)) = value.split_once('=')
                && matches!(
                    key,
                    "tick"
                        | "drop"
                        | "scale"
                        | "retries"
                        | "threads"
                        | "refresh_hz"
                        | "n"
                        | "within"
                        | "total_ms"
                        | "max_ms"
                        | "frame_ms"
                        | "duration_ms"
                        | "start_ms"
                        | "frames"
                        | "peak_at"
                        | "mean_ms"
                        | "usual_ms"
                        | "count"
                        | "ticks"
                        | "hitches_omitted"
                        | "load_ms"
                        | "max_mb"
                        | "cpu_ms"
                        | "gpu_ms"
                        | "sim_ms"
                        | "input_ms"
                        | "wait_ms"
                        | "event_ms"
                        | "present_ms"
                        | "upload_ms"
                        | "encode_ms"
                        | "submit_ms"
                        | "rings_ms"
                        | "tracks_ms"
                )
                && numeric(v)
            {
                let _ = write!(row, " {key}={v}");
            }
        }
        if self.text.len() + row.len() < (512 << 10) {
            self.text.push_str(&row);
            self.text.push('\n');
        } else {
            self.limited = true;
        }
    }
}

pub(super) struct Saved {
    pub(super) path: PathBuf,
    pub(super) tape: bool,
}

pub(super) fn write_new(path: &Path, contents: &[u8]) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut f = options.open(path)?;
    f.write_all(contents)?;
    f.sync_all()
}

pub(super) fn folder(path: &Path) -> io::Result<()> {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut options = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        options.mode(0o700);
    }
    options.create(path)
}

pub(super) fn save(root: &Path, session: Session, include_run: bool) -> io::Result<Saved> {
    local(root, true)?;
    let sessions = root.join("sessions");
    local(&sessions, true)?;
    let mut report = Summary::default();
    read_rows(&sessions.join(session.name()), 20_000_064, |line| {
        report.row(line);
        Some(())
    })
    .filter(|_| report.text.starts_with("0 session "))
    .ok_or(io::ErrorKind::InvalidData)?;
    let replay = if include_run {
        report.run.and_then(|s| recording(root, s))
    } else {
        None
    };
    if report.limited {
        report.text.push_str("Session log shortened at 512 KiB.\n");
    }
    let reports = root.join("Reports");
    if let Err(e) = folder(&reports)
        && e.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(e);
    }
    local(&reports, true)?;
    for n in 1..=1000 {
        let dir = reports.join(format!("Firn-{}-{n}", session.ms));
        if let Err(e) = folder(&dir) {
            if e.kind() == io::ErrorKind::AlreadyExists {
                continue;
            }
            return Err(e);
        }
        let path = dir.join("session.txt");
        write_new(&path, report.text.as_bytes())?;
        if let Some(text) = &replay {
            write_new(&dir.join("run.csv"), text.as_bytes())?;
        }
        return Ok(Saved {
            path,
            tape: replay.is_some(),
        });
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
#[path = "local_tests.rs"]
mod tests;
