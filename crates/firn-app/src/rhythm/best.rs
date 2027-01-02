//! The best score on each song, kept on this machine beside the other saves. Only
//! a ride to the end of the song counts.
use super::recent::Track;
use crate::settings::Storage;
use std::collections::BTreeMap;

const KEY: &str = "afterglow-best.ron";
/// Where a file that cannot be read is kept.
const UNREAD: &str = "afterglow-best-unreadable.ron";
/// Frames from a failed save to the next try.
const RETRY: u16 = 600;

#[derive(Default)]
pub(super) struct Bests {
    songs: BTreeMap<String, usize>,
    dirty: bool,
    /// What the save held if it made no sense. It is set aside before the
    /// first save writes over it.
    unread: Option<String>,
    wait: u16,
    failed: bool,
}

/// A file goes by its own name and length, so it can move to another folder.
fn name(track: &Track, seconds: f64) -> String {
    match track {
        Track::Installed { title, artist, .. } => format!("{artist} - {title}"),
        Track::File { path, .. } => {
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            format!("{file}, {seconds:.0} s")
        }
    }
}

impl Bests {
    pub(super) fn open(storage: &dyn Storage) -> Self {
        let mut bests = Self::default();
        if let Some(text) = storage.load(KEY) {
            match ron::from_str(&text) {
                Ok(songs) => bests.songs = songs,
                Err(_) => bests.unread = Some(text),
            }
        }
        bests
    }

    pub(super) fn of(&self, track: &Track, seconds: f64) -> Option<usize> {
        self.songs.get(&name(track, seconds)).copied()
    }

    /// For a list, where the length of a file is not known. None if two songs
    /// share the file name.
    pub(super) fn listed(&self, track: &Track) -> Option<usize> {
        let Track::File { .. } = track else {
            return self.of(track, 0.);
        };
        let file = name(track, 0.);
        let file = file.strip_suffix("0 s")?;
        let mut found = self.songs.iter().filter(|(song, _)| {
            song.strip_prefix(file)
                .and_then(|rest| rest.strip_suffix(" s"))
                .is_some_and(|length| length.parse::<u64>().is_ok())
        });
        let (_, best) = found.next()?;
        found.next().is_none().then_some(*best)
    }

    /// Keeps the score if it is the best. Returns the best until now.
    pub(super) fn ridden(&mut self, track: &Track, seconds: f64, score: usize) -> Option<usize> {
        let before = self.of(track, seconds);
        if score > before.unwrap_or(0) {
            self.songs.insert(name(track, seconds), score);
            self.dirty = true;
        }
        before
    }

    /// Called every frame. A save that fails is tried again after a while and
    /// reported once.
    pub(super) fn flush(&mut self, storage: &dyn Storage) -> Result<(), String> {
        if !self.dirty {
            return Ok(());
        }
        if self.wait > 0 {
            self.wait -= 1;
            return Ok(());
        }
        let saved = self.save(storage);
        self.dirty = saved.is_err();
        if self.dirty {
            self.wait = RETRY;
        }
        if std::mem::replace(&mut self.failed, self.dirty) {
            return Ok(());
        }
        saved
    }

    fn save(&mut self, storage: &dyn Storage) -> Result<(), String> {
        if let Some(text) = &self.unread {
            storage.save(UNREAD, text)?;
            self.unread = None;
        }
        let data = ron::to_string(&self.songs).map_err(|e| e.to_string())?;
        storage.save(KEY, &data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::MemoryStorage;

    fn file(path: &str) -> Track {
        Track::File {
            path: path.into(),
            video: None,
        }
    }

    #[test]
    fn each_song_keeps_its_best_score_over_a_relaunch() {
        let storage = MemoryStorage::default();
        let mut bests = Bests::open(&storage);
        let (a, b) = (file("/music/a.mp3"), file("/music/b.mp3"));
        assert_eq!(bests.ridden(&a, 200., 900), None);
        assert_eq!(bests.ridden(&a, 200., 400), Some(900));
        assert_eq!(bests.ridden(&b, 200., 0), None);
        bests.flush(&storage).unwrap();
        let mut bests = Bests::open(&storage);
        assert_eq!(bests.of(&file("/moved/a.mp3"), 200.), Some(900));
        assert_eq!(bests.of(&a, 120.), None, "another song of that name");
        assert_eq!(bests.of(&b, 200.), None, "nothing scored");
        assert_eq!((bests.listed(&a), bests.listed(&b)), (Some(900), None));
        bests.ridden(&a, 120., 50);
        assert_eq!(bests.listed(&a), None, "two songs of that name");
    }

    #[test]
    fn a_save_that_cannot_be_read_is_set_aside_before_it_is_replaced() {
        let storage = MemoryStorage::default();
        storage.save(KEY, "{broken").unwrap();
        let mut bests = Bests::open(&storage);
        bests.flush(&storage).unwrap();
        assert_eq!(storage.load(KEY).unwrap(), "{broken");
        bests.ridden(&file("a.mp3"), 200., 900);
        bests.flush(&storage).unwrap();
        assert_eq!(storage.load(UNREAD).unwrap(), "{broken");
        assert_eq!(Bests::open(&storage).of(&file("a.mp3"), 200.), Some(900));
    }

    #[test]
    fn a_failed_save_is_reported_once_and_tried_again() {
        struct Full;
        impl Storage for Full {
            fn load(&self, _: &str) -> Option<String> {
                None
            }
            fn save(&self, _: &str, _: &str) -> Result<(), String> {
                Err("full".into())
            }
        }
        let mut bests = Bests::default();
        bests.ridden(&file("a.mp3"), 200., 900);
        let errors = (0..3 * RETRY).filter(|_| bests.flush(&Full).is_err());
        assert_eq!(errors.count(), 1);
        let storage = MemoryStorage::default();
        for _ in 0..=RETRY {
            bests.flush(&storage).unwrap();
        }
        assert_eq!(Bests::open(&storage).of(&file("a.mp3"), 200.), Some(900));
    }

    #[test]
    fn the_end_of_a_song_shows_the_best_before_it_and_keeps_a_better_one() {
        let (_, mut rhythm) = crate::rhythm::song_at_its_end(&[]);
        for (score, best) in [(700, None), (500, Some(700)), (800, Some(700))] {
            let (mut game, _) = crate::rhythm::song_at_its_end(&[]);
            rhythm.song.as_mut().unwrap().0.score = score;
            rhythm.finish(&mut game);
            let results = game.results.unwrap();
            assert_eq!((results.score, results.best), (score, best));
        }
        let (line, _) = rhythm.song.as_ref().unwrap();
        assert_eq!(rhythm.best(line), Some(800));
    }
}
