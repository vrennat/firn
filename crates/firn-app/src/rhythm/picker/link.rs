//! A YouTube link identifies one local recording.
use crate::rhythm::{Cancel, decode, soundtrack};
use std::path::{Path, PathBuf};

pub(super) const MISSING: &str = "Choose a local file to save this link in Track history.";
pub(super) struct Link(String);

impl Link {
    pub(super) fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.len() > 2048
            || text.contains('\\')
            || text.contains(char::is_control)
            || text.contains(char::is_whitespace)
        {
            return None;
        }
        let (host, rest) = text.strip_prefix("https://")?.split_once('/')?;
        let rest = rest.split('#').next()?;
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let id = match host.to_ascii_lowercase().as_str() {
            "youtu.be" => path.trim_end_matches('/'),
            "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com" => {
                if path == "watch" {
                    let mut values = query.split('&').filter_map(|q| q.strip_prefix("v="));
                    let first = values.next()?;
                    if values.next().is_some() {
                        return None;
                    }
                    first
                } else {
                    let (kind, id) = path.trim_end_matches('/').split_once('/')?;
                    if !matches!(kind, "shorts" | "embed" | "live") {
                        return None;
                    }
                    id
                }
            }
            _ => return None,
        };
        (id.len() == 11
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')))
        .then(|| Self(id.to_owned()))
    }

    pub(super) fn id(&self) -> &str {
        &self.0
    }

    pub(super) fn canonical(&self) -> String {
        format!("https://youtu.be/{}", self.0)
    }

    pub(super) fn load(self, cancel: &Cancel) -> Result<(decode::Song, PathBuf), &'static str> {
        let folder = std::env::var_os("FIRN_MUSIC")
            .map(PathBuf::from)
            .or_else(|| std::env::home_dir().map(|h| h.join("Music").join("Firn")))
            .ok_or(MISSING)?;
        let file = self.local(&folder, cancel).ok_or(MISSING)?;
        Ok((decode::load(&file, cancel)?, file))
    }

    fn local(&self, folder: &Path, cancel: &Cancel) -> Option<PathBuf> {
        if !soundtrack::local_directory(folder) {
            return None;
        }
        let tag = format!("[{}]", self.0);
        let mut found = None;
        for item in std::fs::read_dir(folder).ok()? {
            cancel.check().ok()?;
            let item = item.ok()?;
            let name = item.file_name();
            let Some((stem, ext)) = name.to_str().and_then(|s| s.rsplit_once('.')) else {
                continue;
            };
            if stem.ends_with(&tag)
                && (ext.eq_ignore_ascii_case("wav")
                    || ext.eq_ignore_ascii_case("mp3")
                    || cfg!(any(target_os = "macos", windows)) && ext.eq_ignore_ascii_case("m4a"))
                && item
                    .path()
                    .symlink_metadata()
                    .is_ok_and(|m| m.is_file() && soundtrack::plain(&m))
            {
                // Ambiguous matches need an explicit choice.
                if found.is_some() {
                    return None;
                }
                found = Some(item.path());
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_video_id_survives_paste() {
        for url in [
            " https://www.youtube.com/watch?v=aB_-1234567&list=no#t=9 ",
            "https://YOUTU.BE/aB_-1234567?si=no",
            "https://music.youtube.com/watch?x=foo&v=aB_-1234567",
            "https://m.youtube.com/shorts/aB_-1234567",
            "https://youtube.com/embed/aB_-1234567/",
            "https://youtube.com/live/aB_-1234567",
        ] {
            assert_eq!(
                Link::parse(url).unwrap().canonical(),
                "https://youtu.be/aB_-1234567"
            );
        }
    }

    #[test]
    fn reject_non_video_links_and_ambiguous_inputs() {
        for url in [
            "http://youtu.be/aB_-1234567",
            "file:///aB_-1234567",
            "https://www.youtube.com.evil/watch?v=aB_-1234567",
            "https://evil@youtu.be/aB_-1234567",
            "https://youtu.be:443/aB_-1234567",
            "https://youtu.be/aB_-1234567/extra",
            "https://youtu.be/aB_-1234%2F",
            "https://youtu.be/aB_-12345678",
            "https://youtube.com/watch?v=aB_-1234567&v=aB_-1234567",
            "https://youtube.com/playlist?list=aB_-1234567",
            "https://youtube.com/watch?list=aB_-1234567",
            "https://youtube.com/channel/aB_-1234567",
            "https://www.youtube.com/watch?v=aB_-1234567\n--option",
        ] {
            assert!(Link::parse(url).is_none(), "{url}");
        }
    }

    #[test]
    fn matching_requires_one_complete_regular_recording() {
        let tmp = std::env::temp_dir();
        // Resolve /var on macOS. Windows discovery requires a plain drive path.
        #[cfg(unix)]
        let tmp = tmp.canonicalize().unwrap();
        let folder = tmp.join(format!("firn-link-{}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        let link = Link::parse("https://youtu.be/aB_-1234567").unwrap();
        let cancel = Cancel::default();
        for bad in [
            "[aB_-1234567].mp3.part",
            "[ab_-1234567].wav",
            "[aB_-1234567] extra.wav",
            "[aB_-1234567].m4a.part",
        ] {
            std::fs::write(folder.join(bad), []).unwrap();
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(
            folder.join("[ab_-1234567].wav"),
            folder.join("link [aB_-1234567].wav"),
        )
        .unwrap();
        assert_eq!(link.local(&folder, &cancel), None);
        #[cfg(any(target_os = "macos", windows))]
        {
            let native = folder.join("Local [aB_-1234567].M4A");
            std::fs::write(&native, []).unwrap();
            assert_eq!(link.local(&folder, &cancel).as_ref(), Some(&native));
            std::fs::remove_file(native).unwrap();
        }
        let good = folder.join("Test [aB_-1234567].WAV");
        std::fs::write(&good, soundtrack::wav()).unwrap();
        let chosen = good.canonicalize().unwrap();
        assert_eq!(link.local(&folder, &cancel), Some(good));
        // An explicit file selection can use an extended drive path even
        // though automatic library discovery refuses that namespace.
        #[cfg(windows)]
        assert_eq!(link.local(chosen.parent().unwrap(), &cancel), None);
        assert_eq!(decode::open(&chosen).unwrap().frames, [[1, 2], [3, 4]]);
        std::fs::write(folder.join("Other [aB_-1234567].mp3"), []).unwrap();
        assert_eq!(link.local(&folder, &cancel), None);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
