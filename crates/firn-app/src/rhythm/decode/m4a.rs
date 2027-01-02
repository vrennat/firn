//! Only self-contained AAC tracks. The system readers get a copy or a borrow
//! of the bounded file bytes, never a path or an origin URL.
use super::{Cancel, INVALID, LARGE, Loaded, Song, limit};

#[cfg(target_os = "macos")]
#[path = "m4a/macos.rs"]
mod native;
#[cfg(windows)]
#[path = "m4a/windows.rs"]
mod native;

#[cfg(any(target_os = "macos", windows))]
pub(super) fn decode(bytes: &[u8], cancel: &Cancel) -> Loaded {
    local_track(bytes, cancel)?;
    native::decode(bytes, cancel)
}

// Read only the box headers on the path to the one audio sample description.
// Reject ambiguous siblings and QuickTime reference/compressed movies.
fn child<'a>(
    mut bytes: &'a [u8],
    name: &[u8; 4],
    cancel: &Cancel,
) -> Result<&'a [u8], &'static str> {
    let mut found = None;
    while !bytes.is_empty() {
        cancel.check()?;
        let (header, rest) = bytes.split_at_checked(8).ok_or(INVALID)?;
        let kind = &header[4..];
        let size = u32::from_be_bytes(header[..4].try_into().unwrap());
        let (size, rest) = match size {
            0 if kind == b"mdat" => (rest.len(), rest),
            1 => {
                let (large, rest) = rest.split_at_checked(8).ok_or(INVALID)?;
                let size = usize::try_from(u64::from_be_bytes(large.try_into().unwrap()))
                    .map_err(|_| INVALID)?;
                (size.checked_sub(16).ok_or(INVALID)?, rest)
            }
            n => ((n as usize).checked_sub(8).ok_or(INVALID)?, rest),
        };
        let (body, rest) = rest.split_at_checked(size).ok_or(INVALID)?;
        bytes = rest;
        if matches!(kind, b"rmra" | b"rdrf" | b"cmov" | b"pssh" | b"sinf") {
            return Err(INVALID);
        }
        if kind != name || (kind == b"mdat" && body.is_empty()) {
            continue;
        }
        if found.replace(body).is_some() && name != b"mdat" {
            return Err(INVALID);
        }
    }
    found.ok_or(INVALID)
}

// Version and flags zero, count one. The single entry must fill the table,
// so the system reader cannot see a different description from the one here.
fn entry<'a>(table: &'a [u8], kind: &[u8; 4]) -> Result<&'a [u8], &'static str> {
    let bytes = table.strip_prefix(&1u64.to_be_bytes()).ok_or(INVALID)?;
    let (header, data) = bytes.split_at_checked(8).ok_or(INVALID)?;
    if header[..4] != (bytes.len() as u32).to_be_bytes() || &header[4..] != kind {
        return Err(INVALID);
    }
    Ok(data)
}

// MPEG-4 descriptors carry up to four 7-bit groups of length. Keep the next
// parse inside that length, including when an encoder uses leading zero groups.
fn descriptor(bytes: &[u8], tag: u8) -> Result<&[u8], &'static str> {
    let mut bytes = bytes.strip_prefix(&[tag]).ok_or(INVALID)?;
    let mut size = 0;
    for _ in 0..4 {
        let (&group, tail) = bytes.split_first().ok_or(INVALID)?;
        size = (size << 7) | usize::from(group & 127);
        if group < 128 {
            return tail.get(..size).ok_or(INVALID);
        }
        bytes = tail;
    }
    Err(INVALID)
}

fn local_track(bytes: &[u8], cancel: &Cancel) -> Result<(), &'static str> {
    cancel.check()?;
    if bytes.get(4..8) != Some(b"ftyp") || child(bytes, b"ftyp", cancel)?.len() < 8 {
        return Err(INVALID);
    }
    child(bytes, b"mdat", cancel)?;
    let mut media = bytes;
    for kind in [b"moov", b"trak", b"mdia"] {
        media = child(media, kind, cancel)?;
    }
    let info = child(media, b"minf", cancel)?;
    let references = child(child(info, b"dinf", cancel)?, b"dref", cancel)?;
    // One 'url ' entry with the self-contained flag and no URL.
    if child(media, b"hdlr", cancel)?.get(8..12) != Some(b"soun")
        || entry(references, b"url ")? != [0, 0, 0, 1]
    {
        return Err(INVALID);
    }
    let table = child(child(info, b"stbl", cancel)?, b"stsd", cancel)?;
    let audio = entry(table, b"mp4a")?;
    // Reference 1 and version 0. An MPEG-4 ES descriptor can itself supply
    // an external URL. Only accept inline decoder configuration.
    let esds = child(audio.get(28..).ok_or(INVALID)?, b"esds", cancel)?;
    let es = descriptor(esds.strip_prefix(&[0; 4]).ok_or(INVALID)?, 3)?;
    let [_, _, 0..=31, inline @ ..] = es else {
        return Err(INVALID);
    };
    // MPEG-4 Audio object type and audio stream type. Both OS readers must
    // also identify the actual codec as AAC before conversion.
    if audio[6..10] != [0, 1, 0, 0] || !matches!(descriptor(inline, 4)?, [0x40, 0x14 | 0x15, ..]) {
        return Err(INVALID);
    }
    Ok(())
}

// Native decoders must deliver interleaved PCM16 at the original format.
// Bound the actual frame count, independent of the container's timing tables.
struct Pcm {
    song: Song,
    channels: usize,
    max: usize,
    empty_packets: u8,
}

impl Pcm {
    fn new(rate: u32, channels: u32) -> Result<Self, &'static str> {
        let channels = channels as usize;
        Ok(Self {
            song: Song {
                rate,
                frames: Vec::new(),
            },
            channels,
            max: limit(rate, channels, super::MAX_SECONDS)?,
            empty_packets: 0,
        })
    }

    fn push(&mut self, bytes: &[u8]) -> Result<(), &'static str> {
        // AAC priming and padding may remove whole packets. Allow a short
        // run of those, but never keep reading indefinitely without output.
        if bytes.is_empty() {
            if self.empty_packets >= 8 {
                return Err(INVALID);
            }
            self.empty_packets += 1;
            return Ok(());
        }
        self.empty_packets = 0;
        let stride = self.channels * 2;
        if !bytes.len().is_multiple_of(stride) {
            return Err(INVALID);
        }
        if bytes.len() / stride > self.max - self.song.frames.len() {
            return Err(LARGE);
        }
        self.song.frames.extend(bytes.chunks_exact(stride).map(|f| {
            [
                i16::from_le_bytes([f[0], f[1]]),
                i16::from_le_bytes([f[stride - 2], f[stride - 1]]),
            ]
        }));
        Ok(())
    }

    fn finish(self) -> Loaded {
        (!self.song.frames.is_empty())
            .then_some(self.song)
            .ok_or(INVALID)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn atom(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        [
            &(data.len() as u32 + 8).to_be_bytes(),
            kind.as_slice(),
            data,
        ]
        .concat()
    }

    // Just the structure the preflight reads. No audio or system codec needed.
    fn container(extra_entry: &[u8]) -> Vec<u8> {
        let mut audio = vec![0; 28];
        audio[7] = 1;
        audio.extend(atom(
            b"esds",
            &[0, 0, 0, 0, 3, 7, 0, 1, 0, 4, 2, 0x40, 0x15],
        ));
        let entries = [
            1u64.to_be_bytes().to_vec(),
            extra_entry.to_vec(),
            atom(b"mp4a", &audio),
        ]
        .concat();
        let refs = [1u64.to_be_bytes().to_vec(), atom(b"url ", &[0, 0, 0, 1])].concat();
        let info = [
            atom(b"dinf", &atom(b"dref", &refs)),
            atom(b"stbl", &atom(b"stsd", &entries)),
        ]
        .concat();
        let media = [atom(b"hdlr", b"\0\0\0\0\0\0\0\0soun"), atom(b"minf", &info)].concat();
        [
            atom(b"ftyp", b"M4A \0\0\0\0"),
            atom(b"moov", &atom(b"trak", &atom(b"mdia", &media))),
            atom(b"mdat", &[0]),
        ]
        .concat()
    }

    #[test]
    fn only_a_self_contained_audio_track_reaches_the_codec() {
        let cancel = Cancel::default();
        let file = container(&[]);
        local_track(&file, &cancel).unwrap();
        assert_eq!(
            local_track(&container(&atom(b"enca", &[])), &cancel),
            Err(INVALID)
        );
        for end in 0..file.len() {
            assert_eq!(local_track(&file[..end], &cancel), Err(INVALID));
        }
        for (tag, offset, value) in [
            (b"url ", 7, 0),
            (b"esds", 12, 0x40),
            (b"mp4a", 11, 2),
            (b"mp4a", 0, b'x'),
            (b"soun", 0, b'x'),
        ] {
            let mut bad = file.clone();
            let pos = file.windows(4).position(|w| w == tag).unwrap();
            bad[pos + offset] = value;
            assert_eq!(local_track(&bad, &cancel), Err(INVALID));
        }
        for tag in [b"rmra", b"moov"] {
            let mut bad = file.clone();
            bad.extend(atom(tag, &[]));
            assert_eq!(local_track(&bad, &cancel), Err(INVALID));
        }
        cancel.stop();
        assert_eq!(local_track(&file, &cancel), Err("Music off"));
    }

    #[test]
    fn require_inline_mpeg4_audio_before_opening_the_system_reader() {
        let file = container(&[]);
        let pos = file.windows(4).position(|w| w == b"esds").unwrap();
        for (offset, value) in [(15, 0x6b), (16, 0x11), (14, 32), (9, 2)] {
            let mut bad = file.clone();
            bad[pos + offset] = value;
            assert_eq!(local_track(&bad, &Cancel::default()), Err(INVALID));
        }
    }

    #[test]
    fn empty_trailing_media_data_does_not_hide_a_real_payload() {
        let mut file = container(&[]);
        file.extend(atom(b"mdat", &[]));
        local_track(&file, &Cancel::default()).unwrap();
    }

    #[test]
    fn skip_trimmed_packets_without_permitting_empty_or_stalled_tracks() {
        let mut pcm = Pcm::new(48_000, 2).unwrap();
        for _ in 0..3 {
            pcm.push(&[]).unwrap();
        }
        pcm.push(&[1, 0, 2, 0]).unwrap();
        pcm.push(&[]).unwrap();
        assert_eq!(pcm.finish().unwrap().frames, [[1, 2]]);
        let mut stalled = Pcm::new(48_000, 2).unwrap();
        assert!((0..32).any(|_| stalled.push(&[]).is_err()));
        assert!(stalled.finish().is_err());
    }

    #[test]
    fn bound_actual_output_and_require_complete_frames() {
        let mut pcm = Pcm::new(44_100, 1).unwrap();
        assert_eq!(pcm.max, 44_100 * 1_800);
        pcm.max = 1;
        assert_eq!(pcm.push(&[1]), Err(INVALID));
        pcm.push(&[0, 128]).unwrap();
        assert_eq!(pcm.push(&[0, 0]), Err(LARGE));
        assert_eq!(pcm.finish().unwrap().frames, [[i16::MIN; 2]]);
        let mut pcm = Pcm::new(48_000, 2).unwrap();
        assert_eq!(pcm.push(&[0, 0]), Err(INVALID));
        pcm.push(&[1, 0, 2, 0]).unwrap();
        assert_eq!(pcm.finish().unwrap().frames, [[1, 2]]);
        assert!(Pcm::new(48_000, 2).unwrap().finish().is_err());
    }
}
