use super::*;
use std::{
    fs,
    path::{Path, PathBuf},
};

// Three MPEG-1 Layer III frames carrying silence at 44.1 kHz.
const SAMPLE: Recording = Recording {
    number: 1,
    title: "Test",
    size: 3 * 417,
    sha256: "446904869dac43a5b9995e32d37a1c5cf22c5268ed588da712d27f3aa31fbb67",
};

fn silence() -> Vec<u8> {
    let mut frame = [0; 417];
    frame[..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0x64]);
    frame.repeat(3)
}

fn temporary(name: &str) -> PathBuf {
    let tmp = std::env::temp_dir();
    #[cfg(unix)]
    let tmp = tmp.canonicalize().unwrap();
    let dir = tmp.join(format!("firn-music-{name}-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    dir
}

#[test]
fn only_complete_verified_bytes_reach_the_cache_and_picker() {
    let dir = temporary("cache");
    let disk = || Cache::open(&dir.join("a/b"));
    let cache = disk().unwrap();
    let cancel = Cancel::default();
    let [name, recovery] = SAMPLE.names();
    for bytes in [vec![], vec![0; SAMPLE.size], vec![0; SAMPLE.size + 1]] {
        assert!(SAMPLE.fetch(disk, &cancel, |_, _| Some(bytes)).is_none());
        assert!(!dir.join("a/b").join(&name).exists());
    }
    let valid = SAMPLE.fetch(disk, &cancel, |_, _| Some(silence())).unwrap();
    assert_eq!(SAMPLE.cached(&cache, &cancel), Some(valid.clone()));
    let choice = SAMPLE.choice(valid);
    let song = choice.clone().load(&cancel).unwrap();
    assert_eq!(song.rate, 44_100);
    assert!(!song.frames.is_empty());
    assert_eq!(
        song.frames,
        decode::mp3(&silence(), &cancel).unwrap().frames
    );

    // A same-size corrupt cache entry cannot be played or overwritten.
    let damaged = vec![0; SAMPLE.size];
    fs::write(dir.join("a/b").join(&name), &damaged).unwrap();
    assert!(SAMPLE.cached(&cache, &cancel).is_none());
    assert!(SAMPLE.fetch(disk, &cancel, |_, _| None).is_none());
    assert_eq!(choice.load(&cancel).unwrap().frames, song.frames);
    assert!(
        SAMPLE
            .fetch(disk, &cancel, |_, _| Some(silence()))
            .is_some()
    );
    assert_eq!(fs::read(dir.join("a/b").join(name)).unwrap(), damaged);
    assert_eq!(fs::read(dir.join("a/b").join(recovery)).unwrap(), silence());
    assert_eq!(SAMPLE.cached(&cache, &cancel), Some(silence()));
    cancel.stop();
    assert!(SAMPLE.cached(&cache, &cancel).is_none());
    assert!(
        SAMPLE
            .fetch(|| None, &cancel, |_, _| panic!("cancelled"))
            .is_none()
    );
    drop(cache);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cache_never_walks_links_or_escapes_its_checked_directory() {
    let dir = temporary("paths");
    assert!(Cache::open(Path::new("relative")).is_none());
    assert!(Cache::open(&dir.join("../other")).is_none());
    // Plant the existing link before Cache pins the directory. Windows
    // can deny hard-link creation itself while the directory is held.
    let [name, recovery] = SAMPLE.names();
    let original = dir.join("original");
    fs::write(&original, silence()).unwrap();
    fs::create_dir(dir.join("cache")).unwrap();
    fs::hard_link(&original, dir.join("cache").join(&name)).unwrap();

    let cache = Cache::open(&dir.join("cache")).unwrap();
    assert!(cache.save(&format!("../{name}"), b"outside").is_none());
    assert!(!dir.join(&name).exists());
    assert!(cache.save(&name, b"damage").is_none());
    assert_eq!(fs::read(&original).unwrap(), silence());

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(&original, dir.join("cache").join(&recovery)).unwrap();
        assert!(
            cache
                .load(&recovery, SAMPLE.size, &Cancel::default())
                .is_none()
        );
        assert!(cache.save(&recovery, b"damage").is_none());
        let outside = dir.join("outside");
        fs::create_dir(&outside).unwrap();
        fs::rename(dir.join("cache"), dir.join("moved")).unwrap();
        symlink(&outside, dir.join("cache")).unwrap();
        assert!(Cache::open(&dir.join("cache/nested")).is_none());
        let name = TRACKS[1].names()[0].clone();
        cache.save(&name, b"pinned").unwrap();
        assert_eq!(fs::read(dir.join("moved").join(name)).unwrap(), b"pinned");
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    }
    #[cfg(windows)]
    {
        assert!(cache.save(&recovery, b"pinned").is_some());
        assert!(fs::rename(dir.join("cache"), dir.join("moved")).is_err());
    }
    drop(cache);
    #[cfg(windows)]
    fs::rename(dir.join("cache"), dir.join("moved")).unwrap();
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_local_slot_survives_a_failed_request_and_a_warm_cache_skips_the_network() {
    let dir = temporary("local");
    let disk = || Cache::open(&dir.join("cache"));
    let tracks = [
        SAMPLE,
        Recording {
            number: 2,
            ..SAMPLE
        },
    ];
    let state = Shared::default();
    fs::write(dir.join("02.wav"), super::super::wav()).unwrap();
    fs::write(dir.join("02.txt"), "Custom\nFixture").unwrap();
    let source = super::super::discover(&dir).pop().unwrap();
    let (choice, song) = source.load(&dir, &state.cancel).unwrap();
    state.publish(choice, song);
    let mut requested = Vec::new();
    load_missing(
        &state,
        &tracks,
        disk,
        |entry, _| {
            requested.push(entry.number);
            None
        },
        || panic!("offline"),
    );
    assert_eq!(requested, [1]);
    let local = &state.tracks[1].get().unwrap().choice;
    assert_eq!(local.credit.1, "Custom");
    assert!(state.tracks[0].get().is_none());

    SAMPLE
        .fetch(disk, &state.cancel, |_, _| Some(silence()))
        .unwrap();
    load_missing(&state, &tracks, disk, |_, _| panic!("cache hit"), || {});
    assert_eq!(state.tracks[0].get().unwrap().choice.credit.1, "Test");
    assert_eq!(state.tracks[1].get().unwrap().choice.credit.1, "Custom");
    fs::remove_dir_all(dir).unwrap();
}
