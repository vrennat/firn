//! A short list of successful Afterglow rides on this machine.
//! Store references, never audio, separately from portable settings.
use crate::settings::Storage;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const KEY: &str = "afterglow-recent.ron";
pub(super) const LIMIT: usize = 6;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(super) enum Track {
    Installed {
        slot: usize,
        title: String,
        artist: String,
    },
    File {
        path: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        video: Option<String>,
    },
}

impl Track {
    /// The same song. The link of a file can be added later.
    pub(super) fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::File { path: a, .. }, Self::File { path: b, .. }) => a == b,
            _ => self == other,
        }
    }

    pub(super) fn label(&self) -> (&str, &str) {
        match self {
            Self::Installed { title, artist, .. } => (title, artist),
            Self::File { path, .. } => (
                path.file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Local track"),
                "Local file",
            ),
        }
    }
}

#[derive(Default)]
pub(super) struct History {
    pub(super) tracks: Vec<Track>,
    dirty: bool,
}

impl History {
    pub(super) fn open(storage: &dyn Storage) -> Self {
        let mut tracks: Vec<Track> = storage
            .load(KEY)
            .and_then(|s| ron::from_str(&s).ok())
            .unwrap_or_default();
        tracks.truncate(LIMIT);
        Self {
            tracks,
            dirty: false,
        }
    }

    pub(super) fn paired(&self, id: &str) -> Option<PathBuf> {
        self.tracks.iter().find_map(|track| match track {
            Track::File {
                path,
                video: Some(video),
            } if video == id => Some(path.clone()),
            _ => None,
        })
    }

    pub(super) fn remember(&mut self, mut track: Track) {
        // Reopening the same file from Recent keeps its link. Pairing
        // a replacement leaves the old file available under its own name.
        if let Track::File { path, video } = &mut track {
            self.tracks.retain_mut(|prev| {
                if let Track::File {
                    path: old,
                    video: tag,
                } = prev
                {
                    if old == path {
                        if video.is_none() {
                            *video = tag.take();
                        }
                        return false;
                    }
                    if video.is_some() && tag == video {
                        *tag = None;
                    }
                }
                true
            });
        } else {
            self.tracks.retain(|prev| prev != &track);
        }
        self.tracks.insert(0, track);
        self.tracks.truncate(LIMIT);
        self.dirty = true;
    }

    pub(super) fn clear(&mut self) {
        self.tracks.clear();
        self.dirty = true;
    }

    pub(super) fn flush(&mut self, storage: &dyn Storage) -> Result<(), String> {
        if std::mem::take(&mut self.dirty) {
            let data = ron::to_string(&self.tracks).map_err(|e| e.to_string())?;
            storage.save(KEY, &data)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::MemoryStorage;
    #[test]
    fn recent_tracks_survive_relaunch_without_duplicates_and_clear_independently() {
        let storage = MemoryStorage::default();
        storage.save("settings.ron", "untouched").unwrap();
        let mut h = History::default();
        let entry = |i| Track::File {
            path: PathBuf::from(format!("track-{i}.wav")),
            video: None,
        };
        for i in 0..8 {
            h.remember(entry(i));
        }
        h.remember(entry(4));
        h.flush(&storage).unwrap();
        let mut h = History::open(&storage);
        assert_eq!(h.tracks, [4, 7, 6, 5, 3, 2].map(entry));
        h.clear();
        h.flush(&storage).unwrap();
        assert!(History::open(&storage).tracks.is_empty());
        assert_eq!(storage.load("settings.ron").as_deref(), Some("untouched"));
    }
}
