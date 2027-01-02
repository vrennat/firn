use crate::game::{PostLoadTarget, Screen};
use std::fmt::Write as _;

// Keep note prose, but strip account paths, endpoint addresses and control characters.
pub fn private_text(text: &str) -> String {
    let mut s = text.replace(char::is_control, " ");
    // Windows takes either slash and any case.
    let plain = |s: &str| s.to_ascii_lowercase().replace('\\', "/");
    for key in ["HOME", "USERPROFILE"] {
        if let Ok(home) = std::env::var(key)
            && home.len() > 3
        {
            let home = plain(&home);
            let mut from = 0;
            while let Some(at) = plain(&s)[from..].find(&home) {
                let (start, end) = (from + at, from + at + home.len());
                from = end;
                // Not the start of a longer name.
                if !s[end..].starts_with(|c: char| c.is_alphanumeric()) {
                    s.replace_range(start..end, "~");
                    from = start + 1;
                }
            }
        }
    }
    for prefix in ["/users/", "/home/"] {
        while let Some(at) = plain(&s).find(prefix) {
            let rest = &s[at + prefix.len()..];
            let mut n = rest
                .find(['/', '\\', ' ', ':', '"', '\''])
                .unwrap_or(rest.len());
            let windows = s.as_bytes()[at] == b'\\' || s[..at].ends_with(':');
            // An account name on Windows often has a space in it. Prose after
            // a path has not.
            if windows
                && let Some(longer) = rest.find(['/', '\\'])
                && longer <= 40
                && rest[..longer].matches(' ').count() <= 2
                && !rest[..longer].contains([',', ';', ':', '!', '?', '"'])
            {
                n = longer;
            }
            let drive = s[..at].ends_with(':')
                && (s[..at - 1].bytes().last()).is_some_and(|b| b.is_ascii_alphabetic());
            let start = if drive {
                at - 2
            } else {
                // The computer in a network path.
                (s[..at].rfind(r"\\"))
                    .filter(|&host| windows && !s[host + 2..at].contains(['\\', '/', ' ']))
                    .unwrap_or(at)
            };
            s.replace_range(start..at + prefix.len() + n, "~");
        }
    }
    s.split(' ')
        .map(|word| {
            let bare = word.trim_matches(['(', ')', ',', ';', '"']);
            let addr = bare
                .rsplit_once("://")
                .map_or(bare, |(_, host)| host)
                .split('/')
                .next()
                .unwrap_or("");
            // A pasted invite or LAN address can be embedded in prose,
            // e.g. after a label or before sentence punctuation.
            let invite = word
                .split(|c: char| !c.is_ascii_hexdigit())
                .any(|part| part.len() >= 32);
            let lan = word
                .split(|c: char| !c.is_ascii_digit() && c != '.')
                .any(|part| part.trim_matches('.').parse::<std::net::Ipv4Addr>().is_ok());
            if invite
                || lan
                || addr.parse::<std::net::IpAddr>().is_ok()
                || addr.parse::<std::net::SocketAddr>().is_ok()
                || (addr != "@" && addr.contains('@'))
                || addr.contains(".local")
                || addr.starts_with("0x")
            {
                "[private]"
            } else {
                word
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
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
        Screen::Together => "Ski together",
        Screen::Expedition => "Expedition",
        Screen::Overview => "Overview",
        Screen::Skiing => "Skiing",
        Screen::MountainMap => "MountainMap",
        Screen::Replay => "Replay",
        Screen::Pause => "Pause",
        Screen::Settings { .. } => "Settings",
        Screen::Controls { .. } => "Controls",
        Screen::Wardrobe { .. } => "Wardrobe",
    }
}

/// The number of a screen in a report. A new one goes to the end.
pub fn screen_number(screen: Screen) -> i32 {
    match screen {
        Screen::Loading { .. } => 0,
        Screen::Title => 1,
        Screen::Together => 2,
        Screen::Expedition => 3,
        Screen::Overview => 4,
        Screen::Skiing => 5,
        Screen::MountainMap => 6,
        Screen::Replay => 7,
        Screen::Pause => 8,
        Screen::Settings { .. } => 9,
        Screen::Controls { .. } => 10,
        Screen::Wardrobe { .. } => 11,
    }
}

/// Reuse both buffers on steady frames. No second list of settings to keep in step.
#[derive(Default)]
pub struct Changes {
    previous: std::collections::BTreeMap<&'static str, String>,
    scratch: String,
    out: String,
}

impl Changes {
    pub fn set(&mut self, ms: u64, key: &'static str, value: std::fmt::Arguments<'_>) {
        self.scratch.clear();
        let _ = self.scratch.write_fmt(value);
        let old = self.previous.entry(key).or_default();
        if *old == self.scratch {
            return;
        }
        let kind = match key {
            _ if old.is_empty() => "initial",
            "level" | "muted" => "volume",
            _ => "change",
        };
        let _ = writeln!(
            self.out,
            "{ms} {kind} key={key} value={} prev={old}",
            self.scratch
        );
        old.clone_from(&self.scratch);
    }
    pub fn send(&mut self, sink: &super::writer::Sink) {
        if !self.out.is_empty() {
            sink.send(super::writer::Msg::Line(std::mem::take(&mut self.out)));
        }
    }
}
