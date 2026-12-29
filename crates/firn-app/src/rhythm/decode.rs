//! Everything past the loader works in stereo frames. Neither the file name
//! nor any embedded metadata is part of a song or an error.
use std::io::Read;
use std::path::Path;

const MAX_BYTES: u64 = 128 * 1024 * 1024;
const MAX_SECONDS: usize = 600;
const INVALID: &str = "Use an MP3 or a 16-bit PCM WAV.";
const LARGE: &str = "Choose a track up to 10 minutes and 128 MiB.";
const UNREADABLE: &str = "Couldn’t read that local file.";

pub(super) struct Song {
    pub rate: u32,
    pub frames: Vec<[i16; 2]>,
}

type Loaded = Result<Song, &'static str>;

pub(super) fn open(path: &Path) -> Loaded {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    let decode = if extension.eq_ignore_ascii_case("wav") {
        wave
    } else if extension.eq_ignore_ascii_case("mp3") {
        mp3
    } else {
        return Err(INVALID);
    };
    let meta = path.symlink_metadata().map_err(|_| UNREADABLE)?;
    if !meta.is_file() {
        return Err(UNREADABLE);
    }
    if meta.len() > MAX_BYTES {
        return Err(LARGE);
    }
    let file = std::fs::File::open(path).map_err(|_| UNREADABLE)?;
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| UNREADABLE)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(LARGE);
    }
    decode(&bytes)
}

fn limit(rate: u32, channels: usize) -> Result<usize, &'static str> {
    if !(8_000..=48_000).contains(&rate) || !(1..=2).contains(&channels) {
        return Err("Use mono or stereo audio at 8–48 kHz.");
    }
    Ok(MAX_SECONDS * rate as usize)
}

fn mp3(bytes: &[u8]) -> Loaded {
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
fn wave(bytes: &[u8]) -> Loaded {
    let (header, rest) = bytes.split_at_checked(12).ok_or(INVALID)?;
    if &header[0..4] != b"RIFF" || &header[8..12] != b"WAVE" {
        return Err(INVALID);
    }
    let word = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize;
    let length = word(&header[4..]).checked_sub(4).ok_or(INVALID)?;
    let mut chunks = rest.get(..length).ok_or(INVALID)?;
    let mut format = None;
    while let Some((chunk, tail)) = chunks.split_at_checked(8) {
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
                let frames = data
                    .chunks_exact(stride)
                    .map(|f| {
                        [
                            i16::from_le_bytes([f[0], f[1]]),
                            i16::from_le_bytes([f[stride - 2], f[stride - 1]]),
                        ]
                    })
                    .collect();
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
        let song = wave(&bytes).unwrap();
        assert_eq!(song.rate, 44_100);
        assert_eq!(song.frames, [[0; 2], [i16::MIN; 2]]);
        for n in 0..bytes.len() {
            assert!(wave(&bytes[..n]).is_err());
        }
        bytes[16..20].fill(255);
        assert!(wave(&bytes).is_err());
    }

    #[test]
    fn rejected_drops_never_name_a_file() {
        assert_eq!(open(Path::new("private.ogg")).err(), Some(INVALID));
        assert_eq!(
            open(Path::new("absent/private.MP3")).err(),
            Some(UNREADABLE)
        );
        assert_eq!(mp3(&wave_bytes()).err(), Some(INVALID));
        assert!(limit(0, 1).is_err());
        assert!(limit(48_000, 0).is_err());
        assert!(limit(48_000, 3).is_err());
    }
}
