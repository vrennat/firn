//! Only the soundtrack worker reads the small sidecars at launch. Selecting
//! an entry asks the import worker to reopen and check the pair before use.
use super::{AUDIO_LIMIT, Cancel, Source, TEXT_LIMIT, decode, discover, read};
use std::{
    fs::File,
    io::Seek,
    path::{Path, PathBuf},
    time::SystemTime,
};

type Credit = (usize, String, String);

#[derive(Clone, PartialEq, Eq)]
pub(in crate::rhythm) struct Choice {
    pub(in crate::rhythm) credit: Credit,
    location: Location,
}

#[derive(Clone, PartialEq, Eq)]
enum Location {
    Pair {
        directory: PathBuf,
        audio: Stamp,
        text: Stamp,
    },
    // Both players decode the same verified bytes. Eviction, a read-only
    // cache, or a later disk edit cannot change the title selection.
    #[cfg(any(feature = "grpc", test))]
    Recording(std::sync::Arc<Vec<u8>>),
}

#[derive(Clone, PartialEq, Eq)]
struct Stamp {
    len: u64,
    modified: SystemTime,
    #[cfg(unix)]
    id: (u64, u64),
    #[cfg(windows)]
    created: SystemTime,
}

impl Stamp {
    fn of(file: &File) -> Option<Self> {
        let meta = file.metadata().ok()?;
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Some(Self {
            len: meta.len(),
            modified: meta.modified().ok()?,
            #[cfg(unix)]
            id: (meta.dev(), meta.ino()),
            #[cfg(windows)]
            created: meta.created().ok()?,
        })
    }
}

impl Source {
    pub(super) fn credit(&mut self, cancel: &Cancel) -> Option<Credit> {
        self.text.rewind().ok()?;
        let text = String::from_utf8(read(&mut self.text, TEXT_LIMIT, cancel)?).ok()?;
        let mut lines = text.lines();
        let mut label = || {
            let s = lines.next()?.trim();
            (!s.is_empty() && s.chars().count() <= 96 && !s.chars().any(char::is_control))
                .then(|| s.to_owned())
        };
        Some((self.number, label()?, label()?))
    }

    pub(super) fn choice(&mut self, directory: &Path, cancel: &Cancel) -> Option<Choice> {
        Some(Choice {
            credit: self.credit(cancel)?,
            location: Location::Pair {
                directory: directory.to_owned(),
                audio: Stamp::of(&self.audio)?,
                text: Stamp::of(&self.text)?,
            },
        })
    }
}

impl Choice {
    #[cfg(any(feature = "grpc", test))]
    pub(super) fn recording(credit: Credit, bytes: std::sync::Arc<Vec<u8>>) -> Self {
        Self {
            credit,
            location: Location::Recording(bytes),
        }
    }

    pub(in crate::rhythm) fn load(self, cancel: &Cancel) -> Result<decode::Song, &'static str> {
        cancel.check()?;
        let directory = match &self.location {
            Location::Pair { directory, .. } => directory,
            #[cfg(any(feature = "grpc", test))]
            Location::Recording(bytes) => return decode::mp3(bytes, cancel),
        };
        let mut source = discover(directory)
            .into_iter()
            .find(|s| s.number == self.credit.0)
            .ok_or("Track unavailable. Check the soundtrack folder.")?;
        if source.choice(directory, cancel).as_ref() != Some(&self) {
            return Err("Track changed. Restart Firn to refresh the list.");
        }
        let bytes =
            read(&mut source.audio, AUDIO_LIMIT, cancel).ok_or("Couldn’t read this track.")?;
        decode::stereo_wave(&bytes, cancel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn selection_checks_both_files_and_preserves_slot_two_without_slot_one() {
        let tmp = std::env::temp_dir();
        #[cfg(unix)]
        let tmp = tmp.canonicalize().unwrap();
        let dir = tmp.join(format!("firn-choice-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let cancel = Cancel::default();
        let file = dir.join("02.wav");
        let info = dir.join("02.txt");
        let choice = || discover(&dir).pop().unwrap().choice(&dir, &cancel);
        fs::write(&file, super::super::wav()).unwrap();
        fs::write(&info, "Missing artist").unwrap();
        assert!(choice().is_none());
        fs::write(&info, "Number Two\nExample").unwrap();
        let old = choice().unwrap();
        assert_eq!(
            old.credit,
            (2, "Number Two".to_owned(), "Example".to_owned())
        );
        assert_eq!(old.clone().load(&cancel).unwrap().frames, [[1, 2], [3, 4]]);
        fs::write(&info, "Number One\nExample").unwrap();
        assert!(old.load(&cancel).is_err());
        let original = choice().unwrap();
        fs::rename(&file, dir.join("original.wav")).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.join("original.wav"), &file).unwrap();
            assert!(original.clone().load(&cancel).is_err());
            fs::remove_file(&file).unwrap();
            fs::write(&file, super::super::wav()).unwrap();
        }
        assert!(original.load(&cancel).is_err());
        fs::remove_dir_all(dir).unwrap();
    }
}
