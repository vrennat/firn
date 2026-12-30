//! AVFoundation on the encoding thread. The bridge copies each row into
//! its own pixel buffer and retains a copy of the associated PCM.
use std::{
    ffi::{CString, c_char, c_void},
    os::unix::ffi::OsStrExt,
    path::Path,
    ptr::NonNull,
};

unsafe extern "C" {
    fn firn_movie_open(path: *const c_char, w: u32, h: u32, fps: u32) -> *mut c_void;
    fn firn_movie_frame(
        handle: *mut c_void,
        rgba: *const u8,
        length: usize,
        pcm: *const i16,
        count: usize,
    ) -> bool;
    fn firn_movie_close(handle: *mut c_void, finish: bool) -> bool;
}

pub(super) struct Encoder(Option<NonNull<c_void>>);

impl Encoder {
    pub(super) fn new(path: &Path, width: u32, height: u32, fps: u32) -> Result<Self, String> {
        let name = CString::new(path.as_os_str().as_bytes()).map_err(|_| "Invalid clip path")?;
        // SAFETY: name lives through this call. The bridge builds a URL by
        // value and returns one retained object, owned only by this Encoder.
        let raw = unsafe { firn_movie_open(name.as_ptr(), width, height, fps) };
        let handle = NonNull::new(raw).ok_or("Couldn’t start the Mac video encoder")?;
        Ok(Self(Some(handle)))
    }

    pub(super) fn push(&mut self, rgba: &[u8], pcm: &[i16]) -> Result<(), String> {
        let handle = self.0.unwrap();
        // SAFETY: exclusive access to the live handle. The bridge validates
        // both lengths and copies both slices before returning.
        if unsafe {
            firn_movie_frame(
                handle.as_ptr(),
                rgba.as_ptr(),
                rgba.len(),
                pcm.as_ptr(),
                pcm.len(),
            )
        } {
            Ok(())
        } else {
            Err("Couldn’t encode this frame".into())
        }
    }

    pub(super) fn finish(mut self) -> Result<(), String> {
        let handle = self.0.take().unwrap();
        // SAFETY: take transfers the only retained reference to close.
        if unsafe { firn_movie_close(handle.as_ptr(), true) } {
            Ok(())
        } else {
            Err("Couldn’t finish the MP4".into())
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            // SAFETY: unfinished handles have not been passed to close.
            unsafe { firn_movie_close(handle.as_ptr(), false) };
        }
    }
}
