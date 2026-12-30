//! Bind Media Foundation on demand, as in clips/windows.rs. Windows N
//! without the Media Feature Pack must still start and play WAV and MP3.
use super::{Cancel, INVALID, Loaded, Pcm};
use ::windows::{
    Win32::{
        Foundation::E_FAIL,
        Media::MediaFoundation::*,
        System::{
            Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
            LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        },
        UI::Shell::SHCreateMemStream,
    },
    core::{Error, HRESULT, Interface, Owned, Result as WinResult, Type, s, w},
};
use std::{ffi::c_void, ptr::null_mut};

const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: balance the successful CoInitializeEx on this worker.
        unsafe { CoUninitialize() }
    }
}

struct Session(unsafe extern "system" fn() -> HRESULT);
impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: all interfaces have dropped. Both libraries and COM are live.
        unsafe {
            let _ = (self.0)();
        }
    }
}

pub(super) fn decode(bytes: &[u8], cancel: &Cancel) -> Loaded {
    read(bytes, cancel).unwrap_or(Err(INVALID))
}

fn read(bytes: &[u8], cancel: &Cancel) -> WinResult<Loaded> {
    type Out = *mut *mut c_void;
    type Start = unsafe extern "system" fn(u32, u32) -> HRESULT;
    type Stop = unsafe extern "system" fn() -> HRESULT;
    type MediaType = unsafe extern "system" fn(Out) -> HRESULT;
    type Stream = unsafe extern "system" fn(*mut c_void, Out) -> HRESULT;
    type Reader = unsafe extern "system" fn(*mut c_void, *mut c_void, Out) -> HRESULT;

    // SAFETY: system DLLs only. The five signatures match windows::Win32::
    // Media::MediaFoundation. Drop order releases all COM objects before
    // shutdown and keeps the modules alive while their exports are in use.
    unsafe {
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
                let addr =
                    GetProcAddress(*$dll, s!($name)).ok_or_else(|| Error::from_hresult(E_FAIL))?;
                std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(addr)
            }};
        }
        let start = export!(platform, "MFStartup", Start);
        let stop = export!(platform, "MFShutdown", Stop);
        let make_stream = export!(platform, "MFCreateMFByteStreamOnStream", Stream);
        let make_reader = export!(read_write, "MFCreateSourceReaderFromByteStream", Reader);
        let make_type = export!(platform, "MFCreateMediaType", MediaType);
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let _com = Apartment;
        start(MF_VERSION, MFSTARTUP_NOSOCKET).ok()?;
        let _session = Session(stop);

        // SHCreateMemStream copies our bounded bytes. The three factories
        // each return one owned COM reference on success.
        let memory = SHCreateMemStream(Some(bytes)).ok_or_else(|| Error::from_hresult(E_FAIL))?;
        let mut raw = null_mut();
        make_stream(memory.as_raw(), &mut raw).ok()?;
        let stream = IMFByteStream::from_abi(raw)?;
        if let Ok(attributes) = stream.cast::<IMFAttributes>() {
            attributes.SetString(&MF_BYTESTREAM_CONTENT_TYPE, w!("audio/mp4"))?;
        }
        let mut raw = null_mut();
        make_reader(stream.as_raw(), null_mut(), &mut raw).ok()?;
        let reader = IMFSourceReader::from_abi(raw)?;
        let input = reader.GetNativeMediaType(AUDIO, 0)?;
        if input.GetGUID(&MF_MT_SUBTYPE)? != MFAudioFormat_AAC {
            return Ok(Err(INVALID));
        }
        let rate = input.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?;
        let channels = input.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?;
        let pcm = match Pcm::new(rate, channels) {
            Ok(pcm) => pcm,
            Err(e) => return Ok(Err(e)),
        };
        let mut raw = null_mut();
        make_type(&mut raw).ok()?;
        let format = IMFMediaType::from_abi(raw)?;
        format.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        format.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
        format.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        reader.SetCurrentMediaType(AUDIO, None, &format)?;
        let output = reader.GetCurrentMediaType(AUDIO)?;
        if output.GetGUID(&MF_MT_SUBTYPE)? != MFAudioFormat_PCM
            || output.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)? != channels
            || output.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)? != rate
            || output.GetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE)? != 16
            || output.GetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT)? != channels * 2
        {
            return Ok(Err(INVALID));
        }
        samples(&reader, pcm, cancel)
    }
}

fn samples(reader: &IMFSourceReader, mut pcm: Pcm, cancel: &Cancel) -> WinResult<Loaded> {
    let eof = MF_SOURCE_READERF_ENDOFSTREAM.0 as u32;
    loop {
        if let Err(e) = cancel.check() {
            return Ok(Err(e));
        }
        let mut sample = None;
        let mut flags = 0;
        // SAFETY: the synchronous reader writes to two live stack outputs.
        unsafe { reader.ReadSample(AUDIO, 0, None, Some(&mut flags), None, Some(&mut sample))? };
        if flags & !eof != 0 {
            return Ok(Err(INVALID)); // Includes mid-stream format changes.
        }
        if let Some(sample) = sample {
            // SAFETY: the owned sample stays live and unchanged for these
            // queries. Do not coalesce an empty or oversized sample.
            let length = unsafe {
                if sample.GetBufferCount()? == 0 {
                    0
                } else {
                    sample.GetTotalLength()?
                }
            };
            let result = if length == 0 {
                pcm.push(&[])
            } else if length > 1024 * 1024 {
                Err(INVALID)
            } else {
                // SAFETY: the sample owns its buffer. Check the initialized
                // byte count, borrow only while locked, and always unlock.
                unsafe {
                    let buffer = sample.ConvertToContiguousBuffer()?;
                    let (mut data, mut capacity, mut len) = (null_mut(), 0, 0);
                    buffer.Lock(&mut data, Some(&mut capacity), Some(&mut len))?;
                    let result = if data.is_null() || len > capacity || len != length {
                        Err(INVALID)
                    } else {
                        pcm.push(std::slice::from_raw_parts(data, len as usize))
                    };
                    buffer.Unlock()?;
                    result
                }
            };
            if let Err(e) = result {
                return Ok(Err(e));
            }
        } else if flags == 0 {
            return Ok(Err(INVALID));
        }
        if flags & eof != 0 {
            return Ok(pcm.finish());
        }
    }
}
