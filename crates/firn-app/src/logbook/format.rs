use crate::game::{PostLoadTarget, Screen};
use std::fmt::Write as _;

// Keep note prose, but strip account paths, endpoint addresses and control characters.
pub fn private_text(text: &str) -> String {
    let mut s = text.replace(char::is_control, " ");
    if let Ok(home) = std::env::var("HOME")
        && !home.is_empty()
    {
        s = s.replace(&home, "~");
    }
    for prefix in ["/Users/", "/home/", "C:\\Users\\"] {
        while let Some(start) = s.find(prefix) {
            let rest = &s[start + prefix.len()..];
            let n = rest
                .find(['/', '\\', ' ', ':', '"', '\''])
                .unwrap_or(rest.len());
            s.replace_range(start..start + prefix.len() + n, "~");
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
        Screen::Places => "Places",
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
