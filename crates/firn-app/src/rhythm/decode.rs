//! Everything past the loader works in stereo frames. Neither the file name
//! nor any embedded metadata is part of a song or an error.
use super::Cancel;
use std::io::Read;
use std::path::Path;

#[cfg(any(target_os = "macos", windows, test))]
mod m4a;

const MAX_BYTES: u64 = 128 * 1024 * 1024;
const MAX_SECONDS: usize = 600;

#[cfg(any(target_os = "macos", windows))]
pub(super) const INVALID: &str = "Use an MP3, AAC M4A, or 16-bit PCM WAV.";
#[cfg(not(any(target_os = "macos", windows)))]
pub(super) const INVALID: &str = "Use an MP3 or a 16-bit PCM WAV.";
const LARGE: &str = "Choose a track up to 10 minutes and 128 MiB.";
const UNREADABLE: &str = "Couldn’t read that local file.";

pub(super) use firn_afterglow::Song;

type Loaded = Result<Song, &'static str>;

#[cfg(test)]
pub(super) fn open(path: &Path) -> Loaded {
    load(path, &Cancel::default())
}

// Keep this check lexical. Even asking for metadata on a UNC path can make a
// network connection. Of the double-separator namespaces, keep only ordinary
// extended-length drive paths. Do not convert the rest of the path to text.
#[cfg(any(windows, test))]
fn windows_file_path(path: &Path) -> bool {
    match path.as_os_str().as_encoded_bytes() {
        [b'\\', b'\\', b'?', b'\\', drive, b':', b'\\', ..] => drive.is_ascii_alphabetic(),
        [b'/' | b'\\', b'/' | b'\\', ..] => false,
        _ => true,
    }
}

pub(super) fn load(path: &Path, cancel: &Cancel) -> Loaded {
    cancel.check()?;
    #[cfg(windows)]
    if !windows_file_path(path) {
        return Err(UNREADABLE);
    }
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    let decode = match extension {
        e if e.eq_ignore_ascii_case("wav") => wave,
        e if e.eq_ignore_ascii_case("mp3") => mp3,
        #[cfg(any(target_os = "macos", windows))]
        e if e.eq_ignore_ascii_case("m4a") => m4a::decode,
        _ => return Err(INVALID),
    };
    // Check the opened file and keep using that handle through the last read.
    let mut options = std::fs::File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Err(UNREADABLE);
    }
    let mut file = options.open(path).map_err(|_| UNREADABLE)?;
    let meta = file.metadata().map_err(|_| UNREADABLE)?;
    if !meta.is_file() {
        return Err(UNREADABLE);
    }
    if meta.len() > MAX_BYTES {
        return Err(LARGE);
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    let mut buffer = [0u8; 64 * 1024];
    loop {
        cancel.check()?;
        let n = match file.read(&mut buffer) {
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(UNREADABLE),
        };
        if n == 0 {
            break;
        }
        if (bytes.len() + n) as u64 > MAX_BYTES {
            return Err(LARGE);
        }
        bytes.extend_from_slice(&buffer[..n]);
    }
    decode(&bytes, cancel)
}

fn limit(rate: u32, channels: usize) -> Result<usize, &'static str> {
    if !(8_000..=48_000).contains(&rate) || !(1..=2).contains(&channels) {
        return Err("Use mono or stereo audio at 8–48 kHz.");
    }
    Ok(MAX_SECONDS * rate as usize)
}

pub(super) fn mp3(bytes: &[u8], cancel: &Cancel) -> Loaded {
    let mut reader = nanomp3::SliceReader::<i16>::with_options(
        bytes,
        nanomp3::Options::default().skip_scan(true),
    );
    let rate = reader.sample_rate();
    let channels = reader.channels().ok_or(INVALID)?.num() as usize;
    let max = limit(rate, channels)?;
    let mut frames = Vec::new();
    // Bound the actual output, independent of any length in a tag.
    while let Some(block) = reader.read_frame().map_err(|_| INVALID)? {
        // SliceReader rejects midstream format changes by default.
        cancel.check()?;
        if !block.len().is_multiple_of(channels) {
            return Err(INVALID);
        }
        if frames.len() + block.len() / channels > max {
            return Err(LARGE);
        }
        frames.extend(
            block
                .chunks_exact(channels)
                .map(|f| [f[0], f[channels - 1]]),
        );
    }
    if frames.is_empty() {
        return Err(INVALID);
    }
    Ok(Song { rate, frames })
}

// A deliberately narrow RIFF reader. Unknown chunks include metadata and
// artwork. Skip them without interpreting their contents or trusting sizes.
fn wave(bytes: &[u8], cancel: &Cancel) -> Loaded {
    pcm(bytes, cancel, false)
}

/// Local soundtracks are prepared as 48 kHz stereo PCM16.
pub(super) fn stereo_wave(bytes: &[u8], cancel: &Cancel) -> Loaded {
    pcm(bytes, cancel, true)
}

fn pcm(bytes: &[u8], cancel: &Cancel, soundtrack: bool) -> Loaded {
    let (header, rest) = bytes.split_at_checked(12).ok_or(INVALID)?;
    if &header[0..4] != b"RIFF" || &header[8..12] != b"WAVE" {
        return Err(INVALID);
    }
    let word = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize;
    let length = word(&header[4..]).checked_sub(4).ok_or(INVALID)?;
    let mut chunks = rest.get(..length).ok_or(INVALID)?;
    let mut format = None;
    while let Some((chunk, tail)) = chunks.split_at_checked(8) {
        cancel.check()?;
        let len = word(&chunk[4..]);
        let data = tail.get(..len).ok_or(INVALID)?;
        chunks = tail.get(len + (len & 1)..).ok_or(INVALID)?;
        match &chunk[..4] {
            b"fmt " if data.len() >= 16 => {
                if data[..2] != [1, 0] || data[14..16] != [16, 0] {
                    return Err(INVALID);
                }
                let channels = u16::from_le_bytes([data[2], data[3]]) as usize;
                let rate = word(&data[4..]) as u32;
                if soundtrack
                    && (rate != 48_000
                        || channels != 2
                        || word(&data[8..]) != 192_000
                        || data[12..14] != [4, 0])
                {
                    return Err(INVALID);
                }
                let max = limit(rate, channels)?;
                format = Some((rate, channels * 2, max));
            }
            b"data" => {
                let (rate, stride, max) = format.ok_or(INVALID)?;
                if data.is_empty() || !len.is_multiple_of(stride) {
                    return Err(INVALID);
                }
                if len / stride > max {
                    return Err(LARGE);
                }
                let mut frames = Vec::with_capacity(len / stride);
                for block in data.chunks(64 * 1024) {
                    cancel.check()?;
                    frames.extend(block.chunks_exact(stride).map(|f| {
                        [
                            i16::from_le_bytes([f[0], f[1]]),
                            i16::from_le_bytes([f[stride - 2], f[stride - 1]]),
                        ]
                    }));
                }
                return Ok(Song { rate, frames });
            }
            _ => {}
        }
    }
    Err(INVALID)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave_bytes() -> Vec<u8> {
        let mut wav = b"RIFF\x32\0\0\0WAVEJUNK\x01\0\0\0x\0fmt \x10\0\0\0".to_vec();
        wav.extend_from_slice(&[1, 0, 1, 0]);
        wav.extend_from_slice(&44_100u32.to_le_bytes());
        wav.extend_from_slice(&88_200u32.to_le_bytes());
        wav.extend_from_slice(&[2, 0, 16, 0]);
        wav.extend_from_slice(b"data\x04\0\0\0\0\0\0\x80");
        wav
    }

    #[test]
    fn skips_odd_metadata_and_expands_mono_without_reading_past_the_end() {
        let mut bytes = wave_bytes();
        let song = wave(&bytes, &Cancel::default()).unwrap();
        assert_eq!(song.rate, 44_100);
        assert_eq!(song.frames, [[0; 2], [i16::MIN; 2]]);
        for n in 0..bytes.len() {
            assert!(wave(&bytes[..n], &Cancel::default()).is_err());
        }
        bytes[16..20].fill(255);
        assert!(wave(&bytes, &Cancel::default()).is_err());
    }

    #[test]
    fn a_stopped_job_skips_io_decoding_and_chart_analysis() {
        let cancel = Cancel::default();
        let worker = cancel.clone();
        let song = wave(&wave_bytes(), &worker).unwrap();
        cancel.stop();
        assert_eq!(
            load(Path::new("absent.wav"), &worker).err(),
            Some("Music off")
        );
        assert_eq!(wave(&wave_bytes(), &worker).err(), Some("Music off"));
        assert_eq!(
            super::super::Chart::analyse(&song, &worker).err(),
            Some("Music off")
        );
    }

    #[cfg(any(target_os = "macos", windows))]
    #[test]
    #[ignore = "requires FIRN_TEST_M4A_DIR with one second of mono and stereo AAC silence"]
    fn synthetic_m4a() {
        let dir = std::env::var_os("FIRN_TEST_M4A_DIR").expect("provide a fixture directory");
        for (name, rate) in [("silence.M4A", 44_100), ("stereo.m4a", 48_000)] {
            let song = open(&Path::new(&dir).join(name)).unwrap();
            assert_eq!(song.rate, rate);
            assert!(song.frames.len().abs_diff(rate as usize) <= 2048);
            assert!(song.frames.iter().all(|frame| *frame == [0, 0]));
        }
    }

    #[test]
    fn reject_windows_network_and_device_names_without_any_file_access() {
        for path in [
            r"\\server\share\song.m4a",
            r"//server/share/song.wav",
            r"\/server\share\song.mp3",
            r"\\?\UNC\server\share\song.m4a",
            r"\\.\pipe\song.wav",
            r"\\?\GLOBALROOT\Device\song.mp3",
            r"\\?\C:song.wav",
        ] {
            assert!(!windows_file_path(Path::new(path)), "{path}");
        }
        for path in [
            r"song.m4a",
            r"music\song.wav",
            r"D:\song.mp3",
            r"\\?\C:\song.m4a",
        ] {
            assert!(windows_file_path(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn rejected_drops_never_name_a_file() {
        assert_eq!(open(Path::new("private.ogg")).err(), Some(INVALID));
        assert_eq!(
            open(Path::new("absent/private.MP3")).err(),
            Some(UNREADABLE)
        );
        assert_eq!(mp3(&wave_bytes(), &Cancel::default()).err(), Some(INVALID));
        assert!(limit(0, 1).is_err());
        assert!(limit(48_000, 0).is_err());
        assert!(limit(48_000, 3).is_err());
    }
}
