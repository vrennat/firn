//! One optional check at desktop launch. A reply can supply two labels only.
mod request;

use crate::game::{GameSession, Screen};
use tokio::sync::oneshot::{self, error::TryRecvError};

pub(crate) const PAGE: &str = "https://firn.vrennat.com/download/";

pub(crate) fn offered() -> bool {
    cfg!(test) || option_env!("FIRN_UPDATES") == Some("1")
}

#[derive(Debug, PartialEq)]
pub(crate) struct Release {
    pub version: String,
    pub news: String,
}

fn version(s: &str) -> Option<[u32; 3]> {
    let mut parts = s.split('.');
    let mut numbers = [0; 3];
    for n in &mut numbers {
        let part = parts.next()?;
        *n = part.parse().ok()?;
        if *n > 999 || part != n.to_string() {
            return None;
        }
    }
    parts.next().is_none().then_some(numbers)
}

impl Release {
    fn parse(bytes: &[u8]) -> Option<Self> {
        let (number, news) = std::str::from_utf8(bytes)
            .ok()?
            .strip_suffix('\n')?
            .split_once('\n')?;
        if version(number)? <= version(crate::version::release())?
            || news.len() > 92
            || news.trim() != news
            || !news.bytes().any(|b| b.is_ascii_alphabetic())
            || !news
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b" .,'!-".contains(&b))
        {
            return None;
        }
        Some(Self {
            version: number.into(),
            news: news.into(),
        })
    }
}

#[derive(Default)]
pub(crate) enum Check {
    #[default]
    Idle,
    Waiting(oneshot::Receiver<Release>),
    Ready(Release),
    OpenPage,
}

impl Check {
    pub(crate) fn launch(enabled: bool) -> Self {
        // Tests can show the setting, but must never contact the public host.
        if cfg!(test) || !enabled || !offered() {
            return Self::Idle;
        }
        let (reply, result) = oneshot::channel();
        let _ = std::thread::Builder::new()
            .name("update check".into())
            .spawn(move || request::check(reply));
        Self::Waiting(result)
    }

    // Dropping the receiver stops waiting, even during DNS or TLS.
    fn poll(&mut self, enabled: bool, skiing: bool) {
        if !enabled {
            *self = Self::Idle;
        } else if let Self::Waiting(rx) = self {
            *self = match rx.try_recv() {
                Ok(release) => Self::Ready(release),
                Err(TryRecvError::Empty) if !skiing => return,
                Err(_) => Self::Idle,
            };
        }
    }
}

impl GameSession {
    pub(crate) fn update_notice(&self) -> Option<&Release> {
        if self.screen == Screen::Title
            && self.settings.ui.check_updates
            && self.confirm.is_none()
            && !self.note_open
            && !self.afterglow_open
            && self.load_error().is_none()
            && !self.asks_to_share()
            && self.archive.is_none()
            && let Check::Ready(release) = &self.menus.updates
        {
            Some(release)
        } else {
            None
        }
    }

    pub(crate) fn request_download_page(&mut self) {
        if self.update_notice().is_some() {
            self.menus.updates = Check::OpenPage;
        }
    }

    pub(crate) fn update_frame(&mut self) {
        self.menus.updates.poll(
            self.settings.ui.check_updates,
            self.screen == Screen::Skiing,
        );
        if matches!(self.menus.updates, Check::OpenPage) {
            self.menus.updates = Check::Idle;
            if self.screen == Screen::Title && !self.quit_requested {
                let _ = std::thread::Builder::new()
                    .name("download page".into())
                    .spawn(open_page);
            }
        }
    }
}

// No shell, command line from the network or inherited game input.
fn open_page() {
    use std::process::{Command, Stdio};
    #[cfg(target_os = "macos")]
    let mut show = Command::new("/usr/bin/open");
    #[cfg(windows)]
    let mut show = {
        let Some(root) = std::env::var_os("SystemRoot")
            .map(std::path::PathBuf::from)
            .filter(|root| root.is_absolute())
        else {
            return;
        };
        Command::new(root.join("explorer.exe"))
    };
    #[cfg(not(any(windows, target_os = "macos")))]
    let mut show = Command::new("/usr/bin/xdg-open");
    let _ = show
        .arg(PAGE)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(test)]
mod tests;
