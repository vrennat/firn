//! H.264 and AAC MP4 export on the clip worker. The sink writer supplies backpressure
//! and drains synchronously on Finalize. No callbacks or render-thread waits.
use super::foley::RATE;
use std::{ffi::c_void, os::windows::ffi::OsStrExt, path::Path, ptr::null_mut};

use ::windows::{
    Win32::{
        Foundation::{E_UNEXPECTED, ERROR_PROC_NOT_FOUND, HMODULE},
        Media::MediaFoundation::*,
        System::{
            Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
            LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        },
    },
    core::{Error, GUID, HRESULT, Owned, PCWSTR, Result as WinResult, Type, s, w},
};

pub(super) struct Encoder {
    // Rust drops fields in order. Release the writer before MF and COM, even
    // on cancellation. Only finish() commits the MP4 index.
    writer: IMFSinkWriter,
    media: MediaFoundation,
    streams: [u32; 2],
    width: usize,
    fps: u32,
    frames: u32,
    nv12: Vec<u8>,
}

impl Encoder {
    pub(super) fn new(path: &Path, width: u32, height: u32, fps: u32) -> Result<Self, String> {
        if !(2..=1920).contains(&width)
            || !(2..=1080).contains(&height)
            || !width.is_multiple_of(2)
            || !height.is_multiple_of(2)
            || !matches!(fps, 30 | 60)
        {
            return Err("Unsupported Windows clip size or frame rate".into());
        }
        // The caller owns the fresh staging directory and publishes only after finish.
        let mut name: Vec<u16> = path.as_os_str().encode_wide().collect();
        use std::path::{Component, Prefix};
        if name.contains(&0)
            || !path.is_absolute()
            || !matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_)))
            || path.components().any(|c| matches!(c, Component::ParentDir))
            || path.extension().is_none_or(|ext| ext != "mp4")
            || !matches!(path.symlink_metadata(), Err(e) if e.kind()==std::io::ErrorKind::NotFound)
        {
            return Err("Invalid or existing Windows clip path".into());
        }
        name.push(0);
        let media = MediaFoundation::start().map_err(|e| {
            format!("Could not start Windows Media Foundation. Check the Media Feature Pack ({e})")
        })?;
        let (writer, streams) = media
            .writer(&name, width, height, fps)
            .map_err(|e| format!("Could not open the Windows H.264/AAC MP4 encoder ({e})"))?;
        Ok(Self {
            writer,
            media,
            streams,
            width: width as usize,
            fps,
            frames: 0,
            nv12: vec![0; (width * height * 3 / 2) as usize],
        })
    }

    pub(super) fn push(&mut self, rgba: &[u8], pcm: &[i16]) -> Result<(), String> {
        if rgba.len() != self.nv12.len() / 3 * 8 {
            return Err("Wrong RGBA frame size for Windows clip".into());
        }
        if pcm.len() != (RATE / self.fps * 2) as usize {
            return Err("Wrong stereo frame size for Windows clip".into());
        }
        if self.frames >= self.fps * 60 {
            return Err("Clip too long".into());
        }
        let next = self.frames + 1;
        let start = timestamp(self.frames, self.fps);
        let duration = timestamp(next, self.fps) - start;
        to_nv12(rgba, self.width, &mut self.nv12);
        // NV12 and interleaved PCM share the same boundaries, including
        // the occasional extra 100 ns tick at 60 fps.
        let buffers = [self.nv12.as_slice(), bytemuck::cast_slice(pcm)];
        for (stream, bytes) in self.streams.into_iter().zip(buffers) {
            self.media
                .sample(bytes, start, duration)
                // SAFETY: the sample owns its buffer and stream belongs to this writer.
                .and_then(|sample| unsafe { self.writer.WriteSample(stream, &sample) })
                .map_err(|e| format!("Windows failed to encode frame {next} ({e})"))?;
        }
        self.frames = next;
        Ok(())
    }

    pub(super) fn finish(self) -> Result<(), String> {
        if self.frames == 0 {
            return Err("Cannot save an empty clip".into());
        }
        // SAFETY: BeginWriting succeeded and consuming self prevents another Finalize.
        unsafe { self.writer.Finalize() }
            .map_err(|e| format!("Windows failed to finish the MP4 ({e})"))
    }
}

// MF uses 100 ns units. Difference consecutive boundaries so even 60 fps
// lands exactly on the second instead of accumulating rounded durations.
fn timestamp(frame: u32, fps: u32) -> i64 {
    i64::from(frame) * 10_000_000 / i64::from(fps)
}

// Top-down, tightly packed BT.709 studio-range NV12. Feed H.264 directly,
// avoiding the optional RGB converter and Windows bottom-up RGB convention.
fn to_nv12(rgba: &[u8], width: usize, output: &mut [u8]) {
    let (y, uv) = output.split_at_mut(rgba.len() / 4);
    for (luma, pixel) in y.iter_mut().zip(rgba.as_chunks::<4>().0) {
        let [r, g, b] = [pixel[0], pixel[1], pixel[2]].map(i32::from);
        *luma = (16 + ((11966 * r + 40254 * g + 4064 * b + 32768) >> 16)) as u8;
    }
    // Average each 2x2 block before rounding chroma.
    for (rows, dest) in rgba.chunks_exact(8 * width).zip(uv.chunks_exact_mut(width)) {
        let (top, bottom) = rows.split_at(4 * width);
        for ((a, b), pair) in top
            .as_chunks::<8>()
            .0
            .iter()
            .zip(bottom.as_chunks::<8>().0)
            .zip(dest.as_chunks_mut::<2>().0)
        {
            let [r, g, b] = [0usize, 1, 2].map(|i| {
                i32::from(a[i]) + i32::from(a[4 + i]) + i32::from(b[i]) + i32::from(b[4 + i])
            });
            pair[0] = (128 + ((-6596 * r - 22189 * g + 28785 * b + 131072) >> 18)) as u8;
            pair[1] = (128 + ((28785 * r - 26145 * g - 2640 * b + 131072) >> 18)) as u8;
        }
    }
}

// Windows N without the Media Feature Pack can lack both DLLs. Only bind
// these six exports on demand so their absence never prevents game startup.
// The remaining operations use the windows crate's generated COM methods.
type Out = *mut *mut c_void;
type Start = unsafe extern "system" fn(u32, u32) -> HRESULT;
type Stop = unsafe extern "system" fn() -> HRESULT;
type Create = unsafe extern "system" fn(Out) -> HRESULT;
type CreateBuffer = unsafe extern "system" fn(u32, Out) -> HRESULT;
type CreateWriter = unsafe extern "system" fn(PCWSTR, *mut c_void, *mut c_void, Out) -> HRESULT;

struct MediaFoundation {
    shutdown: Stop,
    create_type: Create,
    create_sample: Create,
    create_buffer: CreateBuffer,
    create_writer: CreateWriter,
    _com: Apartment,
    // Owned HMODULEs also keep the session on the initializing thread.
    _platform: Owned<HMODULE>,
    _read_write: Owned<HMODULE>,
}

struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: exactly one balance for CoInitializeEx, including S_FALSE.
        unsafe { CoUninitialize() }
    }
}

impl Drop for MediaFoundation {
    fn drop(&mut self) {
        // SAFETY: all interfaces have been released. Both DLLs and COM are live.
        unsafe {
            let _ = (self.shutdown)();
        }
    }
}

impl MediaFoundation {
    fn start() -> WinResult<Self> {
        // SAFETY: load only the named system DLLs. Each function is cast to
        // its Win32 ABI from windows::Win32::Media::MediaFoundation. Keep the
        // module references alive until after MFShutdown and CoUninitialize.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            let com = Apartment;
            let platform = Owned::new(LoadLibraryExW(
                w!("mfplat.dll"),
                None,
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            )?);
            let read_write = Owned::new(LoadLibraryExW(
                w!("mfreadwrite.dll"),
                None,
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            )?);
            macro_rules! export {
                ($dll:ident, $name:literal, $ty:ty) => {{
                    let addr = GetProcAddress(*$dll, s!($name))
                        .ok_or_else(|| Error::from_hresult(ERROR_PROC_NOT_FOUND.to_hresult()))?;
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(addr)
                }};
            }
            let startup = export!(platform, "MFStartup", Start);
            let shutdown = export!(platform, "MFShutdown", Stop);
            let create_type = export!(platform, "MFCreateMediaType", Create);
            let create_sample = export!(platform, "MFCreateSample", Create);
            let create_buffer = export!(platform, "MFCreateMemoryBuffer", CreateBuffer);
            let create_writer = export!(read_write, "MFCreateSinkWriterFromURL", CreateWriter);
            startup(MF_VERSION, MFSTARTUP_NOSOCKET).ok()?;
            Ok(Self {
                shutdown,
                create_type,
                create_sample,
                create_buffer,
                create_writer,
                _com: com,
                _platform: platform,
                _read_write: read_write,
            })
        }
    }

    fn writer(
        &self,
        name: &[u16],
        width: u32,
        height: u32,
        fps: u32,
    ) -> WinResult<(IMFSinkWriter, [u32; 2])> {
        assert_eq!(name.last(), Some(&0));
        // SAFETY: name is a terminated UTF-16 string. The factory
        // returns an owned IMFSinkWriter on success. All GUIDs and media
        // types stay valid for the calls. Each input matches the dimensions
        // or channel count and timing of its corresponding output.
        unsafe {
            let mut raw = null_mut();
            (self.create_writer)(PCWSTR(name.as_ptr()), null_mut(), null_mut(), &mut raw).ok()?;
            let writer = IMFSinkWriter::from_abi(raw)?;
            let new_type = || {
                let mut raw = null_mut();
                (self.create_type)(&mut raw).ok()?;
                IMFMediaType::from_abi(raw)
            };
            let media_type = |major: &GUID, subtype: &GUID| -> WinResult<IMFMediaType> {
                let ty = new_type()?;
                ty.SetGUID(&MF_MT_MAJOR_TYPE, major)?;
                ty.SetGUID(&MF_MT_SUBTYPE, subtype)?;
                Ok(ty)
            };
            let video = |subtype: &GUID| -> WinResult<IMFMediaType> {
                let ty = media_type(&MFMediaType_Video, subtype)?;
                let pair = |a: u32, b: u32| (u64::from(a) << 32) | u64::from(b);
                ty.SetUINT64(&MF_MT_FRAME_SIZE, pair(width, height))?;
                ty.SetUINT64(&MF_MT_FRAME_RATE, pair(fps, 1))?;
                ty.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
                ty.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                ty.SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)?;
                ty.SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)?;
                ty.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)?;
                ty.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
                Ok(ty)
            };
            let audio = |subtype: &GUID, bytes: u32| -> WinResult<IMFMediaType> {
                let ty = media_type(&MFMediaType_Audio, subtype)?;
                ty.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
                ty.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE)?;
                ty.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                ty.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, bytes)?;
                Ok(ty)
            };
            let output = video(&MFVideoFormat_H264)?;
            // Match the Mac writer, including for smaller portrait frames.
            let bitrate = (width * height * fps / 5).clamp(6_000_000, 24_000_000);
            output.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)?;
            output.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;
            let aac = audio(&MFAudioFormat_AAC, 20_000)?; // 160 kb/s
            aac.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?; // raw AAC for MP4
            aac.SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29)?;
            let picture = writer.AddStream(&output)?;
            let sound = writer.AddStream(&aac)?;
            let input = video(&MFVideoFormat_NV12)?;
            input.SetUINT32(&MF_MT_DEFAULT_STRIDE, width)?;
            input.SetUINT32(&MF_MT_SAMPLE_SIZE, width * height * 3 / 2)?;
            let pcm = audio(&MFAudioFormat_PCM, RATE * 4)?;
            pcm.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4)?;
            // With B pictures, the Windows MP4 sink can move the first video
            // PTS one frame past the first sound. Request display order instead
            // of shifting PCM on every machine. A blank media type is also an
            // IMFAttributes store, so no extra DLL export is needed.
            let options = new_type()?;
            options.SetUINT32(&CODECAPI_AVEncMPVDefaultBPictureCount, 0)?;
            writer
                .SetInputMediaType(picture, &input, &options)
                .or_else(|_| writer.SetInputMediaType(picture, &input, None))?;
            writer.SetInputMediaType(sound, &pcm, None)?;
            writer.BeginWriting()?;
            Ok((writer, [picture, sound]))
        }
    }

    fn sample(&self, bytes: &[u8], start: i64, duration: i64) -> WinResult<IMFSample> {
        let len = u32::try_from(bytes.len()).expect("bounded frame size");
        // SAFETY: size is bounded at construction. The factory returns a
        // fresh buffer of at least len bytes, writable until Unlock. There
        // are no fallible operations between Lock and Unlock. The sample
        // retains the buffer even after the next frame reuses our scratch.
        unsafe {
            let mut raw = null_mut();
            (self.create_buffer)(len, &mut raw).ok()?;
            let buffer = IMFMediaBuffer::from_abi(raw)?;
            let mut dest = null_mut();
            let mut capacity = 0;
            buffer.Lock(&mut dest, Some(&mut capacity), None)?;
            if dest.is_null() || capacity < len {
                buffer.Unlock()?;
                return Err(Error::from_hresult(E_UNEXPECTED));
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), dest, bytes.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(len)?;
            let mut raw = null_mut();
            (self.create_sample)(&mut raw).ok()?;
            let sample = IMFSample::from_abi(raw)?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(start)?;
            sample.SetSampleDuration(duration)?;
            Ok(sample)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nv12_preserves_orientation_and_studio_range() {
        let mut rgba = Vec::new();
        for colors in [
            [[255, 0, 0, 255], [255, 255, 255, 255]],
            [[0, 0, 255, 255], [0, 0, 0, 255]],
        ] {
            for _ in 0..2 {
                for color in colors {
                    rgba.extend(color);
                    rgba.extend(color);
                }
            }
        }
        let mut nv12 = [0; 24];
        to_nv12(&rgba, 4, &mut nv12);
        assert_eq!(&nv12[..8], &[63, 63, 235, 235, 63, 63, 235, 235]);
        assert_eq!(&nv12[8..16], &[32, 32, 16, 16, 32, 32, 16, 16]);
        assert_eq!(&nv12[16..], &[102, 240, 128, 128, 240, 118, 128, 128]);
    }

    #[test]
    fn chroma_averages_all_four_pixels() {
        let rgba = [
            [255, 0, 0, 255],
            [0, 255, 0, 255],
            [0, 0, 255, 255],
            [0, 0, 0, 255],
        ];
        let mut nv12 = [0; 6];
        to_nv12(rgba.as_flattened(), 2, &mut nv12);
        assert_eq!(&nv12[4..], &[128, 128]);
    }

    #[test]
    fn frame_durations_add_to_a_second() {
        for fps in [30, 60] {
            let duration = (0..fps).map(|i| timestamp(i + 1, fps) - timestamp(i, fps));
            assert_eq!(duration.sum::<i64>(), 10_000_000);
        }
    }

    #[test]
    #[ignore = "requires Windows Media Foundation and FIRN_TEST_MP4_DIR pointing at a new folder"]
    fn synthetic_windows_mp4() {
        let folder = std::env::var_os("FIRN_TEST_MP4_DIR").expect("provide a new output directory");
        std::fs::create_dir(&folder).unwrap();
        let path = Path::new(&folder).join("synthetic.mp4");
        let mut encoder = Encoder::new(&path, 1280, 720, 30).unwrap();
        let pcm = [0; (RATE / 30 * 2) as usize];
        assert!(encoder.push(&[], &pcm).is_err());
        let mut rgba = vec![0; 1280 * 720 * 4];
        // The white bar moves right across red sky and blue ground for one second.
        for frame in 0..30 {
            for (i, pixel) in rgba.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let color = if (frame * 42..frame * 42 + 42).contains(&(i % 1280)) {
                    [255; 4]
                } else if i < 1280 * 360 {
                    [255, 0, 0, 255]
                } else {
                    [0, 0, 255, 255]
                };
                pixel.copy_from_slice(&color);
            }
            encoder.push(&rgba, &pcm).unwrap();
        }
        encoder.finish().unwrap();
        assert!(Encoder::new(&path, 1280, 720, 30).is_err());
        let mp4 = std::fs::read(&path).unwrap();
        assert_eq!(&mp4[4..8], b"ftyp");
        for atom in [b"avc1", b"mp4a", b"mdat", b"moov"] {
            assert!(mp4.windows(4).any(|bytes| bytes == atom));
        }
        eprintln!("Inspect {}", path.display());
    }
}
